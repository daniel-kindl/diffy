import { afterEach, describe, expect, it, vi } from "vitest";

// The page and diffy.toml (A-02): the old values of the browser storage move
// once, and a profile does not change the settings. The page runs with a fake
// document and a fake backend, as in paste.test.ts.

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
  open = false;
  disabled = false;
  checked = false;
  dataset: Record<string, string> = { side: "left" };
  name = "";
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
  getBoundingClientRect() {
    return { top: 0, height: 0 };
  }
  showModal() {
    this.open = true;
  }
  close() {
    this.open = false;
  }
  click() {
    if (!this.disabled) this.dispatchEvent(new Event("click"));
  }
  focus() {}
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  removeAttribute() {}
  add(option: FixtureElement) {
    this.options.push(option);
  }
  append(element: FixtureElement) {
    this.children.push(element);
  }
  replaceChildren(...children: FixtureElement[]) {
    this.children = children;
    this.options = children;
  }
}

const elements = new Map<string, FixtureElement>();
function element(id: string): FixtureElement {
  let entry = elements.get(id);
  if (!entry) {
    entry = new FixtureElement();
    elements.set(id, entry);
  }
  return entry;
}

let radios: FixtureElement[] = [];
let resets: FixtureElement[] = [];

const SETTINGS = {
  settings: {
    theme: "system",
    view: "side_by_side",
    context_lines: 3,
    intraline: "word",
    generated_globs: ["saved/**"],
    check_updates: true,
    log_level: "info",
  },
  warnings: [],
};

/** Load the page with `stored` in the browser storage. `kept` is the answer
 * of Rust to the move of these values. */
async function start(stored: Record<string, string>, kept: boolean) {
  vi.resetModules();
  elements.clear();
  for (const id of ["globs", "profile-select", "intraline-mode", "settings-status", "status"])
    element(id);
  for (const id of ["settings", "settings-open", "settings-context", "settings-context-error"])
    element(id);
  for (const id of ["settings-dialog-status", "settings-data-mode", "settings-data-path"])
    element(id);
  radios = ["system", "light", "dark"].map((value) => {
    const radio = new FixtureElement("", value);
    radio.name = "settings-theme";
    return radio;
  });
  resets = ["appearance", "view", "app"].map((section) => {
    const button = new FixtureElement();
    button.dataset = { section };
    return button;
  });
  const removeItem = vi.fn();
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: vi.fn(),
    localStorage: { getItem: (key: string) => stored[key] ?? null, removeItem },
    matchMedia: () => ({ matches: false, addEventListener: vi.fn() }),
  });
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: vi.fn(),
    readyState: "complete",
    getElementById: (id: string) => elements.get(id),
    querySelectorAll: (query: string) =>
      query === 'input[name="settings-theme"]' ? radios : query === ".settings-reset" ? resets : [],
    createElement: () => new FixtureElement(),
    documentElement: { removeAttribute: vi.fn(), setAttribute: vi.fn() },
  });
  listen.mockResolvedValue(() => undefined);
  invoke.mockImplementation(async (command: string) => {
    switch (command) {
      case "import_browser_settings":
        return kept;
      case "get_settings":
      case "change_settings":
        return SETTINGS;
      case "apply_profile":
        return {
          comparison: null,
          intraline: "off",
          collapse: true,
          context_lines: 3,
          show_generated: false,
          generated_globs: ["profile/**"],
        };
      case "list_tabs":
        return { tabs: [] };
      case "list_profiles":
        return [{ name: "strict" }];
      case "data_folder":
        return { mode: "portable", path: "/apps/diffy-data" };
      default:
        return null;
    }
  });
  await import("./main");
  await vi.waitFor(() => expect(element("globs").value).toBe("saved/**"));
  return { removeItem };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("settings of the page", () => {
  it("forgets the old browser values only when Rust kept them", async () => {
    const stored = { "diffy.theme": "dark", "diffy.generatedGlobs": "dist/**" };
    const { removeItem } = await start(stored, true);
    expect(invoke).toHaveBeenCalledWith("import_browser_settings", {
      old: { theme: "dark", generated_globs: ["dist/**"] },
    });
    expect(removeItem.mock.calls.map((c) => c[0]).sort()).toEqual([
      "diffy.generatedGlobs",
      "diffy.intraline",
      "diffy.theme",
    ]);

    const again = await start(stored, false);
    expect(again.removeItem).not.toHaveBeenCalled();
  });

  it("does not move anything when the storage has no old value", async () => {
    const { removeItem } = await start({}, true);
    expect(invoke).not.toHaveBeenCalledWith("import_browser_settings", expect.anything());
    expect(removeItem).not.toHaveBeenCalled();
  });

  it("does not save the patterns of a profile as a setting", async () => {
    await start({}, true);
    const select = element("profile-select");
    select.value = "strict";
    select.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(element("globs").value).toBe("profile/**"));
    expect(invoke).toHaveBeenCalledWith("apply_profile", { name: "strict" });
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
  });
});

describe("settings dialog", () => {
  it("opens with the saved settings and the data folder", async () => {
    await start({}, true);
    element("settings-open").click();
    expect(element("settings").open).toBe(true);
    expect(element("settings-context").value).toBe("3");
    expect(radios.find((r) => r.checked)?.value).toBe("system");
    await vi.waitFor(() =>
      expect(element("settings-data-path").textContent).toBe("/apps/diffy-data"),
    );
    expect(element("settings-data-mode").textContent).toContain("Portable");
  });

  it("saves a field at once", async () => {
    await start({}, true);
    element("settings-open").click();
    const dark = radios[2] as FixtureElement;
    dark.checked = true;
    dark.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { theme: "dark" } });
  });

  it("shows a value that is not valid next to its field and does not save it", async () => {
    await start({}, true);
    element("settings-open").click();
    const context = element("settings-context");
    context.value = "99";
    context.dispatchEvent(new Event("change"));
    expect(element("settings-context-error").textContent).toBe(
      "Enter a whole number from 0 to 50.",
    );
    expect(context.attributes["aria-invalid"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    context.value = "5";
    context.dispatchEvent(new Event("change"));
    expect(element("settings-context-error").textContent).toBe("");
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { context_lines: 5 } });
  });

  it("resets a section only after a second press", async () => {
    await start({}, true);
    element("settings-open").click();
    const view = resets[1] as FixtureElement;
    const now = vi.spyOn(performance, "now");
    now.mockReturnValue(1000);
    view.click();
    expect(view.attributes["aria-pressed"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    now.mockReturnValue(2000);
    view.click();
    expect(invoke).toHaveBeenCalledWith("change_settings", {
      change: { view: "side_by_side", context_lines: 3, intraline: "word", generated_globs: [] },
    });
    expect(view.attributes["aria-pressed"]).toBe("false");
    now.mockRestore();
  });
});
