import { describe, expect, it } from "vitest";
import { encodingsText, LEGACY_ENCODINGS } from "./encodings";

describe("LEGACY_ENCODINGS", () => {
  it("starts with the default and has unique labels", () => {
    expect(LEGACY_ENCODINGS[0]?.label).toBe("");
    const labels = LEGACY_ENCODINGS.map((e) => e.label);
    expect(new Set(labels).size).toBe(labels.length);
  });

  it("has no utf-16 or utf-8 entry, because the BOM and the default cover them", () => {
    expect(LEGACY_ENCODINGS.some((e) => /^utf/i.test(e.label))).toBe(false);
  });
});

describe("the encodings of the two sides", () => {
  it.each([
    ["", "", "Automatic"],
    ["", "windows-1250", "Automatic, Windows-1250"],
    ["windows-1250", "", "Windows-1250, Automatic"],
    ["gbk", "gbk", "GBK"],
    ["koi8-r", "big5", "KOI8-R, Big5"],
  ])("%s and %s", (before, after, expected) => {
    expect(encodingsText(before, after)).toBe(expected);
  });
});
