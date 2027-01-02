import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke, render, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  render: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./editor", () => ({
  onChangePosition: vi.fn(),
  onGoToLine: vi.fn(),
  setEditorTheme: vi.fn(),
  setCaretAnnouncer: vi.fn(),
  showComparison: render,
  showUnified: vi.fn(),
}));

class FixtureElement extends EventTarget {
  value = "";
  hidden = false;
  textContent = "";
  open = false;
  disabled = false;
  parentElement: FixtureElement | null = null;
  dataset = { side: "left" };
  classList = { add: vi.fn(), toggle: vi.fn() };
  children: FixtureElement[] = [];
  options: FixtureElement[] = [];
  // The file list measures its pane and its rows (#469). The fixture has no
  // layout, so the list draws its first rows.
  style = Object.assign({} as Record<string, string>, { setProperty: vi.fn() });
  scrollTop = 0;
  clientHeight = 0;
  getBoundingClientRect() {
    return { top: 0, height: 0 };
  }
  get lastElementChild(): FixtureElement | null {
    return this.children[this.children.length - 1] ?? null;
  }
  get firstElementChild(): FixtureElement | null {
    return this.children[0] ?? null;
  }
  showModal() {
    this.open = true;
  }
  close() {
    this.open = false;
    this.dispatchEvent(new Event("close"));
  }
  click() {
    if (!this.disabled) this.dispatchEvent(new Event("click"));
  }
  focus = vi.fn();
  setAttribute() {}
  append(...items: FixtureElement[]) {
    this.children.push(...items);
  }
  replaceChildren(...children: FixtureElement[]) {
    this.children = children;
  }
}

const ids = [
  "swap",
  "enc-left",
  "left",
  "right",
  "status",
  "explorer",
  "files",
  "selected",
  "mark-reviewed",
  "f-add",
  "finding-form",
  "paste",
  "before-paste",
  "after-paste",
  "paste-compare",
  "paste-cancel",
  "paste-form",
  "paste-base",
  "paste-head",
  "paste-status",
  "before-file",
  "after-file",
  "before-folder",
  "open-project",
  "before-chosen",
  "after-chosen",
  "start",
  "rev-cancel",
] as const;
const elements = new Map<string, FixtureElement>();
function element(id: (typeof ids)[number]) {
  const entry = elements.get(id);
  if (!entry) throw Error(`missing test element ${id}`);
  return entry;
}
function file(index: number) {
  const entry = element("files").children[index]?.firstElementChild;
  if (!entry) throw Error("missing test file");
  return entry;
}
function submitPaste() {
  element("paste-form").dispatchEvent(new Event("submit", { cancelable: true }));
}
function comparison(label: string) {
  const side = {
    label,
    encoding: "UTF-8",
    encoding_override: label === "pasted" ? null : "",
    first_error: null,
  };
  return { hunks: [], sides: [side, side], base: "base", head: "head" };
}

