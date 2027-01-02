// Measure a resize of a very long file with wrapped lines, a developer tool. It runs the
// built page with the stub backend in headless Chromium (see cdp.mjs), shows all 20,000
// lines of a comparison with a long line in every 30th line, and makes the window narrower
// in 20 steps, as a person who drags its edge.
//
//     npm run build
//     node tools/resize_check.mjs
//
// It prints the result as one JSON line. It exits with 1 when a task blocks the page for more
// than 200 ms during the drag, or when the lines do not wrap at the new width after it.
import { sleep, startPage } from "./cdp.mjs";

const LINES = Number(process.env.LINES ?? 20000);
const page = await startPage({
  before: `window.__big = ${LINES};
let internals;
Object.defineProperty(window, '__TAURI_INTERNALS__', {
  get: () => internals,
  set: (value) => {
    const { invoke } = value;
    const long = (text) =>
      text.split('\\n').map((l, i) => (i % 30 === 3 ? l + ' // word'.repeat(40) : l)).join('\\n');
    value.invoke = async (cmd, args) => {
      const answer = await invoke(cmd, args);
      return answer?.hunks ? { ...answer, base: long(answer.base), head: long(answer.head) } : answer;
    };
    internals = value;
  },
});`,
});
const guard = setTimeout(() => {
  console.log("FAIL the page did not answer in 90 s");
  process.exit(1);
}, 90000);
const size = (width, height) =>
  page.send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: false,
  });
await page.load(1400, 800);
await page.evaluate(`(async () => {
  const box = document.getElementById('all-lines');
  if (!box.checked) { box.click(); await new Promise((r) => setTimeout(r, 4000)); }
  window.__tasks = [];
  new PerformanceObserver((l) => window.__tasks.push(...l.getEntries().map((e) => Math.round(e.duration))))
    .observe({ type: 'longtask' });
})()`);
const tasks = () => page.evaluate("JSON.stringify(window.__tasks.splice(0))").then(JSON.parse);
// The rows of the first long line, and the space that its text leaves at the right edge.
const shown = () =>
  page
    .evaluate(
      `JSON.stringify(['left', 'right'].map((id) => {
        const tops = [...document.querySelectorAll('#' + id + ' .margin-view-overlays .line-numbers')]
          .filter((n) => n.textContent.trim() !== '')
          .map((n) => [Number(n.textContent), Math.round(n.getBoundingClientRect().top)])
          .sort((a, b) => a[0] - b[0]);
        const at = (line) => tops.find(([n]) => n === line)?.[1];
        const pane = document.getElementById(id).getBoundingClientRect();
        const editor = document.querySelector('#' + id + ' .monaco-editor').getBoundingClientRect();
        return { rows: (at(5) - at(4)) / 22, fits: Math.abs(pane.width - editor.width) <= 2 };
      }))`,
    )
    .then(JSON.parse);
const before = await shown();
await sleep(300);
await tasks();
for (let i = 1; i <= 20; i++) {
  await size(1400 - i * 15, 800 - i);
  await sleep(40);
}
// What ran during the drag. The observer gives its entries a moment later.
await sleep(50);
const drag = await tasks();
await sleep(4000);
const after = await shown();
const rest = await tasks();
const level = after[0].rows === after[1].rows;
const wraps = level && after[0].rows > before[0].rows && after.every((side) => side.fits);
// One column has one editor, and its width comes from the card around it.
await page.evaluate(
  "(() => { const r = document.querySelector('input[name=view-mode][value=unified]'); r.checked = true; r.dispatchEvent(new Event('change', { bubbles: true })); })()",
);
await sleep(3000);
await size(1000, 780);
await sleep(3000);
const [column, card] = await page
  .evaluate(
    "JSON.stringify(['#unified .monaco-editor', '.stage'].map((s) => Math.round(document.querySelector(s).getBoundingClientRect().width)))",
  )
  .then(JSON.parse);
const columnFits = Math.abs(column - card) <= 2;
clearTimeout(guard);
console.log(
  JSON.stringify({
    case: `resize a comparison of ${LINES} lines`,
    drag_max_ms: Math.max(0, ...drag),
    drag_blocked_ms: drag.reduce((a, b) => a + b, 0),
    after_max_ms: Math.max(0, ...rest),
    rows_before: before.map((side) => side.rows),
    rows_after: after.map((side) => side.rows),
    fits: after.map((side) => side.fits),
    one_column: { editor: column, card },
  }),
);
page.close();
process.exit(Math.max(0, ...drag) <= 200 && wraps && columnFits ? 0 : 1);
