import { afterEach, describe, expect, it, vi } from "vitest";
import type { Project } from "./projects";

// What the window shows around a comparison, and with none open. The page runs
// with a fake document and a fake backend, as in paste.test.ts.

const { invoke, listen, editor } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  editor: {
    onChangePosition: vi.fn(),
    onGoToLine: vi.fn(),
    setEditorTheme: vi.fn(),
    setCaretAnnouncer: vi.fn(),
    showComparison: vi.fn(),
    showUnified: vi.fn(),
  },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./editor", () => editor);

class FixtureElement extends EventTarget {
  value = "";
  hidden = false;
  disabled = false;
  textContent = "";
  checked = false;
  title = "";
  scrollTop = 0;
  clientHeight = 0;
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  style = Object.assign({} as Record<string, string>, { setProperty: vi.fn() });
  children: FixtureElement[] = [];
  classList = { add: vi.fn(), toggle: vi.fn() };
  focus = vi.fn();
  contains(other: unknown): boolean {
    return other === this;
  }
  querySelector(): null {
    return null;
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
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  removeAttribute(name: string) {
    delete this.attributes[name];
  }
  scrollIntoView() {}
  getAttribute(name: string) {
    return this.attributes[name] ?? null;
  }
  append(...items: FixtureElement[]) {
    this.children.push(...items);
  }
  replaceChildren(...children: FixtureElement[]) {
    this.children = children;
  }
}

const IDS =
  `status left right app unified sides side-before side-after project-name project-branch branch-name file-bar file-note changes file-title change-count
  previous-change next-change start notice notice-text explorer files files-toggle tabs tablist file-folder project-search project-list project-status start-swap
  before-half after-half before-chosen after-chosen before-clear after-clear before-file after-file
  tab-new open-project failed failed-reason try-again before-version swap counts more-open review sessions settings-reset list-pane more-menu hidden-files search generated status-filter reviewed-filter`.split(
    /\s+/,
  );
let elements: Map<string, FixtureElement>;
let needs: FixtureElement[];
let layouts: FixtureElement[];
const at = (id: string): FixtureElement => {
  const found = elements.get(id);
  if (!found) throw Error(`missing test element ${id}`);
  return found;
};

const FILES = [
  { path: "src/ui/a.rs", status: "modified", generated: false, reviewed: true },
  { path: "README.md", status: "added", generated: false, reviewed: false },
];
const SIDES = {
  project: "app",
  branch: "main",
  before: { kind: "last_commit" },
  after: { kind: "working_copy", folder: null, path: "/p/app" },
};
const side = (label: string) => ({
  label,
  encoding: "UTF-8",
  encoding_override: "",
  first_error: null,
});
const COMPARISON = {
  base: "a",
  head: "b",
  hunks: [],
  sides: [side("HEAD:src/ui/a.rs"), side("src/ui/a.rs")],
};

// What Rust answers for a tab with a list and no open file (nothing_selected in folders.rs).
const NOTHING_SELECTED = {
  base: "",
  head: "",
  hunks: [],
  sides: [],
  whitespace: "exact",
  ignore_cr: false,
  ignore_blank_lines: false,
  notice: "Select a file in the list.",
  images: null,
};

interface Backend {
  comparison?: unknown;
  files?: unknown[] | (() => unknown) | null;
  tabs?: number;
  narrow?: boolean;
  recent?: Project[];
  found?: Project[] | Promise<Project[]>;
  /** What is special about the saved session. */
  session?: object;
  renames?: Promise<unknown>;
  /** The answer for a file that opens. */
  open?: () => Promise<unknown>;
  /** The answer of a dialog that opens a project. */
  choose?: () => Promise<unknown>;
}

/** Start the page. It gives a function that turns the window narrow or wide. */
async function start({
  files = null,
  comparison = files && NOTHING_SELECTED,
  tabs = 1,
  narrow = false,
  recent = [],
  found = [],
  session = {},
  renames = Promise.resolve(null),
  open = () => Promise.resolve(COMPARISON),
  choose = () => Promise.resolve({ state: "cancelled" }),
}: Backend) {
  vi.resetModules();
  elements = new Map(IDS.map((id) => [id, new FixtureElement()]));
  for (const id of ["start", "failed", "notice", "explorer", "sides", "file-bar"])
    at(id).hidden = true;
  needs = ["comparison", "input"].map((need) =>
    Object.assign(new FixtureElement(), { dataset: { needs: need } }),
  );
  layouts = ["side_by_side", "unified"].map((value) =>
    Object.assign(new FixtureElement(), { value }),
  );
  const query = Object.assign(new EventTarget(), { matches: false });
  const narrowQuery = Object.assign(new EventTarget(), { matches: narrow });
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: vi.fn(),
    localStorage: { getItem: () => null },
    matchMedia: (text: string) => (text.includes("max-width") ? narrowQuery : query),
  });
  vi.stubGlobal("requestAnimationFrame", (draw: () => void) => queueMicrotask(draw));
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: vi.fn(),
    querySelector: () => null,
    getElementById: (id: string) => elements.get(id) ?? null,
    querySelectorAll: (text: string) =>
      text === "[data-needs]" ? needs : text === 'input[name="view-mode"]' ? layouts : [],
    createElement: () => new FixtureElement(),
    createElementNS: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn(), setAttribute: vi.fn() },
  });
  listen.mockResolvedValue(() => undefined);
  const view = {
    dispose: vi.fn(),
    focus: vi.fn(),
    stepChange: vi.fn(),
    setIntraline: vi.fn(),
    scrollTop: () => 0,
    state: () => ({ expanded: [], cursor: { side: "right", line: 9 } }),
    topLine: () => 7,
    scrollToLine: vi.fn(),
    setCursor: vi.fn(),
  };
  editor.showComparison.mockReturnValue(view);
  editor.showUnified.mockReturnValue(view);
  invoke.mockImplementation(async (command: string) => {
    if (command === "current_comparison")
      return typeof comparison === "function" ? (comparison as () => unknown)() : comparison;
    if (command === "open_repository_file") return open();
    if (command === "open_project") return choose();
    if (command === "list_sessions") return [{ id: 3, name: "two files" }];
    if (command === "restore_session")
      return {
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
        ...session,
      };
    if (command === "detect_renames") return renames;
    if (command === "recent_projects") return recent;
    if (command === "find_projects") return found;
    if (command === "open_listed_project") return { state: "opened" };
    if (command === "drop_side") return { state: "waiting", name: "old\u202Etxt" };
    if (command === "repository_files")
      if (typeof files === "function") return (files as () => unknown)();
      else return files && { files, total: files.length, hidden: 0, generated: 0, sides: SIDES };
    if (command === "list_tabs" || command === "new_tab")
      return {
        tabs: Array.from({ length: tabs }, (_, i) => ({
          id: i,
          title: `t${String(i)}`,
          active: i === 0,
        })),
      };
    return null;
  });
  await import("./main");
  // The page has read its settings last: then the first answers are there.
  await vi.waitFor(() => expect(at("status").dataset["quiet"]).toBeDefined());
  await vi.waitFor(() => expect(at("tabs").hidden).toBe(tabs < 2));
  return {
    view,
    resize(matches: boolean) {
      narrowQuery.matches = matches;
      narrowQuery.dispatchEvent(new Event("change"));
    },
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

const shown = (id: string) => !at(id).hidden;
const listing = (files: object[], more: object = {}) => ({
  files,
  total: files.length,
  hidden: 0,
  generated: 0,
  sides: SIDES,
  ...more,
});
/** With a mark on each file, none opens by itself. */
const ALL_REVIEWED = () =>
  Promise.resolve(listing(FILES, { reviewed: FILES.map(({ path }) => path) }));
const opened = () =>
  invoke.mock.calls
    .filter(([name]) => name === "open_repository_file")
    .map(([, input]) => (input as { path: string }).path);
const event = (name: string) =>
  (listen.mock.calls.find(([listened]) => listened === name)?.[1] as () => void)();
/** Choose the layout in Settings. */
function switchView(oneColumn: boolean): void {
  layouts[oneColumn ? 1 : 0]?.dispatchEvent(new Event("change"));
}
const oneColumnShown = () => layouts[1]?.checked;

describe("a window with no open file", () => {
  it("offers the start screen when the tab has no input", async () => {
    await start({});
    await vi.waitFor(() => expect(shown("start")).toBe(true));
    expect(["notice", "sides", "file-bar", "project-branch"].filter(shown)).toEqual([]);
    expect(needs.map((n) => n.hidden)).toEqual([true, true]);
    expect(shown("before-version")).toBe(false);
    expect(invoke).not.toHaveBeenCalledWith("compare_text", expect.anything());
  });

  const project = (id: string, name: string, branch: string | null = "main"): Project => ({
    id,
    name,
    place: `~/work/${name}`,
    branch,
    linked: false,
  });
  /** The names of the rows, group after group. */
  const listed = () =>
    at("project-list").children.flatMap((group) =>
      group.children.slice(1).map((row) => row.children[1]?.textContent),
    );

  it("lists the recent projects at once, and the found ones after them", async () => {
    let answer: (projects: Project[]) => void = () => {};
    const found = new Promise<Project[]>((done) => {
      answer = done;
    });
    await start({ recent: [project("7f", "shop", null)], found });
    await vi.waitFor(() => expect(listed()).toEqual(["shop"]));
    expect(at("project-status").textContent).toBe("Looking for projects…");
    answer([project("a1", "blog"), project("7f", "shop")]);
    await vi.waitFor(() => expect(listed()).toEqual(["shop", "blog", "shop"]));
    expect(at("project-status").textContent).toBe("");
    at("project-list").children[1]?.children[1]?.click();
    expect(invoke).toHaveBeenCalledWith("open_listed_project", { id: "a1" });
  });

  it("says that it found no project", async () => {
    await start({});
    await vi.waitFor(() => expect(at("project-status").textContent).toBe("No projects"));
  });

  it("takes what is dropped on a half, swaps the sides and clears them", async () => {
    await start({});
    await vi.waitFor(() => expect(shown("start")).toBe(true));
    expect(at("start-swap").disabled).toBe(true);
    const drag = listen.mock.calls.find(([name]) => name === "diffy-drag")?.[1];
    const over = { closest: () => at("after-half") };
    Object.assign(document, { elementFromPoint: () => over });
    drag?.({ payload: { state: "over", x: 1, y: 2 } });
    expect(at("after-half").dataset["over"]).toBe("true");
    expect(at("before-half").dataset["over"]).toBe("false");
    drag?.({ payload: { state: "leave" } });
    expect(at("after-half").dataset["over"]).toBe("false");
    drag?.({ payload: { state: "drop", x: 1, y: 2 } });
    expect(invoke).toHaveBeenCalledWith("drop_side", { side: "after", keep: false });
    await vi.waitFor(() => expect(at("after-chosen").textContent).toBe("old[U+202E]txt"));
    expect(shown("after-clear")).toBe(true);

    await vi.waitFor(() => expect(at("start-swap").disabled).toBe(false));
    at("start-swap").click();
    await vi.waitFor(() => expect(at("before-chosen").textContent).toBe("old[U+202E]txt"));
    expect(invoke).toHaveBeenCalledWith("swap_waiting");
    expect(at("after-chosen").textContent).toBe("");

    at("before-clear").click();
    await vi.waitFor(() => expect(at("before-chosen").textContent).toBe(""));
    expect(invoke).toHaveBeenCalledWith("clear_waiting");
    expect(at("start-swap").disabled).toBe(true);
  });

  it("gives the focus to the search in a new tab", async () => {
    let open: unknown = COMPARISON;
    await start({ comparison: () => open });
    await vi.waitFor(() => expect(shown("start")).toBe(false));
    expect(at("project-search").focus).not.toHaveBeenCalled();
    open = null;
    at("tab-new").click();
    await vi.waitFor(() => expect(at("project-search").focus).toHaveBeenCalledOnce());
    expect(shown("start")).toBe(true);
  });

  it("gives the focus to the two files of a session, and not to the search", async () => {
    let answer: (c: unknown) => void = () => {};
    let asked = false;
    const { view } = await start({
      comparison: () => (asked ? new Promise((done) => (answer = done)) : null),
    });
    await vi.waitFor(() => expect(shown("start")).toBe(true));
    asked = true;
    const open = at("sessions").children[0]?.children.find((b) => b.textContent === "Open");
    invoke.mockClear();
    open?.click();
    // The list answers before the files.
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("folder_files", expect.anything()));
    await new Promise((done) => setTimeout(done));
    expect(at("project-search").focus).not.toHaveBeenCalled();
    answer(COMPARISON);
    await vi.waitFor(() => expect(view.focus).toHaveBeenCalledOnce());
  });

  it("does not open a second empty tab", async () => {
    await start({});
    await vi.waitFor(() => expect(shown("start")).toBe(true));
    at("tab-new").click();
    expect(at("project-search").focus).toHaveBeenCalled();
    expect(invoke).not.toHaveBeenCalledWith("new_tab");
  });

  it("opens the first file that is not reviewed", async () => {
    const list = () => Promise.resolve(listing(FILES, { reviewed: ["README.md"] }));
    await start({ files: list, comparison: NOTHING_SELECTED });
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    expect(opened()).toEqual(["src/ui/a.rs"]);
    expect(shown("notice")).toBe(false);
  });

  it("does not open another file for an input that has one open", async () => {
    await start({ files: FILES, comparison: COMPARISON });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    event("diffy-live-refreshed");
    await new Promise((r) => setTimeout(r, 0));
    expect(opened()).toEqual([]);
  });

  it("opens the first change of a repository that had none", async () => {
    let files: object[] = [];
    await start({ files: () => Promise.resolve(listing(files)), comparison: NOTHING_SELECTED });
    await vi.waitFor(() => expect(at("notice-text").textContent).toBe("No changes"));
    files = FILES;
    event("diffy-live-refreshed");
    await vi.waitFor(() => expect(opened()).toEqual(["README.md"]));
  });

  it("opens the first file of each new input", async () => {
    await start({ files: FILES });
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    event("diffy-changed");
    await vi.waitFor(() => expect(opened()).toHaveLength(2));
  });

  /** Open the first file of a comparison of two commits, whose renames are not found yet. */
  async function beforeRenames(status: string) {
    let found: (o: object) => void = () => {};
    const renames = new Promise((done) => {
      found = done;
    });
    let files: object[] = [{ ...FILES[0], status }];
    const open = { answer: () => Promise.resolve<unknown>(COMPARISON) };
    await start({
      files: () => Promise.resolve(listing(files)),
      comparison: NOTHING_SELECTED,
      session: { repository: true, revisions: true, selected_file: null },
      renames,
      open: () => open.answer(),
    });
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    const restore = () =>
      at("sessions")
        .children[0]?.children.find((b) => b.textContent === "Open")
        ?.click();
    const finds = (to: string) => {
      files = [FILES[1] as object, { ...FILES[0], path: to, status: "renamed" }];
      const paths = [
        ["src/ui/old.rs", "src/ui/new.rs"],
        [to === "src/ui/a.rs" ? "src/ui/z.rs" : "src/ui/a.rs", to],
      ];
      found({ renames: 2, paths, cancelled: false, complete: true, not_applicable: false });
    };
    return { open, restore, finds };
  }

  it.each([
    ["has another kind now", "added", "src/ui/a.rs"],
    ["has another name now", "deleted", "src/ui/b.rs"],
  ])("opens the file again that %s", async (_, status, path) => {
    const { restore, finds } = await beforeRenames(status);
    restore();
    await vi.waitFor(() => expect(opened()).toHaveLength(2));
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    await new Promise((r) => setTimeout(r, 0));
    finds(path);
    await vi.waitFor(() => expect(opened()).toHaveLength(3));
    expect(opened()[2]).toBe(path);
  });

  it("opens the renamed file when its old path is still on its way", async () => {
    const { open, restore, finds } = await beforeRenames("deleted");
    let refuse: (e: unknown) => void = () => {};
    open.answer = () =>
      new Promise((_, no) => {
        refuse = no;
      });
    restore();
    await vi.waitFor(() => expect(opened()).toHaveLength(2));
    open.answer = () => Promise.resolve(COMPARISON);
    finds("src/ui/b.rs");
    refuse("the file is not in the list");
    await vi.waitFor(() => expect(opened()).toHaveLength(3));
    expect(opened()[2]).toBe("src/ui/b.rs");
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    expect(at("status").textContent).not.toContain("not in the list");
  });

  it("opens the first file by its new name while the list still has the old one", async () => {
    const later = () => {
      let done: (value: unknown) => void = () => {};
      const promise = new Promise((resolve) => {
        done = resolve;
      });
      return { promise, done: (value: unknown) => done(value) };
    };
    const [renames, comparison, list] = [later(), later(), later()];
    let compared: () => unknown = () => COMPARISON;
    let files: () => unknown = () => listing([{ ...FILES[0], status: "deleted" }]);
    await start({
      files: () => files(),
      comparison: () => compared(),
      session: { repository: true, revisions: true, selected_file: null },
      renames: renames.promise,
    });
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    compared = () => comparison.promise;
    at("sessions")
      .children[0]?.children.find((b) => b.textContent === "Open")
      ?.click();
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("detect_renames"));
    await new Promise((r) => setTimeout(r, 0));
    files = () => list.promise;
    const paths = [["src/ui/a.rs", "src/ui/b.rs"]];
    renames.done({ renames: 1, paths, cancelled: false, complete: true, not_applicable: false });
    await new Promise((r) => setTimeout(r, 0));
    comparison.done(NOTHING_SELECTED);
    await vi.waitFor(() => expect(opened()).toEqual(["src/ui/b.rs"]));
    list.done(listing([{ ...FILES[0], path: "src/ui/b.rs", status: "renamed" }]));
    await new Promise((r) => setTimeout(r, 20));
    expect(opened()).toEqual(["src/ui/b.rs"]);
    expect(shown("file-bar")).toBe(true);
  });

  it("opens the first file also when the window gets narrow while it loads", async () => {
    let answer: () => unknown = () => COMPARISON;
    const { resize } = await start({ comparison: () => answer(), files: FILES });
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    let done: (c: unknown) => void = () => {};
    answer = () =>
      new Promise((resolve) => {
        done = resolve;
      });
    event("diffy-changed");
    resize(true);
    done(NOTHING_SELECTED);
    await vi.waitFor(() => expect(opened()).toEqual(["README.md"]));
  });

  it("shows two restored files although the search for renames ends meanwhile", async () => {
    const { restore, finds } = await beforeRenames("added");
    restore();
    await vi.waitFor(() => expect(opened()).toHaveLength(2));
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    await new Promise((r) => setTimeout(r, 0));
    const backend = invoke.getMockImplementation();
    let restored: (r: object) => void = () => {};
    invoke.mockImplementation(async (command: string, input?: unknown) => {
      if (command !== "restore_session") return backend?.(command, input) as unknown;
      const files = await new Promise<object>((resolve) => {
        restored = resolve;
      });
      return { ...((await backend?.(command, input)) as object), ...files };
    });
    restore();
    finds("src/ui/a.rs");
    await new Promise((r) => setTimeout(r, 0));
    restored({ repository: false, revisions: false });
    await new Promise((r) => setTimeout(r, 20));
    expect(opened()).toHaveLength(2);
  });

  it("keeps a file that the person chose after the renames were found", async () => {
    const { open, restore, finds } = await beforeRenames("added");
    let show: (c: unknown) => void = () => {};
    open.answer = () =>
      new Promise((done) => {
        show = done;
      });
    restore();
    await vi.waitFor(() => expect(opened()).toHaveLength(2));
    finds("src/ui/a.rs");
    const row = () =>
      at("files")
        .children.flatMap((li) => li.children)
        .find((b) => b.dataset["path"] === "README.md");
    await vi.waitFor(() => expect(row()).toBeDefined());
    open.answer = () => Promise.resolve(COMPARISON);
    row()?.click();
    show(COMPARISON);
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    await new Promise((r) => setTimeout(r, 20));
    expect(opened().slice(2)).toEqual(["README.md"]);
  });

  it("gives the focus to the first file of a project that opens", async () => {
    let comparison: unknown = null;
    let files: object[] | null = null;
    let show: (c: unknown) => void = () => {};
    const { view } = await start({
      comparison: () => comparison,
      files: () => Promise.resolve(files && listing(files)),
      open: () =>
        new Promise((done) => {
          show = done;
        }),
      choose: async () => {
        // Rust tells the page about the new input before it answers.
        comparison = NOTHING_SELECTED;
        files = FILES;
        event("diffy-changed");
        await vi.waitFor(() => expect(opened()).toHaveLength(1));
        return { state: "opened" };
      },
    });
    await vi.waitFor(() => expect(shown("start")).toBe(true));
    at("open-project").click();
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    await new Promise((r) => setTimeout(r, 0));
    show(COMPARISON);
    await vi.waitFor(() => expect(view.focus).toHaveBeenCalled());
  });

  it("asks for a file when each one is reviewed", async () => {
    await start({ files: ALL_REVIEWED, comparison: NOTHING_SELECTED });
    await vi.waitFor(() => expect(at("notice-text").textContent).toBe("Select a file"));
    expect(shown("notice")).toBe(true);
    expect(shown("start")).toBe(false);
    // The versions can be chosen before a file is open.
    expect(["sides", "before-version"].filter(shown)).toEqual(["sides", "before-version"]);
    expect(needs.map((n) => n.hidden)).toEqual([true, false]);
  });

  it("does not name a file beside a list", async () => {
    await start({ files: ALL_REVIEWED, comparison: NOTHING_SELECTED });
    await vi.waitFor(() => expect(shown("notice")).toBe(true));
    expect(shown("file-bar")).toBe(false);
    expect(["side-before", "side-after"].map((id) => at(id).textContent)).toEqual(["", ""]);
  });

  it("offers no start screen while a comparison loads", async () => {
    await start({ comparison: () => new Promise(() => undefined) });
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("folder_files", expect.anything()));
    await new Promise((r) => setTimeout(r, 0));
    expect(shown("start")).toBe(false);
  });

  it("asks for no file while the file of a list loads", async () => {
    await start({ files: FILES, comparison: () => new Promise(() => undefined) });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    expect(at("notice-text").textContent).toBe("");
  });

  it("says why an input does not open, and tries again", async () => {
    let answer = (): Promise<unknown> => Promise.reject(new Error("too large"));
    await start({ comparison: () => answer() });
    await vi.waitFor(() => expect(shown("failed")).toBe(true));
    expect(at("failed-reason").textContent).toContain("too large");
    expect(["start", "notice", "sides"].filter(shown)).toEqual([]);
    // The input can be closed, and the menu offers a new one.
    expect(needs.map((n) => n.hidden)).toEqual([true, false]);
    // It fails once more: the focus stays on the button.
    at("try-again").click();
    await vi.waitFor(() => expect(at("try-again").focus).toHaveBeenCalled());
    // Rust keeps the bytes, so only a new read of the files can change the answer.
    invoke.mockImplementation(
      ((before) => (command: string, args?: unknown) => {
        if (command === "read_again") answer = () => Promise.resolve(COMPARISON);
        return before?.(command, args) as unknown;
      })(invoke.getMockImplementation()),
    );
    at("try-again").click();
    await vi.waitFor(() => expect(shown("failed")).toBe(false));
    expect(at("file-title").textContent).toBe("a.rs");
  });

  it("shows why the files cannot be read again", async () => {
    await start({ comparison: () => Promise.reject(new Error("too large")) });
    await vi.waitFor(() => expect(shown("failed")).toBe(true));
    invoke.mockImplementation((command: string) =>
      command === "read_again" ? Promise.reject(new Error("a.txt: gone")) : new Promise(() => {}),
    );
    at("try-again").click();
    await vi.waitFor(() => expect(at("failed-reason").textContent).toContain("a.txt: gone"));
    expect(shown("failed")).toBe(true);
  });

  it("drops the comparison of another tab also when the view changed meanwhile", async () => {
    let answer = (): Promise<unknown> => Promise.resolve(COMPARISON);
    await start({ comparison: () => answer() });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    let refuse: (reason: Error) => void = () => undefined;
    answer = () => new Promise((_, reject) => (refuse = reject));
    (listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as () => void)();
    switchView(true);
    refuse(new Error("too large"));
    await vi.waitFor(() => expect(shown("failed")).toBe(true));
    expect(shown("sides")).toBe(false);
  });

  it("does not leave the comparison of another tab when a new input fails", async () => {
    let answer = (): Promise<unknown> => Promise.resolve(COMPARISON);
    const { view } = await start({ comparison: () => answer() });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    const on = (event: string) =>
      (listen.mock.calls.find(([name]) => name === event)?.[1] as () => void)();
    // A live refresh reads the same input: the last good read stays.
    answer = () => Promise.reject(new Error("busy"));
    on("diffy-live-refreshed");
    await vi.waitFor(() => expect(at("status").textContent).toContain("busy"));
    expect(shown("sides")).toBe(true);
    on("diffy-changed");
    await vi.waitFor(() => expect(shown("failed")).toBe(true));
    expect(shown("sides")).toBe(false);
    expect(view.dispose).toHaveBeenCalled();
    expect(shown("file-bar")).toBe(false);
  });

  it("does not name the project of another tab before the new list is there", async () => {
    let files = (): Promise<unknown> =>
      Promise.resolve({ files: FILES, total: 3, hidden: 0, generated: 0, sides: SIDES });
    await start({ comparison: COMPARISON, files: () => files() });
    await vi.waitFor(() => expect(at("project-name").textContent).toBe("app"));
    files = () => new Promise(() => undefined);
    (listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as () => void)();
    await vi.waitFor(() => expect(at("project-name").textContent).toBe("Diffy"));
    expect(shown("before-version")).toBe(false);
  });

  it("drops the files of the input before when the new list fails", async () => {
    let answer: () => unknown = () => ({ files: FILES, total: 3, hidden: 1, generated: 0 });
    await start({ files: () => answer(), comparison: NOTHING_SELECTED });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    expect(shown("hidden-files")).toBe(true);
    answer = () => Promise.reject(new Error("no list"));
    (listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as () => void)();
    await vi.waitFor(() => expect(at("files").children).toHaveLength(0));
    expect(["start", "hidden-files"].filter(shown)).toEqual([]);
  });

  it("says that a repository has no changes", async () => {
    await start({ files: [] });
    await vi.waitFor(() => expect(at("notice-text").textContent).toBe("No changes"));
    expect(["sides", "before-version"].filter(shown)).toEqual(["sides", "before-version"]);
  });

  it("names the project and its branch", async () => {
    await start({ files: FILES });
    await vi.waitFor(() => expect(at("project-name").textContent).toBe("app"));
    expect([shown("project-branch"), at("branch-name").textContent]).toEqual([true, "main"]);
  });

  it("reads the two versions again after a swap, also with no open file", async () => {
    await start({ files: FILES });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    const reads = () => invoke.mock.calls.filter(([c]) => c === "repository_files").length;
    const before = reads();
    at("swap").click();
    await vi.waitFor(() => expect(reads()).toBe(before + 1));
  });
});

