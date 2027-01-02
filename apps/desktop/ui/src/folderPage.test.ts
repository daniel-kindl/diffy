import { afterEach, describe, expect, it, vi } from "vitest";

// The page with a comparison of two folders (FD-01, #539). The page runs with a
// fake document and a fake backend, as in paste.test.ts.

const { invoke, listen } = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./editor", () => ({
  onChangePosition: vi.fn(),
  onGoToLine: vi.fn(),
  setEditorTheme: vi.fn(),
  setCaretAnnouncer: vi.fn(),
  showComparison: vi.fn(),
  showUnified: vi.fn(),
}));

class FixtureElement extends EventTarget {
  value = "";
  hidden = false;
  textContent = "";
  title = "";
  disabled = false;
  open = false;
  checked = false;
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  children: FixtureElement[] = [];
  style = Object.assign({} as Record<string, string>, { setProperty: vi.fn() });
  classList = { add: vi.fn(), toggle: vi.fn() };
  scrollTop = 0;
  clientHeight = 0;
  constructor(text = "", value = "") {
    super();
    this.textContent = text;
    this.value = value;
  }
  get options(): FixtureElement[] {
    return this.children;
  }
  get firstElementChild(): FixtureElement | null {
    return this.children[0] ?? null;
  }
  get lastElementChild(): FixtureElement | null {
    return this.children.at(-1) ?? null;
  }
  getBoundingClientRect() {
    return { top: 0, height: 0 };
  }
  click() {
    if (!this.disabled) this.dispatchEvent(new Event("click"));
  }
  focus = vi.fn();
  scrollIntoView = vi.fn();
  close() {
    this.open = false;
  }
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  append(...items: FixtureElement[]) {
    this.children.push(...items);
  }
  querySelector(): null {
    return null;
  }
  querySelectorAll() {
    return this.children.flatMap((li) => li.children).filter((b) => "path" in b.dataset);
  }
  replaceChildren(...children: FixtureElement[]) {
    this.children = children;
  }
  removeChild(child: FixtureElement) {
    this.children = this.children.filter((c) => c !== child);
  }
  /** The text of the element and of everything in it. */
  get text(): string {
    return this.textContent + this.children.map((c) => c.text).join("");
  }
}

const ids = [
  "explorer",
  "list-pane",
  "files",
  "counts",
  "hidden-files",
  "status",
  "left",
  "right",
  "swap",
  "whitespace-mode",
  "status-filter",
  "before-version",
  "reviewed-filter",
  "reviewed-filter-label",
  "before-folder",
  "folder-tools",
  "folder-gitignore",
  "folder-stop",
  "folder-again",
  "folder-progress",
  "folder-status",
] as const;
const elements = new Map<string, FixtureElement>();
function element(id: (typeof ids)[number]): FixtureElement {
  const found = elements.get(id);
  if (!found) throw Error(`missing test element ${id}`);
  return found;
}

const listeners = new Map<string, () => void>();
let keyHandlers: ((e: Event) => void)[] = [];
let notice: string | null = null;

const DONE = {
  files: [
    { path: "README.md", status: "identical", generated: false, reviewed: false },
    { path: "src/a.rs", status: "added", generated: false, reviewed: false },
    { path: "src/b.rs", status: "modified", generated: false, reviewed: false },
    { path: "src/c.rs", status: "equivalent", generated: false, reviewed: false },
  ],
  total: 5,
  hidden: 1,
  generated: 1,
  folders: [{ path: "void", status: "deleted" }],
  notes: { "src/c.rs": "The bytes differ." },
  base: "/x/old",
  head: "/x/new",
  restored: null as { path: string; line: number } | null,
  state: { kind: "done", done: 5, total: 5, message: null },
  problems: 0,
  first_problem: null,
  gitignore: false,
  whitespace: "trailing",
  ignore_cr: false,
  ignore_blank_lines: false,
};

/** The compared folders, with the file that the restored session had open. */
const RESTORED = { ...DONE, restored: { path: "src/c.rs", line: 12 } };

/** Two texts that no list holds. */
const PAIR = {
  base: "a",
  head: "b",
  hunks: [],
  sides: ["/a.rs", "/b.rs"].map((label) => ({
    label,
    encoding: "UTF-8",
    encoding_override: "",
    first_error: null,
  })),
  whitespace: "exact",
  ignore_cr: false,
  ignore_blank_lines: false,
};

let folder: unknown = DONE;
let findings: unknown = null;
let compared: unknown = null;
let exportReview: () => Promise<unknown> = async () => "saved";
let markReviewed: () => Promise<unknown> = async () => null;
let repository: unknown = null;
let sessions: unknown = [];
const ONE_TAB = [{ id: 1, title: "old ↔ new", active: true }];
let tabs = ONE_TAB;

