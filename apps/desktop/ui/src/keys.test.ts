import { afterEach, describe, expect, it } from "vitest";
import {
  actionFor,
  ariaKeys,
  isShortcut,
  type KeyInfo,
  keysOf,
  ownerOf,
  pressedKeys,
  setShortcuts,
  SHORTCUTS,
  shortcutOf,
} from "./keys";

const k = (key: string, mods: Partial<KeyInfo> = {}): KeyInfo => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

afterEach(() => setShortcuts({}));

describe("actionFor", () => {
  it.each([
    ["F3", k("F3"), "nextChange"],
    ["Shift+F3", k("F3", { shiftKey: true }), "previousChange"],
    ["Alt+Down", k("ArrowDown", { altKey: true }), "nextChange"],
    ["Alt+Up", k("ArrowUp", { altKey: true }), "previousChange"],
    ["Ctrl+f", k("f", { ctrlKey: true }), "find"],
    ["Cmd+G", k("G", { metaKey: true }), "goToLine"],
    ["F6", k("F6"), "switchSide"],
    // Tab is never bound, so there is no keyboard trap.
    ["Tab", k("Tab"), undefined],
    ["Shift+Tab", k("Tab", { shiftKey: true }), undefined],
    ["Ctrl+Tab", k("Tab", { ctrlKey: true }), undefined],
    ["Alt+Tab", k("Tab", { altKey: true }), undefined],
    ["a plain letter", k("f"), undefined],
    ["a plain arrow", k("ArrowDown"), undefined],
    ["Ctrl+Shift+f", k("f", { ctrlKey: true, shiftKey: true }), undefined],
  ])("%s", (_name, info, action) => {
    expect(actionFor(info)).toBe(action);
  });

  it("follows the keys that the person chose", () => {
    setShortcuts({ next_change: "Alt+J" });
    expect(actionFor(k("j", { altKey: true }))).toBe("nextChange");
    expect(actionFor(k("F3"))).toBeUndefined();
  });
});

describe("shortcutOf", () => {
  it.each([
    ["Alt+R", k("r", { altKey: true }), "mark_reviewed"],
    ["Alt+N", k("n", { altKey: true }), "next_to_review"],
    ["Alt+A with Caps Lock", k("A", { altKey: true }), "add_finding"],
    // AltGr is Ctrl+Alt on Windows, and it types a character.
    ["AltGr+A", k("a", { altKey: true, ctrlKey: true }), undefined],
    ["Alt+Shift+R", k("R", { altKey: true, shiftKey: true }), undefined],
    ["a plain letter", k("r"), undefined],
    ["Alt+Page Down", k("PageDown", { altKey: true }), "next_file"],
    ["Alt+Page Up", k("PageUp", { altKey: true }), "previous_file"],
    ["Page Down", k("PageDown"), undefined],
    ["Alt+Shift+Page Up", k("PageUp", { altKey: true, shiftKey: true }), undefined],
    ["Ctrl+,", k(",", { ctrlKey: true }), "settings"],
    ["Cmd+,", k(",", { metaKey: true }), "settings"],
    ["Ctrl+Shift+,", k(",", { ctrlKey: true, shiftKey: true }), undefined],
    ["Ctrl+B", k("b", { ctrlKey: true }), "file_list"],
    ["Ctrl+Shift+B", k("B", { ctrlKey: true, shiftKey: true }), undefined],
    ["Alt+1", k("1", { altKey: true, code: "Digit1" }), "one_column"],
    ["Alt+1 in a Czech layout", k("+", { altKey: true, code: "Digit1" }), "one_column"],
    // The comma is at the place of W there, which would close the comparison.
    ["Ctrl+, in Dvorak", k(",", { ctrlKey: true, code: "KeyW" }), "settings"],
    ["Ctrl+, in AZERTY", k(",", { ctrlKey: true, code: "KeyM" }), "settings"],
    ["Ctrl+B in a Cyrillic layout", k("и", { ctrlKey: true, code: "KeyB" }), "file_list"],
  ])("%s", (_name, info, id) => {
    expect(shortcutOf(info)).toBe(id);
  });

  it("gives the keys to the action that the person chose, and not to the old one", () => {
    setShortcuts({ swap_sides: "Ctrl+Shift+S" });
    expect(shortcutOf(k("S", { ctrlKey: true, shiftKey: true }))).toBe("swap_sides");
    expect(shortcutOf(k("s", { altKey: true }))).toBeUndefined();
    expect(keysOf("swap_sides")).toBe("Ctrl+Shift+S");
  });

  it("prefers the choice of the person over the default of another action", () => {
    setShortcuts({ swap_sides: "Alt+A" });
    expect(shortcutOf(k("a", { altKey: true }))).toBe("swap_sides");
  });

  it("never takes a key that every program has", () => {
    setShortcuts({ swap_sides: "Ctrl+C" });
    expect(shortcutOf(k("c", { ctrlKey: true }))).toBeUndefined();
  });
});

describe("the choice of keys", () => {
  it("has defaults that are valid and used once", () => {
    const keys = SHORTCUTS.map((s) => s.keys);
    expect(keys.filter((text) => !isShortcut(text))).toEqual([]);
    expect(new Set(keys).size).toBe(keys.length);
    for (const s of SHORTCUTS) expect(ownerOf(s.keys, s.id)).toBeUndefined();
  });

  it("takes a function key, or Ctrl or Alt with another key", () => {
    for (const good of ["F1", "Shift+F12", "Ctrl+Shift+K", "Alt+.", "Alt+Shift+Page Up"])
      expect(isShortcut(good), good).toBe(true);
    for (const bad of ["", "A", "Shift+A", "F13", "Ctrl+Alt+A", "Ctrl+a", "Ctrl++", "Alt+", "Tab"])
      expect(isShortcut(bad), bad).toBe(false);
    for (const key of ["Tab", "Enter", " ", "Escape", "ArrowLeft", "Dead", "ú"])
      expect(pressedKeys(k(key, { ctrlKey: true })), key).toBeUndefined();
  });

  it("names the action that has the keys", () => {
    expect(ownerOf("Alt+R", "add_finding")).toBe("Mark as reviewed");
    expect(ownerOf("Ctrl+F", "add_finding")).toBe("Find");
    expect(ownerOf("Alt+A", "add_finding")).toBeUndefined();
    setShortcuts({ mark_reviewed: "Alt+M" });
    expect(ownerOf("Alt+R", "add_finding")).toBeUndefined();
  });

  it("names the keys for a screen reader", () => {
    expect(ariaKeys("Ctrl+B")).toBe("Control+B Meta+B");
    expect(ariaKeys("Alt+Page Down")).toBe("Alt+PageDown");
    expect(ariaKeys("F3")).toBe("F3");
  });
});
