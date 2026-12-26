import { afterEach, describe, expect, it, vi } from "vitest";

// The page with a comparison of two folders (FD-01, #539). The page runs with a
// fake document and a fake backend, as in paste.test.ts.

const { invoke, listen } = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./editor", () => ({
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
  options: FixtureElement[] = [];
  style: Record<string, string> = {};
  scrollTop = 0;
  clientHeight = 0;
  constructor(text = "", value = "") {
    super();
    this.textContent = text;
    this.value = value;
  }
  get firstElementChild(): FixtureElement | null {
    return this.children[0] ?? null;
  }
  getBoundingClientRect() {
    return { top: 0, height: 0 };
  }
  click() {
    if (!this.disabled) this.dispatchEvent(new Event("click"));
  }
  focus() {}
  close() {
    this.open = false;
  }
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  append(...items: FixtureElement[]) {
    this.children.push(...items);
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
  "files",
  "counts",
  "status",
  "left",
  "right",
  "swap",
  "whitespace-mode",
  "status-filter",
  "revisions",
  "reviewed-filter",
  "reviewed-filter-label",
  "open-folders",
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
  state: { kind: "done", done: 5, total: 5, message: null },
  problems: 0,
  first_problem: null,
  gitignore: false,
  whitespace: "trailing",
  ignore_cr: false,
  ignore_blank_lines: false,
};

let folder: unknown = DONE;
let repository: unknown = null;

async function start(more: readonly string[] = []) {
  vi.resetModules();
  elements.clear();
  listeners.clear();
  for (const id of [...ids, ...more]) elements.set(id, new FixtureElement());
  element("explorer").hidden = true;
  element("folder-tools").hidden = true;
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    localStorage: { getItem: () => null },
    matchMedia: () => ({ matches: false, addEventListener: vi.fn() }),
  });
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: vi.fn(),
    getElementById: (id: string) => elements.get(id) ?? null,
    querySelectorAll: () => [],
    createElement: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn(), setAttribute: vi.fn() },
  });
  listen.mockImplementation(async (event: string, handler: () => void) => {
    listeners.set(event, handler);
    return () => undefined;
  });
  invoke.mockImplementation(async (command: string) => {
    switch (command) {
      case "repository_files":
        return repository;
      case "folder_files":
        return folder;
      case "compare_text":
        return {
          base: "a",
          head: "b",
          hunks: [],
          sides: [],
          whitespace: "exact",
          ignore_cr: false,
          ignore_blank_lines: false,
        };
      case "list_tabs":
        return { tabs: [{ id: 1, title: "old ↔ new", active: true }] };
      default:
        return null;
    }
  });
  await import("./main");
}

afterEach(() => {
  folder = DONE;
  repository = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

const rows = () => element("files").children.map((li) => li.text);

describe("a comparison of two folders", () => {
  it("lists both trees with a status, and the counts of each folder", async () => {
    await start();
    await vi.waitFor(() => expect(element("files").children.length).toBeGreaterThan(0));
    expect(element("explorer").hidden).toBe(false);
    const text = rows().join("\n");
    expect(text).toContain("src/ (3 files: 1 added, 1 modified, 1 equal, bytes differ)");
    expect(text).toContain("void/ (0 files, deleted)");
    expect(text).toContain("Identical, README.md");
    expect(text).toContain("Equal, bytes differ, c.rs");
    expect(element("counts").textContent).toBe("4 shown, 1 hidden, 5 files, 1 generated");
  });

  it("shows its own controls and not those of a Git review", async () => {
    await start();
    await vi.waitFor(() => expect(element("folder-tools").hidden).toBe(false));
    expect(element("revisions").hidden).toBe(true);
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
    const row = element("files")
      .children.flatMap((li) => li.children)
      .find((b) => b.dataset["path"] === "src/c.rs");
    // Only the rows near the view are drawn, so Tab passes through each file.
    // It opens nothing yet.
    expect(row).toMatchObject({ type: "button", disabled: false });
    expect(row?.attributes).toMatchObject({
      "aria-disabled": "true",
      "aria-description": "The bytes differ.",
    });
  });

  it("gives a file no note that comes from JavaScript", async () => {
    folder = {
      ...DONE,
      files: [{ path: "constructor", status: "added", generated: false, reviewed: false }],
    };
    await start();
    await vi.waitFor(() => expect(rows()).toContain("A  Added, constructor"));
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
      (answer as (c: string) => unknown)(command === "open_text" ? "compare_text" : command),
    );
    elements.get("paste-form")?.dispatchEvent(new Event("submit", { cancelable: true }));
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(true));
    expect(element("folder-tools").hidden).toBe(true);
    // The options are those of the pasted comparison.
    expect(element("whitespace-mode").value).toBe("exact");
  });

  it("opens two folders from the bar", async () => {
    await start();
    element("open-folders").click();
    expect(invoke).toHaveBeenCalledWith("open_folders");
  });

  it("hides the list when the active tab has none", async () => {
    await start();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(false));
    folder = null;
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(true));
    // A repository brings its own controls back.
    repository = { files: [], total: 0, hidden: 0, generated: 0 };
    listeners.get("diffy-changed")?.();
    await vi.waitFor(() => expect(element("explorer").hidden).toBe(false));
    expect(element("folder-tools").hidden).toBe(true);
    expect(element("revisions").hidden).toBe(false);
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