async function start(more: readonly string[] = []) {
  vi.resetModules();
  elements.clear();
  listeners.clear();
  for (const id of [...ids, ...more]) elements.set(id, new FixtureElement());
  element("explorer").hidden = true;
  element("folder-tools").hidden = true;
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: vi.fn(),
    localStorage: { getItem: () => null },
    matchMedia: () => ({ matches: false, addEventListener: vi.fn() }),
  });
  vi.stubGlobal("Option", FixtureElement);
  keyHandlers = [];
  vi.stubGlobal("document", {
    addEventListener: (type: string, handler: (e: Event) => void) => {
      if (type === "keydown") keyHandlers.push(handler);
    },
    querySelector: () => null,
    getElementById: (id: string) => elements.get(id) ?? null,
    querySelectorAll: () => [],
    createElementNS: () => new FixtureElement(),
    createElement: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn(), setAttribute: vi.fn() },
  });
  listen.mockImplementation(async (event: string, handler: () => void) => {
    listeners.set(event, handler);
    return () => undefined;
  });
  invoke.mockImplementation(async (command: string, args?: { path?: string }) => {
    switch (command) {
      case "open_repository_file":
      case "open_folder_file": {
        // Rust forgets the file of a restored session once a file is open.
        if (folder === RESTORED) folder = DONE;
        const side = (root: string) => ({
          label: `${root}/${args?.path ?? ""}`,
          encoding: "UTF-8",
          encoding_override: "",
          first_error: null,
        });
        return {
          base: "a",
          head: "b",
          hunks: [],
          sides: [side("/x/old"), side("/x/new")],
          whitespace: "trailing",
          ignore_cr: false,
          ignore_blank_lines: false,
          notice,
        };
      }
      case "repository_files":
        return repository;
      case "current_comparison":
        return compared;
      case "list_sessions":
        return sessions;
      case "review_findings":
        if (findings instanceof Error) throw findings;
        return findings;
      case "mark_file_reviewed":
        return markReviewed();
      case "export_review":
        return exportReview();
      case "folder_files":
        return folder;
      case "list_tabs":
        return { tabs };
      default:
        return null;
    }
  });
  await import("./main");
}

