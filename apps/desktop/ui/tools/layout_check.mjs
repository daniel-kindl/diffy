// Check the layout of the page in the states that spec section 16 lists (#154):
// narrow windows, scaling, long paths, empty states and error states. A developer
// tool: it runs the built page with the stub backend in Chromium (the engine of
// WebView2, see cdp.mjs), so it is not the app and it does not test the Rust
// commands.
//
// - Narrow windows and scaling: the window is made narrower, down to 320 CSS px
//   (a display scaling of 400 percent on a 1280 px window), and the page must not
//   scroll sideways, and every control must stay inside the window.
// - Long paths: file names and folders of 100 to 200 characters must not push the
//   page wider than the window.
// - Empty states: with no changed file, no finding and no saved session, the page
//   must say so in words (not show a blank area).
// - Error states: when Rust fails to read the comparison or the file list, the
//   page must show the error in a status region and stay usable.
//
//     npm run build
//     node tools/layout_check.mjs [out-directory-for-screenshots]
//     BREAK=wide node tools/layout_check.mjs   (a control: it must fail)
//
// It prints each result and exits with 0 when every check passes, 1 otherwise.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sleep, startPage } from "./cdp.mjs";

const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
const failures = [];
const expect = (ok, message) => {
  console.log((ok ? "PASS " : "FAIL ") + message);
  if (!ok) failures.push(message);
};
const shoot = async (page, name) => {
  if (!shots) return;
  const r = await page.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(shots, name + ".png"), Buffer.from(r.data, "base64"));
};

// What is wrong with the layout now: the page is wider than the window, or a
// control (a button, an input, a select, a summary) sticks out of it.
const OVERFLOW = String.raw`(() => {
  const w = window.innerWidth;
  const page = document.documentElement.scrollWidth;
  // checkVisibility: a closed disclosure keeps the boxes of its content, hidden.
  const out = [...document.querySelectorAll('button, input, select, summary, textarea, a[href]')]
    .filter((e) => e.offsetParent !== null && e.checkVisibility() && !e.closest('dialog:not([open])') && !e.closest('.monaco-editor'))
    .map((e) => { const r = e.getBoundingClientRect(); return { id: e.id || e.textContent.trim().slice(0, 24) || e.tagName, left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width) }; })
    .filter((r) => r.width > 0 && (r.right > w + 1 || r.left < -1));
  return JSON.stringify({ w, page, out: out.slice(0, 6), count: out.length });
})()`;

// Narrow windows and scaling: a window of 1280 px at a display scaling of
// 100, 125, 150, 200, 300 and 400 percent is 1280, 1024, 853, 640, 427 and 320 CSS px.
{
  // BREAK=wide adds a toolbar that is 1600 px wide: a control that must fail.
  const broken =
    process.env.BREAK === "wide"
      ? "document.addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = '.bar { min-width: 1600px }'; document.head.append(s); });"
      : "";
  const page = await startPage({ before: broken });
  for (const [width, label] of [
    [1280, "100 percent"],
    [1024, "125 percent"],
    [853, "150 percent"],
    [640, "200 percent"],
    [427, "300 percent"],
    [320, "400 percent"],
  ]) {
    await page.load(width, Math.round((720 * width) / 1280) + 200);
    const m = JSON.parse(await page.evaluate(OVERFLOW));
    expect(
      m.page <= m.w && m.count === 0,
      `a window of ${width} px (${label}): the page is ${m.page} px wide and ${m.count} controls stick out ${m.count ? JSON.stringify(m.out) : ""}`,
    );
    if (width === 320 || width === 640) await shoot(page, `width-${width}`);
  }
  page.close();
}

