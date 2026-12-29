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

class FixtureElement extends EventTarget {
  value = "";
  hidden = false;
  disabled = false;
  textContent = "";
  title = "";
  className = "";
  scrollTop = 0;
  clientHeight = 0;
  dataset: Record<string, string> = {};
  attributes: Record<string, string> = {};
  style: Record<string, string> = {};
  children: FixtureElement[] = [];
  classList = { add: vi.fn(), toggle: vi.fn() };
  focus = vi.fn(() => {
    active = this;
  });
  scrollIntoView = vi.fn();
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

const IDS = `status left right app unified sides side-before side-after file-title change-count
  previous-change next-change start notice notice-text explorer files files-toggle tabs tablist
  tab-new failed failed-reason try-again revisions-open view-mode counts more-open review
  review-open review-close review-cards review-status finding-form finding-lines finding-new
  f-notes f-severity f-category f-add f-cancel mark-reviewed next-unreviewed findings
  copy-findings file-folder progress progress-text progress-bar sessions selected`.split(/\s+/);
let elements: Map<string, FixtureElement>;
let active: FixtureElement | undefined;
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
let open: ReturnType<typeof comparisonOf>;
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
  for (const id of ["start", "failed", "notice", "explorer", "sides", "review"])
    at(id).hidden = true;
  const query = Object.assign(new EventTarget(), { matches: false });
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
    if (command === "list_tabs") return { tabs: [{ id: 0, title: "t", active: true }] };
    if (command === "list_sessions") return [{ id: 7, name: "s" }];
    if (command === "review_findings") return { review_key: 1, findings };
    if (command === "line_counts") return counts;
    if (command === "resolve_finding")
      findings = findings.map((f) => (f.id === input?.id ? { ...f, resolved: true } : f));
    return null;
  });
  await import("./main");
  await vi.waitFor(() => expect(at("status").dataset["quiet"]).toBeDefined());
  await vi.waitFor(() => expect(at("review-open").hidden).toBe(false));
  await openFile(0);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("the review of a repository", () => {
  it("shows the unresolved findings of the open file only while it is open", async () => {
    expect(at("review").hidden).toBe(true);
    expect(marks).toBeUndefined();
    at("review-open").click();
    expect(at("review").hidden).toBe(false);
    expect(lines()).toEqual([3]);
    await openFile(1);
    await vi.waitFor(() => expect(lines()).toEqual([9]));
    at("review-close").click();
    expect(at("review").hidden).toBe(true);
    expect(marks).toBeUndefined();
  });

  it("adds a finding at the selected lines, with no typed number", async () => {
    at("review-open").click();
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
    at("review-open").click();
    marks?.addAt({ start: 12, end: 12 });
    expect(at("finding-lines").textContent).toBe("Line 12");
    expect(active).toBe(at("f-notes"));
  });

  it("keeps the text of the form when the file changes on the disk", async () => {
    at("review-open").click();
    at("finding-new").click();
    at("f-notes").value = "half a thought";
    const before = editor.showComparison.mock.calls.length;
    live();
    await vi.waitFor(() => expect(editor.showComparison.mock.calls.length).toBeGreaterThan(before));
    await vi.waitFor(() => expect(marks?.cards.some((c) => isForm(c.node))).toBe(true));
    expect(at("f-notes").value).toBe("half a thought");
  });

  it("moves the form with its lines when the file changes on the disk", async () => {
    at("review-open").click();
    at("finding-new").click();
    open = comparisonOf("src/a.rs", `new\n${open.head}`);
    live();
    await vi.waitFor(() => expect(at("finding-lines").textContent).toBe("Lines 5–7"));
    expect(marks?.cards.find((c) => isForm(c.node))?.line).toBe(7);
  });

  it("does not save a finding at lines that are gone", async () => {
    at("review-open").click();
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
    at("review-open").click();
    await vi.waitFor(() => expect(marks?.side).toBe("base"));
    at("finding-new").click();
    expect(view.selectedLines).toHaveBeenLastCalledWith("base");
  });

  it("adds one finding for a double click", async () => {
    at("review-open").click();
    at("finding-new").click();
    submit();
    submit();
    expect(called("add_review_finding")).toHaveLength(1);
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Finding added."));
  });

  it("shows the form only with its own file", async () => {
    at("review-open").click();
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
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Marked as reviewed."));
    await openFile(1);
    expect(at("review-status").textContent).toBe("");
  });

  it("keeps the message about a file when the file changes on the disk", async () => {
    at("mark-reviewed").click();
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
    at("mark-reviewed").click();
    await openFile(1);
    const lists = called("repository_files").length;
    marked();
    await vi.waitFor(() => expect(called("repository_files").length).toBeGreaterThan(lists));
    expect(at("review-status").textContent).toBe("");
  });

  it("takes the mark of a reviewed file back", async () => {
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("mark-reviewed").textContent).toBe("Mark not reviewed"));
    expect(reviewed).toEqual(new Set(["src/a.rs"]));
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("mark-reviewed").textContent).toBe("Mark reviewed"));
    expect(reviewed.size).toBe(0);
    expect(at("review-status").textContent).toBe("Marked as not reviewed.");
  });

  it("marks a file once for a double click", async () => {
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("mark-reviewed").textContent).toBe("Mark not reviewed"));
    at("mark-reviewed").dispatchEvent(Object.assign(new Event("click"), { detail: 2 }));
    expect(called("unmark_file_reviewed")).toEqual([]);
  });

  it("opens the next file that is not reviewed, and goes on at the start of the list", async () => {
    const opened = () => called("open_repository_file").at(-1)?.[1] as { path: string };
    at("next-unreviewed").click();
    await vi.waitFor(() => expect(opened().path).toBe("src/b.rs"));
    await vi.waitFor(() => expect(at("next-unreviewed").disabled).toBe(false));
    at("next-unreviewed").click();
    await vi.waitFor(() => expect(opened().path).toBe("src/a.rs"));
    await vi.waitFor(() => expect(at("mark-reviewed").disabled).toBe(false));
    reviewed.add("src/b.rs");
    live();
    await vi.waitFor(() => expect(at("next-unreviewed").disabled).toBe(true));
  });

  it("opens the next file also while no file is open", async () => {
    const backend = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, input?: { path?: string }) => {
      if (command === "open_repository_file" && input?.path === "src/b.rs") throw Error("gone");
      return backend?.(command, input) as unknown;
    });
    press("n");
    await vi.waitFor(() => expect(at("next-unreviewed").disabled).toBe(true));
    await vi.waitFor(() => expect(at("next-unreviewed").disabled).toBe(false));
    expect(at("mark-reviewed").disabled).toBe(true);
    press("n");
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenLastCalledWith("open_repository_file", { path: "src/a.rs" }),
    );
  });

  it("does not go back to a file that is reviewed before the list says so", async () => {
    reviewed.add("src/b.rs");
    live();
    await vi.waitFor(() => expect(at("next-unreviewed").disabled).toBe(true));
    defer("repository_files");
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("mark-reviewed").textContent).toBe("Mark not reviewed"));
    await openFile(1);
    expect(at("next-unreviewed").disabled).toBe(true);
  });

  it("does the steps of a review with the keyboard", async () => {
    press("r");
    expect(at("review").hidden).toBe(false);
    await vi.waitFor(() => expect(at("mark-reviewed").textContent).toBe("Mark not reviewed"));
    press("r", { repeat: true });
    press("r", { ctrlKey: true });
    expect(called("unmark_file_reviewed")).toEqual([]);
    press("a");
    expect(at("finding-form").hidden).toBe(false);
    press("n");
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenLastCalledWith("open_repository_file", { path: "src/b.rs" }),
    );
  });

  it("goes from the list of findings to the lines", async () => {
    at("review-open").click();
    const place = (path: string) => {
      const found = everyNode(at("findings")).find(
        (n) => n.className.includes("finding-place") && n.title === path,
      );
      if (!found) throw Error(`no finding of ${path}`);
      return found;
    };
    expect(texts(place("src/b.rs"))).toContain("b.rs, lines 8–9");
    place("src/a.rs").click();
    expect(view.goToLine).toHaveBeenLastCalledWith("right", 2);
    expect(called("open_repository_file")).toHaveLength(1);
    place("src/b.rs").click();
    await vi.waitFor(() => expect(view.goToLine).toHaveBeenLastCalledWith("right", 8));
    expect(open.sides[1]?.label).toBe("src/b.rs");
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
    return everyNode(card).find((n) => n.textContent === "Resolve");
  };

  it("does not say on another file that a finding of the file before is resolved", async () => {
    at("review-open").click();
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
    ["mark_file_reviewed", () => at("mark-reviewed").click()],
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
    at("review-open").click();
    const answer = defer(command);
    act();
    expect(called(command)).toHaveLength(1);
    await openFile(1);
    answer.reject(new Error("locked"));
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("src/a.rs: Error: locked"));
  });

  it("keeps the failure of the file before while the next file still opens", async () => {
    const marked = defer("mark_file_reviewed");
    at("mark-reviewed").click();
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
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("review-status").textContent).toBe("Marked as reviewed."));
    expect(called("mark_file_reviewed").at(-1)?.[1]).toMatchObject({ path: "src/b.rs" });
    await openFile(0);
    expect(at("review-status").textContent).toBe("");
  });

  it("does not drop the text of a newer finding when an older one is saved", async () => {
    at("review-open").click();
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
    at("review-open").click();
    at("finding-new").click();
    at("f-notes").value = "text";
    at("finding-form").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    expect(at("finding-form").hidden).toBe(true);
    expect(at("review").hidden).toBe(false);
    expect(at("f-notes").value).toBe("text");
    at("finding-new").click();
    at("f-cancel").click();
    expect(at("f-notes").value).toBe("");
  });

  it("takes the card away when the finding is resolved", async () => {
    at("review-open").click();
    const card = marks?.cards[0]?.node as unknown as FixtureElement;
    card.children[0]?.children[2]?.click();
    expect(invoke).toHaveBeenCalledWith("resolve_finding", { id: 1, resolved: true });
    await vi.waitFor(() => expect(lines()).toEqual([]));
  });
});

describe("the bar and the list of a review", () => {
  const button = (index: number) => at("files").children[index]?.firstElementChild;
  const facts = (index: number) =>
    button(index)
      ?.children.at(-1)
      ?.children.map((c) => c.dataset["fact"]);
  /** The scroll has come to rest: the page asks for the counts of its rows. */
  const rest = () => {
    const [run] = vi.mocked(window.setTimeout).mock.calls.at(-1) ?? [];
    (run as () => void)();
  };

  it("opens and closes the review with its button", () => {
    expect(at("review-open").getAttribute("aria-pressed")).not.toBe("true");
    at("review-open").click();
    expect(at("review-open").getAttribute("aria-pressed")).toBe("true");
    expect(at("review").hidden).toBe(false);
    at("review-open").click();
    expect(at("review-open").getAttribute("aria-pressed")).toBe("false");
    expect(at("review").hidden).toBe(true);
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
    at("review-open").click();
    at("mark-reviewed").click();
    await vi.waitFor(() => expect(at("progress-text").textContent).toBe("1 of 2 reviewed"));
    expect(at("progress-bar").value).toBe(1);
  });
});