describe("the window around a comparison", () => {
  it("does not call the bytes of an image invalid", async () => {
    const image = { size: [1, 1], bytes: 43, url: null };
    const sides = COMPARISON.sides.map((s) => ({ ...s, first_error: 0 }));
    await start({
      comparison: { ...COMPARISON, sides, notice: "An image.", images: [image, image] },
    });
    expect(at("side-before").textContent).toBe("Last commit");
    expect(at("file-note").textContent).toBe("");
  });

  it("does not call the bytes of a binary file invalid", async () => {
    const sides = COMPARISON.sides.map((s) => ({ ...s, encoding: "Latin-1", first_error: 5 }));
    await start({ comparison: { ...COMPARISON, sides, notice: "This is a binary file." } });
    expect(at("side-after").textContent).toBe("Working copy");
    expect(at("file-note").textContent).toBe("");
  });

  it("names the file and the source of each side", async () => {
    await start({ comparison: COMPARISON });
    expect([at("project-name").textContent, shown("project-branch")]).toEqual(["Diffy", false]);
    expect(shown("file-bar")).toBe(true);
    expect(at("file-title").textContent).toBe("a.rs");
    expect(at("side-before").textContent).toBe("Last commit");
    expect(at("side-after").textContent).toBe("Working copy");
    expect(["sides", "app"].filter(shown)).toEqual(["sides", "app"]);
    expect(["start", "failed", "notice", "tabs"].filter(shown)).toEqual([]);
    // The headings show the sources, so the status line is for a screen reader only.
    expect(at("status").dataset["quiet"]).toBe("true");
  });

  it("counts the changes and steps through them", async () => {
    const { view } = await start({ comparison: COMPARISON });
    const say = editor.onChangePosition.mock.calls[0]?.[0] as (a: number | null, t: number) => void;
    say(1, 3);
    expect(at("change-count").textContent).toBe("2 of 3");
    at("next-change").click();
    at("previous-change").click();
    expect(view.stepChange.mock.calls).toEqual([[1], [-1]]);
    say(null, 0);
    expect(at("change-count").textContent).toBe("No changes");
    expect(["previous-change", "next-change"].filter(shown)).toEqual([]);
  });

  it("lists the changed files of a repository under a heading for each folder", async () => {
    await start({ files: FILES });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    const buttons = at("files").children.map((li) => li.firstElementChild);
    expect(buttons.map((b) => b?.attributes["aria-label"])).toEqual([
      "Added, README.md",
      "src/ui, 1 file",
      "Modified, a.rs src/ui, reviewed",
    ]);
    const words = (b?: FixtureElement | null) => b?.children.map((c) => c.textContent);
    expect(words(buttons[1])).toEqual(["", "src", "/ui", ""]);
    expect(buttons[1]?.children.at(-1)?.dataset["fact"]).toBe("1");
    expect(words(buttons[2])).toEqual(["", "a.rs", ""]);
    expect(buttons[2]?.children[0]?.dataset["mark"]).toBe("~");
  });

  it("shows the tabs only when there are more than one", async () => {
    await start({ comparison: COMPARISON, tabs: 2 });
    expect(shown("tabs")).toBe(true);
  });
});

