// Check the "Comparing…" state of the page (#475), a developer tool. It runs the
// built page with the stub backend in headless Chromium (cdp.mjs). The stub holds
// the reply of `swap_sides` for 4 s, so
// the page stays in the state. Each check compares the state with the same page
// before the change, so a problem that the page already had does not fail it:
//
// - The status (role status) says "Comparing…", the text is not cut, and the
//   result replaces it.
// - Nothing moves: the toolbar and the editors keep their boxes before, during
//   and after the change.
// - The page is not wider than before, in light, dark and forced colors, at
//   1280, 1024 and 320 px, and with 200 percent text and the text spacing of
//   WCAG 1.4.12.
// - axe-core (WCAG 2.2 A and AA tags) finds no violation that the page did not
//   have before.
//
//     npm run build
//     node tools/comparing_check.mjs [out-directory-for-screenshots]
//     BREAK=shift node tools/comparing_check.mjs   (a control: it must fail)
//
// It prints PASS or FAIL for each check and exits with 1 when one fails.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { sleep, startPage } from "./cdp.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const axe = readFileSync(join(here, "..", "node_modules", "axe-core", "axe.min.js"), "utf8");
const shots = process.argv[2];
if (shots) mkdirSync(shots, { recursive: true });
const HOLD_MS = 4000;
const COMPARING = "Comparing…";
const TEXT_200 =
  "html { font-size: 200% !important } * { line-height: 1.5 !important; letter-spacing: 0.12em !important; word-spacing: 0.16em !important } p { margin-bottom: 2em !important }";
// BREAK=shift makes the message taller while it says "Comparing…": the layout
// check must fail.
const BREAK =
  process.env.BREAK === "shift"
    ? `document.addEventListener('DOMContentLoaded', () => { const s = document.getElementById('busy'); new MutationObserver(() => { s.style.paddingBlock = s.hidden ? '' : '20px'; }).observe(s, { attributes: true, attributeFilter: ['hidden'] }); });`
    : "";

let failed = false;
function expect(ok, text) {
  console.log(`${ok ? "PASS" : "FAIL"} ${text}`);
  if (!ok) failed = true;
}

const GEOMETRY = String.raw`JSON.stringify((() => {
  const box = (s) => { const e = document.querySelector(s); if (!e) return null; const b = e.getBoundingClientRect(); return [Math.round(b.top), Math.round(b.left), Math.round(b.width), Math.round(b.height)]; };
  const s = document.getElementById('status');
  const shown = document.getElementById('busy');
  const text = shown.hidden ? s.textContent : shown.textContent;
  return { text, said: s.textContent, role: s.getAttribute('role'), cut: shown.scrollWidth > shown.clientWidth + 1 || shown.getBoundingClientRect().right > innerWidth,
    app: box('#app'), bar: box('.file-bar'), page: document.documentElement.scrollWidth };
})())`;

const AXE = String.raw`axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22a', 'wcag22aa'] } })
  .then((r) => JSON.stringify(r.violations.flatMap((v) => v.nodes.map((n) => v.id + ' ' + n.target.join(' ')))))`;

async function shoot(page, name) {
  if (!shots) return;
  const r = await page.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(shots, name + ".png"), Buffer.from(r.data, "base64"));
}

/** Load the v0.1 page at a width, and wait for it to draw. */
async function load(page, width) {
  await page.send("Emulation.setDeviceMetricsOverride", {
    width,
    height: 720,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await page.send("Page.navigate", { url: page.url });
  await sleep(3500);
}

const geometry = async (page) => JSON.parse(await page.evaluate(GEOMETRY));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

for (const [theme, forced] of [
  ["light", false],
  ["dark", false],
  ["light", true],
]) {
  for (const width of [1280, 1024, 320]) {
    const name = `${forced ? "forced" : theme}-${width}`;
    const label = `${forced ? "forced colors" : theme}, ${width} px`;
    const page = await startPage({
      theme,
      forced,
      width,
      before: `window.__delay = { swap_sides: ${HOLD_MS} };` + BREAK,
    });
    await load(page, width);
    const before = await geometry(page);
    let axeBefore = [];
    if (!forced) {
      await page.evaluate(axe);
      axeBefore = JSON.parse(await page.evaluate(AXE));
    }
    await page.evaluate("document.getElementById('swap').click()");
    await sleep(1000);
    const during = await geometry(page);
    await shoot(page, `comparing-${name}`);
    expect(
      during.text === COMPARING &&
        during.said === COMPARING &&
        during.role === "status" &&
        !during.cut,
      `${label}: the status says "${during.text}" (role ${during.role}), not cut`,
    );
    expect(
      same(before.app, during.app) && same(before.bar, during.bar),
      `${label}: nothing moves (bar of the file ${JSON.stringify(before.bar)} -> ${JSON.stringify(during.bar)}, editors ${JSON.stringify(before.app)} -> ${JSON.stringify(during.app)})`,
    );
    expect(
      during.page <= before.page,
      `${label}: the page is ${during.page} px wide (before: ${before.page} px)`,
    );
    if (!forced) {
      const now = JSON.parse(await page.evaluate(AXE));
      const added = now.filter((v) => !axeBefore.includes(v));
      expect(
        added.length === 0,
        `${label}: axe finds no new violation (${now.length} during, ${axeBefore.length} before) ${added.length ? JSON.stringify(added) : ""}`,
      );
    }
    await sleep(HOLD_MS);
    const after = await geometry(page);
    await shoot(page, `result-${name}`);
    expect(
      after.text.includes("↔") && same(before.app, after.app) && same(before.bar, after.bar),
      `${label}: the result replaces it ("${after.text.slice(0, 40)}"), nothing moved`,
    );
    page.close();
  }
}

// 200 percent text and the text spacing of WCAG 1.4.12.
for (const width of [1280, 320]) {
  const page = await startPage({
    width,
    before:
      `window.__delay = { swap_sides: ${HOLD_MS} };` +
      `document.addEventListener('DOMContentLoaded', () => { const s = document.createElement('style'); s.textContent = ${JSON.stringify(TEXT_200)}; document.head.append(s); });`,
  });
  await load(page, width);
  const before = await geometry(page);
  await page.evaluate("document.getElementById('swap').click()");
  await sleep(1000);
  const during = await geometry(page);
  await shoot(page, `comparing-text-200-${width}`);
  expect(
    during.text === COMPARING && !during.cut && during.page <= before.page,
    `200 percent text and text spacing, ${width} px: "${during.text}", not cut, the page is ${during.page} px wide (before: ${before.page} px)`,
  );
  page.close();
}

process.exit(failed ? 1 : 0);
