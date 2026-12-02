// Check the page in forced colors (Windows High Contrast), a developer tool (#113).
//
// It starts the installed Chromium (the engine of WebView2, so the engine of the
// Windows app) in headless mode, emulates `forced-colors: active` through the
// DevTools protocol, loads the built page with the stub backend (stub.py) and
// measures it. In forced colors the system replaces the colors of the page, so
// what must still tell a change, a focus and a boundary is not color: the gutter
// marks, the underline of a changed word, the outline of the focus, the borders.
//
// Needs Node 22 or later (the global WebSocket), python3 (it prints the stub), and
// a headless Chromium: CHROME names the program, the default is
// /usr/lib64/chromium-browser/headless_shell.
//
//     npm run build
//     node tools/forced_colors_check.mjs [out.png]
//     THEME=dark node tools/forced_colors_check.mjs   (the dark theme)
//     FORCED=off node tools/forced_colors_check.mjs   (a control: it must fail)
//
// It prints each result and exits with 0 when every check passes, 1 otherwise.
import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const dist = join(here, "..", "dist");
const chrome = process.env.CHROME ?? "/usr/lib64/chromium-browser/headless_shell";
const out = process.argv[2];
const theme = process.env.THEME ?? "light";

// The stub backend (shared with the other tools), as a script for every page.
const stub = execFileSync(
  "python3",
  [
    "-c",
    `import sys; sys.path.insert(0, ${JSON.stringify(here)}); from stub import make_stub; print(make_stub(${JSON.stringify(theme)}))`,
  ],
  { encoding: "utf8" },
);

// A static server for dist, on a free port, so the page has a real origin.
const types = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".ttf": "font/ttf",
  ".woff2": "font/woff2",
  ".json": "application/json",
  ".svg": "image/svg+xml",
};
const server = createServer((req, res) => {
  const path = normalize(decodeURIComponent((req.url ?? "/").split("?")[0] ?? "/")).replace(
    /^(\.\.[/\\])+/,
    "",
  );
  let file = join(dist, path === "/" ? "index.html" : path);
  try {
    if (statSync(file).isDirectory()) file = join(file, "index.html");
    res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
    res.end(readFileSync(file));
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const url = `http://127.0.0.1:${server.address().port}/`;

// Chromium with a DevTools port that it picks itself and prints.
const profile = mkdtempSync(join(tmpdir(), "diffy-forced-"));
const browser = spawn(
  chrome,
  [
    "--no-sandbox",
    "--disable-gpu",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--window-size=1280,720",
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
const port = await new Promise((resolve, reject) => {
  let text = "";
  browser.stderr.on("data", (d) => {
    text += d;
    const m = text.match(/ws:\/\/127\.0\.0\.1:(\d+)\//);
    if (m) resolve(m[1]);
  });
  browser.on("exit", () => reject(new Error("the browser stopped: " + text.slice(0, 300))));
  setTimeout(() => reject(new Error("the browser did not start")), 15000);
});
const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const ws = new WebSocket(list.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r));
let id = 0;
const waiting = new Map();
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting.has(m.id)) waiting.get(m.id)(m);
});
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const n = ++id;
    waiting.set(n, (m) =>
      m.error ? reject(new Error(method + ": " + m.error.message)) : resolve(m.result),
    );
    ws.send(JSON.stringify({ id: n, method, params }));
  });
const evaluate = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (r.exceptionDetails)
    throw new Error(r.exceptionDetails.exception?.description ?? "the script failed");
  return r.result.value;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

await send("Page.enable");
await send("Runtime.enable");
await send("Page.addScriptToEvaluateOnNewDocument", { source: stub });
// FORCED=off leaves the emulation out: a control that must fail the first check.
await send("Emulation.setEmulatedMedia", {
  features: [
    { name: "forced-colors", value: process.env.FORCED === "off" ? "none" : "active" },
    { name: "prefers-color-scheme", value: theme },
  ],
});
await send("Page.navigate", { url });
await sleep(4000);