beforeEach(async () => {
  vi.resetModules();
  for (const id of ids) elements.set(id, new FixtureElement());
  element("enc-left").parentElement = new FixtureElement();
  element("mark-reviewed").disabled = true;
  element("f-add").disabled = true;
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: vi.fn(),
    localStorage: { getItem: vi.fn() },
    matchMedia: () => ({ matches: false, addEventListener: vi.fn() }),
  });
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: vi.fn(),
    getElementById: (id: string) => elements.get(id),
    querySelectorAll: (query: string) =>
      query === "select[data-side]"
        ? [element("enc-left")]
        : query.startsWith("#files")
          ? element("files").children.map((row) => row.firstElementChild)
          : [],
    createElement: () => new FixtureElement(),
    createElementNS: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn() },
  });
  listen.mockResolvedValue(() => undefined);
  render.mockReturnValue({
    dispose: vi.fn(),
    scrollTop: () => 0,
    setScrollTop: vi.fn(),
    setIntraline: vi.fn(),
    setDiscussionMarks: vi.fn(),
    goToLine: vi.fn(),
    state: () => ({ expanded: [], cursor: null }),
    topLine: () => null,
    scrollToLine: vi.fn(),
    setCursor: vi.fn(),
    focus: vi.fn(),
  });
  invoke.mockImplementation(async (command: string, input?: { path: string }) => {
    switch (command) {
      case "current_comparison":
        return comparison("initial");
      case "open_repository_file":
        return comparison(input?.path ?? "");
      case "open_text":
        return comparison("pasted");
      case "list_tabs":
        return { tabs: [{ id: 1, title: "initial", active: true }] };
      case "repository_files":
        return {
          files: ["old.rs", "next.rs"].map((path) => ({ path, status: "modified" })),
          total: 2,
          hidden: 0,
          generated: 0,
        };
      case "review_findings":
        return { review_key: 1, findings: [] };
      default:
        return [];
    }
  });
  await import("./main");
  await vi.waitFor(() => expect(element("files").children).toHaveLength(2));
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("paste comparison", () => {
  it("cannot review the prior repo file after displaying pasted text", async () => {
    file(0).click();
    await vi.waitFor(() => expect(element("mark-reviewed").disabled).toBe(false));
    element("before-paste").click();
    submitPaste();

    await vi.waitFor(() => expect(element("status").textContent).toContain("pasted"));
    expect(element("mark-reviewed").disabled).toBe(true);
    expect(element("f-add").disabled).toBe(true);
    element("mark-reviewed").click();
    element("finding-form").dispatchEvent(new Event("submit", { cancelable: true }));
    expect(invoke).not.toHaveBeenCalledWith("mark_file_reviewed", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("add_review_finding", expect.anything());
  });

  it("keeps the modal open while comparing, ignores duplicate submissions, and clears inputs when closed", async () => {
    const baseline = invoke.getMockImplementation();
    let resolve: (value: unknown) => void = () => {};
    const waiting = new Promise((done) => {
      resolve = done;
    });
    invoke.mockImplementation((command, ...args) =>
      command === "open_text" ? waiting : baseline?.(command, ...args),
    );
    element("before-paste").click();
    element("paste-base").value = "private base";
    element("paste-head").value = "private head";
    submitPaste();
    submitPaste();
    const cancel = new Event("cancel", { cancelable: true });
    element("paste").dispatchEvent(cancel);
    element("paste-cancel").click();
    expect(cancel.defaultPrevented).toBe(true);
    expect(element("paste").open).toBe(true);
    expect(invoke.mock.calls.filter(([command]) => command === "open_text")).toHaveLength(1);

    resolve(comparison("pasted"));
    await vi.waitFor(() => expect(element("paste").open).toBe(false));
    expect(element("paste-base").value).toBe("");
    expect(element("paste-head").value).toBe("");
  });

  it("starts at the side that the person chose", () => {
    element("after-paste").click();
    expect(element("paste-head").focus).toHaveBeenCalled();
    expect(element("paste-base").focus).not.toHaveBeenCalled();
  });

  it("preserves the displayed repo file and lets the user correct failed input", async () => {
    file(0).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
    const baseline = invoke.getMockImplementation();
    invoke.mockImplementation((command, ...args) =>
      command === "open_text"
        ? Promise.reject(Error("invalid input"))
        : baseline?.(command, ...args),
    );
    element("before-paste").click();
    element("paste-base").value = "edit me";
    submitPaste();

    await vi.waitFor(() => expect(element("paste-status").textContent).toContain("invalid input"));
    expect(element("paste").open).toBe(true);
    expect(element("paste-compare").disabled).toBe(false);
    expect(element("paste-base").value).toBe("edit me");
    expect(element("status").textContent).toContain("old.rs");
    expect(element("mark-reviewed").disabled).toBe(false);

    element("paste-cancel").click();
    expect(element("paste-base").value).toBe("");
  });
});

function deferComparison(command: string) {
  const baseline = invoke.getMockImplementation();
  let done: (value: ReturnType<typeof comparison>) => void = () => {};
  const pending = new Promise<ReturnType<typeof comparison>>((resolve) => {
    done = resolve;
  });
  invoke.mockImplementation((name, ...args) =>
    name === command ? pending : baseline?.(name, ...args),
  );
  return async (label: string) => {
    done(comparison(label));
    await pending;
  };
}

function forwardComparison() {
  const callback = listen.mock.calls.find(([name]) => name === "diffy-changed")?.[1] as
    (() => void) | undefined;
  if (!callback) throw Error("missing forward event listener");
  callback();
}

/** Hold the open of one repository file until the test finishes or fails it. */
function deferOpen(path: string) {
  const baseline = invoke.getMockImplementation();
  let finish: (value: ReturnType<typeof comparison>) => void = () => {};
  let refuse: (error: Error) => void = () => {};
  const pending = new Promise<ReturnType<typeof comparison>>((resolve, reject) => {
    finish = resolve;
    refuse = reject;
  });
  invoke.mockImplementation((name, ...args) =>
    name === "open_repository_file" && (args[0] as { path: string }).path === path
      ? pending
      : baseline?.(name, ...args),
  );
  return {
    finish: async (label: string) => {
      finish(comparison(label));
      await pending.catch(() => undefined);
    },
    refuse: async (message: string) => {
      refuse(Error(message));
      await pending.catch(() => undefined);
    },
  };
}

describe("cancel of a file open (#509)", () => {
  it("opens a file selected while another file opens, and drops the late result", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    expect(invoke).toHaveBeenCalledWith("open_repository_file", { path: "old.rs" });
    expect(file(1).disabled).toBe(false);

    file(1).click();
    expect(invoke).toHaveBeenCalledWith("open_repository_file", { path: "next.rs" });
    await vi.waitFor(() => expect(element("status").textContent).toContain("next.rs"));
    expect(element("selected").textContent).toBe("Selected: next.rs");

    await slow.finish("old.rs");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(element("status").textContent).toContain("next.rs");
    expect(element("status").textContent).not.toContain("old.rs");
    expect(element("selected").textContent).toBe("Selected: next.rs");
    expect(element("before-paste").disabled).toBe(false);
  });

  it("does not report the refusal of an open that a later file replaced", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    file(1).click();
    await vi.waitFor(() => expect(element("status").textContent).toContain("next.rs"));

    await slow.refuse("another comparison opened meanwhile");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(element("status").textContent).not.toContain("could not load");
    expect(element("status").textContent).toContain("next.rs");
  });

  it("ignores a second select of the file that opens", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    file(0).click();
    const opens = invoke.mock.calls.filter(([name]) => name === "open_repository_file");
    expect(opens).toHaveLength(1);
    await slow.finish("old.rs");
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
  });

  it("clears the selection while a file opens", async () => {
    file(1).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: next.rs"));
    const slow = deferOpen("old.rs");
    file(0).click();
    expect(element("selected").textContent).toBe("Select a file.");
    await slow.finish("old.rs");
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
  });

  it("takes no select of a file while a forwarded input waits", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    forwardComparison();
    const before = invoke.mock.calls.filter(([name]) => name === "open_repository_file").length;
    file(1).click();
    const after = invoke.mock.calls.filter(([name]) => name === "open_repository_file").length;
    expect(after).toBe(before);
    await slow.finish("old.rs");
    await vi.waitFor(() => expect(element("status").textContent).toContain("initial"));
  });

  it("reads the comparison again when the newest open fails after a replace", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    const next = deferOpen("next.rs");
    file(1).click();
    await slow.finish("old.rs");
    const reads = invoke.mock.calls.filter(([name]) => name === "current_comparison").length;
    const drawn = render.mock.calls.length;
    await next.refuse("the file is gone");
    await vi.waitFor(() =>
      expect(invoke.mock.calls.filter(([name]) => name === "current_comparison").length).toBe(
        reads + 1,
      ),
    );
    await vi.waitFor(() => expect(element("status").textContent).toContain("the file is gone"));
    expect(element("selected").textContent).toBe("Select a file.");
    // What Rust holds now is drawn, under the error.
    await vi.waitFor(() => expect(render.mock.calls.length).toBeGreaterThan(drawn));
  });

  it("ends the comparing state once after a replace (#525)", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    const next = deferOpen("next.rs");
    file(1).click();
    await slow.finish("old.rs");
    await next.finish("next.rs");
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: next.rs"));
    // A later change starts and ends the comparing state once. If the replace
    // had started it twice, the status would stay "Comparing…" after it.
    const finishSwap = deferComparison("swap_sides");
    element("swap").click();
    await finishSwap("swapped");
    await new Promise((resolve) => setTimeout(resolve, 450));
    expect(element("status").textContent).not.toBe("Comparing…");
    expect(element("status").textContent).toContain("swapped");
  });

  it("turns the file rows off while a forwarded input waits", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    expect(file(1).disabled).toBe(false);
    forwardComparison();
    expect(file(1).disabled).toBe(true);
    await slow.finish("old.rs");
    await vi.waitFor(() => expect(file(1).disabled).toBe(false));
  });

  it("builds the file rows off while a forwarded input waits (#518)", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    const before = file(1);
    forwardComparison();
    // The forwarded input lists the files again; the rows are built anew.
    await vi.waitFor(() => expect(file(1)).not.toBe(before));
    expect(file(1).disabled).toBe(true);
    await slow.finish("old.rs");
    await vi.waitFor(() => expect(file(1).disabled).toBe(false));
  });

  it("shows the error of a failed newest open at once", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    const next = deferOpen("next.rs");
    file(1).click();
    await slow.finish("old.rs");
    const read = deferComparison("current_comparison");
    await next.refuse("the file is gone");
    await vi.waitFor(() => expect(element("status").textContent).toContain("the file is gone"));
    await read("initial");
    await vi.waitFor(() => expect(element("status").textContent).toContain("the file is gone"));
  });

  it("opens files one after another", async () => {
    const first = deferOpen("old.rs");
    file(0).click();
    await first.finish("old.rs");
    await vi.waitFor(() => expect(element("before-paste").disabled).toBe(false));
    const second = deferOpen("next.rs");
    file(1).click();
    expect(element("before-paste").disabled).toBe(true);
    expect(element("selected").textContent).toBe("Select a file.");
    await second.finish("next.rs");
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: next.rs"));
    expect(element("before-paste").disabled).toBe(false);
    file(0).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
  });

  it("keeps the other controls off until the last open ends", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    expect(element("before-paste").disabled).toBe(true);
    expect(element("swap").disabled).toBe(true);

    const next = deferOpen("next.rs");
    file(1).click();
    await slow.finish("old.rs");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(element("before-paste").disabled).toBe(true);

    await next.finish("next.rs");
    await vi.waitFor(() => expect(element("before-paste").disabled).toBe(false));
    expect(element("swap").disabled).toBe(false);
  });
});

