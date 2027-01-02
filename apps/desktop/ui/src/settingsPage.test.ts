import { afterEach, describe, expect, it, vi } from "vitest";

// The page and diffy.toml (A-02): the old values of the browser storage move
// once, and a profile does not change the settings. The page runs with a fake
// document and a fake backend, as in paste.test.ts.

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
  open = false;
  disabled = false;
  checked = false;
  dataset: Record<string, string> = { side: "left" };
  name = "";
  attributes: Record<string, string> = {};
  children: FixtureElement[] = [];
  options: FixtureElement[] = [];
  style = Object.assign({} as Record<string, string>, { setProperty: vi.fn() });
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
  focus = vi.fn();
  setAttribute(name: string, value: string) {
    this.attributes[name] = value;
  }
  removeAttribute() {}
  /** A part of the page around this one that is hidden. */
  hiddenPart: object | null = null;
  closest() {
    return this.hiddenPart;
  }
  getAttribute(name: string) {
    return this.attributes[name] ?? null;
  }
  add(option: FixtureElement) {
    this.options.push(option);
  }
  append(...elements: FixtureElement[]) {
    this.children.push(...elements);
  }
  querySelector(): FixtureElement | null {
    return this.children.find((child) => child.attributes["class"] === "menu-keys") ?? null;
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
let tabs: FixtureElement[] = [];
/** A button of the bar and one of the menu, with the keys of an action. */
let named: FixtureElement[] = [];
let layouts: FixtureElement[] = [];
let shows: FixtureElement[] = [];
let links: FixtureElement[] = [];
let writeText = vi.fn();
let timers: (() => void)[] = [];
const runTimers = () => {
  for (const run of timers.splice(0)) run();
};
const ABOUT_IDS = [
  "about",
  "about-open",
  "about-version",
  "about-kind",
  "about-commit",
  "about-date",
  "about-os",
  "about-channel",
  "about-paths",
  "about-data-mode",
  "about-data-error",
  "about-path-folder",
  "about-path-database",
  "about-path-settings",
  "about-path-log",
  "about-status",
  "about-copy",
  "about-update-check",
  "about-update-status",
  "news",
  "news-open",
  "news-versions",
  "notice",
];
const COMMIT = "0123456789abcdef0123456789abcdef01234567";
const ABOUT = {
  build: { version: "0.1.0", commit: COMMIT, date: "2026-12-10", kind: "local" },
  os: "windows",
  arch: "x86_64",
  channel: "prerelease",
  channel_note: null,
  data: {
    Ok: {
      mode: "portable",
      folder: "C:\\Apps\\diffy-data",
      database: "C:\\Apps\\diffy-data\\diffy.db",
      settings: "C:\\Apps\\diffy-data\\diffy.toml",
      log: "C:\\Apps\\diffy-data\\diffy.log",
    },
  },
};
let root = { removeAttribute: vi.fn(), setAttribute: vi.fn() };
let keydown: ((e: KeyboardEvent) => void) | undefined;
// change_settings refuses a change that has this key, as Rust refuses a
// pattern that is not valid.
let refused: string | undefined;
// Whether this is the first start after an update.
let updated = false;
const refusal = "The pattern [ is not valid.";

const SETTINGS = {
  settings: {
    theme: "system",
    view: "side_by_side",
    context_lines: 3,
    intraline: "word",
    wrap: "always",
    generated_globs: ["saved/**"],
    check_updates: true,
    log_level: "info",
  },
  warnings: [],
};

let settings: object = SETTINGS.settings;

/** Load the page with `stored` in the browser storage. `kept` is the answer
 * of Rust to the move of these values. */
async function start(stored: Record<string, string>, kept: boolean) {
  vi.resetModules();
  elements.clear();
  for (const id of ["globs", "profile-select", "settings-status", "status"]) element(id);
  for (const id of [
    "settings",
    "settings-open",
    "settings-tabs",
    "settings-comparison",
    "settings-files",
    "settings-shortcuts",
    "settings-app",
    "settings-reset",
    "shortcut-rows",
    "swap",
    "comparison-close",
    "context-lines-error",
    "list-width",
    "list-width-error",
    "whitespace-mode",
    "ignore-blank",
    "ignore-cr",
    "all-lines",
    "wrap-mode",
    "wrap-indent",
  ])
    element(id);
  for (const id of [
    "settings-dialog-status",
    "settings-data-error",
    "settings-data-show",
    "settings-data-path",
  ])
    element(id);
  for (const id of ["context-lines", "globs-error", "settings-updates"]) element(id);
  for (const id of ["settings-log", "intraline-mode"]) element(id);
  root = { removeAttribute: vi.fn(), setAttribute: vi.fn() };
  layouts = ["side_by_side", "unified"].map((value) => {
    const radio = new FixtureElement("", value);
    radio.name = "view-mode";
    return radio;
  });
  keydown = undefined;
  timers = [];
  for (const id of ABOUT_IDS) element(id);
  shows = ["folder", "database", "settings", "log"].map((place) => {
    const button = new FixtureElement();
    button.dataset = { place };
    return button;
  });
  links = ["repository", "release_notes", "issues", "license", "notices"].map((link) => {
    const button = new FixtureElement();
    button.dataset = { link };
    return button;
  });
  writeText = vi.fn(async () => undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  radios = ["system", "light", "dark"].map((value) => {
    const radio = new FixtureElement("", value);
    radio.name = "settings-theme";
    return radio;
  });
  tabs = ["comparison", "files", "shortcuts", "app"].map((section) => {
    const button = new FixtureElement();
    button.dataset = { section };
    return button;
  });
  named = ["swap_sides", "add_finding"].map((shortcut) => {
    const button = new FixtureElement();
    button.dataset = { shortcut };
    button.attributes["aria-label"] = "Swap sides";
    return button;
  });
  const inMenu = new FixtureElement();
  inMenu.attributes["class"] = "menu-keys";
  named[1]?.append(inMenu);
  const removeItem = vi.fn();
  vi.stubGlobal("window", {
    addEventListener: vi.fn(),
    clearTimeout: vi.fn(),
    setTimeout: (run: () => void) => timers.push(run),
    localStorage: { getItem: (key: string) => stored[key] ?? null, removeItem },
    matchMedia: () => ({ matches: false, addEventListener: vi.fn() }),
  });
  vi.stubGlobal("Option", FixtureElement);
  vi.stubGlobal("document", {
    addEventListener: (type: string, handler: (e: KeyboardEvent) => void) => {
      if (type === "keydown") keydown = handler;
    },
    readyState: "complete",
    getElementById: (id: string) => elements.get(id),
    querySelector: () => null,
    querySelectorAll: (query: string) =>
      query === 'input[name="settings-theme"]'
        ? radios
        : query === 'input[name="view-mode"]'
          ? layouts
          : query === "[data-shortcut]"
            ? named
            : query === "#settings-tabs [data-section]"
              ? tabs
              : query === ".about-show"
                ? shows
                : query === ".about-link"
                  ? links
                  : [],
    createElement: () => new FixtureElement(),
    createElementNS: () => new FixtureElement(),
    documentElement: root,
  });
  listen.mockResolvedValue(() => undefined);
  invoke.mockImplementation(async (command: string, args?: { change?: object }) => {
    switch (command) {
      case "import_browser_settings":
        return kept;
      case "change_settings":
        if (refused && args?.change && refused in args.change) throw refusal;
        return SETTINGS;
      case "get_settings":
        return { settings, warnings: [] };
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
      case "about":
        return ABOUT;
      case "update_installed":
        return updated;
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
  refused = undefined;
  updated = false;
  settings = SETTINGS.settings;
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
    expect(element("context-lines").value).toBe("3");
    expect(radios.find((r) => r.checked)?.value).toBe("system");
    await vi.waitFor(() =>
      expect(element("settings-data-path").textContent).toBe("/apps/diffy-data"),
    );
    expect(element("settings-data-error").textContent).toBe("");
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
    const context = element("context-lines");
    context.value = "99";
    context.dispatchEvent(new Event("change"));
    expect(element("context-lines-error").textContent).toBe("Enter a whole number from 0 to 50.");
    expect(context.attributes["aria-invalid"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    context.value = "5";
    context.dispatchEvent(new Event("change"));
    expect(element("context-lines-error").textContent).toBe("");
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { context_lines: 5 } });
  });

  it("changes the width of the file list without a drag", async () => {
    await start({}, true);
    element("settings-open").click();
    const width = element("list-width");
    expect(width.value).toBe("288");
    width.value = "219";
    width.dispatchEvent(new Event("change"));
    expect(width.attributes["aria-invalid"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    width.value = "400";
    width.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { list_width: 400 } });
  });

  it("resets the part that shows, only after a second press", async () => {
    await start({}, true);
    element("settings-open").click();
    const reset = element("settings-reset");
    const now = vi.spyOn(performance, "now");
    now.mockReturnValue(1000);
    reset.click();
    expect(reset.dataset["armed"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    now.mockReturnValue(2000);
    reset.click();
    expect(invoke).toHaveBeenCalledWith("change_settings", {
      change: {
        view: "side_by_side",
        wrap: "always",
        wrap_indent: true,
        all_lines: false,
        context_lines: 3,
        intraline: "word",
        whitespace: "exact",
        ignore_blank_lines: false,
        ignore_cr: false,
      },
    });
    expect(reset.dataset["armed"]).toBe("false");
    now.mockRestore();
  });

  it("does not reset another part with the second press", async () => {
    await start({}, true);
    element("settings-open").click();
    const reset = element("settings-reset");
    const now = vi.spyOn(performance, "now");
    now.mockReturnValue(1000);
    reset.click();
    tabs[3]?.click();
    expect(reset.dataset["armed"]).toBe("false");
    now.mockReturnValue(2000);
    reset.click();
    expect(reset.dataset["armed"]).toBe("true");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    now.mockRestore();
  });

  it("shows one part, and the arrow keys go to the next one", async () => {
    await start({}, true);
    element("settings-open").click();
    const shown = () =>
      ["comparison", "files", "shortcuts", "app"].filter(
        (part) => !element(`settings-${part}`).hidden,
      );
    const press = (key: string) =>
      element("settings-tabs").dispatchEvent(Object.assign(new Event("keydown"), { key }));
    expect(shown()).toEqual(["comparison"]);
    expect(tabs[0]?.focus).toHaveBeenCalled();
    press("ArrowDown");
    expect(shown()).toEqual(["files"]);
    expect(tabs[1]?.focus).toHaveBeenCalled();
    expect(tabs.map((tab) => tab.attributes["aria-selected"])).toEqual([
      "false",
      "true",
      "false",
      "false",
    ]);
    press("End");
    expect(shown()).toEqual(["app"]);
    press("ArrowDown");
    expect(shown()).toEqual(["comparison"]);
    press("ArrowUp");
    expect(shown()).toEqual(["app"]);
    press("Home");
    expect(shown()).toEqual(["comparison"]);
    // In a narrow window the tabs are a row.
    press("ArrowRight");
    expect(shown()).toEqual(["files"]);
    press("ArrowLeft");
    expect(shown()).toEqual(["comparison"]);
  });

  it("keeps how the lines are compared as a setting", async () => {
    await start({}, true);
    element("settings-open").click();
    const whitespace = element("whitespace-mode");
    whitespace.value = "trailing";
    whitespace.dispatchEvent(new Event("change"));
    await vi.waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("change_settings", {
        change: { whitespace: "trailing" },
      }),
    );
    for (const [id, command, key] of [
      ["ignore-blank", "select_ignore_blank_lines", "ignore_blank_lines"],
      ["ignore-cr", "select_ignore_cr", "ignore_cr"],
    ] as const) {
      await vi.waitFor(() => expect(element(id).disabled).toBe(false));
      element(id).checked = true;
      element(id).dispatchEvent(new Event("change"));
      await vi.waitFor(() =>
        expect(invoke).toHaveBeenCalledWith("change_settings", { change: { [key]: true } }),
      );
      expect(invoke).toHaveBeenCalledWith(command, { ignore: true });
    }
    element("all-lines").checked = true;
    element("all-lines").dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { all_lines: true } });
    element("wrap-indent").checked = false;
    element("wrap-indent").dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { wrap_indent: false } });
    element("wrap-mode").value = "never";
    element("wrap-mode").dispatchEvent(new Event("change"));
    expect(element("wrap-indent").disabled).toBe(true);
  });

  it("indents wrapped lines again after a reset", async () => {
    await start({}, true);
    element("settings-open").click();
    element("wrap-indent").checked = false;
    element("wrap-indent").dispatchEvent(new Event("change"));
    const now = vi.spyOn(performance, "now");
    for (const time of [1000, 2000]) {
      now.mockReturnValue(time);
      element("settings-reset").click();
    }
    await vi.waitFor(() => expect(element("settings-reset").dataset["armed"]).toBe("false"));
    await vi.waitFor(() => expect(element("wrap-indent").checked).toBe(true));
    now.mockRestore();
  });

  it("shows the defaults of the whitespace after a reset with nothing open", async () => {
    await start({}, true);
    element("settings-open").click();
    const whitespace = element("whitespace-mode");
    whitespace.value = "all";
    const now = vi.spyOn(performance, "now");
    for (const time of [1000, 2000]) {
      now.mockReturnValue(time);
      element("settings-reset").click();
    }
    await vi.waitFor(() => expect(whitespace.value).toBe("exact"));
    now.mockRestore();
  });

  it("goes back to the settings when the profile is None", async () => {
    await start({}, true);
    const select = element("profile-select");
    select.value = "strict";
    select.dispatchEvent(new Event("change"));
    await vi.waitFor(() => expect(select.disabled).toBe(false));
    select.value = "";
    select.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("apply_profile", { name: null });
  });

  it("opens with Ctrl+, from anywhere in the page", async () => {
    await start({}, true);
    const preventDefault = vi.fn();
    keydown?.({
      key: ",",
      ctrlKey: true,
      metaKey: false,
      altKey: false,
      shiftKey: false,
      preventDefault,
      stopPropagation: vi.fn(),
    } as unknown as KeyboardEvent);
    expect(preventDefault).toHaveBeenCalled();
    expect(element("settings").open).toBe(true);
    element("settings").open = false;
    keydown?.({
      key: ",",
      ctrlKey: false,
      metaKey: false,
      altKey: false,
      shiftKey: false,
      preventDefault,
      stopPropagation: vi.fn(),
    } as unknown as KeyboardEvent);
    expect(element("settings").open).toBe(false);
  });

  it("saves the layout, the update check and the log level", async () => {
    await start({}, true);
    element("settings-open").click();
    const unified = layouts[1] as FixtureElement;
    unified.checked = true;
    unified.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { view: "unified" } });
    const updates = element("settings-updates");
    updates.checked = false;
    updates.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { check_updates: false } });
    const log = element("settings-log");
    log.value = "debug";
    log.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { log_level: "debug" } });
  });

  it("shows a pattern that Rust refuses next to the patterns field", async () => {
    await start({}, true);
    element("settings-open").click();
    refused = "generated_globs";
    const globs = element("globs");
    globs.value = "[";
    globs.dispatchEvent(new Event("input"));
    runTimers();
    await vi.waitFor(() => expect(element("globs-error").textContent).toBe(refusal));
    expect(globs.attributes["aria-invalid"]).toBe("true");
    expect(element("settings-dialog-status").textContent).toBe("");
    // The next time, the field has the patterns that are saved.
    element("settings").open = false;
    element("settings-open").click();
    expect(globs.value).toBe("saved/**");
    expect(element("globs-error").textContent).toBe("");
  });

  it("keeps the view of the open comparison when another part resets", async () => {
    await start({}, true);
    element("settings-open").click();
    const lines = element("context-lines");
    lines.value = "10";
    lines.dispatchEvent(new Event("change"));
    const now = vi.spyOn(performance, "now");
    const press = async (part: number) => {
      tabs[part]?.click();
      for (const time of [1000, 2000]) {
        now.mockReturnValue(time);
        element("settings-reset").click();
      }
      await vi.waitFor(() =>
        expect(element("settings-dialog-status").textContent).toContain("defaults"),
      );
    };
    await press(1);
    expect(lines.value).toBe("10");
    await press(2);
    expect(lines.value).toBe("10");
    await press(3);
    expect(lines.value).toBe("10");
    expect(invoke).not.toHaveBeenCalledWith("apply_profile", expect.anything());
    // The open comparison gets the defaults too, also when it has a profile.
    element("profile-select").value = "strict";
    await press(0);
    await vi.waitFor(() => expect(lines.value).toBe("3"));
    expect(invoke).toHaveBeenCalledWith("apply_profile", { name: null });
    expect(element("profile-select").value).toBe("");
    now.mockRestore();
  });

  it("applies each change to the open page at once", async () => {
    await start({}, true);
    element("settings-open").click();
    const dark = radios[2] as FixtureElement;
    dark.checked = true;
    dark.dispatchEvent(new Event("change"));
    expect(root.setAttribute).toHaveBeenCalledWith("data-theme", "dark");
    layouts[1]?.dispatchEvent(new Event("change"));
    expect(layouts.map((radio) => radio.checked)).toEqual([false, true]);
    element("profile-select").value = "strict";
    const intraline = element("intraline-mode");
    intraline.value = "character";
    intraline.dispatchEvent(new Event("change"));
    expect(invoke).toHaveBeenCalledWith("change_settings", { change: { intraline: "character" } });
    expect(element("profile-select").value).toBe("__custom");
  });

  it("shows the defaults in the page and in the fields after a reset of App", async () => {
    await start({}, true);
    element("settings-open").click();
    tabs[3]?.click();
    const dark = radios[2] as FixtureElement;
    // A browser unchecks the other radios of the group; the fixture does not.
    for (const radio of radios) radio.checked = radio === dark;
    dark.dispatchEvent(new Event("change"));
    root.removeAttribute.mockClear();
    const now = vi.spyOn(performance, "now");
    for (const time of [1000, 2000]) {
      now.mockReturnValue(time);
      element("settings-reset").click();
    }
    await vi.waitFor(() => expect(root.removeAttribute).toHaveBeenCalledWith("data-theme"));
    expect(radios.find((radio) => radio.checked)?.value).toBe("system");
    now.mockRestore();
  });
});

