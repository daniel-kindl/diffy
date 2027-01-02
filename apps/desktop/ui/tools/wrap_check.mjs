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
// The next rows of a wrapped line start at its indent, until the person turns that off. The
// text for a screen reader is there in both cases.
const rows = () =>
  code
    .evaluate(
      `(async () => {
        await new Promise((r) => setTimeout(r, 700));
        const lines = [...document.querySelectorAll('#right .view-line')]
          .filter((l) => l.textContent.includes('word'))
          .sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
        const input = document.querySelector('#right :is(.native-edit-context, textarea)');
        input.focus();
        await new Promise((r) => setTimeout(r, 300));
        return JSON.stringify({
          indents: lines.map((l) => /^[ \u00a0]*/.exec(l.textContent)[0].length),
          label: input.getAttribute('aria-label'),
          reads: (input.value ?? input.textContent).includes('value_'),
        });
      })()`,
    )
    .then(JSON.parse);
const indented = await rows();
check(
  "a wrapped line keeps its indent",
  indented.indents.length > 1 && new Set(indented.indents).size === 1 && indented.indents[0] > 0,
  indented,
);
await code.evaluate("document.getElementById('wrap-indent').click()");
const flat = await rows();
check(
  "a wrapped line has no indent when that is off",
  flat.indents.length > 1 && flat.indents.slice(1).every((n) => n === 0),
  flat,
);
for (const [name, seen] of Object.entries({ indented, flat })) {
  check(
    `a screen reader gets the text, ${name}`,
    seen.label.startsWith("After") && seen.reads,
    seen,
  );
}
code.close();

