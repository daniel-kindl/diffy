import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ReviewMarks } from "./editor";

// The review of a repository in the page: its bar, the cards at the lines and the form
// (#652). The page runs with a fake document and a fake backend, as in emptyPage.test.ts.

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
// What the picker of a version gives to the page.
const picker = { choose: (_: object) => {}, close: vi.fn(), show: vi.fn(), refuse: vi.fn() };
vi.mock("./versionPicker", () => ({
  setUpVersionPicker: (_: unknown, { choose }: typeof picker) => {
    picker.choose = choose;
    return picker;
  },
}));

class FixtureElement extends EventTarget {
  value = "";
  checked = false;
  open = false;
  hidden = false;
  disabled = false;
  textContent = "";
  title = "";
  className = "";
  scrollTop = 0;
  clientHeight = 0;
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  style = Object.assign({} as Record<string, string>, { setProperty: vi.fn() });
  children: FixtureElement[] = [];
  classList = { add: vi.fn(), toggle: vi.fn() };
  focus = vi.fn(() => {
    active = this;
  });
  scrollIntoView = vi.fn();
  select = vi.fn();
  insertBefore = vi.fn();
  contains(other: unknown): boolean {
    return other === this;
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
  getAttribute(name: string) {
    return this.attributes[name] ?? null;
  }
  querySelector(): FixtureElement | null {
    return null;
  }
  querySelectorAll(): FixtureElement[] {
    return [];
  }
  append(...items: FixtureElement[]) {
    this.children.push(...items);
  }
  replaceChildren(...children: FixtureElement[]) {
    this.children = children;
  }
}

const IDS =
  `status left right app unified sides side-before side-after file-bar changes file-title change-count
  previous-change next-change start notice notice-text explorer files files-toggle tabs tablist
  tab-new tab-close before-version failed failed-reason try-again view-mode counts more-open review
  review-cards review-status retry-findings live-toggle live-text live-icon finding-form finding-lines finding-new explorer-tabs files-tab
  findings-tab files-view findings-view findings-count findings-empty findings-resolved
  resolved-count resolved findings-outdated f-notes f-severity f-category f-add f-cancel f-delete
  mark-reviewed mark-reviewed-text mark-reviewed-icon findings manual-copy manual-copy-text
  copy-findings file-folder progress progress-text search comparison-close reviewed-filter status-filter generated explorer-edge sessions selected`.split(
    /\s+/,
  );
let elements: Map<string, FixtureElement>;
let active: FixtureElement | undefined;
/** The answer to each question about the window, such as whether it is narrow. */
let query: EventTarget & { matches: boolean };
const at = (id: string): FixtureElement => {
  const found = elements.get(id);
  if (!found) throw Error(`missing test element ${id}`);
  return found;
};

const FILES = ["src/a.rs", "src/b.rs"].map((path) => ({
  path,
  status: "modified",
  generated: false,
  reviewed: false,
}));
const finding = (id: number, path: string, line: number, resolved = false) => ({
  id,
  path,
  start_line: line,
  end_line: line + 1,
  severity: "major",
  category: "correctness",
  notes: `note ${String(id)}`,
  resolved,
});
const side = (label: string) => ({
  label,
  encoding: "UTF-8",
  encoding_override: "",
  first_error: null,
});
const comparisonOf = (path: string, head = "1\n2\n3\n4\n5\n6\n7\n8\n9\n") => ({
  base: "a",
  head,
  swapped: false,
  hunks: [],
  sides: [side(`HEAD:${path}`), side(path)],
});

let findings: ReturnType<typeof finding>[];
let marks: ReviewMarks | undefined;
let reviewed: Set<string>;
let counts: { path: string; added: number; removed: number }[];
let live: () => void;
let open: ReturnType<typeof comparisonOf> & { path?: string };
const view = {
  dispose: vi.fn(),
  focus: vi.fn(),
  stepChange: vi.fn(),
  setIntraline: vi.fn(),
  setReview: vi.fn((review: ReviewMarks | undefined) => {
    marks = review;
  }),
  selectedLines: vi.fn(() => ({ start: 4, end: 6 })),
  scrollTop: () => 0,
  state: () => ({ expanded: [], cursor: { side: "right", line: 9 } }),
  topLine: () => 7,
  scrollToLine: vi.fn(),
  goToLine: vi.fn(() => "ok"),
  setCursor: vi.fn(),
};

const lines = () => marks?.cards.map((c) => c.line);
const isForm = (node: unknown) => node === at("finding-form");
const called = (command: string) => invoke.mock.calls.filter(([name]) => name === command);
/** Press a key: the page listens on the document. */
const press = (key: string, more = {}) => {
  const event = {
    key,
    ctrlKey: false,
    metaKey: false,
    altKey: true,
    shiftKey: false,
    repeat: false,
    preventDefault: vi.fn(),
    stopPropagation: vi.fn(),
    ...more,
  };
  for (const [type, run] of vi.mocked(document.addEventListener).mock.calls)
    if (type === "keydown") (run as unknown as (e: typeof event) => void)(event);
};
const texts = (node: FixtureElement): string =>
  [node.textContent, ...node.children.filter((c) => typeof c === "object").map(texts)].join(" ");
const everyNode = (node: FixtureElement): FixtureElement[] => [
  node,
  ...node.children.filter((c) => typeof c === "object").flatMap(everyNode),
];
const submit = () => at("finding-form").dispatchEvent(new Event("submit", { cancelable: true }));

/** Rust has another input. */
const changeInput = () => {
  for (const [event, run] of listen.mock.calls) if (event === "diffy-changed") run();
};

async function openFile(index: number) {
  const path = FILES[index]?.path ?? "";
  const rows = (node: FixtureElement): FixtureElement[] => [node, ...node.children.flatMap(rows)];
  const row = rows(at("files")).find((node) => node.dataset["path"] === path);
  if (!row) throw Error(`no row for ${path}`);
  row.click();
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("open_repository_file", expect.objectContaining({ path })),
  );
  await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
}

/** Restore two commits with an open file. The search for renames ends with the answer. */
async function searchRenames(from: string) {
  let found: (o: object) => void = () => {};
  const backend = invoke.getMockImplementation();
  invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
    if (command === "detect_renames")
      return new Promise((done) => {
        found = done;
      });
    if (command !== "restore_session") return backend?.(command, input) as unknown;
    open = comparisonOf(from);
    return {
      ...{ restored: true, left: "unchanged", right: "unchanged" },
      ...{ left_path: "/x/repo", right_path: "/x/repo", view: "side", intraline: "word" },
      ...{ collapse: true, context_lines: 3, show_generated: false, generated_globs: [] },
      ...{ scroll_line: 0, repository: true, folders: false, search: "", status: null },
      ...{ revisions: true, selected_file: from, note: null },
    };
  });
  const openButton = () => everyNode(at("sessions")).find((n) => n.textContent === "Open");
  await vi.waitFor(() => expect(openButton()?.disabled).toBe(false));
  openButton()?.click();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("detect_renames"));
  await vi.waitFor(() => expect(at("finding-new").disabled).toBe(false));
  await new Promise((r) => setTimeout(r, 0));
  return (...paths: [string, string][]) =>
    found({ renames: 1, paths, cancelled: false, complete: true, not_applicable: false });
}

