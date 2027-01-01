import { describe, expect, it } from "vitest";
import { actionFor, fileStep, type KeyInfo, opensSettings, reviewStep, togglesFiles } from "./keys";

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

describe("reviewStep", () => {
  it.each([
    ["Alt+R", k("r", { altKey: true }), "mark"],
    ["Alt+N", k("n", { altKey: true }), "next"],
    ["Alt+A with Caps Lock", k("A", { altKey: true }), "add"],
    // AltGr is Ctrl+Alt on Windows, and it types a character.
    ["AltGr+A", k("a", { altKey: true, ctrlKey: true }), undefined],
    ["Alt+Shift+R", k("R", { altKey: true, shiftKey: true }), undefined],
    ["a plain letter", k("r"), undefined],
  ])("%s", (_name, info, step) => {
    expect(reviewStep(info)).toBe(step);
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

describe("the key of the file list", () => {
  const none = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  const key = (name: string, held: Partial<KeyInfo>): KeyInfo => ({ ...none, key: name, ...held });
  it("is Ctrl+B or Cmd+B alone", () => {
    expect(togglesFiles(key("b", { ctrlKey: true }))).toBe(true);
    expect(togglesFiles(key("b", { metaKey: true }))).toBe(true);
    expect(togglesFiles(key("b", {}))).toBe(false);
    expect(togglesFiles(key("b", { ctrlKey: true, altKey: true }))).toBe(false);
    expect(togglesFiles(key("B", { ctrlKey: true, shiftKey: true }))).toBe(false);
  });
});