describe("shortcuts", () => {
  const hit = (key: string, held: object = {}) => {
    const event = {
      key,
      ctrlKey: false,
      metaKey: false,
      altKey: false,
      shiftKey: false,
      repeat: false,
      preventDefault: vi.fn(),
      stopPropagation: vi.fn(),
      ...held,
    };
    keydown?.(event as unknown as KeyboardEvent);
    return event;
  };
  /** The name, the button and the error of an action in Settings. */
  const row = (name: string) => {
    const found = element("shortcut-rows").children.find(
      (r) => r.children[0]?.textContent === name,
    );
    return found?.children as [FixtureElement, FixtureElement, FixtureElement];
  };
  const caps = (button: FixtureElement) =>
    button.children
      .map((c) => (typeof c === "string" ? (c as string) : c.textContent))
      .filter((text) => text !== " ");
  const type = (button: FixtureElement, key: string, held: object = {}) =>
    button.dispatchEvent(
      Object.assign(new Event("keydown", { cancelable: true }), {
        key,
        ctrlKey: false,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        ...held,
      }),
    );

  it("shows the keys in Settings, in the menu and in the tooltips", async () => {
    settings = { ...SETTINGS.settings, keys: { swap_sides: "Ctrl+Shift+S" } };
    await start({}, true);
    expect(caps(row("Swap sides")[1])).toEqual(["Ctrl", "Shift", "S"]);
    expect(named[0]?.attributes["aria-keyshortcuts"]).toBe("Control+Shift+S Meta+Shift+S");
    expect(named[1]?.children[0]?.textContent).toBe("Alt+A");
  });

  it("changes the keys after a click, and refuses keys that another action has", async () => {
    await start({}, true);
    const [, button, error] = row("Swap sides");
    const other = row("One column")[1];
    const [cap] = other.children;
    button.click();
    expect(caps(button)).toEqual(["Press keys"]);
    expect(button.focus, "the end of the focus ends the wait").toHaveBeenCalled();
    expect(other.children[0], "another row keeps its caps").toBe(cap);
    // The keys that the page waits for do nothing else.
    expect(hit(",", { ctrlKey: true }).preventDefault).not.toHaveBeenCalled();
    type(button, "Alt", { altKey: true });
    expect(error.textContent).toBe("");
    type(button, "r", { altKey: true });
    expect(error.textContent).toBe("Mark as reviewed has these keys.");
    type(button, "x");
    expect(error.textContent).toBe("These keys cannot be used.");
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
    type(button, "x", { altKey: true });
    expect(error.textContent).toBe("");
    expect(invoke).toHaveBeenCalledWith("change_settings", {
      change: { keys: { swap_sides: "Alt+X" } },
    });
  });

  it("saves no keys that are the default", async () => {
    settings = { ...SETTINGS.settings, keys: { swap_sides: "Alt+X", next_file: "Alt+J" } };
    await start({}, true);
    const [, button] = row("Swap sides");
    button.click();
    type(button, "s", { altKey: true });
    expect(invoke).toHaveBeenCalledWith("change_settings", {
      change: { keys: { next_file: "Alt+J" } },
    });
  });

  it("stops to wait with Escape and when the focus goes away", async () => {
    await start({}, true);
    const [, button] = row("Swap sides");
    button.click();
    type(button, "Escape");
    expect(caps(button)).toEqual(["Alt", "S"]);
    button.click();
    button.dispatchEvent(new Event("blur"));
    expect(caps(button)).toEqual(["Alt", "S"]);
    expect(invoke).not.toHaveBeenCalledWith("change_settings", expect.anything());
  });

  it("turns the wrap and the layout on and off", async () => {
    await start({}, true);
    for (const wrap of ["never", "always"]) {
      invoke.mockClear();
      expect(hit("w", { altKey: true }).preventDefault).toHaveBeenCalled();
      expect(invoke).toHaveBeenCalledWith("change_settings", { change: { wrap } });
    }
    for (const view of ["unified", "side_by_side"]) {
      invoke.mockClear();
      hit("1", { altKey: true });
      expect(invoke).toHaveBeenCalledWith("change_settings", { change: { view } });
    }
    invoke.mockClear();
    hit("w", { altKey: true, repeat: true });
    expect(invoke, "a key that is held down").not.toHaveBeenCalled();
  });

  it("presses a button only when it is there", async () => {
    await start({}, true);
    const pressed = vi.fn();
    const close = element("comparison-close");
    close.addEventListener("click", pressed);
    close.hidden = true;
    expect(hit("w", { ctrlKey: true }).preventDefault).not.toHaveBeenCalled();
    close.hidden = false;
    close.hiddenPart = {};
    expect(hit("w", { ctrlKey: true }).preventDefault).not.toHaveBeenCalled();
    close.hiddenPart = null;
    expect(hit("w", { ctrlKey: true }).preventDefault).toHaveBeenCalled();
    expect(pressed).toHaveBeenCalledOnce();
  });
});