// A narrow window is not a short one: in a window of 720 px height, the two
// editors must keep room (the toolbar wraps and must not take the whole window).
{
  const page = await startPage();
  for (const width of [640, 427, 320]) {
    await page.load(width, 720);
    const m = JSON.parse(
      await page.evaluate(
        `JSON.stringify({ editors: Math.round(document.getElementById('app').getBoundingClientRect().height), bar: Math.round(document.querySelector('.bar').getBoundingClientRect().height), scrolls: document.documentElement.scrollHeight > window.innerHeight })`,
      ),
    );
    expect(
      m.editors >= 120,
      `a window of ${width} x 720 px: the editors keep ${m.editors} px of height (the toolbar takes ${m.bar} px, the page ${m.scrolls ? "scrolls" : "does not scroll"})`,
    );
  }
  page.close();
}

// Long paths: 100 to 200 characters in the file list.
{
  const page = await startPage({ before: "window.__longPaths = true;" });
  await page.load(1280, 720);
  const m = JSON.parse(await page.evaluate(OVERFLOW));
  const explorer = JSON.parse(
    await page.evaluate(
      `(() => { const e = document.getElementById('explorer'); const r = e.getBoundingClientRect(); return JSON.stringify({ w: Math.round(r.width), inner: e.scrollWidth, shown: document.querySelectorAll('#files button').length }); })()`,
    ),
  );
  expect(
    explorer.shown > 0,
    `the file list shows the files with long paths (${explorer.shown} files)`,
  );
  expect(
    m.page <= m.w && m.count === 0,
    `long paths do not push the page wider than the window (${m.page} of ${m.w} px)`,
  );
  const names = JSON.parse(
    await page.evaluate(
      `JSON.stringify([...document.querySelectorAll('#files button')].map((b) => ({ text: b.textContent.trim().length, name: (b.getAttribute('aria-label') || b.textContent).trim().length })))`,
    ),
  );
  expect(
    names.every((n) => n.name >= n.text),
    "each file button keeps its full name for assistive technology",
  );
  await shoot(page, "long-paths");
  page.close();
}

// Empty states: the page says so in words.
{
  const page = await startPage({ before: "window.__empty = true;" });
  await page.load(1280, 720);
  const text = JSON.parse(
    await page.evaluate(
      `JSON.stringify({ counts: document.getElementById('counts').textContent.trim(), files: document.getElementById('files').textContent.trim(), overview: document.getElementById('overview-text').textContent.trim(), findings: document.getElementById('findings').textContent.trim(), sessions: [...document.getElementById('sessions').options].map((o) => o.textContent.trim()) })`,
    ),
  );
  expect(
    text.counts.length > 0 || text.files.length > 0,
    `no changed file: the list says so ("${text.counts || text.files}")`,
  );
  expect(text.overview.length > 0, `no review yet: the overview says so ("${text.overview}")`);
  expect(
    text.sessions.length > 0 && text.sessions.every((s) => s.length > 0),
    `no saved session: the session list says so ("${text.sessions.join(" | ")}")`,
  );
  await shoot(page, "empty");
  page.close();
}

// Error states: Rust cannot read the comparison, or the file list.
for (const [command, label] of [
  ["current_comparison", "the comparison"],
  ["repository_files", "the file list"],
]) {
  const page = await startPage({ before: `window.__fail = ['${command}'];` });
  await page.load(1280, 720);
  const shown = JSON.parse(
    await page.evaluate(
      `JSON.stringify([...document.querySelectorAll('[role="status"]')].map((e) => e.textContent.trim()).filter((t) => t.length > 0))`,
    ),
  );
  const m = JSON.parse(await page.evaluate(OVERFLOW));
  expect(
    shown.some((t) => /could not|cannot|permission/i.test(t)),
    `Rust cannot read ${label}: the page shows the error in a status region ("${(shown.find((t) => /could not|cannot|permission/i.test(t)) ?? "").slice(0, 70)}")`,
  );
  expect(
    m.page <= m.w && m.count === 0,
    `after the error the layout is intact (${m.page} of ${m.w} px)`,
  );
  const usable = await page.evaluate(
    "document.getElementById('paste-open') && !document.getElementById('paste-open').disabled",
  );
  expect(usable === true, "after the error the page is usable (Paste text is enabled)");
  await shoot(page, "error-" + command);
  page.close();
}

process.exit(failures.length ? 1 : 0);