beforeEach(async () => {
  vi.resetModules();
  findings = [
    finding(1, "src/a.rs", 2),
    finding(2, "src/b.rs", 8),
    finding(3, "src/a.rs", 9, true),
  ];
  marks = undefined;
  reviewed = new Set();
  counts = [{ path: "src/a.rs", added: 12, removed: 3 }];
  active = undefined;
  elements = new Map(IDS.map((id) => [id, new FixtureElement()]));
  for (const id of ["start", "failed", "notice", "explorer", "sides", "review", "findings-view"])
    at(id).hidden = true;
  query = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: vi.fn(),
    localStorage: { getItem: () => null },
    matchMedia: () => query,
  });
  vi.stubGlobal("requestAnimationFrame", (draw: () => void) => queueMicrotask(draw));
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: vi.fn(),
    querySelector: () => null,
    getElementById: (id: string) => elements.get(id) ?? null,
    querySelectorAll: () => [],
    createElement: () => new FixtureElement(),
    createElementNS: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn(), setAttribute: vi.fn() },
    get activeElement() {
      return active ?? null;
    },
  });
  listen.mockImplementation(async (event: string, run: () => void) => {
    if (event === "diffy-live-refreshed") live = run;
    return () => undefined;
  });
  editor.showComparison.mockReturnValue(view);
  editor.showUnified.mockReturnValue(view);
  open = comparisonOf("src/a.rs");
  invoke.mockImplementation(async (command: string, input?: { path?: string; id?: number }) => {
    if (command === "open_repository_file") open = comparisonOf(input?.path ?? "");
    if (command === "current_comparison" || command === "open_repository_file") return open;
    if (command === "repository_files")
      return {
        files: FILES.map((f) => ({ ...f, reviewed: reviewed.has(f.path) })),
        total: FILES.length,
        hidden: 0,
        generated: 0,
        reviewed: [...reviewed],
      };
    if (command === "mark_file_reviewed") reviewed.add(input?.path ?? "");
    if (command === "unmark_file_reviewed") reviewed.delete(input?.path ?? "");
    if (command === "list_tabs" || command === "close_tab")
      return { tabs: [{ id: 0, title: "t", active: true }] };
    if (command === "list_sessions") return [{ id: 7, name: "s" }];
    if (command === "review_findings") return { review_key: 1, findings };
    if (command === "line_counts") return counts;
    if (command === "live_status") return { status: "live", paused: false, waiting: false };
    if (command === "set_live_paused") return { status: "paused", paused: true, waiting: false };
    if (command === "resolve_finding")
      findings = findings.map((f) => (f.id === input?.id ? { ...f, resolved: true } : f));
    if (command === "delete_review_finding") findings = findings.filter((f) => f.id !== input?.id);
    return null;
  });
  await import("./main");
  await vi.waitFor(() => expect(at("status").dataset["quiet"]).toBeDefined());
  await vi.waitFor(() => expect(at("explorer-tabs").hidden).toBe(false));
  await openFile(0);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("the review of a repository", () => {
  it("shows the unresolved findings of the open file at their lines", async () => {
    await vi.waitFor(() => expect(lines()).toEqual([3]));
    expect(at("review").hidden).toBe(true);
    await openFile(1);
    await vi.waitFor(() => expect(lines()).toEqual([9]));
  });

  it("adds a finding at the selected lines, with no typed number", async () => {
    at("finding-new").click();
    expect(at("finding-lines").textContent).toBe("Lines 4–6");
    expect(at("finding-form").hidden).toBe(false);
    expect(marks?.cards.find((c) => isForm(c.node))?.line).toBe(6);
    at("f-notes").value = "wrong";
    at("f-severity").value = "minor";
    at("f-category").value = "style";
    submit();
    expect(invoke).toHaveBeenCalledWith("add_review_finding", {
      input: {
        path: "src/a.rs",
        start_line: 4,
        end_line: 6,
        severity: "minor",
        category: "style",
        notes: "wrong",
      },
    });
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
    expect(at("f-notes").value).toBe("");
    expect(at("review-status").textContent).toBe("Finding added.");
  });

  it("adds a finding at the line of the plus button", () => {
    marks?.addAt({ start: 12, end: 12 });
    expect(at("finding-lines").textContent).toBe("Line 12");
    expect(active).toBe(at("f-notes"));
  });

  it("keeps the text of the form when the file changes on the disk", async () => {
    at("finding-new").click();
    at("f-notes").value = "half a thought";
    const before = editor.showComparison.mock.calls.length;
    live();
    await vi.waitFor(() => expect(editor.showComparison.mock.calls.length).toBeGreaterThan(before));
    await vi.waitFor(() => expect(marks?.cards.some((c) => isForm(c.node))).toBe(true));
    expect(at("f-notes").value).toBe("half a thought");
  });

  it("moves the form with its lines when the file changes on the disk", async () => {
    at("finding-new").click();
    open = comparisonOf("src/a.rs", `new\n${open.head}`);
    live();
    await vi.waitFor(() => expect(at("finding-lines").textContent).toBe("Lines 5–7"));
    expect(marks?.cards.find((c) => isForm(c.node))?.line).toBe(7);
  });

  it("does not save a finding at lines that are gone", async () => {
    at("finding-new").click();
    at("f-notes").value = "half a thought";
    open = comparisonOf("src/a.rs", "all\nnew\n");
    live();
    await vi.waitFor(() => expect(at("finding-lines").textContent).toBe("Lines changed"));
    expect(at("f-add").disabled).toBe(true);
    submit();
    expect(called("add_review_finding")).toEqual([]);
    view.selectedLines.mockReturnValueOnce({ start: 2, end: 2 });
    at("finding-new").click();
    expect(at("finding-lines").textContent).toBe("Line 2");
    expect(at("f-add").disabled).toBe(false);
    expect(at("f-notes").value).toBe("half a thought");
  });

  it("is about the new version also after a swap", async () => {
    open = { ...open, swapped: true };
    live();
    await vi.waitFor(() => expect(marks?.side).toBe("base"));
    at("finding-new").click();
    expect(view.selectedLines).toHaveBeenLastCalledWith("base");
  });

  it("adds one finding for a double click", async () => {
    at("finding-new").click();
    submit();
    submit();
    expect(called("add_review_finding")).toHaveLength(1);
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding added."));
  });

  it("shows the form only with its own file", async () => {
    at("finding-new").click();
    at("f-notes").value = "half a thought";
    await openFile(1);
    expect(at("finding-form").hidden).toBe(true);
    submit();
    expect(called("add_review_finding")).toEqual([]);
    await openFile(0);
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(at("f-notes").value).toBe("half a thought");
  });

  it("clears the message about a file when another file opens", async () => {
    press("r");
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Marked as reviewed."));
    await openFile(1);
    expect(at("review-status").textContent).toBe("");
  });

  it("keeps the message about a file when the file changes on the disk", async () => {
    press("r");
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Marked as reviewed."));
    const before = editor.showComparison.mock.calls.length;
    open = comparisonOf("src/a.rs", `new\n${open.head}`);
    live();
    await vi.waitFor(() => expect(editor.showComparison.mock.calls.length).toBeGreaterThan(before));
    expect(at("review-status").textContent).toBe("Marked as reviewed.");
  });

  it("does not say on another file that the file before is reviewed", async () => {
    let marked = (): void => undefined;
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "mark_file_reviewed")
        return new Promise<void>((resolve) => {
          marked = resolve;
        });
      return backend?.(command, input) as unknown;
    });
    press("r");
    await openFile(1);
    const lists = called("repository_files").length;
    marked();
    await vi.waitFor(() => expect(called("repository_files").length).toBeGreaterThan(lists));
    expect(at("review-status").textContent).toBe("");
  });

  const label = () => at("mark-reviewed-text").textContent;
  const opened = () => called("open_repository_file").at(-1)?.[1] as { path: string };
  const settled = () => vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));

  it("marks the open file and goes on to the next one, until the last", async () => {
    expect(label()).toBe("Mark reviewed");
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(opened().path).toBe("src/b.rs"));
    expect(reviewed).toEqual(new Set(["src/a.rs"]));
    await settled();
    expect(label()).toBe("Mark reviewed");
    at("mark-reviewed").focus();
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(true));
    expect(reviewed.size).toBe(2);
    expect(opened().path).toBe("src/b.rs");
    await vi.waitFor(() => expect(view.focus).toHaveBeenCalled());
  });

  it("keeps the focus when the key marks the last file", async () => {
    reviewed.add("src/b.rs");
    live();
    await vi.waitFor(() => expect(at("mark-reviewed").title).toBe("Mark reviewed"));
    at("mark-reviewed").focus();
    view.focus.mockClear();
    press("r");
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(true));
    expect(view.focus).toHaveBeenCalledOnce();
  });

  it("names only a shortcut that does the same as the button", async () => {
    expect(at("mark-reviewed").title).toBe("Mark reviewed and open the next file");
    press("r");
    await vi.waitFor(() => expect(at("mark-reviewed").title).toBe("Next file (Alt+N)"));
  });

  it("stays at the file when the mark fails", async () => {
    const answer = defer("mark_file_reviewed");
    at("mark-reviewed").click();
    answer.reject(new Error("locked"));
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Error: locked"));
    expect(at("review-status").dataset["quiet"]).toBe("false");
    expect(opened().path).toBe("src/a.rs");
  });

  it("goes on from a file that is reviewed already, and keeps its mark", async () => {
    press("r");
    await vi.waitFor(() => expect(label()).toBe("Next file"));
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(opened().path).toBe("src/b.rs"));
    expect(called("unmark_file_reviewed")).toEqual([]);
  });

  it("marks one file for a double click", async () => {
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(opened().path).toBe("src/b.rs"));
    await settled();
    at("mark-reviewed").dispatchEvent(Object.assign(new Event("click"), { detail: 2 }));
    expect(called("mark_file_reviewed")).toHaveLength(1);
  });

  it("opens the next file also while no file is open", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "open_repository_file" && input?.path === "src/b.rs") throw Error("gone");
      return backend?.(command, input) as unknown;
    });
    press("n");
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(true));
    await settled();
    expect(label()).toBe("Next file");
    press("n");
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenLastCalledWith("open_repository_file", { path: "src/a.rs" }),
    );
  });

  it("does not go back to a file that is reviewed before the list says so", async () => {
    defer("repository_files");
    press("r");
    await vi.waitFor(() => expect(label()).toBe("Next file"));
    await openFile(1);
    expect(at("mark-reviewed").title).toBe("Mark reviewed");
  });

  describe("a close of the comparison with a finding that is not saved", () => {
    let now: number;
    beforeEach(() => {
      now = 1000;
      vi.spyOn(performance, "now").mockImplementation(() => now);
    });
    afterEach(() => vi.restoreAllMocks());
    const close = () => at("comparison-close").click();
    const write = (text: string) => {
      press("a");
      at("f-notes").value = text;
      at("f-notes").dispatchEvent(new Event("input"));
    };

    it("takes a second press, from the keys and from the menu", async () => {
      write("Not clear.");
      press("w", { altKey: false, ctrlKey: true });
      expect(at("review-status").textContent).toBe(
        "The finding is not saved. Close again to drop it.",
      );
      // A double click is one press.
      now += 100;
      close();
      expect(called("close_tab")).toEqual([]);
      now += 1000;
      close();
      await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
      expect(at("f-notes").value).toBe("");
    });

    it("shows a finding on another file first", async () => {
      write("Not clear.");
      await openFile(1);
      expect(at("finding-form").hidden).toBe(true);
      close();
      expect(called("close_tab")).toEqual([]);
      await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
      expect(invoke).toHaveBeenCalledWith("open_repository_file", { path: "src/a.rs" });
      expect(at("f-notes").value).toBe("Not clear.");
      expect(at("review-status").textContent).toBe(
        "The finding is not saved. Close again to drop it.",
      );
    });

    it("asks again after more text", () => {
      write("Not clear.");
      close();
      now += 1000;
      at("f-notes").dispatchEvent(new Event("input"));
      expect(at("review-status").textContent).toBe("");
      close();
      expect(called("close_tab")).toEqual([]);
    });

    it("asks again when the question is not shown any more", async () => {
      write("Not clear.");
      close();
      await openFile(1);
      expect(at("review-status").textContent).toBe("");
      now += 1000;
      close();
      expect(called("close_tab")).toEqual([]);
      expect(at("f-notes").value).toBe("Not clear.");
    });

    it("does not close while the finding is saved", async () => {
      write("Not clear.");
      let saved = (): void => undefined;
      const backend = invoke.getMockImplementation();
      invoke.mockImplementation(async (command: string, input?: unknown) => {
        if (command === "add_review_finding") await new Promise<void>((r) => (saved = r));
        return backend?.(command, input) as unknown;
      });
      at("finding-form").dispatchEvent(new Event("submit", { cancelable: true }));
      close();
      expect(called("close_tab")).toEqual([]);
      expect(at("review-status").textContent).toBe("");
      saved();
      await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding added."));
      await vi.waitFor(() => {
        close();
        expect(called("close_tab")).toHaveLength(1);
      });
    });

    it("keeps the text when the close fails", async () => {
      write("Not clear.");
      const backend = invoke.getMockImplementation();
      invoke.mockImplementation(async (command: string, input?: unknown) => {
        if (command === "close_tab") throw new Error("no");
        return backend?.(command, input) as unknown;
      });
      close();
      now += 1000;
      close();
      await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
      await vi.waitFor(() => expect(at("status").textContent).toContain("no"));
      expect(at("f-notes").value).toBe("Not clear.");
    });

    it("drops the text that Escape left", async () => {
      write("Not clear.");
      at("finding-form").dispatchEvent(
        Object.assign(new Event("keydown", { cancelable: true }), { key: "Escape" }),
      );
      expect(at("f-notes").value).toBe("Not clear.");
      close();
      await vi.waitFor(() => expect(at("f-notes").value).toBe(""));
    });

    it("takes the question away with the form", () => {
      write("Not clear.");
      close();
      at("f-cancel").click();
      expect(at("review-status").textContent).toBe("");
    });

    it("scrolls to the finding", async () => {
      write("Not clear.");
      view.goToLine.mockClear();
      close();
      expect(view.goToLine).toHaveBeenCalledTimes(1);
      await openFile(1);
      view.goToLine.mockClear();
      close();
      await vi.waitFor(() => expect(view.goToLine).toHaveBeenCalledTimes(1));
    });

    it("does not drop the finding while its file opens", async () => {
      write("Not clear.");
      await openFile(1);
      let opened = (): void => undefined;
      const backend = invoke.getMockImplementation();
      invoke.mockImplementation(async (command: string, input?: unknown) => {
        if (command === "open_repository_file") await new Promise<void>((r) => (opened = r));
        return backend?.(command, input) as unknown;
      });
      close();
      now += 1000;
      close();
      expect(called("close_tab")).toEqual([]);
      expect(at("f-notes").value).toBe("Not clear.");
      opened();
      await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
      close();
      await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
    });

    it.each([undefined, " "])("does not ask when the notes are %j", async (text) => {
      if (text !== undefined) write(text);
      close();
      await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
    });
  });

  describe("a close of the window with a finding that is not saved", () => {
    let now: number;
    beforeEach(() => {
      now = 1000;
      vi.spyOn(performance, "now").mockImplementation(() => now);
    });
    afterEach(() => vi.restoreAllMocks());
    /** Rust asks after a close of the window, and gets this answer. */
    const close = () => {
      now += 1000;
      for (const [event, run] of listen.mock.calls) if (event === "diffy-close-asked") run();
      return called("answer_close").at(-1)?.[1] as unknown;
    };
    const holds = () => called("hold_close").map(([, input]) => input as unknown);
    const write = (text: string) => {
      at("f-notes").value = text;
      at("f-notes").dispatchEvent(new Event("input"));
    };

    it("tells Rust when there is such a finding, and when not", () => {
      press("a");
      expect(holds()).toEqual([]);
      write("N");
      write("Not clear.");
      expect(holds()).toEqual([{ unsaved: true }]);
      write(" ");
      expect(holds().slice(1)).toEqual([{ unsaved: false }]);
      write("Not clear.");
      at("f-cancel").click();
      expect(holds().slice(2)).toEqual([{ unsaved: true }, { unsaved: false }]);
    });

    it("lets the window go with the comparison of the finding", () => {
      press("a");
      write("Not clear.");
      changeInput();
      expect(holds()).toEqual([{ unsaved: true }, { unsaved: false }]);
    });

    it("takes a second close", () => {
      press("a");
      write("Not clear.");
      expect(close()).toEqual({ close: false });
      expect(at("review-status").textContent).toBe(
        "The finding is not saved. Close again to drop it.",
      );
      expect(close()).toEqual({ close: true });
    });

    it("closes the page that covers the question", () => {
      const settings = { close: vi.fn() };
      document.querySelectorAll = vi.fn((selector: string) =>
        selector === "dialog[open]" ? [settings] : [],
      ) as never;
      press("a");
      write("Not clear.");
      close();
      expect(settings.close).toHaveBeenCalledOnce();
    });

    it("closes also when Rust does not answer an open of a file", async () => {
      press("a");
      write("Not clear.");
      const backend = invoke.getMockImplementation();
      invoke.mockImplementation(async (command: string, input?: unknown) => {
        if (command === "open_repository_file") await new Promise(() => undefined);
        return backend?.(command, input) as unknown;
      });
      press("n");
      await vi.waitFor(() => expect(called("open_repository_file").length).toBeGreaterThan(1));
      expect(close()).toEqual({ close: false });
      expect(close()).toEqual({ close: true });
    });
  });

  it("does the steps of a review with the keyboard", async () => {
    press("r");
    await vi.waitFor(() => expect(reviewed).toEqual(new Set(["src/a.rs"])));
    press("r", { repeat: true });
    press("r", { ctrlKey: true });
    expect(called("unmark_file_reviewed")).toEqual([]);
    press("a");
    expect(at("finding-form").hidden).toBe(false);
    await vi.waitFor(() => expect(label()).toBe("Next file"));
    press("r");
    await vi.waitFor(() => expect(reviewed.size).toBe(0));
    expect(at("review-status").textContent).toBe("Marked as not reviewed.");
    press("n");
    await vi.waitFor(() => expect(opened().path).toBe("src/b.rs"));
  });

  it("goes from the list of findings to the lines", async () => {
    const row = (id: number) =>
      everyNode(at("findings")).find((n) => n.dataset["row"] === `${String(id)} open`);
    expect(at("findings").children.map((g) => g.attributes["aria-label"])).toEqual([
      "src/a.rs",
      "src/b.rs",
    ]);
    row(1)?.click();
    expect(view.goToLine).toHaveBeenLastCalledWith("right", 2);
    expect(called("open_repository_file")).toHaveLength(1);
    row(2)?.click();
    await vi.waitFor(() => expect(view.goToLine).toHaveBeenLastCalledWith("right", 8));
    expect(open.sides[1]?.label).toBe("src/b.rs");
  });

  it("counts the open findings, and keeps the resolved ones apart", async () => {
    expect(at("findings-count").textContent).toBe("2");
    expect(at("resolved-count").textContent).toBe("1 resolved");
    expect(at("copy-findings").hidden).toBe(false);
    const toggle = (id: number) =>
      everyNode(at("findings")).find((n) => n.dataset["row"] === `${String(id)} toggle`);
    toggle(1)?.focus();
    toggle(1)?.click();
    await vi.waitFor(() => expect(at("findings-count").textContent).toBe("1"));
    expect(at("resolved-count").textContent).toBe("2 resolved");
    expect(active, "the focus goes to the next finding").toBe(toggle(2));
    toggle(2)?.click();
    await vi.waitFor(() => expect(at("findings-count").hidden).toBe(true));
    expect(at("copy-findings").hidden).toBe(true);
    expect(active).toBe(at("findings-tab"));
  });

  it("keeps the focus in the group of the resolved findings", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { id?: number }) => {
      if (command !== "resolve_finding") return backend?.(command, input) as unknown;
      findings = findings.map((f) => (f.id === input?.id ? { ...f, resolved: !f.resolved } : f));
      return null;
    });
    const toggle = (list: string, id: number) =>
      everyNode(at(list)).find((n) => n.dataset["row"] === `${String(id)} toggle`);
    // The group opens after the list is drawn.
    at("findings-resolved").open = true;
    toggle("resolved", 3)?.focus();
    toggle("resolved", 3)?.click();
    await vi.waitFor(() => expect(at("findings-resolved").hidden).toBe(true));
    expect(active).toBe(at("findings-tab"));
    toggle("findings", 3)?.click();
    await vi.waitFor(() => expect(at("resolved-count").textContent).toBe("1 resolved"));
    toggle("findings", 1)?.focus();
    toggle("findings", 1)?.click();
    await vi.waitFor(() => expect(at("resolved-count").textContent).toBe("2 resolved"));
    expect(active, "not the same finding in the other group").toBe(toggle("findings", 2));
    toggle("resolved", 3)?.focus();
    toggle("resolved", 3)?.click();
    await vi.waitFor(() => expect(at("resolved-count").textContent).toBe("1 resolved"));
    expect(active).toBe(toggle("resolved", 1));
    toggle("resolved", 1)?.click();
    await vi.waitFor(() => expect(at("findings-resolved").hidden).toBe(true));
    expect(active).toBe(at("findings-tab"));
  });

  it("says that there are no findings only when they are loaded", async () => {
    const backend = invoke.getMockImplementation();
    let locked = true;
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "review_findings" && locked) throw Error("locked");
      return backend?.(command, input) as unknown;
    });
    findings = [];
    changeInput();
    await vi.waitFor(() => expect(at("review-status").textContent).toContain("locked"));
    expect(at("findings-empty").hidden).toBe(true);
    locked = false;
    at("retry-findings").click();
    await vi.waitFor(() => expect(at("findings-empty").hidden).toBe(false));
  });

  it("opens no next file when the findings did not load", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "review_findings") throw Error("locked");
      return backend?.(command, input) as unknown;
    });
    changeInput();
    await vi.waitFor(() => expect(at("review-status").textContent).toContain("locked"));
    await openFile(0);
    const opened = called("open_repository_file").length;
    expect(at("mark-reviewed").title).toBe("Mark reviewed");
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(reviewed.has("src/a.rs")).toBe(true));
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(true));
    expect(called("open_repository_file")).toHaveLength(opened);
  });

  it("names the list a tab panel only while it has tabs", async () => {
    expect(at("files-view").attributes["role"]).toBe("tabpanel");
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) =>
      command === "review_findings" ? null : (backend?.(command, input) as unknown),
    );
    changeInput();
    await vi.waitFor(() => expect(at("explorer-tabs").hidden).toBe(true));
    expect(at("files-view").attributes["role"]).toBe("group");
  });

  it("closes the list with Escape, but not from an open menu in it", () => {
    vi.stubGlobal("Element", FixtureElement);
    query.matches = true;
    at("files-toggle").click();
    if (at("explorer").dataset["open"] !== "true") at("files-toggle").click();
    /** Press Escape in an open `details`. */
    const escape = (menu: boolean) => {
      const closest = (selector: string) =>
        selector === "details[open]" || (menu && selector === "details.menu[open]");
      const event = Object.assign(new Event("keydown"), { key: "Escape" });
      Object.defineProperty(event, "target", {
        value: Object.assign(new FixtureElement(), { closest }),
      });
      at("explorer").dispatchEvent(event);
    };
    escape(true);
    expect(at("explorer").dataset["open"]).toBe("true");
    escape(false);
    expect(at("explorer").dataset["open"]).toBe("false");
    expect(active).toBe(at("files-toggle"));
  });

  it("gives the focus to the open tab when the list opens", () => {
    at("findings-tab").click();
    query.matches = true;
    at("files-toggle").click();
    if (at("explorer").dataset["open"] !== "true") at("files-toggle").click();
    expect(active).toBe(at("findings-tab"));
  });

  it("changes between the files and the findings, and each keeps its place", () => {
    const key = (name: string) =>
      at("explorer-tabs").dispatchEvent(
        Object.assign(new Event("keydown", { cancelable: true }), { key: name }),
      );
    at("explorer").scrollTop = 300;
    at("findings-tab").click();
    expect([at("files-view").hidden, at("findings-view").hidden]).toEqual([true, false]);
    expect(at("findings-tab").attributes["aria-selected"]).toBe("true");
    expect(at("explorer").scrollTop).toBe(0);
    key("ArrowRight");
    expect([at("files-view").hidden, at("findings-view").hidden]).toEqual([false, true]);
    expect(active).toBe(at("files-tab"));
    expect(at("explorer").scrollTop).toBe(300);
  });

  it("copies the findings with the keys also while the files show", async () => {
    expect(at("findings-view").hidden).toBe(true);
    press("c");
    await vi.waitFor(() => expect(called("findings_markdown")).toHaveLength(1));
  });

  it("shows the findings to copy by hand when the clipboard fails", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) =>
      command === "findings_markdown" ? "- note" : (backend?.(command, input) as unknown),
    );
    vi.stubGlobal("navigator", {});
    at("copy-findings").click();
    await vi.waitFor(() => expect(at("manual-copy-text").value).toBe("- note"));
    expect(at("manual-copy").hidden).toBe(false);
    expect(at("findings-view").hidden).toBe(false);
    expect(at("review-status").dataset["quiet"]).toBe("false");
  });

  /** The answer to a command waits until the test gives it. */
  const defer = (wanted: string) => {
    const answer = { resolve: (): void => undefined, reject: (_: Error): void => undefined };
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command !== wanted) return backend?.(command, input) as unknown;
      return new Promise<void>((resolve, reject) => {
        answer.resolve = resolve;
        answer.reject = reject;
      });
    });
    return answer;
  };
  const resolveButton = () => {
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    return everyNode(card).find((n) => n.attributes["aria-label"]?.startsWith("Resolve "));
  };

  it("says what a click on the live button does, with its icon", async () => {
    const shown = () => [
      at("live-text").textContent,
      at("live-icon").attributes["href"],
      at("live-toggle").textContent,
    ];
    await vi.waitFor(() => expect(shown()).toEqual(["Pause live", "#i-pause", ""]));
    at("live-toggle").click();
    await vi.waitFor(() => expect(shown()).toEqual(["Resume live", "#i-play", ""]));
  });

  it("shows the word of the button that resolves a finding", () => {
    expect(resolveButton()?.children.at(-1)).toBe("Resolve");
  });

  it("does not say on another file that a finding of the file before is resolved", async () => {
    const answer = defer("resolve_finding");
    resolveButton()?.click();
    expect(called("resolve_finding")).toHaveLength(1);
    await openFile(1);
    const reads = called("review_findings").length;
    answer.resolve();
    await vi.waitFor(() => expect(called("review_findings").length).toBeGreaterThan(reads));
    expect(at("review-status").textContent).toBe("");
  });

  it.each([
    ["mark_file_reviewed", () => press("r")],
    ["resolve_finding", () => resolveButton()?.click()],
    [
      "add_review_finding",
      () => {
        at("finding-new").click();
        at("f-notes").value = "note";
        submit();
      },
    ],
  ])("names the file before when its %s fails on another file", async (command, act) => {
    const answer = defer(command);
    act();
    expect(called(command)).toHaveLength(1);
    await openFile(1);
    answer.reject(new Error("locked"));
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("src/a.rs: Error: locked"));
  });

  it("keeps the failure of the file before while the next file still opens", async () => {
    const marked = defer("mark_file_reviewed");
    press("r");
    const backend = invoke.getMockImplementation();
    let opened = (): void => undefined;
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "open_repository_file")
        await new Promise<void>((resolve) => {
          opened = resolve;
        });
      return backend?.(command, input) as unknown;
    });
    const opening = openFile(1);
    await vi.waitFor(() => expect(called("open_repository_file")).toHaveLength(2));
    marked.reject(new Error("locked"));
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("src/a.rs: Error: locked"));
    opened();
    await opening;
    expect(at("review-status").textContent).toBe("src/a.rs: Error: locked");
    invoke.mockImplementation(backend ?? (async () => null));
    await openFile(0);
    expect(at("review-status").textContent).toBe("");
  });

  it.each([
    ["has another kind", "src/a.rs", "src/a.rs"],
    ["has another name", "src/a.rs", "src/b.rs"],
  ])("keeps the form and its focus when its file %s now", async (_, from, to) => {
    const finds = await searchRenames(from);
    marks?.addAt({ start: 2, end: 2 });
    at("f-notes").value = "half a thought";
    expect(active).toBe(at("f-notes"));
    at("finding-form").contains = (node: unknown) => node === at("f-notes");
    const hides = vi.fn();
    let hidden = false;
    Object.defineProperty(at("finding-form"), "hidden", {
      get: () => hidden,
      set: (now: boolean) => {
        hidden = now;
        if (now) hides();
      },
    });
    invoke.mockClear();
    finds([to === from ? "src/old.rs" : from, to]);
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("open_repository_file", { path: to }),
    );
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    expect(hides).not.toHaveBeenCalled();
    expect(active).toBe(at("f-notes"));
    expect(at("f-notes").value).toBe("half a thought");
    submit();
    expect(invoke).toHaveBeenCalledWith("add_review_finding", {
      input: expect.objectContaining({ path: to }) as unknown,
    });
  });

  it("clears the message about the file of a restored session", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command !== "restore_session") return backend?.(command, input) as unknown;
      open = comparisonOf("src/b.rs");
      return {
        restored: true,
        left: "unchanged",
        right: "unchanged",
        left_path: "/x/repo",
        right_path: "/x/repo",
        view: "side",
        intraline: "word",
        collapse: true,
        context_lines: 3,
        show_generated: false,
        generated_globs: [],
        scroll_line: 0,
        repository: true,
        folders: false,
        search: "",
        status: null,
        revisions: false,
        selected_file: "src/b.rs",
        note: null,
      };
    });
    const openButton = () => everyNode(at("sessions")).find((n) => n.textContent === "Open");
    await vi.waitFor(() => expect(openButton()?.disabled).toBe(false));
    openButton()?.click();
    await vi.waitFor(() => expect(at("selected").textContent).toBe("Selected: src/b.rs"));
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    press("r");
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Marked as reviewed."));
    expect(called("mark_file_reviewed").at(-1)?.[1]).toMatchObject({ path: "src/b.rs" });
    await openFile(0);
    expect(at("review-status").textContent).toBe("");
  });

  it("does not drop the text of a newer finding when an older one is saved", async () => {
    at("finding-new").click();
    at("f-notes").value = "first";
    submit();
    marks?.addAt({ start: 20, end: 20 });
    at("f-notes").value = "second";
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding added."));
    expect(at("finding-form").hidden).toBe(false);
    expect(at("f-notes").value).toBe("second");
  });

  it("keeps the text after Escape and drops it after Cancel", () => {
    at("finding-new").click();
    at("f-notes").value = "text";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    expect(at("finding-form").hidden).toBe(true);
    expect(at("f-notes").value).toBe("text");
    at("finding-new").click();
    at("f-cancel").click();
    expect(at("f-notes").value).toBe("");
  });

  it("takes the card away when the finding is resolved", async () => {
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    card.children[0]?.children[3]?.click();
    expect(invoke).toHaveBeenCalledWith("resolve_finding", { id: 1, resolved: true });
    await vi.waitFor(() => expect(lines()).toEqual([]));
  });
});

