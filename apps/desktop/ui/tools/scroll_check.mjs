// Measure the smoothness of scrolling a large comparison (spec section 18: 60 FPS
// normal scrolling), a developer tool. It runs the built page with the stub
// backend in headless Chromium (the engine of WebView2, see cdp.mjs), shows a
// comparison of 20,000 lines with a change in every 20th line, folds nothing, and
// scrolls the head editor with real wheel input (a notch every 16 ms) for 4 s while
// the page records the time of every animation frame.
// It reports the frames per second and the longest frames.
//
// The browser draws with the CPU here (no GPU in the container), so the numbers
// are a lower bound for the drawing, and they include the cost of Monaco and the
// page. They are not a measure of the app window on the reference host.
//
//     npm run build
//     node tools/scroll_check.mjs
//
// It prints the result as one JSON line. It exits with 0 when the median frame is
// 17 ms or less (60 FPS) and no frame is longer than 100 ms, and with 1 otherwise.
import { sleep, startPage } from "./cdp.mjs";

const LINES = Number(process.env.LINES ?? 20000);
const page = await startPage({ before: `window.__big = ${LINES};` });
// A page that hangs must not leave the browser running.
const guard = setTimeout(() => {
  console.log("FAIL the page did not answer in 90 s");
  page.close();
  process.exit(1);
}, 90000);
await page.load(1280, 720);
// All lines, so that there is something to scroll through.
await page.evaluate(String.raw`(async () => {
  const button = document.getElementById('collapse-mode');
  if (button.textContent.includes('collapsed')) { button.click(); await new Promise((r) => setTimeout(r, 3000)); }
  window.__frames = [];
  window.__recording = true;
  const frame = (t) => { window.__frames.push(t); if (window.__recording) requestAnimationFrame(frame); };
  requestAnimationFrame(frame);
  return 'ok';
})()`);
const firstLine = () =>
  page.evaluate(
    `(() => { const n = document.querySelector('#right .margin-view-overlays .line-numbers'); return n ? Number(n.textContent) : 0; })()`,
  );
const before = await firstLine();
// Real wheel input, as a mouse wheel gives it: one notch every 16 ms for 4 s.
const start = Date.now();
while (Date.now() - start < 4000) {
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseWheel",
    x: 900,
    y: 400,
    deltaX: 0,
    deltaY: 120,
  });
  await sleep(16);
}
await page.evaluate("window.__recording = false");
await sleep(200);
const times = await page.evaluate("JSON.stringify(window.__frames)").then(JSON.parse);
const after = await firstLine();
const deltas = times
  .slice(1)
  .map((t, i) => t - times[i])
  .sort((a, b) => a - b);
const at = (q) => deltas[Math.min(deltas.length - 1, Math.ceil(deltas.length * q) - 1)];
const result = {
  case: `scroll a comparison of ${LINES} lines`,
  frames: times.length,
  seconds: +((times[times.length - 1] - times[0]) / 1000).toFixed(2),
  fps: +(1000 / (deltas.reduce((a, b) => a + b, 0) / deltas.length)).toFixed(1),
  median_ms: +at(0.5).toFixed(1),
  p95_ms: +at(0.95).toFixed(1),
  max_ms: +deltas[deltas.length - 1].toFixed(1),
  over_33_ms: deltas.filter((d) => d > 33.4).length,
  over_100_ms: deltas.filter((d) => d > 100).length,
  scrolled_from_line: before,
  to_line: after,
};
clearTimeout(guard);
console.log(JSON.stringify(result));
page.close();
const scrolled = result.to_line > result.scrolled_from_line + 100;
if (!scrolled) console.log("FAIL the editor did not scroll");
process.exit(scrolled && result.median_ms <= 17 && result.over_100_ms === 0 ? 0 : 1);