afterEach(() => {
  folder = DONE;
  findings = null;
  compared = null;
  exportReview = async () => "saved";
  markReviewed = async () => null;
  repository = null;
  sessions = [];
  tabs = ONE_TAB;
  notice = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

/** The row of a file. Each list draws new ones. */
function fileRow(path: string): FixtureElement {
  const found = element("files")
    .children.flatMap((li) => li.children)
    .find((b) => b.dataset["path"] === path);
  if (!found) throw Error(`no row for ${path}`);
  return found;
}

/** The files whose rows are marked as open. */
const current = () =>
  element("files")
    .children.flatMap((li) => li.children)
    .filter((b) => b.attributes["aria-current"] === "true")
    .map((b) => b.dataset["path"]);

function press(key: string): void {
  const event = Object.assign(new Event("keydown", { cancelable: true }), {
    key,
    altKey: true,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
  });
  for (const handler of keyHandlers) handler(event);
}

/** Do something that opens a file, and wait until the page shows it. */
async function opensFrom(action: () => void, path: string): Promise<void> {
  await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
  invoke.mockClear();
  action();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_folder_file", { path }));
  await vi.waitFor(() => expect(element("status").textContent).toContain(path));
}

const rows = () => element("files").children.map((li) => li.text);
/** What assistive technology reads for each file row. */
const names = () =>
  element("files").children.flatMap((li) => li.children.map((b) => b.attributes["aria-label"]));

function sessionButton(at: number, action: "Open" | "Rename" | "Delete"): FixtureElement {
  const buttons = elements.get("sessions")?.children[at]?.children ?? [];
  const found = buttons.find((b) => b.attributes["aria-label"]?.startsWith(`${action} `));
  if (!found) throw Error(`no ${action} button in session ${String(at)}`);
  return found;
}

/** Restore a session of two folders that had src/c.rs open at line 12. The folders
 * are not compared yet. It gives the spy for the scroll. */
async function restoreFolders() {
  sessions = [{ id: 7, name: "s" }];
  folder = null;
  repository = { files: [], total: 0, hidden: 0, generated: 0 };
  await start(["sessions", "session-status", "search", "swap", "context-lines"]);
  const scrollToLine = vi.fn();
  const { showComparison } = await import("./editor");
  const view = { scrollToLine, dispose: vi.fn(), setIntraline: vi.fn(), scrollTop: () => 0 };
  vi.mocked(showComparison).mockImplementation(
    () =>
      ({ ...view, state: () => ({ expanded: [], cursor: null }) }) as unknown as ReturnType<
        typeof showComparison
      >,
  );
  vi.stubGlobal("requestAnimationFrame", (draw: () => void) => draw());
  await vi.waitFor(() => expect(sessionButton(0, "Open").disabled).toBe(false));
  // The page has read the comparison of the tab, so the button is on.
  await vi.waitFor(() => expect(element("status").dataset["quiet"]).toBe("false"));
  const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
  invoke.mockImplementation((command: string, args?: unknown) => {
    if (command !== "restore_session") return answer(command, args);
    repository = null;
    folder = {
      ...RESTORED,
      files: [],
      state: { kind: "listing", done: 0, total: 0, message: null },
    };
    return Promise.resolve({
      restored: true,
      left: "unchanged",
      right: "unchanged",
      left_path: "/x/old",
      right_path: "/x/new",
      view: "side",
      intraline: "word",
      collapse: true,
      context_lines: 3,
      show_generated: false,
      generated_globs: [],
      scroll_line: 0,
      repository: false,
      folders: true,
      search: "src/",
      status: "equivalent",
      revisions: false,
      selected_file: null,
      note: null,
    });
  });
  sessionButton(0, "Open").click();
  return scrollToLine;
}

describe("a comparison of two folders", () => {
  it("lists both trees with a status, and the counts of each folder", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    expect(element("explorer").hidden).toBe(false);
    expect(element("list-pane").attributes["aria-label"]).toBe("Compared files");
    const text = rows().join("\n");
    expect(text).toContain("src/ (3 files: 1 added, 1 modified, 1 equal, bytes differ)");
    expect(text).toContain("void/ (0 files, deleted)");
    expect(names()).toContain("Identical, README.md");
    expect(names()).toContain("Equal, bytes differ, c.rs");
    expect(element("counts").textContent).toBe("4 of 5 files");
  });

  it("opens the first file with a difference when the folders are compared", async () => {
    compared = { ...PAIR, sides: [] };
    notice = "A file without lines.";
    folder = { ...DONE, state: { kind: "comparing", done: 1, total: 5, message: null } };
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    await new Promise((r) => setTimeout(r, 0));
    const opens = () => invoke.mock.calls.filter(([name]) => name === "open_folder_file");
    expect(opens()).toEqual([]);
    folder = DONE;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(element("status").textContent).toContain("src/a.rs"));
    expect(opens()).toEqual([["open_folder_file", { path: "src/a.rs" }]]);
  });

  it("gives the focus of the page to the first file when the folders are compared", async () => {
    compared = { ...PAIR, sides: [] };
    notice = "A file without lines.";
    folder = { ...DONE, state: { kind: "comparing", done: 1, total: 5, message: null } };
    await start(["notice", "notice-text"]);
    const box = elements.get("notice") as FixtureElement;
    await vi.waitFor(() => expect(elements.get("notice-text")?.textContent).toContain("Comparing"));
    const focus = vi.fn();
    Object.assign(box, { focus, contains: (node: unknown) => node === box });
    // The notice has the focus, and a hidden element loses it.
    Object.defineProperty(document, "activeElement", { get: () => (box.hidden ? null : box) });
    folder = DONE;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(element("status").textContent).toContain("src/a.rs"));
    expect(focus).toHaveBeenCalled();
  });

  it("has no filter for merge conflicts, which the list before had", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const filter = element("status-filter");
    const values = () => filter.children.map((option) => option.value);
    folder = null;
    repository = { files: [], total: 0, hidden: 0, generated: 0 };
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(true));
    const conflict = Object.assign(new FixtureElement(), { value: "conflict" });
    filter.append(conflict);
    filter.value = "conflict";
    folder = DONE;
    repository = null;
    invoke.mockClear();
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    await vi.waitFor(() => expect(values()).toEqual(["identical", "equivalent", "unreadable"]));
    await vi.waitFor(() => expect(filter.value).toBe(""));
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("folder_files", {
        input: expect.objectContaining({ status: null }) as unknown,
      }),
    );
    folder = null;
    repository = { files: [], total: 0, hidden: 0, generated: 0 };
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(values()).toEqual(["conflict"]));
  });

  it("opens the file of a restored session and not the first one", async () => {
    compared = { ...PAIR, sides: [] };
    notice = "A file without lines.";
    folder = RESTORED;
    await start();
    await vi.waitFor(() => expect(element("status").textContent).toContain("src/c.rs"));
    const opens = invoke.mock.calls.filter(([name]) => name === "open_folder_file");
    expect(opens).toEqual([["open_folder_file", { path: "src/c.rs" }]]);
  });

  it("shows its own controls and not those of a Git review", async () => {
    await start();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    expect(element("before-version").hidden).toBe(true);
    expect(element("reviewed-filter-label").hidden).toBe(true);
    expect(element("folder-stop").hidden).toBe(true);
    expect(element("folder-again").hidden).toBe(false);
    element("folder-gitignore").checked = true;
    element("folder-gitignore").dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("set_folder_gitignore", { on: true });
    element("folder-again").click();
    expect(invoke).toHaveBeenCalledWith("compare_folders_again");
  });

  it("shows the progress, and the person can stop it", async () => {
    folder = {
      ...DONE,
      files: [],
      folders: [],
      total: 0,
      hidden: 0,
      state: { kind: "comparing", done: 3, total: 10, message: null },
    };
    await start();
    await vi.waitFor(() =>
      expect(element("folder-progress").textContent).toBe("3 of 10 files compared"),
    );
    expect(element("folder-again").hidden).toBe(true);
    expect(element("folder-stop").hidden).toBe(false);
    element("folder-stop").click();
    expect(invoke).toHaveBeenCalledWith("stop_folder_comparison");
    // The result comes with an event.
    folder = DONE;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(element("folder-stop").hidden).toBe(true));
    expect(element("folder-progress").textContent).toBe("");
  });

  it("says why a comparison failed and how much could not be read", async () => {
    folder = {
      ...DONE,
      files: [],
      state: { kind: "failed", done: 0, total: 0, message: "/x/old: gone" },
    };
    await start();
    await vi.waitFor(() =>
      expect(element("folder-status").textContent).toBe(
        "The folders were not compared: /x/old: gone",
      ),
    );
    folder = { ...DONE, problems: 2, first_problem: "locked: Permission denied" };
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() =>
      expect(element("folder-status").textContent).toBe(
        "2 paths could not be read. The first: locked: Permission denied",
      ),
    );
  });

  it("keeps the view options that Rust compares with, also with no open file", async () => {
    await start();
    await vi.waitFor(() => expect(element("whitespace-mode").value).toBe("trailing"));
    folder = { ...DONE, whitespace: "all" };
    element("whitespace-mode").value = "all";
    element("whitespace-mode").dispatchEvent(new Event("change"));
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("select_whitespace", { mode: "all" }),
    );
    await Promise.resolve();
    expect(element("whitespace-mode").value).toBe("all");
  });

  it("lets the keyboard reach each file and hear its note", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const row = fileRow("src/c.rs");
    expect(row).toMatchObject({ type: "button", disabled: false });
    expect(row.attributes["aria-disabled"]).toBeUndefined();
    expect(row.attributes["aria-description"]).toBe("The bytes differ.");
  });

  it("opens a file, marks its row and keeps the review off", async () => {
    await start(["mark-reviewed", "f-add"]);
    await opensFrom(() => fileRow("src/b.rs").click(), "src/b.rs");
    expect(element("status").textContent).toBe("/x/old/src/b.rs (UTF-8) ↔ /x/new/src/b.rs (UTF-8)");
    expect(current()).toEqual(["src/b.rs"]);
    await vi.waitFor(() => expect(element("swap").disabled).toBe(false));
    expect(elements.get("mark-reviewed")?.disabled).toBe(true);
    expect(elements.get("f-add")?.disabled).toBe(true);
  });

  it("shows a character that reorders a name, and opens the real file", async () => {
    const path = "s\u202Erc/invoice-\u202Etxt.exe";
    const shown = "s[U+202E]rc/invoice-[U+202E]txt.exe";
    folder = { ...DONE, files: [{ ...DONE.files[1], path }], folders: [], notes: {} };
    await start(["tabs"]);
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    expect(rows().join("\n")).not.toContain("\u202E");
    expect(fileRow(path).title).toBe(shown);
    fileRow(path).click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("open_folder_file", { path }));
    await vi.waitFor(() => expect(element("status").textContent).toContain(`/x/new/${shown}`));
  });

  it("shows a character that reorders a name in the list of saved sessions", async () => {
    sessions = [{ id: 7, name: "a\u202Etxt.exe" }];
    await start(["sessions", "rename", "rename-name"]);
    await vi.waitFor(() => expect(elements.get("sessions")?.children).toHaveLength(1));
    const row = elements.get("sessions")?.children[0];
    expect(row?.children[0]?.textContent).toBe("a[U+202E]txt.exe");
    expect(sessionButton(0, "Open").attributes["aria-label"]).toBe("Open a[U+202E]txt.exe");
    // The field of the new name has the stored name.
    Object.assign(elements.get("rename") ?? {}, { showModal: vi.fn() });
    const field = Object.assign(elements.get("rename-name") ?? {}, { select: vi.fn() });
    sessionButton(0, "Rename").click();
    expect(field.select).toHaveBeenCalled();
    expect(elements.get("rename-name")?.value).toBe("a\u202Etxt.exe");
  });

  it("deletes a session with a second press, and says so on its button", async () => {
    sessions = [
      { id: 7, name: "one" },
      { id: 8, name: "two" },
    ];
    await start(["sessions", "sessions-page", "sessions-message", "sessions-empty"]);
    await vi.waitFor(() => expect(elements.get("sessions")?.children).toHaveLength(2));
    const dialog = elements.get("sessions-page");
    if (dialog) dialog.open = true;
    const now = vi.spyOn(performance, "now").mockReturnValue(1000);
    const button = sessionButton(0, "Delete");
    button.click();
    expect(button.text).toBe("Press again to delete");
    expect(sessionButton(1, "Delete").text).toBe("Delete");
    expect(invoke).not.toHaveBeenCalledWith("delete_session", expect.anything());
    now.mockReturnValue(3000);
    sessions = [{ id: 8, name: "two" }];
    button.click();
    expect(invoke).toHaveBeenCalledWith("delete_session", { id: 7 });
    await vi.waitFor(() => expect(sessionButton(0, "Open").focus).toHaveBeenCalled());
    expect(elements.get("sessions-message")?.textContent).toBe("Deleted: one");
    expect(sessionButton(0, "Open").attributes["aria-label"]).toBe("Open two");
  });

  it("does not ask for a second press after the page closed", async () => {
    sessions = [{ id: 7, name: "one" }];
    await start(["sessions", "sessions-page", "sessions-message", "sessions-empty"]);
    await vi.waitFor(() => expect(elements.get("sessions")?.children).toHaveLength(1));
    sessionButton(0, "Delete").click();
    expect(elements.get("sessions-message")?.textContent).toBe("Press Delete again to delete: one");
    elements.get("sessions-page")?.dispatchEvent(new Event("close"));
    expect(elements.get("sessions-message")?.textContent).toBe("Delete cancelled.");
  });

  it("says that there is no saved session", async () => {
    await start(["sessions", "sessions-empty"]);
    await vi.waitFor(() => expect(elements.get("sessions")?.hidden).toBe(true));
    expect(elements.get("sessions-empty")?.hidden).toBe(false);
  });

  it("saves the folders with the filters", async () => {
    await start(["save-session", "session-status", "search"]);
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const field = elements.get("search");
    if (field) field.value = "src/";
    element("status-filter").value = "equivalent";
    // No file is open, and the folders are saved all the same.
    elements.get("save-session")?.click();
    const saved = invoke.mock.calls.find(([command]) => command === "save_session");
    expect(saved?.[1]).toEqual({
      input: expect.objectContaining({
        name: expect.stringMatching(/^old ↔ new \(/) as unknown,
        search: "src/",
        status: "equivalent",
        scroll_line: 0,
      }) as unknown,
    });
  });

  it("clears a session message when another tab becomes active, and only then", async () => {
    await start(["save-session", "session-status", "tablist"]);
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const message = () => elements.get("session-status")?.textContent;
    elements.get("save-session")?.click();
    await vi.waitFor(() => expect(message()).toMatch(/^Saved: /));
    // The same tab, listed again with another title.
    tabs = [{ id: 1, title: "new title", active: true }];
    listeners.get("diffy-tabs-changed")?.();
    await vi.waitFor(() => expect(elements.get("tablist")?.text).toBe("new title"));
    expect(message()).toMatch(/^Saved: /);
    tabs = [
      { id: 1, title: "new title", active: false },
      { id: 2, title: "other", active: true },
    ];
    listeners.get("diffy-tabs-changed")?.();
    await vi.waitFor(() => expect(message()).toBe(""));
  });

  it("restores the filters, and the open file when the folders are compared", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("folder_files", {
        input: expect.objectContaining({ search: "src/", status: "equivalent" }) as unknown,
      }),
    );
    expect(element("status-filter").value).toBe("equivalent");
    expect(elements.get("session-status")?.textContent).toBe("Folders restored: /x/old ↔ /x/new.");
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    expect(invoke).not.toHaveBeenCalledWith("open_folder_file", expect.anything());
    // The comparison ends: the file opens once.
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    invoke.mockClear();
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("folder_files", expect.anything()));
    await new Promise((done) => setTimeout(done, 20));
    expect(invoke).not.toHaveBeenCalledWith("open_folder_file", expect.anything());
    expect(scrollToLine.mock.calls).toEqual([[12]]);
  });

  it("does not scroll another file to the line of the restored one", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    // The restored file opens slowly, and the person selects another one meanwhile.
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    invoke.mockImplementation((command: string, args?: { path?: string }) =>
      args?.path === "src/c.rs" ? new Promise(() => undefined) : answer(command, args),
    );
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("open_folder_file", { path: "src/c.rs" }),
    );
    fileRow("src/b.rs").click();
    await vi.waitFor(() => expect(current()).toEqual(["src/b.rs"]));
    expect(scrollToLine).not.toHaveBeenCalled();
  });

  it("opens the restored file after the change that was running", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    // The comparison ends while a swap runs.
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    let endSwap = (): void => undefined;
    invoke.mockImplementation((command: string, args?: unknown) =>
      command === "swap_sides"
        ? new Promise((done) => {
            endSwap = () => {
              done(null);
            };
          })
        : answer(command, args),
    );
    elements.get("swap")?.click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("swap_sides"));
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(rows().join()).toContain("c.rs"));
    expect(invoke).not.toHaveBeenCalledWith("open_folder_file", expect.anything());
    endSwap();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    expect(scrollToLine.mock.calls).toEqual([[12]]);
  });

  it("opens the restored file when a new input came during another change", async () => {
    await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    let endSwap = (): void => undefined;
    invoke.mockImplementation((command: string, args?: unknown) =>
      command === "swap_sides"
        ? new Promise((done) => {
            endSwap = () => {
              done(null);
            };
          })
        : answer(command, args),
    );
    elements.get("swap")?.click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("swap_sides"));
    folder = RESTORED;
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(rows().join()).toContain("c.rs"));
    endSwap();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
  });

  it("does not scroll the comparison after a restored file that is binary", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    notice = "This is a binary file.";
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    // A second diffy opens two files.
    notice = null;
    folder = null;
    compared = PAIR;
    const status = element("status");
    status.textContent = "";
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(status.textContent).toContain("↔"));
    expect(scrollToLine).not.toHaveBeenCalled();
  });

  it("opens the restored file when its tab is active again", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    // Another tab, while the folders are compared.
    folder = null;
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(true));
    folder = RESTORED;
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    expect(scrollToLine.mock.calls).toEqual([[12]]);
  });

  it("does not scroll a comparison that came before the restored line was used", async () => {
    const frames: (() => void)[] = [];
    const scrollToLine = await restoreFolders();
    vi.stubGlobal("requestAnimationFrame", (draw: () => void) => frames.push(draw));
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    // A second diffy opens two files before the first frame.
    folder = null;
    compared = PAIR;
    const status = element("status");
    status.textContent = "";
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(status.textContent).toContain("↔"));
    for (const draw of frames) draw();
    expect(scrollToLine).not.toHaveBeenCalled();
  });

  it("keeps the restored line when the old comparison is drawn during the open", async () => {
    const scrollToLine = await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    let endOpen = (): void => undefined;
    invoke.mockImplementation((command: string, args?: unknown) =>
      command === "open_folder_file"
        ? new Promise((done) => {
            endOpen = () => {
              done(answer(command, args));
            };
          })
        : answer(command, args),
    );
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("open_folder_file", { path: "src/c.rs" }),
    );
    elements.get("context-lines")?.dispatchEvent(new Event("change"));
    expect(scrollToLine).not.toHaveBeenCalled();
    endOpen();
    await vi.waitFor(() => expect(current()).toEqual(["src/c.rs"]));
    expect(scrollToLine.mock.calls).toEqual([[12]]);
  });

  it("does not keep the comparison from before when the restored file is gone", async () => {
    await restoreFolders();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    invoke.mockImplementation((command: string, args?: unknown) =>
      command === "open_folder_file" ? Promise.reject(Error("gone")) : answer(command, args),
    );
    invoke.mockClear();
    folder = RESTORED;
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(element("status").textContent).toContain("gone"));
    folder = DONE;
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("current_comparison"));
    await vi.waitFor(() => expect(element("status").textContent).toContain("gone"));
  });

  it("shows a notice in place of a binary file, and the text of the next file", async () => {
    await start(["notice", "notice-text", "app"]);
    notice = "This is a binary file.";
    await opensFrom(() => fileRow("src/a.rs").click(), "src/a.rs");
    expect(elements.get("notice")?.hidden).toBe(false);
    expect(elements.get("notice-text")?.textContent).toBe("This is a binary file.");
    expect(elements.get("app")?.hidden).toBe(true);
    expect(element("status").textContent).toBe("/x/old/src/a.rs ↔ /x/new/src/a.rs");
    notice = null;
    await opensFrom(() => fileRow("src/b.rs").click(), "src/b.rs");
    expect(elements.get("notice")?.hidden).toBe(true);
    expect(elements.get("app")?.hidden).toBe(false);
  });

  it("steps through the files with a difference in the order of the tree", async () => {
    folder = {
      ...DONE,
      files: ["a.txt", "src/a.rs", "src/b.rs", "src/c.rs", "z.txt"].map((path) => ({
        path,
        status: path === "src/b.rs" ? "identical" : "modified",
        generated: false,
        reviewed: false,
      })),
    };
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    // The folders come first in the tree. The step goes into a closed one too.
    element("files")
      .children.flatMap((li) => li.children)
      .find((b) => b.dataset["folder"] === "src")
      ?.click();
    expect(rows().join()).not.toContain("a.rs");
    await opensFrom(() => press("PageDown"), "src/a.rs");
    expect(current()).toEqual(["src/a.rs"]);
    await opensFrom(() => press("PageDown"), "src/c.rs");
    await opensFrom(() => press("PageDown"), "a.txt");
    await opensFrom(() => press("PageUp"), "src/c.rs");
    await opensFrom(() => press("PageDown"), "a.txt");
    await opensFrom(() => press("PageDown"), "z.txt");
    invoke.mockClear();
    press("PageDown");
    expect(element("status").textContent).toBe("The list has no next changed file.");
    expect(invoke).not.toHaveBeenCalledWith("open_folder_file", expect.anything());
  });

  it("never turns off the row that has the focus while a file opens", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const row = fileRow("src/a.rs");
    // The page finds the rows by this selector to turn them off.
    (document as unknown as { querySelectorAll: unknown }).querySelectorAll = (s: string) =>
      s.startsWith("#files") ? [row] : [];
    const seen: boolean[] = [];
    Object.defineProperty(row, "disabled", { get: () => false, set: (v: boolean) => seen.push(v) });
    await opensFrom(() => press("PageDown"), "src/a.rs");
    expect(seen.length).toBeGreaterThan(0);
    // A browser takes the focus away from a button that is off.
    expect(seen).not.toContain(true);
  });

  it("scrolls to a file in a folder that was closed", async () => {
    const paths = Array.from({ length: 200 }, (_, i) => `src/f${String(i).padStart(3, "0")}`);
    folder = {
      ...DONE,
      folders: [],
      files: [...paths, "z.txt"].map((path) => ({
        path,
        status: path === "src/f199" || path === "z.txt" ? "modified" : "identical",
        generated: false,
        reviewed: false,
      })),
    };
    const ROW = 20;
    vi.spyOn(FixtureElement.prototype, "getBoundingClientRect").mockReturnValue({
      top: 0,
      height: ROW,
    });
    await start();
    const list = element("files");
    const pane = element("explorer");
    pane.clientHeight = 200;
    let scroll = 0;
    // As a browser, the pane does not scroll past what the list holds now.
    Object.defineProperty(pane, "scrollTop", {
      get: () => scroll,
      set: (to: number) => {
        const padding = parseFloat(list.style["paddingTop"] ?? "0");
        const below = parseFloat(list.style["paddingBottom"] ?? "0");
        const height = padding + below + list.children.length * ROW;
        scroll = Math.max(0, Math.min(to, height - pane.clientHeight));
      },
    });
    list.getBoundingClientRect = () => ({ top: -scroll, height: 0 });
    await vi.waitFor(() => expect(list.children.length).toBeGreaterThan(0));
    list.children
      .flatMap((li) => li.children)
      .find((b) => b.dataset["folder"] === "src")
      ?.click();
    expect(list.children.length).toBe(2);
    await opensFrom(() => press("PageDown"), "src/f199");
    expect(current()).toEqual(["src/f199"]);
    expect(scroll).toBeGreaterThan(3000);
  });

  it("shows its hidden files and leaves the reviewed files of a repository closed", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const folderRow = () =>
      element("files")
        .children.flatMap((li) => li.children)
        .find((b) => b.dataset["folder"] === "src");
    const open = element("files").children.length;
    folderRow()?.click();
    expect(element("files").children.length).toBeLessThan(open);
    element("hidden-files").click();
    await vi.waitFor(() => expect(element("files").children).toHaveLength(open));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    const file = { path: "done.rs", status: "modified", generated: false, reviewed: true };
    const listing = { files: [file], total: 1, hidden: 0, generated: 0, reviewed: ["done.rs"] };
    invoke.mockImplementation(async (command: string, args?: unknown) =>
      command === "repository_files" ? listing : answer(command, args),
    );
    listeners.get("diffy-changed")?.();
    // Only the heading of the reviewed files, and not the file below it.
    await vi.waitFor(() => expect(element("files").children).toHaveLength(1));
    expect(rows()[0]).toContain("Reviewed");
  });

  it("goes on from the file that is still opening", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    let finish: (() => void) | undefined;
    invoke.mockImplementation((command: string, args?: { path?: string }) =>
      command === "open_folder_file" && args?.path === "src/a.rs"
        ? new Promise((resolve) => (finish = () => resolve(answer(command, args))))
        : answer(command, args),
    );
    press("PageDown");
    await opensFrom(() => press("PageDown"), "src/b.rs");
    await vi.waitFor(() => expect(current()).toEqual(["src/b.rs"]));
    // The slow answer comes last and changes nothing.
    finish?.();
    await new Promise((r) => setTimeout(r, 0));
    expect(current()).toEqual(["src/b.rs"]);
    expect(element("status").textContent).toContain("b.rs");
  });

  it("goes on from a file that did not open", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    const answer = invoke.getMockImplementation() as (c: string, a?: unknown) => unknown;
    invoke.mockImplementation(async (command: string, args?: { path?: string }) => {
      if (command === "open_folder_file" && args?.path === "src/a.rs") throw Error("too large");
      return answer(command, args);
    });
    press("PageDown");
    await vi.waitFor(() => expect(element("status").textContent).toContain("too large"));
    await opensFrom(() => press("PageDown"), "src/b.rs");
  });

  it("reads the open file again after the folders are compared again", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    await opensFrom(() => fileRow("src/b.rs").click(), "src/b.rs");
    invoke.mockClear();
    folder = { ...DONE, files: [], state: { ...DONE.state, kind: "listing" } };
    element("folder-again").click();
    listeners.get("diffy-folder-changed")?.();
    await vi.waitFor(() => expect(element("folder-stop").hidden).toBe(false));
    expect(invoke).not.toHaveBeenCalledWith("open_folder_file", expect.anything());
    folder = DONE;
    await opensFrom(() => listeners.get("diffy-folder-changed")?.(), "src/b.rs");
  });

  it("follows a live refresh and keeps the selected file", async () => {
    await start();
    await opensFrom(() => fileRow("src/b.rs").click(), "src/b.rs");
    await vi.waitFor(() => expect(element("swap").disabled).toBe(false));
    invoke.mockClear();
    folder = { ...DONE, files: DONE.files.filter((f) => f.path !== "src/a.rs"), total: 4 };
    listeners.get("diffy-live-refreshed")?.();
    await vi.waitFor(() => expect(rows().join()).not.toContain("a.rs"));
    expect(invoke).toHaveBeenCalledWith("current_comparison");
    expect(current()).toEqual(["src/b.rs"]);
  });

  it("gives a file no note that comes from JavaScript", async () => {
    folder = {
      ...DONE,
      files: [{ path: "constructor", status: "added", generated: false, reviewed: false }],
    };
    await start();
    await vi.waitFor(() => expect(rows()).toContain("constructor"));
    const row = element("files")
      .children.flatMap((li) => li.children)
      .find((b) => b.dataset["path"] === "constructor");
    expect(row?.title).toBe("constructor");
    expect(row?.attributes["aria-description"]).toBeUndefined();
  });

  it("leaves the folders when pasted text replaces them", async () => {
    await start(["paste", "paste-form"]);
    await vi.waitFor(() => expect(element("whitespace-mode").value).toBe("trailing"));
    folder = null;
    const dialog = elements.get("paste");
    if (dialog) dialog.open = true;
    const answer = invoke.getMockImplementation();
    invoke.mockImplementation((command: string) =>
      command === "open_text" ? Promise.resolve(PAIR) : (answer as (c: string) => unknown)(command),
    );
    elements.get("paste-form")?.dispatchEvent(new Event("submit", { cancelable: true }));
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(true));
    expect(element("folder-tools").hidden).toBe(true);
    // The options are those of the pasted comparison.
    expect(element("whitespace-mode").value).toBe("exact");
  });

  it("chooses a folder for a side", async () => {
    await start();
    element("before-folder").click();
    expect(invoke).toHaveBeenCalledWith("choose_side", {
      side: "before",
      folder: true,
      keep: false,
    });
  });

  it("hides the list when the active tab has none", async () => {
    await start();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(false));
    folder = null;
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(true));
    // A repository brings its own controls back.
    repository = {
      files: [],
      total: 0,
      hidden: 0,
      generated: 0,
      sides: {
        before: { kind: "last_commit" },
        after: { kind: "working_copy", folder: null, path: "/p/app" },
      },
    };
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(false));
    expect(element("folder-tools").hidden).toBe(true);
    expect(element("before-version").hidden).toBe(false);
  });

  it("does not filter a repository by a status that only folders have", async () => {
    await start();
    const filter = element("status-filter");
    await vi.waitFor(() =>
      expect(filter.children.map((o) => o.value)).toEqual([
        "identical",
        "equivalent",
        "unreadable",
      ]),
    );
    filter.value = "identical";
    repository = { files: [], total: 0, hidden: 0, generated: 0 };
    invoke.mockClear();
    listeners.get("diffy-changed")?.();
    // The first list still used the filter, so the page asks again without it.
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("repository_files", {
        input: expect.objectContaining({ status: null }) as unknown,
      }),
    );
    expect(filter.value).toBe("");
    expect(filter.children).toEqual([]);
  });
});