describe("a saved finding", () => {
  /** Press Edit in the card of the open file. */
  const edit = async () => {
    await vi.waitFor(() => expect(lines()).toEqual([3]));
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    card.children[0]?.children[2]?.click();
  };
  const fields = () => ["f-notes", "f-severity", "f-category"].map((id) => at(id).value);

  it("opens in the form, in the place of its card, and saves its new text", async () => {
    await edit();
    expect(fields()).toEqual(["note 1", "major", "correctness"]);
    expect(at("finding-lines").textContent).toBe("Lines 2–3");
    expect(marks?.cards.map((c) => isForm(c.node))).toEqual([true]);
    expect(at("f-delete").hidden).toBe(false);
    at("f-notes").value = "clearer";
    at("f-severity").value = "nit";
    submit();
    expect(called("edit_review_finding")).toEqual([
      [
        "edit_review_finding",
        {
          input: {
            review_key: 1,
            id: 1,
            severity: "nit",
            category: "correctness",
            notes: "clearer",
          },
        },
      ],
    ]);
    expect(called("add_review_finding")).toHaveLength(0);
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding saved."));
    expect(at("finding-form").hidden).toBe(true);
  });

  it("is deleted with a second press", async () => {
    const now = vi.spyOn(performance, "now").mockReturnValue(1000);
    await edit();
    at("f-delete").click();
    expect(at("f-delete").textContent).toBe("Delete?");
    at("f-delete").click();
    expect(called("delete_review_finding")).toHaveLength(0);
    now.mockReturnValue(2000);
    at("f-delete").click();
    expect(invoke).toHaveBeenCalledWith("delete_review_finding", { reviewKey: 1, id: 1 });
    await vi.waitFor(() => expect(lines()).toEqual([]));
    expect(at("review-status").textContent).toBe("Finding deleted.");
    now.mockRestore();
  });

  it("gives the text back that waited in the form", async () => {
    at("finding-new").click();
    at("f-notes").value = "half a thought";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    await edit();
    expect(at("f-notes").value).toBe("note 1");
    at("f-cancel").click();
    expect(at("f-notes").value).toBe("half a thought");
    at("finding-new").click();
    expect(at("f-delete").hidden).toBe(true);
  });

  it("does not take the form from a text that is not saved", async () => {
    await vi.waitFor(() => expect(lines()).toEqual([3]));
    at("finding-new").click();
    at("f-notes").value = "new";
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    card.children[0]?.children[2]?.click();
    expect(at("f-notes").value).toBe("new");
    expect(at("review-status").textContent).toBe("Save or cancel the finding first.");
  });

  it("keeps a change that is not saved after Escape and after the plus button", async () => {
    await edit();
    at("f-notes").value = "changed";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    marks?.addAt({ start: 12, end: 12 });
    expect(at("f-notes").value).toBe("changed");
    expect(at("finding-lines").textContent).toBe("Lines 2–3");
    submit();
    expect(called("edit_review_finding")).toHaveLength(1);
  });

  it("holds the close of the window only when it was changed", async () => {
    await edit();
    expect(called("hold_close")).toHaveLength(0);
    at("f-severity").value = "nit";
    at("f-severity").dispatchEvent(new Event("input"));
    expect(invoke).toHaveBeenLastCalledWith("hold_close", { unsaved: true });
  });

  /** The button that resolves the first finding, in the list of them. */
  const resolveInList = () =>
    everyNode(at("findings"))
      .find((n) => n.attributes["aria-label"]?.startsWith("Resolve"))
      ?.click();

  it("leaves the form when it is resolved in the list, but not with a change", async () => {
    await edit();
    at("f-notes").value = "changed";
    resolveInList();
    expect(called("resolve_finding")).toHaveLength(0);
    expect(at("review-status").textContent).toBe("Save or cancel the finding first.");
    at("f-notes").value = "note 1";
    resolveInList();
    expect(called("resolve_finding")).toHaveLength(1);
    expect(at("finding-form").hidden).toBe(true);
  });

  it("leaves the form when it was resolved before the list says so", async () => {
    await vi.waitFor(() => expect(lines()).toEqual([3]));
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    resolveInList();
    card.children[0]?.children[2]?.click();
    expect(at("finding-form").hidden).toBe(false);
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
  });

  it("is saved only in the review that it is from", async () => {
    await edit();
    at("f-notes").value = "clearer";
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) =>
      command === "review_findings"
        ? { review_key: 2, findings }
        : (backend?.(command, input) as unknown),
    );
    at("retry-findings").click();
    await new Promise((r) => setTimeout(r, 0));
    submit();
    expect(invoke).toHaveBeenCalledWith("edit_review_finding", {
      input: expect.objectContaining({ review_key: 1, notes: "clearer" }) as unknown,
    });
  });

  it("closes after its save, although the file got its new name meanwhile", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "clearer";
    submit();
    finds(["src/old.rs", "src/a.rs"]);
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding saved."));
    expect(at("finding-form").hidden).toBe(true);
  });

  it("moves a change to the new name of its file at once", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "changed";
    invoke.mockClear();
    finds(["src/a.rs", "src/c.rs"]);
    await vi.waitFor(() => expect(called("open_repository_file")).toHaveLength(1));
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    expect(called("open_repository_file")[0]?.[1]).toEqual({ path: "src/c.rs" });
    expect(at("finding-form").hidden).toBe(false);
    expect(at("f-notes").value).toBe("changed");
    submit();
    expect(called("edit_review_finding").map(([, a]) => a)).toEqual([
      { input: expect.objectContaining({ id: 1, notes: "changed" }) as unknown },
    ]);
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
  });

  it("finds a change again under the new name of its file", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "changed";
    finds(["src/a.rs", "src/c.rs"]);
    await new Promise((r) => setTimeout(r, 10));
    await openFile(1);
    expect(at("finding-form").hidden).toBe(true);
    invoke.mockClear();
    at("tab-new").click();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(called("open_repository_file")).toEqual([
      ["open_repository_file", { path: "src/c.rs" }],
    ]);
    expect(at("f-notes").value).toBe("changed");
    submit();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
  });

  it("finds a text again that came while another finding was on its way", async () => {
    const finds = await searchRenames("src/a.rs");
    const backend = invoke.getMockImplementation();
    let answer = () => {};
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "add_review_finding") await new Promise<void>((done) => (answer = done));
      return backend?.(command, input) as unknown;
    });
    marks?.addAt({ start: 9, end: 9 });
    at("f-notes").value = "first";
    submit();
    finds(["src/a.rs", "src/c.rs"]);
    await new Promise((r) => setTimeout(r, 10));
    marks?.addAt({ start: 12, end: 12 });
    at("f-notes").value = "second";
    await openFile(1);
    answer();
    await new Promise((r) => setTimeout(r, 10));
    invoke.mockClear();
    at("comparison-close").click();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(called("open_repository_file")).toEqual([
      ["open_repository_file", { path: "src/c.rs" }],
    ]);
    expect(at("f-notes").value).toBe("second");
  });

  it("saves a new finding under the new name after a change was undone", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "changed";
    finds(["src/a.rs", "src/c.rs"]);
    await new Promise((r) => setTimeout(r, 10));
    at("f-notes").value = "note 1";
    marks?.addAt({ start: 9, end: 9 });
    at("f-notes").value = "another";
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    submit();
    expect(called("add_review_finding").map(([, a]) => a)).toEqual([
      { input: expect.objectContaining({ path: "src/c.rs", notes: "another" }) as unknown },
    ]);
  });

  it("finds a change again when the search ends while another file is open", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "changed";
    await openFile(1);
    finds(["src/a.rs", "src/c.rs"]);
    await new Promise((r) => setTimeout(r, 10));
    invoke.mockClear();
    at("tab-new").click();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(called("open_repository_file")).toEqual([
      ["open_repository_file", { path: "src/c.rs" }],
    ]);
    expect(at("f-notes").value).toBe("changed");
  });

  it("finds a change again when the search ends while its file opens", async () => {
    const finds = await searchRenames("src/a.rs");
    await edit();
    at("f-notes").value = "changed";
    await openFile(1);
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) =>
      command === "open_repository_file" && input?.path === "src/a.rs"
        ? new Promise(() => {})
        : (backend?.(command, input) as unknown),
    );
    at("tab-new").click();
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("open_repository_file", { path: "src/a.rs" }),
    );
    finds(["src/a.rs", "src/c.rs"]);
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(called("open_repository_file").at(-1)).toEqual([
      "open_repository_file",
      { path: "src/c.rs" },
    ]);
    expect(at("f-notes").value).toBe("changed");
  });

  it("leaves nothing in the form for the next comparison", async () => {
    at("f-severity").value = "minor";
    at("finding-new").click();
    at("f-notes").value = "draft";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    await edit();
    at("comparison-close").click();
    await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
    expect(at("f-notes").value).toBe("");
    expect(at("f-severity").value).toBe("minor");
  });

  it("shows a change on another file before the form is for another finding", async () => {
    await edit();
    at("f-notes").value = "changed";
    await openFile(1);
    invoke.mockClear();
    at("finding-new").click();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(false));
    expect(called("open_repository_file")).toEqual([
      ["open_repository_file", { path: "src/a.rs" }],
    ]);
    expect(at("f-notes").value).toBe("changed");
    expect(at("review-status").textContent).toBe("Save or cancel the finding first.");
  });

  it("loses neither text when another comparison comes", async () => {
    at("finding-new").click();
    at("f-notes").value = "draft";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    await edit();
    at("f-notes").value = "changed";
    changeInput();
    expect(at("f-notes").value).toBe("draft\n\nchanged");
  });

  it("keeps what the person writes while the save is on its way", async () => {
    await edit();
    at("f-notes").value = "clearer";
    submit();
    at("f-notes").value = "clearer, and more";
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding saved."));
    await new Promise((r) => setTimeout(r, 0));
    expect(at("finding-form").hidden).toBe(false);
    expect(at("f-notes").value).toBe("clearer, and more");
    submit();
    await vi.waitFor(() => expect(called("edit_review_finding")).toHaveLength(2));
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
  });

  it("keeps its tab open for a change that is not saved", async () => {
    await edit();
    at("f-notes").value = "changed";
    at("tab-new").click();
    expect(called("new_tab")).toHaveLength(0);
    expect(at("review-status").textContent).toBe("Save or cancel the finding first.");
    at("f-cancel").click();
    at("tab-new").click();
    expect(called("new_tab")).toHaveLength(1);
  });

  it("selects the open file again when its tab is selected again", async () => {
    at("tab-new").click();
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(true));
    open = { ...comparisonOf("src/b.rs"), path: "src/b.rs" };
    changeInput();
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    press("r");
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("mark_file_reviewed", { path: "src/b.rs" }),
    );
  });

  it("closes an empty tab with the keys", async () => {
    at("comparison-close").hidden = true;
    press("w", { altKey: false, ctrlKey: true });
    await vi.waitFor(() => expect(called("close_tab")).toHaveLength(1));
  });

  it("says why the input of a second diffy did not open", () => {
    for (const [event, run] of listen.mock.calls)
      if (event === "diffy-refused")
        (run as unknown as (e: object) => void)({ payload: "/x does not exist" });
    expect(at("status").textContent).toContain("/x does not exist");
    expect(at("mark-reviewed").disabled).toBe(false);
  });

  it("keeps its comparison for a change that is not saved", async () => {
    await edit();
    at("f-severity").value = "nit";
    picker.choose({ kind: "uncommitted" });
    expect(called("compare_worktree")).toHaveLength(0);
    expect(picker.close).toHaveBeenCalled();
    expect(at("review-status").textContent).toBe("Save or cancel the finding first.");
    everyNode(at("sessions"))
      .find((n) => n.textContent === "Open")
      ?.click();
    expect(called("restore_session")).toHaveLength(0);
    expect(at("f-severity").value).toBe("nit");
    at("f-cancel").click();
    picker.choose({ kind: "uncommitted" });
    expect(called("compare_worktree")).toHaveLength(1);
  });

  it("shows its new text at once, also when the findings do not load again", async () => {
    await edit();
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "review_findings") throw Error("locked");
      return backend?.(command, input) as unknown;
    });
    at("f-notes").value = "clearer";
    submit();
    await vi.waitFor(() => expect(at("finding-form").hidden).toBe(true));
    expect(texts(at("findings"))).toContain("clearer");
    await edit();
    expect(at("f-notes").value).toBe("clearer");
    const now = vi.spyOn(performance, "now").mockReturnValue(1000);
    at("f-delete").click();
    now.mockReturnValue(2000);
    at("f-delete").click();
    await vi.waitFor(() => expect(lines()).toEqual([]));
    expect(at("findings-count").textContent).toBe("1");
    now.mockRestore();
  });

  it("takes no text while its delete is on its way", async () => {
    const now = vi.spyOn(performance, "now").mockReturnValue(1000);
    await edit();
    at("f-delete").click();
    now.mockReturnValue(2000);
    at("f-delete").click();
    expect(at("f-notes").disabled).toBe(true);
    at("f-cancel").click();
    expect(at("finding-form").hidden).toBe(false);
    await vi.waitFor(() => expect(at("f-notes").disabled).toBe(false));
    expect(at("finding-form").hidden).toBe(true);
    now.mockRestore();
  });

  it("gives its place to a new finding when nothing changed", async () => {
    await edit();
    at("finding-new").click();
    expect(at("finding-lines").textContent).toBe("Lines 4–6");
    expect(at("f-delete").hidden).toBe(true);
    expect(at("f-notes").value).toBe("");
  });
});

