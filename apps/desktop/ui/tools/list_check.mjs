// Check the file list of a repository with very many changed files (#469), a
// developer tool. It runs the built page with the stub backend in headless
// Chromium (cdp.mjs) and a list of 24,000 files, 100 in each of 240 folders. The
// page must draw only the rows near the visible part of the explorer, keep the
// full height of the list, show the right rows after a scroll, draw a refresh of
// the list without a long task, and keep the keyboard and the focus working.
//
//     npm run build
//     node tools/list_check.mjs
//
// It prints PASS or FAIL for each check and exits with 1 when one fails. The
// browser draws with the CPU here, so the times are an upper bound.
import { sleep, startPage } from "./cdp.mjs";

const FILES = 24000;
const PER_FOLDER = 100;
// The rows of the list: the folder "junk", then each folder and its files.
const ROWS = 1 + (FILES / PER_FOLDER) * (PER_FOLDER + 1);

let failed = false;
function expect(ok, text) {
  console.log(`${ok ? "PASS" : "FAIL"} ${text}`);
  if (!ok) failed = true;
}

/** The text of a row, as the page shows it, at a row index of the full list. */
function expectedRow(index) {
  if (index === 0) return "junk/";
  const folder = Math.floor((index - 1) / (PER_FOLDER + 1));
  const inFolder = (index - 1) % (PER_FOLDER + 1);
  return inFolder === 0 ? `d${folder}/` : `f${folder * PER_FOLDER + inFolder - 1}.txt`;
}

const page = await startPage({
  before: `window.__manyFiles = ${FILES}; window.__long = []; new PerformanceObserver((l) => { for (const e of l.getEntries()) window.__long.push(Math.round(e.duration)); }).observe({ type: 'longtask', buffered: true });`,
});
const guard = setTimeout(() => {
  console.log("FAIL the page did not answer in 120 s");
  page.close();
  process.exit(1);
}, 120000);
const json = async (script) => JSON.parse(await page.evaluate(`JSON.stringify(${script})`));

await page.load(1280, 720);
for (let i = 0; i < 100; i++) {
  if ((await json(`document.getElementById('counts').textContent`)).startsWith(`${FILES} shown`))
    break;
  await sleep(100);
}

// Only the rows near the visible part have page nodes.
const drawn = await json(
  `({ rows: document.querySelectorAll('#files li').length, nodes: document.querySelectorAll('#files *').length })`,
);
expect(
  drawn.nodes < 500,
  `the list has ${drawn.nodes} page nodes for ${FILES} files (${drawn.rows} rows drawn)`,
);

// The list keeps the height of all its rows, so the scroll bar is true.
const size = await json(`(() => {
  const list = document.getElementById('files');
  const pane = document.getElementById('explorer');
  const row = list.querySelector('li').getBoundingClientRect().height;
  const listTop = list.getBoundingClientRect().top - pane.getBoundingClientRect().top + pane.scrollTop;
  return { row, height: list.getBoundingClientRect().height, listTop };
})()`);
expect(
  Math.abs(size.height - ROWS * size.row) <= size.row,
  `the list is ${Math.round(size.height)} px high for ${ROWS} rows of ${size.row} px`,
);

// Each row is a target of at least 24 px (WCAG 2.5.8): the rows touch, so the
// spacing exception does not apply.
expect(size.row >= 24, `a row is ${size.row} px high (at least 24 px)`);

// After a scroll to the middle, the row in the middle of the pane is the right one.
// The scroll puts the centre of a row at the middle of the pane, not its edge:
// at an edge, the rounding of the scroll decides between two rows.
const middle = Math.floor(ROWS / 2);
await page.evaluate(
  `(() => { const pane = document.getElementById('explorer'); pane.scrollTop = ${size.listTop} + (${middle} + 0.5) * ${size.row} - pane.clientHeight / 2; })()`,
);
await sleep(500);
const seen = await json(`(() => {
  const pane = document.getElementById('explorer');
  const r = pane.getBoundingClientRect();
  const el = document.elementFromPoint(r.left + 40, r.top + pane.clientHeight / 2);
  const index = Math.floor((pane.scrollTop + pane.clientHeight / 2 - ${size.listTop}) / ${size.row});
  const button = el && el.closest('li') && el.closest('li').querySelector('button');
  const text = button ? button.textContent.replace('Added, ', '').replace(/[▾▸]\\s*/, '').replace(/ \\(.*\\)$/, '').trim() : null;
  return { index, text };
})()`);
expect(
  seen.text !== null && seen.text.endsWith(expectedRow(seen.index)),
  `after a scroll, row ${seen.index} shows "${seen.text}" (expected "${expectedRow(seen.index)}")`,
);

// A refresh of the list (a new answer of Rust) draws without a long task.
const callsBefore = await json(`window.__calls.filter((c) => c[0] === 'repository_files').length`);
await page.evaluate(`window.__long = [];`);
await page.evaluate(
  `(() => { const s = document.getElementById('search'); s.value = ''; s.dispatchEvent(new Event('input', { bubbles: true })); })()`,
);
await sleep(2000);
const refresh = await json(`window.__long`);
const longest = Math.max(0, ...refresh);
const callsAfter = await json(`window.__calls.filter((c) => c[0] === 'repository_files').length`);
expect(
  callsAfter > callsBefore && longest < 200,
  `a refresh of ${FILES} files (${callsAfter - callsBefore} new list) has no task over 200 ms (longest ${longest} ms)`,
);

