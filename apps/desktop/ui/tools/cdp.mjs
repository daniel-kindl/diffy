// A headless Chromium driven through the DevTools protocol, for the developer
// checks of the page (scroll_check.mjs, list_check.mjs, comparing_check.mjs). Chromium is the
// engine of WebView2, the engine of the Windows app. The page is the built one
// (dist) with the stub backend (stub.py), served from a free local port.
//
// Needs Node 22 or later (the global WebSocket), python3 (it prints the stub), and
// a headless Chromium: CHROME names the program, the default is
// /usr/lib64/chromium-browser/headless_shell.
import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Start the browser and the server. `theme` is light or dark; `forced` turns on
 * forced colors; `before` is a script that runs in the page before its own scripts
 * (a test flag for the stub). It returns the helpers and a `close`.
 */
// Each started browser, stopped when the tool exits: one handler for every page.
const browsers = new Set();
process.once("exit", () => {
  for (const stop of browsers) stop();
});
// A signal does not run the exit handler, and the browser has its own process
// group, so Ctrl+C would not reach it: exit, which stops each browser.
for (const [signal, code] of [
  ["SIGINT", 130],
  ["SIGTERM", 143],
  ["SIGHUP", 129],
]) {
  process.once(signal, () => process.exit(code));
}

export async function startPage({
  theme = "light",
  forced = false,
  before = "",
  width = 1280,
  height = 720,
} = {}) {
  const here = fileURLToPath(new URL(".", import.meta.url));
  const dist = join(here, "..", "dist");
  const chrome = process.env.CHROME ?? "/usr/lib64/chromium-browser/headless_shell";
  const stub = execFileSync(
    "python3",
    [
      "-c",
      `import sys; sys.path.insert(0, ${JSON.stringify(here)}); from stub import make_stub; print(make_stub(${JSON.stringify(theme)}))`,
    ],
    { encoding: "utf8" },
  );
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
  const profile = mkdtempSync(join(tmpdir(), "diffy-chromium-"));
  const browser = spawn(
    chrome,
    [
      "--no-sandbox",
      "--disable-gpu",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      `--window-size=${width},${height}`,
      "about:blank",
    ],
    // Its own process group on Linux, so that a stop also reaches the helper
    // processes, which otherwise still write to the profile after it is removed.
    { stdio: ["ignore", "ignore", "pipe"], detached: process.platform !== "win32" },
  );
  const stop = () => {
    try {
      process.kill(process.platform === "win32" ? browser.pid : -browser.pid, "SIGKILL");
    } catch {
      // The browser has already exited.
    }
    rmSync(profile, { recursive: true, force: true });
  };
  browsers.add(stop);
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
    const r = await send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (r.exceptionDetails)
      throw new Error(r.exceptionDetails.exception?.description ?? "the script failed");
    return r.result.value;
  };
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Page.addScriptToEvaluateOnNewDocument", { source: before + "\n" + stub });
  await send("Emulation.setEmulatedMedia", {
    features: [
      { name: "forced-colors", value: forced ? "active" : "none" },
      { name: "prefers-color-scheme", value: theme },
    ],
  });
  await send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: false,
  });
  return {
    url,
    send,
    evaluate,
    /** Load the page again at a window size, and wait for it to draw. */
    async load(w = width, h = height, scale = 1) {
      await send("Emulation.setDeviceMetricsOverride", {
        width: w,
        height: h,
        deviceScaleFactor: scale,
        mobile: false,
      });
      await send("Page.navigate", { url });
      await sleep(3500);
    },
    async key(key, code, windowsVirtualKeyCode) {
      await send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode });
    },
    /** Stop the browser and remove its profile. The exit handler removes it again. */
    close() {
      stop();
      server.close();
    },
  };
}
