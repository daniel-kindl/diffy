// Check that the two sides stay level when long lines wrap, a developer tool. It runs the
// built page with the stub backend in headless Chromium (see cdp.mjs), because only a real
// layout has wrapped lines.
//
//     npm run build
//     node tools/wrap_check.mjs
//
// It prints PASS or FAIL for each check and exits with 1 when one fails.
import { sleep, startPage } from "./cdp.mjs";

const page = await startPage({ before: "window.__prose = true;" });
const guard = setTimeout(() => {
  console.log("FAIL the page did not answer in 60 s");
  process.exit(1);
}, 60000);
let failed = 0;
const check = (name, ok, detail) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : `: ${JSON.stringify(detail)}`}`);
};
// The top of each line number on the screen, by side, and the height of the text.
const measure = () =>
  page
    .evaluate(
      `JSON.stringify(['left', 'right'].map((id) => ({
        tops: Object.fromEntries([...document.querySelectorAll('#' + id + ' .margin-view-overlays .line-numbers')]
          .filter((n) => n.textContent.trim() !== '')
          .map((n) => [n.textContent.trim(), Math.round(n.getBoundingClientRect().top)])),
      })))`,
    )
    .then(JSON.parse);
// The unchanged lines: two head lines are new after line 15.
const uneven = ([left, right]) =>
  Object.entries(left.tops).flatMap(([line, top]) => {
    const beside = right.tops[Number(line) > 15 ? Number(line) + 2 : line];
    return beside === undefined || Math.abs(beside - top) <= 1 ? [] : [{ line, top, beside }];
  });
const wraps = ([left]) => (left.tops[2] ?? 0) - (left.tops[1] ?? 0) > 30;

for (const [width, height] of [
  [1280, 5000],
  [1000, 7000],
]) {
  await page.load(width, height);
  await page.evaluate("document.getElementById('all-lines').click()");
  await sleep(1000);
  const seen = await measure();
  check(`${width} px: a long line of a text file wraps`, wraps(seen), seen);
  check(`${width} px: many lines show`, Object.keys(seen[0].tops).length >= 25, seen);
  check(`${width} px: the unchanged lines are level`, uneven(seen).length === 0, uneven(seen));
}
await page.evaluate(
  "(() => { const s = document.getElementById('wrap-mode'); s.value = 'never'; s.dispatchEvent(new Event('change')); })()",
);
await sleep(1000);
const plain = await measure();
check("no line wraps when the wrap is off", !wraps(plain), plain);
check("the lines are level when the wrap is off", uneven(plain).length === 0, uneven(plain));
page.close();

// Code wraps too. A finding at a long line has its card below all rows of the line, and below
// the space beside the longer line of the other side. The focus brings all of it into view.
const code = await startPage({
  before: `let internals;
Object.defineProperty(window, '__TAURI_INTERNALS__', {
  get: () => internals,
  set: (value) => {
    const { invoke } = value;
    value.invoke = async (cmd, args) => {
      const answer = await invoke(cmd, args);
      if (!answer?.hunks) return answer;
      const long = (text, words) =>
        text.split('\\n').map((l, i) => (i === 19 ? l + ' word'.repeat(words) : l)).join('\\n');
      return { ...answer, base: long(answer.base, 120), head: long(answer.head, 60) };
    };
    internals = value;
  },
});`,
});
await code.load(1280, 420);
// The file is reviewed, so it is in the closed group at the end of the list.
await code.evaluate(`(async () => {
  [...document.querySelectorAll('#files button')].find((b) => b.textContent.includes('Reviewed')).click();
  await new Promise((r) => setTimeout(r, 300));
  document.querySelector('#files button[data-path="src/main.rs"]').click();
})()`);
await sleep(1000);
const card = await code
  .evaluate(
    `(async () => {
      const wait = () => new Promise((r) => setTimeout(r, 500));
      const button = [...document.querySelectorAll('.line-card')].at(-1).querySelector('button');
      button.focus();
      await wait();
      const rows = [...document.querySelectorAll('#right .view-line')].filter((l) => l.textContent.includes('word'));
      const box = button.closest('.line-card').getBoundingClientRect();
      const editor = document.querySelector('#right .monaco-editor').getBoundingClientRect();
      return JSON.stringify({ rows: rows.length, card: [box.top, box.bottom], editor: [editor.top, editor.bottom] });
    })()`,
  )
  .then(JSON.parse);
check("a long line of code wraps", card.rows > 1, card);
check(
  "the card below it is in view",
  card.card[0] >= card.editor[0] - 1 && card.card[1] <= card.editor[1] + 1,
  card,
);
code.close();

// The name of a version is more important than the encoding and the text of the button. An
// open file that is not reviewed gives the button its longest text.
const bar = await startPage();
for (const width of [900, 1000, 1100, 1240, 1270, 1300, 1370]) {
  await bar.load(width, 400);
  await bar.evaluate(`document.querySelector('#files [data-path="README.md"]').click()`);
  await sleep(300);
  const label = await bar.evaluate(
    `document.querySelector('#mark-reviewed .button-label').textContent`,
  );
  check(`${width} px: the button has the longest text`, label === "Reviewed, next file", label);
  const names = await bar
    .evaluate(
      `JSON.stringify(['before', 'after'].map((side) => {
        const box = document.getElementById(side + '-version-text');
        const text = document.createRange();
        text.selectNodeContents(box.querySelector('.version-name'));
        return { needs: text.getBoundingClientRect().width, has: box.getBoundingClientRect().width };
      }))`,
    )
    .then(JSON.parse);
  check(
    `${width} px: the names of the versions show in full`,
    names.every(({ needs, has }) => needs > 0 && needs <= has),
    names,
  );
}
clearTimeout(guard);
bar.close();
process.exit(failed === 0 ? 0 : 1);
