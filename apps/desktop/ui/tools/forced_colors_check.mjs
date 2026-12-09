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
import { writeFileSync } from "node:fs";
import { sleep, startPage } from "./cdp.mjs";

const out = process.argv[2];
const theme = process.env.THEME ?? "light";
// FORCED=off leaves the emulation out: a control that must fail the first check.
const page = await startPage({ theme, forced: process.env.FORCED !== "off" });
const { send, evaluate } = page;
await page.load();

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

// An open disclosure panel (#482): its shadow is gone in forced colors, so its
// border must show it.
await evaluate(`document.getElementById('options-menu').open = true`);
await sleep(300);
const panel = JSON.parse(
  await evaluate(String.raw`(() => {
  const p = document.querySelector('#options-menu > .menu-panel'); const s = getComputedStyle(p);
  const rgb = (c) => { const m = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(c); return m ? [+m[1], +m[2], +m[3]] : null; };
  const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
  const [l1, l2] = [lum(rgb(s.borderTopColor)), lum(rgb(s.backgroundColor))].sort((a, b) => b - a);
  return JSON.stringify({ style: s.borderTopStyle, width: parseFloat(s.borderTopWidth), ratio: (l1 + 0.05) / (l2 + 0.05) });
})()`),
);
await evaluate(`document.getElementById('options-menu').open = false`);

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

expect(
  panel.style !== "none" && panel.width >= 1 && panel.ratio >= 3,
  `an open panel of the bar has a border with a contrast of ${panel.ratio.toFixed(1)}:1`,
);

page.close();
process.exit(failures.length ? 1 : 0);