describe("the files that a filter hides", () => {
  const asked = () => invoke.mock.calls.filter(([c]) => c === "repository_files").at(-1)?.[1];

  it("have a button with their number that shows them", async () => {
    let answer = listing(FILES, { total: 5, hidden: 2, generated: 1 });
    await start({ comparison: COMPARISON, files: () => answer });
    await vi.waitFor(() => expect(shown("hidden-files")).toBe(true));
    expect(at("hidden-files").textContent).toBe("2 hidden files");
    at("status-filter").value = "added";
    at("reviewed-filter").value = "no";
    answer = listing(FILES);
    at("hidden-files").click();
    await vi.waitFor(() => expect(shown("hidden-files")).toBe(false));
    expect(asked()).toEqual({
      input: expect.objectContaining({
        status: null,
        reviewed: null,
        show_generated: true,
      }) as unknown,
    });
  });

  it("show also when they are reviewed", async () => {
    const reviewed = { path: "b.rs", status: "modified", generated: false, reviewed: true };
    let answer = listing(FILES, { total: 3, hidden: 1 });
    await start({ comparison: COMPARISON, files: () => answer });
    await vi.waitFor(() => expect(shown("hidden-files")).toBe(true));
    answer = listing([...FILES, reviewed], { reviewed: ["b.rs"] });
    at("hidden-files").click();
    const buttons = () => at("files").children.flatMap((row) => row.children);
    await vi.waitFor(() => expect(buttons().some((b) => b.dataset["path"] === "b.rs")).toBe(true));
  });

  it("does not ask for generated files when there are none", async () => {
    await start({
      comparison: COMPARISON,
      files: () => listing(FILES, { total: 4, hidden: 1 }),
    });
    await vi.waitFor(() => expect(at("hidden-files").textContent).toBe("1 hidden file"));
    at("hidden-files").click();
    expect(at("generated").checked).not.toBe(true);
  });

  it("show as a count while a search hides them", async () => {
    await start({
      comparison: COMPARISON,
      files: () => listing(FILES, { total: 9, hidden: 6 }),
    });
    await vi.waitFor(() => expect(shown("hidden-files")).toBe(true));
    expect(at("counts").dataset["quiet"]).toBe("true");
    at("search").value = "a";
    at("search").dispatchEvent(new Event("input"));
    await vi.waitFor(() => expect(shown("hidden-files")).toBe(false));
    expect(at("counts").dataset["quiet"]).toBe("false");
  });
});

