// Check the accessibility tree of the page, a developer tool (#479).
//
// It starts the installed Chromium (the engine of WebView2, so the engine of the
// Windows app) in headless mode, loads the built page with the stub backend
// (stub.py) and reads the full accessibility tree through the DevTools protocol,
// as an accessibility inspector shows it. It checks two things:
//
// - each control (a button, a field, a list box, a check box, a tab) has a name;
// - each status of the page and of each dialog is in the tree also while it is
//   empty. A screen reader announces a live region only when it already knows the
//   region before its text changes.
//
// Needs Node 22 or later (the global WebSocket), python3 (it prints the stub), and
// a headless Chromium: CHROME names the program, the default is
// /usr/lib64/chromium-browser/headless_shell.
//
//     npm run build
//     node tools/ax_check.mjs
//     THEME=dark node tools/ax_check.mjs   (the dark theme)
//
// It prints each result and exits with 0 when every check passes, 1 otherwise.
import { startPage } from "./cdp.mjs";

const page = await startPage({ theme: process.env.THEME ?? "light" });
const { send, evaluate } = page;
await page.load();
await send("Accessibility.enable");

const failures = [];
function expect(ok, what) {
  console.log(`${ok ? "PASS" : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
}

const version = await send("Browser.getVersion");
console.log(`Chromium ${version.product}`);

/** The nodes of the tree that a screen reader reads. */
async function tree() {
  const { nodes } = await send("Accessibility.getFullAXTree");
  return nodes.filter((n) => !n.ignored);
}

/** The DOM ids of the nodes, read with the backend node ids. */
async function ids(nodes) {
  const out = new Map();
  for (const n of nodes) {
    if (n.backendDOMNodeId === undefined) continue;
    const { object } = await send("DOM.resolveNode", { backendNodeId: n.backendDOMNodeId });
    if (!object?.objectId) continue;
    const { result } = await send("Runtime.callFunctionOn", {
      objectId: object.objectId,
      functionDeclaration: "function () { return this.id || ''; }",
      returnByValue: true,
    });
    if (result.value) out.set(result.value, n);
  }
  return out;
}

const CONTROLS = new Set([
  "button",
  "textbox",
  "searchbox",
  "combobox",
  "checkbox",
  "tab",
  "spinbutton",
]);
const nameless = (nodes) =>
  nodes.filter((n) => CONTROLS.has(n.role?.value) && !(n.name?.value ?? "").trim());

await send("DOM.getDocument", { depth: -1 });
const main = await tree();
const controls = main.filter((n) => CONTROLS.has(n.role?.value));
const unnamed = nameless(main);
expect(
  controls.length > 20 && unnamed.length === 0,
  `the page has ${controls.length} controls and ${unnamed.length} without a name ${JSON.stringify(unnamed.map((n) => n.role.value))}`,
);

const statuses = JSON.parse(
  await evaluate(
    `JSON.stringify([...document.querySelectorAll('body > :not(dialog) [role="status"], body > [role="status"]')].filter((e) => !e.hidden && !e.closest('dialog, [hidden], details:not([open])')).map((e) => e.id))`,
  ),
);
const mainIds = await ids(main);
for (const id of statuses) {
  expect(
    mainIds.has(id) && mainIds.get(id).role?.value === "status",
    `the status #${id} is in the tree with the role status`,
  );
}

// Each disclosure of the bar (#482): its button tells whether it is expanded,
// and each control in its open panel has a name.
async function summaryNode(menu) {
  const { result } = await send("Runtime.evaluate", {
    expression: `document.querySelector('#${menu} > summary')`,
  });
  const { node } = await send("DOM.describeNode", { objectId: result.objectId });
  const { nodes } = await send("Accessibility.getPartialAXTree", {
    backendNodeId: node.backendNodeId,
    fetchRelatives: false,
  });
  return nodes[0];
}
const expanded = (n) => n?.properties?.find((p) => p.name === "expanded")?.value?.value;
for (const menu of ["options-menu", "sessions-menu", "profile-menu"]) {
  const closed = await summaryNode(menu);
  await evaluate(`document.getElementById('${menu}').open = true`);
  await send("DOM.getDocument", { depth: -1 });
  const opened = await summaryNode(menu);
  const nodes = await tree();
  const bad = nameless(nodes);
  expect(
    !!closed?.name?.value && expanded(closed) === false && expanded(opened) === true,
    `#${menu}: its button "${closed?.name?.value}" is collapsed, then expanded when open`,
  );
  expect(bad.length === 0, `#${menu}: open, ${bad.length} controls without a name`);
  await evaluate(`document.getElementById('${menu}').open = false`);
}

// A status in a closed disclosure or a hidden panel is not in the tree, and need
// not be: the panel is not shown either.

// Each dialog: open it, then its status must be in the tree while it is empty.
const dialogs = JSON.parse(
  await evaluate(
    `JSON.stringify([...document.querySelectorAll('dialog')].map((d) => ({ id: d.id, status: [...d.querySelectorAll('[role="status"]')].map((s) => s.id) })))`,
  ),
);
for (const d of dialogs) {
  await evaluate(
    `(() => { const d = document.getElementById(${JSON.stringify(d.id)}); for (const s of d.querySelectorAll('[role="status"]')) s.textContent = ''; d.showModal(); })()`,
  );
  await send("DOM.getDocument", { depth: -1 });
  const nodes = await tree();
  const found = await ids(nodes);
  for (const id of d.status) {
    expect(
      found.has(id) && found.get(id).role?.value === "status",
      `the empty status #${id} of #${d.id} is in the tree`,
    );
  }
  const bad = nameless(nodes);
  expect(bad.length === 0, `the dialog #${d.id} has ${bad.length} controls without a name`);
  await evaluate(`document.getElementById(${JSON.stringify(d.id)}).close()`);
}

page.close();
process.exit(failures.length ? 1 : 0);
