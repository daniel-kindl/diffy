// Check the toolbar and its disclosures, a developer tool (#482).
//
// It starts the installed Chromium (the engine of WebView2, so the engine of the
// Windows app) in headless mode, loads the built page of the local build (v0.1,
// `?local-only`) with the stub backend (stub.py), and checks with real key and
// mouse events, not with element.click(), which also works on a hidden control:
//
// - at rest the bar shows at most 10 controls besides the tabs, on one row;
// - each disclosure (Options, Sessions, Profile) opens with Enter, shows its
//   controls inside the window, closes with Escape and gives the focus back to its
//   button, closes on a click outside it and when another one opens;
// - a disclosure stays open while a dialog that it opened is shown, and Escape in
//   the dialog closes only the dialog;
// - the status bar is below the comparison.
//
// Needs Node 22 or later (the global WebSocket), python3 (it prints the stub), and
// a headless Chromium: CHROME names the program, the default is
// /usr/lib64/chromium-browser/headless_shell.
//
//     npm run build
//     node tools/menu_check.mjs
//     THEME=dark node tools/menu_check.mjs   (the dark theme)
//
// It prints each result and exits with 0 when every check passes, 1 otherwise.
import { sleep, startPage } from "./cdp.mjs";

const page = await startPage({ theme: process.env.THEME ?? "light" });
const { send, evaluate } = page;

const failures = [];
function expect(ok, what) {
  console.log(`${ok ? "PASS" : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
}
const json = async (expr) => JSON.parse(await evaluate(`JSON.stringify(${expr})`));

async function open(width, height) {
  await send("Emulation.setDeviceMetricsOverride", {
    width,
    height,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await send("Page.navigate", { url: page.url + "?local-only" });
  await sleep(3500);
}
async function key(key, code, keyCode, text) {
  await send("Input.dispatchKeyEvent", {
    type: "keyDown",
    key,
    code,
    windowsVirtualKeyCode: keyCode,
    ...(text ? { text } : {}),
  });
  await send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key,
    code,
    windowsVirtualKeyCode: keyCode,
  });
  await sleep(250);
}
const enter = () => key("Enter", "Enter", 13, "\r");
const escape = () => key("Escape", "Escape", 27);
async function click(x, y) {
  for (const type of ["mousePressed", "mouseReleased"]) {
    await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  }
  await sleep(250);
}
/** The centre of an element in the window, or null when it is not shown. */
const centre = (selector) =>
  json(
    `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e || !e.checkVisibility()) return null; const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`,
  );
const isOpen = (id) => json(`!!document.getElementById(${JSON.stringify(id)})?.open`);
/** The ids that are shown. A closed disclosure hides its content with
 * content-visibility, which keeps the boxes, so getClientRects() is not enough. */
const shown = (ids) =>
  json(
    `${JSON.stringify(ids)}.filter((id) => { const e = document.getElementById(id); return e && e.checkVisibility(); })`,
  );

const MENUS = {
  "options-menu": [
    "whitespace-mode",
    "ignore-cr",
    "ignore-blank",
    "intraline-mode",
    "context-lines",
    "enc-left",
    "enc-right",
  ],
  "sessions-menu": [
    "save-session",
    "sessions",
    "restore-session",
    "rename-session",
    "delete-session",
  ],
  "profile-menu": ["profile-select", "profile-save", "profile-delete"],
};

await open(1280, 720);

// At rest: the controls that a person sees in the bar, besides the tabs.
const rest = await json(`(() => {
  const bar = document.querySelector('.bar');
  const all = [...bar.querySelectorAll('button, select, input, summary')]
    .filter((e) => !e.closest('.tabs') && e.checkVisibility());
  const tops = all.map((e) => e.getBoundingClientRect().top);
  const heights = all.map((e) => e.getBoundingClientRect().height);
  return { n: all.length, names: all.map((e) => e.id || e.textContent.trim()), spread: Math.max(...tops) - Math.min(...tops), height: Math.max(...heights) };
})()`);
expect(
  rest.n <= 10,
  `at rest the bar shows ${rest.n} controls besides the tabs (at most 10): ${rest.names.join(", ")}`,
);
expect(
  rest.spread < rest.height,
  `at 1280 px the controls are on one row (their tops differ by ${Math.round(rest.spread)} px)`,
);

for (const [menu, ids] of Object.entries(MENUS)) {
  const summary = `#${menu} > summary`;
  expect((await shown(ids)).length === 0, `#${menu}: closed, its controls are not shown`);
  await evaluate(`document.querySelector(${JSON.stringify(summary)}).focus()`);
  await enter();
  expect(await isOpen(menu), `#${menu}: Enter opens it`);
  const visible = await shown(ids);
  expect(
    visible.length === ids.length,
    `#${menu}: open, it shows ${visible.length} of ${ids.length} controls`,
  );
  const fits = await json(
    `(() => { const r = document.querySelector('#${menu} > :not(summary)').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()`,
  );
  expect(fits, `#${menu}: its panel is inside the window`);
  await escape();
  const focus = await json(
    `document.activeElement === document.querySelector(${JSON.stringify(summary)})`,
  );
  expect(
    !(await isOpen(menu)) && focus,
    `#${menu}: Escape closes it and the focus goes back to its button`,
  );

  const c = await centre(summary);
  await click(c.x, c.y);
  expect(await isOpen(menu), `#${menu}: a click opens it`);
  // The left editor: no panel covers it, also the long Options panel.
  const outside = await centre("#left");
  await click(outside.x, outside.y);
  expect(!(await isOpen(menu)), `#${menu}: a click outside closes it`);
}