describe("the file list of a wide window", () => {
  const state = () => [
    at("explorer").dataset["collapsed"] === "true",
    at("files-toggle").getAttribute("aria-expanded"),
  ];

  it("closes and opens with its button, and stays closed for the next file", async () => {
    await start({ comparison: COMPARISON, files: FILES });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    expect(shown("files-toggle")).toBe(true);
    expect(state()).toEqual([false, "true"]);
    at("files-toggle").click();
    expect(state()).toEqual([true, "false"]);
    (listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as () => void)();
    await new Promise((r) => setTimeout(r, 20));
    expect(state()).toEqual([true, "false"]);
    at("files-toggle").click();
    expect(state()).toEqual([false, "true"]);
  });

  it("has the project above it, or before the name of the file when it is closed", async () => {
    const { resize } = await start({ comparison: COMPARISON, files: FILES });
    await vi.waitFor(() => expect(at("files").children).toHaveLength(3));
    const place = () => at("list-pane").dataset["list"];
    expect(place()).toBe("open");
    at("files-toggle").click();
    expect(place()).toBe("closed");
    at("files-toggle").click();
    expect(place()).toBe("open");
    // The list lies over the comparison of a narrow window.
    resize(true);
    at("files-toggle").click();
    expect(place()).toBe("closed");
  });

  it("keeps the versions in one column of a narrow window, also with no open file", async () => {
    const { resize } = await start({ comparison: NOTHING_SELECTED, files: ALL_REVIEWED });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    expect(at("sides").dataset["columns"]).toBe("two");
    resize(true);
    expect(at("sides").dataset["columns"]).toBe("one");
  });

  it("stays closed when the first file of a new input opens", async () => {
    let answer: unknown = COMPARISON;
    await start({ comparison: () => answer, files: FILES });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    at("files-toggle").click();
    const collapsed = vi.fn();
    at("files-toggle").setAttribute = collapsed;
    answer = NOTHING_SELECTED;
    event("diffy-changed");
    await vi.waitFor(() => expect(opened()).toHaveLength(1));
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    expect(at("explorer").dataset["collapsed"]).toBe("true");
    expect(collapsed).not.toHaveBeenCalledWith("aria-expanded", "true");
  });

  it("comes back when no file is open", async () => {
    let answer: unknown = COMPARISON;
    await start({ comparison: () => answer, files: ALL_REVIEWED });
    await vi.waitFor(() => expect(shown("sides")).toBe(true));
    at("files-toggle").click();
    expect(state()).toEqual([true, "false"]);
    answer = NOTHING_SELECTED;
    (listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as () => void)();
    await vi.waitFor(() => expect(state()).toEqual([false, "true"]));
  });

  it("has its own state beside the list of a narrow window", async () => {
    const { resize } = await start({ comparison: COMPARISON, files: FILES });
    at("files-toggle").click();
    resize(true);
    expect(state()[1]).toBe("false");
    at("files-toggle").click();
    expect(at("explorer").dataset["open"]).toBe("true");
    expect(state()[1]).toBe("true");
    // The focus is in the list, which goes away.
    at("explorer").contains = () => true;
    resize(false);
    expect(state()).toEqual([true, "false"]);
    expect(at("files-toggle").focus).toHaveBeenCalledOnce();
  });
});