describe("comparison ordering", () => {
  it("waits for the swap reply before opening a different repo file", async () => {
    element("before-paste").click();
    submitPaste();
    await vi.waitFor(() => expect(element("paste").open).toBe(false));

    const finishSwap = deferComparison("swap_sides");
    element("swap").click();
    file(1).click();
    expect(invoke).not.toHaveBeenCalledWith("open_repository_file", { path: "next.rs" });
    expect(element("before-paste").disabled).toBe(true);
    await finishSwap("swapped paste");
    await vi.waitFor(() => expect(element("before-paste").disabled).toBe(false));
    file(1).click();
    await vi.waitFor(() => expect(element("status").textContent).toContain("next.rs"));
    expect(element("selected").textContent).toBe("Selected: next.rs");
  });

  it("blocks a paste while an earlier encoding change is still pending", async () => {
    const input = element("enc-left");
    expect(input.disabled).toBe(false);
    const finishEncoding = deferComparison("select_encoding");
    input.value = "windows-1252";
    input.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("select_encoding", {
      side: "left",
      label: "windows-1252",
    });
    element("before-paste").click();
    submitPaste();
    expect(invoke).not.toHaveBeenCalledWith("open_text", expect.anything());

    await finishEncoding("encoded");
    await vi.waitFor(() => expect(element("before-paste").disabled).toBe(false));
    element("before-paste").click();
    submitPaste();
    await vi.waitFor(() => expect(element("status").textContent).toContain("pasted"));
  });

  it("offers the encoding only when it is not the usual one", async () => {
    const shows = async (changes: object): Promise<boolean> => {
      const c = comparison("a.rs");
      const answer = { ...c, sides: c.sides.map((side) => ({ ...side, ...changes })), ...changes };
      const backend = invoke.getMockImplementation();
      invoke.mockImplementation(async (command: string) =>
        command === "swap_sides" ? answer : ((await backend?.(command)) as unknown),
      );
      element("swap").click();
      await vi.waitFor(() => expect(element("swap").disabled).toBe(false));
      return element("enc-left").parentElement?.hidden === false;
    };
    expect(await shows({})).toBe(false);
    expect(await shows({ encoding: "UTF-16LE" })).toBe(true);
    expect(await shows({ encoding_override: "windows-1252" })).toBe(true);
    expect(await shows({ first_error: 3 })).toBe(true);
    expect(await shows({ notice: "This is a binary file." })).toBe(true);
    expect(await shows({ notice: "This is an image.", images: [null, null] })).toBe(false);
    expect(await shows({ encoding_override: null })).toBe(false);
  });

  it("does not show a late forwarded snapshot over a new paste", async () => {
    const finishLoad = deferComparison("current_comparison");
    forwardComparison();
    element("before-paste").click();
    submitPaste();
    await vi.waitFor(() => expect(element("status").textContent).toContain("pasted"));

    await finishLoad("earlier snapshot");
    await new Promise<void>((resolve) => setTimeout(resolve, 0));
    expect(element("status").textContent).toContain("pasted");
    expect(element("mark-reviewed").disabled).toBe(true);
  });

  it("reads the settled Rust comparison when forwarding arrives during a mutation", async () => {
    const finishSwap = deferComparison("swap_sides");
    invoke.mockClear();
    element("swap").click();
    forwardComparison();
    expect(invoke).not.toHaveBeenCalledWith("current_comparison");

    await finishSwap("swapped old comparison");
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith("current_comparison"));
    await vi.waitFor(() => expect(element("status").textContent).toContain("initial"));
  });
});