describe("the bar and the list of a review", () => {
  const pointerOver = (id: string) => {
    for (const [type, run] of vi.mocked(document.addEventListener).mock.calls) {
      if (type === "pointerover") (run as (e: unknown) => void)({ target: at(id) });
    }
  };
  const fileRows = () => at("files").children.filter((li) => li.children.length === 2);
  const button = (index: number) => fileRows()[index]?.firstElementChild;
  const box = (index: number) => fileRows()[index]?.lastElementChild;
  const facts = (index: number) =>
    button(index)
      ?.children.at(-1)
      ?.children.map((c) => c.dataset["fact"]);
  /** The scroll has come to rest: the page asks for the counts of its rows. */
  const rest = () => {
    const [run] = vi.mocked(window.setTimeout).mock.calls.at(-1) ?? [];
    (run as () => void)();
  };

  it("marks a file with its box, and takes the mark away again when that fails", async () => {
    pointerOver("explorer");
    const tick = (index: number) => {
      const found = box(index);
      if (!found) throw Error("no box");
      found.checked = !found.checked;
      found.dispatchEvent(new Event("change"));
      return found;
    };
    expect(box(1)?.attributes["aria-label"]).toBe("Reviewed: b.rs src");
    tick(1);
    await vi.waitFor(() => expect(reviewed).toEqual(new Set(["src/b.rs"])));
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    pointerOver("left");
    expect(fileRows()).toHaveLength(1);
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "mark_file_reviewed") throw Error("locked");
      return backend?.(command, input) as unknown;
    });
    const failed = tick(0);
    await vi.waitFor(() => expect(failed.checked).toBe(false));
    expect(at("review-status").textContent).toBe("Error: locked");
  });

  it("names the folder beside the file", () => {
    expect(at("file-title").textContent).toBe("a.rs");
    expect(at("file-folder").textContent).toBe("src");
  });

  it("shows the findings and the changed lines of each file", async () => {
    rest();
    await vi.waitFor(() => expect(facts(0)).toEqual(["1", "+12", "\u22123"]));
    expect(called("line_counts")).toEqual([["line_counts", { paths: ["src/a.rs", "src/b.rs"] }]]);
    expect(button(0)?.getAttribute("aria-label")).toBe(
      "Modified, a.rs src, 12 added, 3 removed, 1 finding",
    );
    // A file with no count, such as an image, has only its finding.
    expect(facts(1)).toEqual(["1"]);
    rest();
    expect(called("line_counts")).toHaveLength(1);
  });

  it("counts again after a live refresh, and never shows the numbers of an older list", async () => {
    let answer: (value: unknown) => void = () => undefined;
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation((command: string, ...more: unknown[]) =>
      command === "line_counts"
        ? new Promise((done) => {
            answer = done;
          })
        : backend?.(command, ...more),
    );
    rest();
    const late = answer;
    const before = button(0);
    live();
    await vi.waitFor(() => expect(button(0)).not.toBe(before));
    late([{ path: "src/a.rs", added: 99, removed: 0 }]);
    await vi.waitFor(() => {
      rest();
      expect(called("line_counts")).toHaveLength(2);
    });
    expect(facts(0)).toEqual(["1"]);
    const row = button(0);
    answer([{ path: "src/a.rs", added: 5, removed: 0 }]);
    await vi.waitFor(() => expect(facts(0)).toEqual(["1", "+5"]));
    expect(button(0), "the row stays, and so does its focus").toBe(row);
  });

  it("says how many files are reviewed", async () => {
    expect(at("progress").hidden).toBe(false);
    expect(at("progress-text").textContent).toBe("0 of 2 reviewed");
    press("r");
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    expect(at("progress").style.setProperty).toHaveBeenLastCalledWith("--progress", "50%");
  });

  const headings = () =>
    at("files")
      .children.map((li) => li.firstElementChild)
      .filter((b) => b?.dataset["folder"] !== undefined);

  it("folds the reviewed files away, and opens them with their heading", async () => {
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    expect(headings()[1]?.attributes).toMatchObject({
      "aria-label": "Reviewed, 1 file",
      "aria-expanded": "false",
    });
    expect(fileRows()).toHaveLength(1);
    headings()[1]?.click();
    expect(button(1)?.attributes["aria-label"]).toContain("a.rs src");
    expect(button(1)?.children.map((c) => c.textContent)).toEqual(["", "a.rs", " src", ""]);
    expect(box(1)?.checked).toBe(true);
  });

  it("finds a reviewed file in its folder", async () => {
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    at("search").value = "rs";
    live();
    await vi.waitFor(() => expect(headings()).toHaveLength(1));
    expect(fileRows()).toHaveLength(2);
    at("search").value = "";
    at("reviewed-filter").value = "yes";
    live();
    await new Promise((r) => setTimeout(r, 20));
    expect(headings()).toHaveLength(1);
  });

  it("opens the reviewed files when the next step goes to one of them", async () => {
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    await openFile(1);
    expect(headings()[1]?.attributes["aria-expanded"]).toBe("false");
    press("PageUp");
    await vi.waitFor(() => expect(headings()[1]?.attributes["aria-expanded"]).toBe("true"));
    await vi.waitFor(() => expect(at("selected").textContent).toBe("Selected: src/a.rs"));
  });

  it("keeps a focus when the heading that has it goes away", async () => {
    at("files").querySelectorAll = () =>
      at("files").children.flatMap((li) => li.children) as FixtureElement[];
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    headings()[1]?.focus();
    expect(active?.dataset["folder"]).toBe("//reviewed");
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(1));
    expect(active?.dataset["path"]).toBe("src/b.rs");
  });

  it("does not lose the focus of the edge when the list closes", () => {
    at("explorer-edge").focus();
    at("files-toggle").click();
    expect(active).toBe(at("files-toggle"));
  });

  it("keeps a file that gets its mark at its ring in its place until the pointer leaves", async () => {
    pointerOver("explorer");
    const found = box(0);
    if (!found) throw Error("no box");
    found.checked = true;
    found.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    expect(headings()).toHaveLength(1);
    expect(box(0)?.checked).toBe(true);
    expect(button(0)?.dataset["path"]).toBe("src/a.rs");
    pointerOver("explorer");
    expect(headings()).toHaveLength(1);
    pointerOver("left");
    expect(headings()).toHaveLength(2);
    expect(fileRows()).toHaveLength(1);
  });

  const tickFirst = async () => {
    const found = box(0);
    if (!found) throw Error("no box");
    found.checked = true;
    found.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    return found;
  };

  it("keeps the place for the keyboard when the pointer rests outside the list", async () => {
    (await tickFirst()).focus();
    pointerOver("left");
    expect(headings()).toHaveLength(1);
  });

  it.each([
    ["search", "input"],
    ["status-filter", "change"],
    ["reviewed-filter", "change"],
    ["generated", "change"],
  ])("does not keep the place when %s changes", async (id, event) => {
    pointerOver("explorer");
    await tickFirst();
    at(id).dispatchEvent(new Event(event));
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
  });

  it("does not keep the place for another comparison", async () => {
    pointerOver("explorer");
    await tickFirst();
    for (const [name, run] of listen.mock.calls) {
      if (name === "diffy-changed") (run as (e: unknown) => void)({ payload: "input" });
    }
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
  });

  it("does not keep the place of a file whose mark failed", async () => {
    pointerOver("explorer");
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: unknown) => {
      if (command === "mark_file_reviewed") throw Error("locked");
      return backend?.(command, input) as unknown;
    });
    const found = box(0);
    if (!found) throw Error("no box");
    found.checked = true;
    found.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(found.checked).toBe(false));
    invoke.mockImplementation(backend ?? (async () => null));
    press("r");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
  });

  it("leaves the scroll of the findings alone when a file comes to the top of the list", async () => {
    const size = vi.spyOn(FixtureElement.prototype, "getBoundingClientRect");
    size.mockReturnValue({ top: 0, height: 32 });
    reviewed.add("src/a.rs").add("src/b.rs");
    live();
    await vi.waitFor(() => expect(fileRows()).toHaveLength(0));
    at("findings-tab").click();
    at("explorer").scrollTop = 200;
    reviewed.delete("src/a.rs");
    live();
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    expect(at("explorer").scrollTop).toBe(200);
    size.mockRestore();
  });

  it("gives the focus to the next file when the marked one goes away", async () => {
    pointerOver("explorer");
    at("files").querySelectorAll = () =>
      at("files").children.flatMap((li) => li.children) as FixtureElement[];
    box(0)?.focus();
    const found = box(0);
    if (!found) throw Error("no box");
    found.checked = true;
    found.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    expect(active?.dataset["review"]).toBe("src/a.rs");
    pointerOver("left");
    await vi.waitFor(() => expect(headings()).toHaveLength(2));
    expect(active?.dataset["review"]).toBe("src/b.rs");
  });

  it("keeps a new width of the list", async () => {
    const key = Object.assign(new Event("keydown", { cancelable: true }), { key: "ArrowRight" });
    at("explorer-edge").dispatchEvent(key);
    expect(at("explorer-edge").attributes["aria-valuenow"]).toBe("304");
    rest();
    await vi.waitFor(() =>
      expect(called("change_settings")).toEqual([
        ["change_settings", { change: { list_width: 304 } }],
      ]),
    );
  });
});