// An error and the result of an export must be seen. Another result is for a screen reader.
describe("the message of a review", () => {
  const more = ["review", "review-status", "export-review", "mark-reviewed", "retry-findings"];
  const at = (id: string) => {
    const found = elements.get(id);
    if (!found) throw Error(`missing test element ${id}`);
    return found;
  };

  async function exports(result: () => Promise<unknown>, message: string): Promise<void> {
    findings = { review_key: 1, findings: [] };
    exportReview = result;
    await start(more);
    await vi.waitFor(() => expect(at("export-review").disabled).toBe(false));
    at("export-review").click();
    await vi.waitFor(() => expect(at("review-status").textContent).toBe(message));
  }

  it("shows when Diffy refuses to save a report", async () => {
    await exports(() => Promise.reject(Error("in the repository")), "Error: in the repository");
    expect(at("review-status").dataset["quiet"]).toBe("false");
  });

  it("shows when a report is saved", async () => {
    await exports(async () => "saved", "The review is exported.");
    expect(at("review-status").dataset["quiet"]).toBe("false");
  });

  async function marks(result: () => Promise<unknown>, message: string): Promise<void> {
    findings = { review_key: 1, findings: [] };
    markReviewed = result;
    folder = null;
    const file = { path: "src/b.rs", status: "modified", generated: false, reviewed: false };
    repository = { files: [file], total: 1, hidden: 0, generated: 0 };
    await start(more);
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    fileRow("src/b.rs").click();
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("review-status").textContent).toBe(message));
  }

  it("shows when an action fails", async () => {
    await marks(() => Promise.reject(Error("no database")), "Error: no database");
    expect(at("review-status").dataset["quiet"]).toBe("false");
  });

  it("does not show when the page shows the result", async () => {
    await marks(async () => null, "Marked as reviewed.");
    expect(at("review-status").dataset["quiet"]).toBe("true");
  });

  it("shows when the findings do not load, also after a retry", async () => {
    findings = Error("no database");
    await start(more);
    await vi.waitFor(() => expect(at("review-status").textContent).toContain("no database"));
    expect(at("review-status").dataset["quiet"]).toBe("false");
    await vi.waitFor(() => expect(at("retry-findings").hidden).toBe(false));
    at("retry-findings").click();
    findings = { review_key: 1, findings: [] };
    await vi.waitFor(() => expect(at("retry-findings").hidden).toBe(false));
    at("retry-findings").click();
    await vi.waitFor(() => expect(at("review-status").textContent).toBe(""));
  });
});

// `git difftool` compares a deleted file with an empty side (#629).
it("gives the editors the name of a deleted file, for its language", async () => {
  const side = (label: string) => ({
    label,
    encoding: "UTF-8",
    encoding_override: null,
    first_error: null,
  });
  compared = {
    base: "fn main() {}",
    head: "",
    hunks: [],
    sides: [side("/tmp/git-blob-1/main.rs"), side("/dev/null")],
    whitespace: "exact",
    ignore_cr: false,
    ignore_blank_lines: false,
  };
  await start();
  const { showComparison } = await import("./editor");
  await vi.waitFor(() => expect(showComparison).toHaveBeenCalled());
  expect(vi.mocked(showComparison).mock.calls[0]?.[5]).toBe("/tmp/git-blob-1/main.rs");
});