describe("open files", () => {
  function deferOpenFiles() {
    const baseline = invoke.getMockImplementation();
    let resolve: (value: unknown) => void = () => {};
    let reject: (reason: unknown) => void = () => {};
    const waiting = new Promise((done, fail) => {
      resolve = done;
      reject = fail;
    });
    invoke.mockImplementation((command, ...args) =>
      command === "choose_side" ? waiting : baseline?.(command, ...args),
    );
    return { resolve, reject };
  }
  const reads = () => invoke.mock.calls.filter(([c]) => c === "current_comparison").length;

  it("asks Rust with no path, once, and disables the button while Rust works", async () => {
    const reply = deferOpenFiles();
    element("before-file").click();
    expect(element("before-file").disabled).toBe(true);
    element("before-file").click();
    const calls = invoke.mock.calls.filter(([c]) => c === "choose_side");
    expect(calls).toEqual([["choose_side", { side: "before", folder: false, keep: false }]]);
    reply.resolve({ state: "opened" });
    await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
  });

  it("other comparison controls stay usable while the dialog is open", async () => {
    const reply = deferOpenFiles();
    element("before-file").click();
    // Other controls stay usable: the dialog is not a change of the comparison.
    expect(element("before-paste").disabled).toBe(false);
    reply.resolve({ state: "cancelled" });
    await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
  });

  it("only an opened pair ends the rename search, and Rust's event refreshes", async () => {
    // As if a rename search runs.
    const searchShown = () => {
      element("rev-cancel").hidden = false;
    };
    for (const outcome of ["cancelled", "error"] as const) {
      searchShown();
      const reply = deferOpenFiles();
      element("before-file").click();
      if (outcome === "error") reply.reject("no");
      else reply.resolve({ state: outcome });
      await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
      expect([outcome, element("rev-cancel").hidden]).toEqual([outcome, false]);
    }
    searchShown();
    const reply = deferOpenFiles();
    const before = reads();
    element("before-file").click();
    reply.resolve({ state: "opened" });
    await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
    expect(element("rev-cancel").hidden).toBe(true);
    // The page reads the new pair when Rust says `diffy-changed`, not here too.
    expect(reads()).toBe(before);
  });

  it("shows the side that waits, and asks for the other one", async () => {
    element("start").hidden = false;
    const first = deferOpenFiles();
    element("before-file").click();
    first.resolve({ state: "waiting", name: "a\u202Etxt" });
    await vi.waitFor(() => expect(element("before-chosen").textContent).toBe("a[U+202E]txt"));
    expect(element("after-chosen").textContent).toBe("");
    expect(element("after-file").focus).toHaveBeenCalled();
    // A folder does not compare with a file: the newer choice is the one that waits.
    const second = deferOpenFiles();
    element("before-folder").click();
    expect(invoke).toHaveBeenLastCalledWith("choose_side", {
      side: "before",
      folder: true,
      keep: true,
    });
    second.reject("no");
    await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
    expect(element("before-chosen").textContent).toBe("a[U+202E]txt");
    const third = deferOpenFiles();
    element("after-file").click();
    third.resolve({ state: "waiting", name: "b" });
    await vi.waitFor(() => expect(element("after-chosen").textContent).toBe("b"));
    expect(element("before-chosen").textContent).toBe("");
  });

  it("forgets the side that waits when a comparison shows", async () => {
    element("start").hidden = false;
    const reply = deferOpenFiles();
    element("before-file").click();
    reply.resolve({ state: "waiting", name: "a" });
    await vi.waitFor(() => expect(element("before-chosen").textContent).toBe("a"));
    forwardComparison();
    await vi.waitFor(() => expect(element("before-chosen").textContent).toBe(""));
    element("after-file").click();
    expect(invoke).toHaveBeenLastCalledWith("choose_side", {
      side: "after",
      folder: false,
      keep: false,
    });
  });

  it("opens a project with no path from the page, one dialog at a time", async () => {
    const baseline = invoke.getMockImplementation();
    let answer: (value: unknown) => void = () => {};
    const waiting = new Promise((done) => {
      answer = done;
    });
    invoke.mockImplementation((command, ...args) =>
      command === "open_project" ? waiting : baseline?.(command, ...args),
    );
    element("rev-cancel").hidden = false;
    element("open-project").click();
    expect(element("open-project").disabled).toBe(true);
    expect(element("before-file").disabled).toBe(true);
    element("open-project").click();
    expect(invoke.mock.calls.filter(([c]) => c === "open_project")).toEqual([["open_project"]]);
    answer({ state: "opened" });
    await vi.waitFor(() => expect(element("open-project").disabled).toBe(false));
    // The search for renames of the tab that went away is over.
    expect(element("rev-cancel").hidden).toBe(true);
  });

  it("a folder that is no project gives its error, and the focus stays", async () => {
    const baseline = invoke.getMockImplementation();
    invoke.mockImplementation((command, ...args) =>
      command === "open_project"
        ? Promise.reject(new Error("notes is not in a Git repository"))
        : baseline?.(command, ...args),
    );
    element("open-project").click();
    await vi.waitFor(() =>
      expect(element("status").textContent).toContain(
        "Diffy could not load the project: Error: notes is not in a Git repository",
      ),
    );
    expect(element("open-project").disabled).toBe(false);
    expect(element("open-project").focus).toHaveBeenCalled();
  });

  it("a cancel changes nothing that is shown", async () => {
    const reply = deferOpenFiles();
    const shown = element("status").textContent;
    const before = reads();
    element("before-file").click();
    reply.resolve({ state: "cancelled" });
    await vi.waitFor(() => expect(element("before-file").disabled).toBe(false));
    expect(element("status").textContent).toBe(shown);
    expect(reads()).toBe(before);
  });

  it("an error from Rust is shown in the status", async () => {
    const reply = deferOpenFiles();
    element("before-file").click();
    reply.reject("/tmp/missing.txt: No such file or directory");
    await vi.waitFor(() =>
      expect(element("status").textContent).toBe(
        "Diffy could not load the files: /tmp/missing.txt: No such file or directory",
      ),
    );
    expect(element("before-file").disabled).toBe(false);
  });
});