// Tab moves through the rows, past the drawn ones, and the focused row is in view.
await page.evaluate(
  `(() => { const pane = document.getElementById('explorer'); pane.scrollTop = 0; })()`,
);
await sleep(300);
await page.evaluate(`document.querySelector('#files button[data-path]').focus()`);
const start = await json(`document.activeElement.dataset.path`);
await page.evaluate(
  `window.__focusins = 0; document.getElementById('files').addEventListener('focusin', () => { window.__focusins += 1; }); 'ok'`,
);
for (let i = 0; i < 150; i++) {
  await page.key("Tab", "Tab", 9);
  await sleep(10);
}
await sleep(300);
const tabbed = await json(`(() => {
  const a = document.activeElement;
  const pane = document.getElementById('explorer').getBoundingClientRect();
  const r = a.getBoundingClientRect();
  return { inList: !!a.closest('#files'), path: a.dataset.path || a.dataset.folder || null, inView: r.top >= pane.top - 1 && r.bottom <= pane.bottom + 1, focusins: window.__focusins };
})()`);
expect(
  tabbed.inList && tabbed.inView && tabbed.path !== start && tabbed.focusins <= 150,
  `150 Tab presses from ${start} reach ${tabbed.path}, in the list and in view, with ${tabbed.focusins} focus events`,
);

// A refresh keeps the focus on the same entry.
await page.evaluate(`(() => { const s = document.getElementById('search'); s.blur(); })()`);
await page.evaluate(
  `(() => { const s = document.getElementById('search'); s.dispatchEvent(new Event('input', { bubbles: true })); })()`,
);
await sleep(2000);
const kept = await json(
  `document.activeElement.dataset.path || document.activeElement.dataset.folder || document.activeElement.id`,
);
expect(kept === tabbed.path, `after a refresh the focus is still on ${tabbed.path} (${kept})`);

// A mouse user can scroll away from a row that has the focus (a click focuses it).
await page.evaluate(
  `(() => { const pane = document.getElementById('explorer'); pane.scrollTop = 0; })()`,
);
await sleep(300);
const target = await json(
  `(() => { const b = document.querySelector('#files button[data-path]'); const r = b.getBoundingClientRect(); return { x: r.left + 20, y: r.top + r.height / 2 }; })()`,
);
for (const type of ["mousePressed", "mouseReleased"]) {
  await page.send("Input.dispatchMouseEvent", {
    type,
    x: target.x,
    y: target.y,
    button: "left",
    clickCount: 1,
  });
}
await sleep(300);
for (let i = 0; i < 90; i++) {
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseWheel",
    x: target.x,
    y: target.y,
    deltaX: 0,
    deltaY: 100,
  });
  await sleep(16);
}
await sleep(500);
const wheeled = await json(
  `({ top: document.getElementById('explorer').scrollTop, focus: document.activeElement.id || document.activeElement.tagName })`,
);
expect(
  wheeled.top > 5000,
  `after a click on a row, 9,000 px of wheel scroll the pane to ${Math.round(wheeled.top)} px (focus on ${wheeled.focus})`,
);

clearTimeout(guard);
page.close();

// Rows with names in other scripts keep one height, and a scroll does not hang.
const mixed = await startPage({
  before: `window.__manyFiles = ${FILES}; window.__mixedNames = true; window.__long = []; new PerformanceObserver((l) => { for (const e of l.getEntries()) window.__long.push(Math.round(e.duration)); }).observe({ type: 'longtask', buffered: true });`,
});
const guard2 = setTimeout(() => {
  console.log("FAIL the page with mixed names did not answer in 60 s");
  mixed.close();
  process.exit(1);
}, 60000);
await mixed.load(1280, 720);
await mixed.evaluate(`window.__long = [];`);
await mixed.evaluate(
  `(() => { const pane = document.getElementById('explorer'); pane.scrollTop = 15009; })()`,
);
await sleep(1000);
const heights = JSON.parse(
  await mixed.evaluate(
    `JSON.stringify({ heights: [...new Set([...document.querySelectorAll('#files li')].map((li) => Math.round(li.getBoundingClientRect().height)))], long: window.__long })`,
  ),
);
// The focus outline of a row must not be cut off (spec section 15: visible
// focus), and each button fits in its row, also with Arabic names.
const fit = JSON.parse(
  await mixed.evaluate(
    `JSON.stringify((() => { const rows = [...document.querySelectorAll('#files li')]; return { clipped: rows.filter((li) => getComputedStyle(li).overflow !== 'visible').length, outside: rows.filter((li) => { const r = li.getBoundingClientRect(); const b = li.querySelector('button').getBoundingClientRect(); return b.top < r.top - 0.5 || b.bottom > r.bottom + 0.5; }).length, rows: rows.length }; })())`,
  ),
);
expect(
  fit.clipped === 0 && fit.outside === 0,
  `no row cuts off its focus outline (${fit.clipped} of ${fit.rows} clip) and each button fits its row (${fit.outside} do not)`,
);
expect(
  heights.heights.length === 1 && Math.max(0, ...heights.long) < 200,
  `rows with Arabic names have one height (${heights.heights.join(", ")} px) and a scroll has no task over 200 ms (longest ${Math.max(0, ...heights.long)} ms)`,
);
clearTimeout(guard2);
mixed.close();
process.exit(failed ? 1 : 0);