describe("what's new", () => {
  it("opens from the menu", async () => {
    await start({}, true);
    expect(element("news").open).toBe(false);
    element("news-open").click();
    await vi.waitFor(() => expect(element("news").open).toBe(true));
    expect(element("news-versions").children.length).toBeGreaterThan(0);
  });

  it("opens by itself at the first start after an update", async () => {
    updated = true;
    await start({}, true);
    await vi.waitFor(() => expect(element("news").open).toBe(true));
    element("notice").focus.mockClear();
    element("news").dispatchEvent(new Event("close"));
    expect(element("notice").focus, "the focus goes to the page").toHaveBeenCalledOnce();
  });
});

describe("about page", () => {
  it("shows the build, the channel and the data paths", async () => {
    await start({}, true);
    element("about-open").click();
    expect(element("about").open).toBe(true);
    await vi.waitFor(() => expect(element("about-version").textContent).toBe("0.1.0"));
    expect(element("about-kind").textContent).toBe("Local build, not a release");
    expect(element("about-commit").textContent).toBe("0123456789ab");
    expect(element("about-date").textContent).toBe("2026-12-10");
    expect(element("about-os").textContent).toBe("windows x86_64");
    expect(element("about-channel").textContent).toBe("Pre-release channel");
    expect(element("about-data-mode").textContent).toContain("Portable");
    expect(element("about-path-log").textContent).toBe("C:\\Apps\\diffy-data\\diffy.log");
    expect(element("about-paths").hidden).toBe(false);
  });

  it("opens only a fixed place or link", async () => {
    await start({}, true);
    element("about-open").click();
    (shows[3] as FixtureElement).click();
    expect(invoke).toHaveBeenCalledWith("open_place", { place: "log" });
    (links[2] as FixtureElement).click();
    expect(invoke).toHaveBeenCalledWith("open_link", { link: "issues" });
  });

  it("copies the details for a bug report", async () => {
    await start({}, true);
    element("about-open").click();
    await vi.waitFor(() => expect(element("about-version").textContent).toBe("0.1.0"));
    element("about-copy").click();
    expect(writeText).toHaveBeenCalledTimes(1);
    const copied = writeText.mock.calls[0]?.[0] as string;
    expect(copied).toContain("Diffy 0.1.0\n");
    expect(copied).toContain(`Build: local, commit ${COMMIT}, 2026-12-10`);
    expect(copied).toContain("System: windows x86_64");
    expect(copied).toContain("Log: C:\\Apps\\diffy-data\\diffy.log");
    await vi.waitFor(() =>
      expect(element("about-status").textContent).toContain("Copied the details"),
    );
  });
});
