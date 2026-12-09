import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invoke, render, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  render: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));
vi.mock("./editor", () => ({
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
  dataset = { side: "left" };
  children: FixtureElement[] = [];
  // The file list measures its pane and its rows (#469). The fixture has no
  // layout, so the list draws its first rows.
  style: Record<string, string> = {};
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
  focus() {}
  setAttribute() {}
  append(element: FixtureElement) {
    this.children.push(element);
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
  "paste-open",
  "paste-compare",
  "paste-cancel",
  "paste-form",
  "paste-base",
  "paste-head",
  "paste-status",
  "open-files",
  "pr-check",
  "rev-cancel",
] as const;
const elements = new Map<string, FixtureElement>();
function element(id: (typeof ids)[number]) {
  const entry = elements.get(id);
  if (!entry) throw Error(`missing test element ${id}`);
  return entry;
}
function file(index: number) {
  const entry = element("files").children[index]?.children[0];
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
  element("mark-reviewed").disabled = true;
  element("f-add").disabled = true;
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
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
        : query === "#files button[data-path]"
          ? element("files").children.map((row) => row.children[0])
          : [],
    createElement: () => new FixtureElement(),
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
    element("paste-open").click();
    submitPaste();

    await vi.waitFor(() => expect(element("status").textContent).toContain("pasted"));
    expect(element("mark-reviewed").disabled).toBe(true);
    expect(element("f-add").disabled).toBe(true);
    element("mark-reviewed").click();
    element("finding-form").dispatchEvent(new Event("submit", { cancelable: true }));
    expect(invoke).not.toHaveBeenCalledWith("mark_file_reviewed", expect.anything());
    expect(invoke).not.toHaveBeenCalledWith("add_review_finding", expect.anything());

    file(1).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: next.rs"));
    expect(element("mark-reviewed").disabled).toBe(false);
    element("mark-reviewed").click();
    expect(invoke).toHaveBeenCalledWith("mark_file_reviewed", { path: "next.rs" });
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
    element("paste-open").click();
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

  it("preserves the displayed repo file and lets the user correct failed input", async () => {
    file(0).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
    const baseline = invoke.getMockImplementation();
    invoke.mockImplementation((command, ...args) =>
      command === "open_text"
        ? Promise.reject(Error("invalid input"))
        : baseline?.(command, ...args),
    );
    element("paste-open").click();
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
    expect(element("paste-open").disabled).toBe(false);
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

  it("ends the comparing state once after a replace (#518)", async () => {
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
    await vi.waitFor(() => expect(element("paste-open").disabled).toBe(false));
    const second = deferOpen("next.rs");
    file(1).click();
    expect(element("paste-open").disabled).toBe(true);
    expect(element("selected").textContent).toBe("Select a file.");
    await second.finish("next.rs");
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: next.rs"));
    expect(element("paste-open").disabled).toBe(false);
    file(0).click();
    await vi.waitFor(() => expect(element("selected").textContent).toBe("Selected: old.rs"));
  });

  it("keeps the other controls off until the last open ends", async () => {
    const slow = deferOpen("old.rs");
    file(0).click();
    expect(element("paste-open").disabled).toBe(true);
    expect(element("swap").disabled).toBe(true);

    const next = deferOpen("next.rs");
    file(1).click();
    await slow.finish("old.rs");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(element("paste-open").disabled).toBe(true);

    await next.finish("next.rs");
    await vi.waitFor(() => expect(element("paste-open").disabled).toBe(false));
    expect(element("swap").disabled).toBe(false);
  });
});

describe("comparison ordering", () => {
  it("waits for the swap reply before opening a different repo file", async () => {
    element("paste-open").click();
    submitPaste();
    await vi.waitFor(() => expect(element("paste").open).toBe(false));

    const finishSwap = deferComparison("swap_sides");
    element("swap").click();
    file(1).click();
    expect(invoke).not.toHaveBeenCalledWith("open_repository_file", { path: "next.rs" });
    expect(element("paste-open").disabled).toBe(true);
    await finishSwap("swapped paste");
    await vi.waitFor(() => expect(element("paste-open").disabled).toBe(false));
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
    element("paste-open").click();
    submitPaste();
    expect(invoke).not.toHaveBeenCalledWith("open_text", expect.anything());

    await finishEncoding("encoded");
    await vi.waitFor(() => expect(element("paste-open").disabled).toBe(false));
    element("paste-open").click();
    submitPaste();
    await vi.waitFor(() => expect(element("status").textContent).toContain("pasted"));
    expect(input.disabled).toBe(true);
  });

  it("does not show a late forwarded snapshot over a new paste", async () => {
    const finishLoad = deferComparison("current_comparison");
    forwardComparison();
    element("paste-open").click();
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
      command === "open_files" ? waiting : baseline?.(command, ...args),
    );
    return { resolve, reject };
  }
  const reads = () => invoke.mock.calls.filter(([c]) => c === "current_comparison").length;

  it("asks Rust with no path, once, and disables the button while Rust works", async () => {
    const reply = deferOpenFiles();
    element("open-files").click();
    expect(element("open-files").disabled).toBe(true);
    element("open-files").click();
    const calls = invoke.mock.calls.filter(([c]) => c === "open_files");
    expect(calls).toEqual([["open_files"]]);
    reply.resolve("opened");
    await vi.waitFor(() => expect(element("open-files").disabled).toBe(false));
  });

  it("other comparison controls stay usable while the dialog is open", async () => {
    const reply = deferOpenFiles();
    element("open-files").click();
    // Other controls stay usable: the dialog is not a change of the comparison.
    expect(element("paste-open").disabled).toBe(false);
    reply.resolve("cancelled");
    await vi.waitFor(() => expect(element("open-files").disabled).toBe(false));
  });

  it("only an opened pair ends the pull request view and the rename search, and Rust's event refreshes", async () => {
    // As if a pull request is open and its rename search runs.
    const pullRequestShown = () => {
      element("pr-check").hidden = false;
      element("rev-cancel").hidden = false;
    };
    for (const outcome of ["cancelled", "error"] as const) {
      pullRequestShown();
      const reply = deferOpenFiles();
      element("open-files").click();
      if (outcome === "error") reply.reject("no");
      else reply.resolve(outcome);
      await vi.waitFor(() => expect(element("open-files").disabled).toBe(false));
      expect([outcome, element("pr-check").hidden, element("rev-cancel").hidden]).toEqual([
        outcome,
        false,
        false,
      ]);
    }
    pullRequestShown();
    const reply = deferOpenFiles();
    const before = reads();
    element("open-files").click();
    reply.resolve("opened");
    await vi.waitFor(() => expect(element("open-files").disabled).toBe(false));
    expect(element("pr-check").hidden).toBe(true);
    expect(element("rev-cancel").hidden).toBe(true);
    // The page reads the new pair when Rust says `diffy-changed`, not here too.
    expect(reads()).toBe(before);
  });

  it("a cancel changes nothing that is shown", async () => {
    const reply = deferOpenFiles();
    const shown = element("status").textContent;
    const before = reads();
    element("open-files").click();
    reply.resolve("cancelled");
    await vi.waitFor(() => expect(element("open-files").disabled).toBe(false));
    expect(element("status").textContent).toBe(shown);
    expect(reads()).toBe(before);
  });

  it("an error from Rust is shown in the status", async () => {
    const reply = deferOpenFiles();
    element("open-files").click();
    reply.reject("/tmp/missing.txt: No such file or directory");
    await vi.waitFor(() =>
      expect(element("status").textContent).toBe(
        "Diffy could not load the files: /tmp/missing.txt: No such file or directory",
      ),
    );
    expect(element("open-files").disabled).toBe(false);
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