// The measures run in the page. A color is read from the computed style, which
// is the forced color when the system has replaced it.
const MEASURE = String.raw`(() => {
  const rgb = (c) => { const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?/.exec(c); return m ? [+m[1], +m[2], +m[3], m[4] === undefined ? 1 : +m[4]] : null; };
  const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
  const ratio = (a, b) => { const x = rgb(a), y = rgb(b); if (!x || !y) return 0; const [l1, l2] = [lum(x), lum(y)].sort((p, q) => q - p); return (l1 + 0.05) / (l2 + 0.05); };
  const bg = getComputedStyle(document.body).backgroundColor;
  const fg = getComputedStyle(document.body).color;
  const marks = [...document.querySelectorAll('#right [class*="diffy-mark-"], #left [class*="diffy-mark-"]')].map((e) => {
    const p = getComputedStyle(e, '::before');
    return { cls: [...e.classList].find((c) => c.startsWith('diffy-mark-')), content: p.content, color: p.color, ratio: ratio(p.color, bg), shown: e.getBoundingClientRect().width > 0 };
  });
  const intra = [...document.querySelectorAll('.diffy-intra-added, .diffy-intra-removed')].map((e) => { const s = getComputedStyle(e); return { line: s.textDecorationLine, width: s.textDecorationThickness, color: s.textDecorationColor, ratio: ratio(s.textDecorationColor, bg) }; });
  const numbers = [...document.querySelectorAll('#right .line-numbers, #left .line-numbers')].map((e) => ratio(getComputedStyle(e).color, bg));
  const button = getComputedStyle(document.getElementById('view-mode'));
  const tab = document.querySelector('#tablist .tab.active');
  const tabStyle = tab ? getComputedStyle(tab) : null;
  return JSON.stringify({
    forced: matchMedia('(forced-colors: active)').matches,
    bg, fg, textRatio: ratio(fg, bg),
    marks, intra, numbers,
    button: { style: button.borderTopStyle, width: parseFloat(button.borderTopWidth), ratio: ratio(button.borderTopColor, bg) },
    tab: tabStyle && { width: parseFloat(tabStyle.borderBottomWidth), style: tabStyle.borderBottomStyle, ratio: ratio(tabStyle.borderBottomColor, bg) },
  });
})()`;
const m = JSON.parse(await evaluate(MEASURE));

// The focus ring: Tab until a control has the focus, then read its outline.
await send("Input.dispatchKeyEvent", {
  type: "keyDown",
  key: "Tab",
  code: "Tab",
  windowsVirtualKeyCode: 9,
});
await send("Input.dispatchKeyEvent", {
  type: "keyUp",
  key: "Tab",
  code: "Tab",
  windowsVirtualKeyCode: 9,
});
await sleep(300);
const focus = JSON.parse(
  await evaluate(String.raw`(() => {
  const e = document.activeElement; const s = getComputedStyle(e);
  const rgb = (c) => { const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(c); return m ? [+m[1], +m[2], +m[3]] : null; };
  const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
  const bg = getComputedStyle(document.body).backgroundColor;
  const [l1, l2] = [lum(rgb(s.outlineColor)), lum(rgb(bg))].sort((a, b) => b - a);
  return JSON.stringify({ tag: e.tagName, id: e.id, style: s.outlineStyle, width: parseFloat(s.outlineWidth), ratio: (l1 + 0.05) / (l2 + 0.05) });
})()`),
);

if (out) {
  const shot = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(out, Buffer.from(shot.data, "base64"));
}

const failures = [];
const expect = (ok, message) => {
  console.log((ok ? "PASS " : "FAIL ") + message);
  if (!ok) failures.push(message);
};
expect(m.forced, "forced colors are active in the page");
expect(
  m.textRatio >= 4.5,
  `the text has a contrast of ${m.textRatio.toFixed(1)}:1 on the page (the system colors)`,
);
const kinds = new Set(m.marks.filter((x) => x.shown).map((x) => x.cls));
expect(
  m.marks.length > 0 &&
    m.marks.every((x) => x.content && x.content !== "none" && x.content !== "normal"),
  `each changed line has a gutter mark with text (${m.marks.length} marks)`,
);
expect(
  kinds.has("diffy-mark-modified") && kinds.has("diffy-mark-added"),
  `the marks name the kinds of change (${[...kinds].join(", ")})`,
);
expect(
  m.marks.every((x) => x.ratio >= 4.5),
  `each mark has a contrast of at least 4.5:1 (lowest ${Math.min(...m.marks.map((x) => x.ratio)).toFixed(1)})`,
);
expect(
  m.numbers.length > 0 && Math.min(...m.numbers) >= 4.5,
  `the line numbers of Monaco have a contrast of at least 4.5:1 (${m.numbers.length} numbers, lowest ${m.numbers.length ? Math.min(...m.numbers).toFixed(1) : "n/a"})`,
);
expect(
  m.intra.length > 0 &&
    m.intra.every((x) => x.line.includes("underline") && parseFloat(x.width) >= 2 && x.ratio >= 3),
  `a changed word is underlined, 2 px or more, with a contrast of 3:1 (${m.intra.length} marks)`,
);
expect(
  m.button.style !== "none" && m.button.width >= 1 && m.button.ratio >= 3,
  `a button has a border with a contrast of ${m.button.ratio.toFixed(1)}:1`,
);
expect(
  !!m.tab && m.tab.style !== "none" && m.tab.width >= 3 && m.tab.ratio >= 3,
  `the active tab has a thick underline with a contrast of ${m.tab ? m.tab.ratio.toFixed(1) : "n/a"}:1`,
);
expect(
  focus.style !== "none" && focus.width >= 2 && focus.ratio >= 3,
  `the focus has an outline of ${focus.width}px with a contrast of ${focus.ratio.toFixed(1)}:1 (${focus.tag}#${focus.id})`,
);

browser.kill();
server.close();
process.exit(failures.length ? 1 : 0);
