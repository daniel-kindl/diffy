import { describe, expect, it } from "vitest";
import { actionFor, fileStep, type KeyInfo, opensSettings } from "./keys";

const k = (key: string, mods: Partial<KeyInfo> = {}): KeyInfo => ({
  key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...mods,
});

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
});

describe("fileStep", () => {
  it("takes Alt with a page key only", () => {
    expect(fileStep(k("PageDown", { altKey: true }))).toBe(1);
    expect(fileStep(k("PageUp", { altKey: true }))).toBe(-1);
    expect(fileStep(k("PageDown"))).toBeUndefined();
    expect(fileStep(k("PageDown", { altKey: true, ctrlKey: true }))).toBeUndefined();
    expect(fileStep(k("PageUp", { altKey: true, shiftKey: true }))).toBeUndefined();
    expect(fileStep(k("ArrowDown", { altKey: true }))).toBeUndefined();
  });
});

describe("settings shortcut", () => {
  const key = (
    k: string,
    mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }>,
  ) => ({
    key: k,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...mods,
  });
  it("opens the settings with Ctrl+, or Cmd+, only", () => {
    expect(opensSettings(key(",", { ctrlKey: true }))).toBe(true);
    expect(opensSettings(key(",", { metaKey: true }))).toBe(true);
    expect(opensSettings(key(",", {}))).toBe(false);
    expect(opensSettings(key(",", { ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(opensSettings(key(",", { ctrlKey: true, altKey: true }))).toBe(false);
    expect(opensSettings(key(".", { ctrlKey: true }))).toBe(false);
  });
});
