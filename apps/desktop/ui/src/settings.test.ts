import { describe, expect, it } from "vitest";
import { BROWSER_KEYS, DEFAULT_SETTINGS, browserSettings, readSettingsView } from "./settings";

describe("settings answer", () => {
  it("reads a full answer of Rust", () => {
    const settings = {
      theme: "dark",
      view: "unified",
      context_lines: 0,
      intraline: "character",
      wrap: "always",
      wrap_indent: false,
      all_lines: true,
      whitespace: "trailing",
      ignore_blank_lines: true,
      ignore_cr: true,
      generated_globs: ["dist/**"],
      list_width: 400,
      keys: { swap_sides: "Alt+X" },
      check_updates: false,
      log_level: "debug",
    };
    expect(readSettingsView({ settings, warnings: ["diffy.toml: x"] })).toEqual({
      settings,
      warnings: ["diffy.toml: x"],
    });
  });

  it("wraps every file by default, and keeps the value that the person chose", () => {
    expect(DEFAULT_SETTINGS.wrap).toBe("always");
    for (const wrap of ["text", "never"] as const) {
      const settings = { ...DEFAULT_SETTINGS, wrap };
      expect(readSettingsView({ settings }).settings.wrap).toBe(wrap);
    }
  });

  it("uses the default for each value that is not valid", () => {
    for (const bad of [undefined, null, "x", {}, { settings: null }]) {
      expect(readSettingsView(bad)).toEqual({ settings: DEFAULT_SETTINGS, warnings: [] });
    }
    const view = readSettingsView({
      settings: {
        theme: "blue",
        view: "tabs",
        context_lines: 51,
        intraline: 3,
        all_lines: 1,
        whitespace: "some",
        ignore_blank_lines: "yes",
        ignore_cr: null,
        keys: { swap_sides: "X", one_column: "Ctrl+C", fly: "Alt+X", next_file: 3 },
        generated_globs: ["a", 1],
        check_updates: "no",
        log_level: 2,
      },
      warnings: [1, "w"],
    });
    expect(view.settings).toEqual({ ...DEFAULT_SETTINGS, generated_globs: ["a"] });
    expect(view.warnings).toEqual(["w"]);
    expect(readSettingsView({ settings: { context_lines: 2.5 } }).settings.context_lines).toBe(3);
  });
});

describe("browser storage of older versions", () => {
  it("gives nothing when no value was kept", () => {
    expect(browserSettings(() => null)).toBeUndefined();
    // A storage mock, or a broken storage, can give another value than a text.
    expect(browserSettings(() => undefined as unknown as null)).toBeUndefined();
    expect(browserSettings(() => 3 as unknown as null)).toBeUndefined();
  });

  it("gives each kept value, with the patterns as a list", () => {
    const stored: Record<string, string> = {
      [BROWSER_KEYS.theme]: "dark",
      [BROWSER_KEYS.globs]: "dist/**\n\n  *.min.js \n",
    };
    expect(browserSettings((k) => stored[k] ?? null)).toEqual({
      theme: "dark",
      generated_globs: ["dist/**", "*.min.js"],
    });
    expect(browserSettings((k) => (k === BROWSER_KEYS.intraline ? "off" : null))).toEqual({
      intraline: "off",
    });
  });
});
