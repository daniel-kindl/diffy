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
clearTimeout(guard);
page.close();
process.exit(failed === 0 ? 0 : 1);