// Tab out of the last control closes the panel, so it cannot cover the control
// that gets the focus (WCAG 2.4.11).
await click(...Object.values(await centre("#options-menu > summary")));
await evaluate(`document.getElementById('update-check').focus()`);
await key("Tab", "Tab", 9);
const tabbed = await json(`document.activeElement && document.activeElement.id`);
expect(
  !(await isOpen("options-menu")),
  `Tab out of the last control of Options closes it (the focus is on ${tabbed})`,
);

// A click on the panel itself, not on a control, keeps it open.
await evaluate(`for (const d of document.querySelectorAll('details.menu')) d.open = false`);
await click(...Object.values(await centre("#options-menu > summary")));
const pad = await json(
  `(() => { const r = document.querySelector('#options-menu > .menu-panel').getBoundingClientRect(); return { x: r.left + 4, y: r.top + 4 }; })()`,
);
await click(pad.x, pad.y);
expect(await isOpen("options-menu"), "a click on the panel padding keeps Options open");
await escape();

// Escape with the focus outside an open panel closes it and leaves the focus.
await evaluate(
  `document.getElementById('search').focus(); document.getElementById('options-menu').open = true`,
);
await escape();
const kept = await json(`document.activeElement && document.activeElement.id`);
expect(
  !(await isOpen("options-menu")) && kept === "search",
  `Escape with the focus outside the panel closes it and the focus stays (focus: ${kept})`,
);

// Opening one closes the other.
await click(...Object.values(await centre("#options-menu > summary")));
await click(...Object.values(await centre("#sessions-menu > summary")));
expect(
  !(await isOpen("options-menu")) && (await isOpen("sessions-menu")),
  "opening Sessions closes Options",
);
await escape();

// A dialog that a disclosure opens keeps it open; Escape closes only the dialog.
await click(...Object.values(await centre("#profile-menu > summary")));
await click(...Object.values(await centre("#profile-save")));
const dialogOpen = await json(`document.getElementById('profile-dialog').open`);
const name = await centre("#profile-name");
if (name) await click(name.x, name.y);
expect(
  dialogOpen && (await isOpen("profile-menu")),
  "Save as profile opens its dialog, and a click in the dialog keeps Profile open",
);
await escape();
const after = await json(
  `({ dialog: document.getElementById('profile-dialog').open, focus: document.activeElement && document.activeElement.id })`,
);
expect(
  !after.dialog && (await isOpen("profile-menu")) && after.focus === "profile-save",
  `Escape closes the dialog only, and the focus goes back to Save as profile (focus: ${after.focus})`,
);
await escape();

// The status bar is below the comparison.
const status = await json(`(() => {
  const bar = document.querySelector('footer.statusbar');
  const app = document.getElementById('app').getBoundingClientRect();
  const inside = ['status', 'live-status', 'session-status'].every((id) => bar && bar.contains(document.getElementById(id)));
  return { inside, below: !!bar && bar.getBoundingClientRect().top >= app.bottom - 1, bottom: bar ? bar.getBoundingClientRect().bottom : 0 };
})()`);
expect(
  status.inside && status.below && status.bottom <= 721,
  "the status bar holds the source labels, the live status and the session status, below the comparison",
);

// A narrow window: each open panel stays inside it.
await open(320, 720);
for (const menu of Object.keys(MENUS)) {
  const c = await centre(`#${menu} > summary`);
  if (!c) {
    expect(false, `320 px: #${menu} is shown`);
    continue;
  }
  await click(c.x, c.y);
  const r = await json(
    `(() => { const p = document.querySelector('#${menu} > :not(summary)'); const r = p.getBoundingClientRect(); const out = [...p.querySelectorAll('button, select, input')].filter((e) => { const b = e.getBoundingClientRect(); return b.left < 0 || b.right > innerWidth; }).map((e) => e.id); return { left: Math.round(r.left), right: Math.round(r.right), out }; })()`,
  );
  expect(
    r.left >= 0 && r.right <= 320 && r.out.length === 0,
    `320 px: the panel of #${menu} and its controls are inside the window (${r.left} to ${r.right}${r.out.length ? ", out: " + r.out.join(" ") : ""})`,
  );
  await escape();
}

page.close();
process.exit(failures.length ? 1 : 0);
