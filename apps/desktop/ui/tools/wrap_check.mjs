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
// open file that is not reviewed gives the button its longest text. The letters of the system
// can be wider: DejaVu Sans has digits that are 11 percent wider than those of Noto Sans.
const WIDE = `{
  const style = document.createElement('style');
  style.textContent = '@font-face { font-family: wide; src: local("Noto Sans Regular"), local("Liberation Sans"), local("DejaVu Sans"), local("Arial"); size-adjust: 115%; }' +
    ':root { --t-font-ui: wide !important; }';
  document.head.append(style);
}`;
const bar = await startPage();
await bar.load(1300, 400);
await bar.evaluate(`document.querySelector('#files [data-path="README.md"]').click()`);
for (const [font, widths] of [
  ["the system font", [900, 1000, 1100, 1240, 1270, 1280, 1300, 1360, 1370]],
  ["a wide font", [900, 1000, 1020, 1030, 1240, 1300, 1360, 1400, 1420, 1500, 1600]],
]) {
  if (font === "a wide font") {
    await bar.evaluate(WIDE);
    await sleep(300);
    // Without one of the named fonts, the page takes another one, which proves nothing.
    const status = await bar.evaluate(
      `[...document.fonts].find(({ family }) => family === 'wide').status`,
    );
    check("the wide font is there", status === "loaded", status);
  }
  for (const width of widths) {
    await bar.send("Emulation.setDeviceMetricsOverride", {
      width,
      height: 400,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await sleep(400);
    const seen = await bar
      .evaluate(
        `JSON.stringify({
          label: document.querySelector('#mark-reviewed .button-label').textContent,
          shows: document.querySelector('#mark-reviewed .button-label').offsetWidth > 0,
          // The swap button is on the line between the sides, or between the rows of a low bar.
          covered: (() => {
            const swap = document.getElementById('swap').getBoundingClientRect();
            return ['#after-heading', '#enc-left + .icon'].filter((part) => {
              const box = document.querySelector(part).getBoundingClientRect();
              return swap.right > box.left && swap.left < box.right && swap.bottom > box.top && swap.top < box.bottom;
            });
          })(),
          names: ['before', 'after'].map((side) => {
            const box = document.getElementById(side + '-version-text');
            const text = document.createRange();
            text.selectNodeContents(box.querySelector('.version-name'));
            return { needs: text.getBoundingClientRect().width, has: box.getBoundingClientRect().width };
          }),
        })`,
      )
      .then(JSON.parse);
    check(
      `${width} px, ${font}: the names of the versions show in full`,
      seen.label === "Reviewed, next file" &&
        seen.names.every(({ needs, has }) => needs > 0 && needs <= has),
      seen,
    );
    check(`${width} px, ${font}: the swap button covers nothing`, seen.covered.length === 0, seen);
  }
}
clearTimeout(guard);
bar.close();
process.exit(failed === 0 ? 0 : 1);