// #475: Rust can take long to compute a large comparison. The page says so,
// but a fast comparison does not flash the message.
describe("comparison progress", () => {
  function deferSwap() {
    const baseline = invoke.getMockImplementation();
    let resolve: (value: unknown) => void = () => {};
    const reply = new Promise((done) => {
      resolve = done;
    });
    invoke.mockImplementation((command: string, ...args: unknown[]) =>
      command === "swap_sides" ? reply : baseline?.(command, ...args),
    );
    return { resolve };
  }

  it("a slow comparison says that it is comparing, and the result replaces it", async () => {
    await vi.waitFor(() => expect(element("status").textContent).toContain("initial"));
    const reply = deferSwap();
    element("swap").click();
    await vi.waitFor(() => expect(element("status").textContent).toBe("Comparing…"));
    reply.resolve(comparison("swapped"));
    await vi.waitFor(() => expect(element("status").textContent).toContain("swapped"));
  });

  it("a comparison that ends with no result puts back the status that was shown", async () => {
    await vi.waitFor(() => expect(element("status").textContent).toContain("initial"));
    const shown = element("status").textContent;
    const reply = deferSwap();
    element("swap").click();
    await vi.waitFor(() => expect(element("status").textContent).toBe("Comparing…"));
    reply.resolve(null);
    await vi.waitFor(() => expect(element("status").textContent).toBe(shown));
  });

  it("a fast comparison does not show the message", async () => {
    await vi.waitFor(() => expect(element("status").textContent).toContain("initial"));
    const reply = deferSwap();
    element("swap").click();
    reply.resolve(comparison("swapped"));
    await vi.waitFor(() => expect(element("status").textContent).toContain("swapped"));
    // A timer that started with the change must not write the message later.
    await new Promise((done) => setTimeout(done, 400));
    expect(element("status").textContent).toContain("swapped");
  });
});