describe("a narrow window", () => {
  it("shows one column until the person chooses the other view", async () => {
    const { resize } = await start({ comparison: COMPARISON, narrow: true });
    expect(editor.showUnified).toHaveBeenCalled();
    expect(shown("unified")).toBe(true);
    // Settings say what shows.
    expect(oneColumnShown()).toBe(true);

    resize(false);
    expect(shown("unified")).toBe(false);
    resize(true);
    expect(shown("unified")).toBe(true);

    switchView(false);
    expect(shown("unified")).toBe(false);
    resize(false);
    resize(true);
    expect(shown("unified")).toBe(false);
  });

  it("goes back to one column with a reset of the settings", async () => {
    await start({ comparison: COMPARISON, narrow: true });
    switchView(false);
    expect(shown("unified")).toBe(false);
    const now = vi.spyOn(performance, "now");
    for (const time of [1000, 2000]) {
      now.mockReturnValue(time);
      at("settings-reset").click();
    }
    await vi.waitFor(() => expect(shown("unified")).toBe(true));
    now.mockRestore();
  });

  it("opens the list over the comparison, and closes it when a file opens", async () => {
    await start({ files: FILES, narrow: true });
    await vi.waitFor(() => expect(shown("file-bar")).toBe(true));
    at("files-toggle").click();
    expect(at("explorer").dataset["open"]).toBe("true");
    at("files").children[2]?.firstElementChild?.click();
    await vi.waitFor(() => expect(at("explorer").dataset["open"]).toBe("false"));
    at("files-toggle").click();
    expect(at("explorer").dataset["open"]).toBe("true");
  });

  it("keeps the place and the cursor when the view changes with the width", async () => {
    const { view, resize } = await start({ comparison: COMPARISON });
    resize(true);
    expect(editor.showUnified).toHaveBeenCalled();
    await vi.waitFor(() => expect(view.scrollToLine).toHaveBeenCalledWith(7));
    expect(view.setCursor).toHaveBeenLastCalledWith({ side: "right", line: 9 });
  });

  it("draws the view that the menu names after the view was chosen", async () => {
    const { resize } = await start({ comparison: COMPARISON });
    switchView(true);
    switchView(false);
    editor.showUnified.mockClear();
    resize(true);
    expect(editor.showUnified).not.toHaveBeenCalled();
    expect(oneColumnShown()).toBe(false);
  });

  it("closes the list when the focus goes to the comparison", async () => {
    await start({ comparison: COMPARISON, files: FILES, narrow: true });
    at("files-toggle").click();
    expect(at("explorer").dataset["open"]).toBe("true");
    const editorPart = Object.assign(new FixtureElement(), { closest: () => null });
    at("explorer").dispatchEvent(
      Object.assign(new Event("focusout"), { relatedTarget: editorPart }),
    );
    expect(at("explorer").dataset["open"]).toBe("false");
  });

  it("closes the list with its button, which takes the focus first", async () => {
    await start({ comparison: COMPARISON, files: FILES, narrow: true });
    at("files-toggle").click();
    const button = Object.assign(at("files-toggle"), { closest: () => null });
    at("explorer").dispatchEvent(Object.assign(new Event("focusout"), { relatedTarget: button }));
    button.click();
    expect(at("explorer").dataset["open"]).toBe("false");
  });
});