// The names of the versions and the button of a review show in full, also when the letters of
// the system are wider: DejaVu Sans has digits that are 11 percent wider than those of Noto Sans.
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
  ["the system font", [560, 640, 700, 800, 1000, 1280]],
  ["a wide font", [560, 640, 700, 800, 1000, 1280]],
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
          cut: ['#more-open', '#swap', '#mark-reviewed', '#next-change'].filter((part) => {
            const box = document.querySelector(part).getBoundingClientRect();
            const middle = document.elementFromPoint((box.left + box.right) / 2, (box.top + box.bottom) / 2);
            return box.right > innerWidth || !middle?.closest(part);
          }),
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
      seen.label === "Mark reviewed" &&
        seen.names.every(({ needs, has }) => needs > 0 && needs <= has),
      seen,
    );
    check(`${width} px, ${font}: each button is there`, seen.cut.length === 0, seen);
  }
}
// Long names are cut. They do not push the versions or the menu to another line.
for (const width of [320, 480, 660, 800, 1000, 1280]) {
  await bar.send("Emulation.setDeviceMetricsOverride", {
    width,
    height: 400,
    deviceScaleFactor: 1,
    mobile: false,
  });
  const boxes = await bar
    .evaluate(
      `(async () => {
        document.getElementById('project-name').textContent = 'a-long-name-of-a-project'.repeat(3);
        document.getElementById('file-title').textContent = 'a_long_name_of_a_file'.repeat(5);
        document.getElementById('branch-name').textContent = 'feat/a-long-name-of-a-branch'.repeat(3);
        for (const part of document.querySelectorAll('.version-detail')) part.textContent = 'a long subject '.repeat(8);
        await new Promise((r) => setTimeout(r, 300));
        return JSON.stringify(['#files-toggle', '#file-title', '#mark-reviewed', '#more-open', '#before-version', '#swap', '#after-version', '#project-name', '#branch-name'].map((part) => {
          const box = document.querySelector(part).getBoundingClientRect();
          return { part, middle: (box.top + box.bottom) / 2, left: box.left, right: box.right, width: box.width };
        }));
      })()`,
    )
    .then(JSON.parse);
  // The bar of the file and the versions. The first part of each gives the line.
  // In a narrow window the project, and then also the name of the file, have rows of their own.
  const rows = {
    320: [[boxes[0], boxes[7]], [boxes[1], boxes[3]], [boxes[2]], boxes.slice(4, 7)],
    480: [[boxes[0], boxes[7]], boxes.slice(1, 4), boxes.slice(4, 7)],
  }[width] ?? [boxes.slice(0, 4), boxes.slice(4, 7)];
  for (const line of rows) {
    check(
      `${width} px: one line from ${line[0].part} with long names`,
      line.every(
        (box, i) =>
          box.width > 0 &&
          box.right <= width &&
          Math.abs(box.middle - line[0].middle) < 4 &&
          (i === 0 || box.left >= line[i - 1].right - 1),
      ),
      line,
    );
  }
  const name = boxes[7];
  check(`${width} px: the name of the project is there`, name.width > 20, name);
  check(
    `${width} px: the branch is there`,
    boxes[8].width > 20 && boxes[8].right <= width && boxes[8].left >= name.left,
    boxes[8],
  );
  check(`${width} px: the name of the file is there`, boxes[1].width > 40, boxes[1]);
}
// With no open file, the list of a narrow window opens by itself. The versions stay free, and
// an open picker lies above the list.
for (const width of [320, 900]) {
  const empty = await startPage({ before: "window.__noFile = true;" });
  await empty.load(width, 480);
  await sleep(700);
  const seen = await empty
    .evaluate(
      `(async () => {
        const list = document.getElementById('explorer');
        const box = list.getBoundingClientRect();
        const free = (element) => {
          const at = element.getBoundingClientRect();
          return element.contains(document.elementFromPoint((at.left + at.right) / 2, (at.top + at.bottom) / 2));
        };
        const row = document.getElementById('sides').getBoundingClientRect();
        const menu = document.getElementById('before-version');
        const controls = [...document.querySelectorAll('#sides summary, #swap')].map(free);
        menu.open = true;
        await new Promise((r) => setTimeout(r, 200));
        const panel = free(menu.querySelector('.menu-panel'));
        return JSON.stringify({ open: box.width > 0, gap: box.top - row.bottom, controls, panel });
      })()`,
    )
    .then(JSON.parse);
  check(
    `${width} px: the list does not cover the versions with no open file`,
    seen.open && Math.abs(seen.gap) <= 1 && seen.controls.every(Boolean) && seen.panel,
    seen,
  );
  empty.close();
}
// An open picker stays inside the comparison next to a wide file list, and above the scroll
// bars of the editors.
for (const [width, list] of [
  [1000, 600],
  [1280, 288],
]) {
  const picker = await startPage();
  await picker.load(width, 720);
  await sleep(700);
  const seen = await picker
    .evaluate(
      `(async () => {
        document.getElementById('explorer').style.setProperty('--list-width', '${list}px');
        await new Promise((r) => setTimeout(r, 300));
        const stage = document.querySelector('.stage').getBoundingClientRect();
        const seen = [];
        for (const id of ['before-version', 'after-version']) {
          const menu = document.getElementById(id);
          menu.open = true;
          await new Promise((r) => setTimeout(r, 200));
          for (const bar of document.querySelectorAll('.app .scrollbar.invisible')) bar.classList.replace('invisible', 'visible');
          const panel = menu.querySelector('.menu-panel');
          const box = panel.getBoundingClientRect();
          let covered = 0;
          for (let x = box.left + 4; x < box.right - 4; x += 5)
            for (let y = box.top + 4; y < box.bottom - 4; y += 20)
              if (!panel.contains(document.elementFromPoint(x, y))) covered++;
          const half = document.querySelector(id === 'before-version' ? '.sides > .side' : '.sides > .side:last-child').getBoundingClientRect();
          const editor = document.querySelector(id === 'before-version' ? '.app > section' : '.app > section + section').getBoundingClientRect();
          const level = Math.abs(half.left - editor.left) < 0.6 && Math.abs(half.right - editor.right) < 0.6;
          seen.push({ id, left: box.left - stage.left, right: stage.right - box.right, covered, level });
          menu.open = false;
        }
        return JSON.stringify(seen);
      })()`,
    )
    .then(JSON.parse);
  check(
    `${width} px, list of ${list} px: an open picker shows in full`,
    seen.every((panel) => panel.left >= 0 && panel.right >= 0 && panel.covered === 0),
    seen,
  );
  check(
    `${width} px, list of ${list} px: each version is as wide as its side`,
    seen.every((panel) => panel.level),
    seen,
  );
  picker.close();
}
// The button of the next step stays below the pointer when its words change.
const place = () =>
  bar
    .evaluate(
      `JSON.stringify((({ left, right }) => [left, right, document.getElementById('mark-reviewed').textContent.trim()])(document.getElementById('mark-reviewed').getBoundingClientRect()))`,
    )
    .then(JSON.parse);
const marks = await place();
await bar.evaluate(`(async () => {
  [...document.querySelectorAll('#files button')].find((b) => b.textContent.includes('Reviewed')).click();
  await new Promise((r) => setTimeout(r, 300));
  document.querySelector('#files button[data-path="src/main.rs"]').click();
})()`);
await sleep(700);
const goesOn = await place();
check(
  "the button of a review stays in its place",
  marks[2] !== goesOn[2] && marks[0] === goesOn[0] && marks[1] === goesOn[1],
  { marks, goesOn },
);
// A long branch is cut before the short name of the project.
await bar.load(900, 400);
await sleep(500);
const names = await bar
  .evaluate(
    `(() => {
      document.getElementById('project-name').textContent = 'diffy';
      document.getElementById('branch-name').textContent = 'feat/a-long-name-of-a-branch'.repeat(3);
      const cut = (id) => { const e = document.getElementById(id); const text = document.createRange(); text.selectNodeContents(e); return text.getBoundingClientRect().width > e.getBoundingClientRect().width; };
      return JSON.stringify({ project: cut('project-name'), branch: cut('branch-name') });
    })()`,
  )
  .then(JSON.parse);
check("a long branch does not cut the name of the project", !names.project && names.branch, names);
clearTimeout(guard);
bar.close();
process.exit(failed === 0 ? 0 : 1);
