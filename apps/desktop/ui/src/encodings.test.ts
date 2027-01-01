import { describe, expect, it } from "vitest";
import { encodingsText } from "./encodings";

describe("the encodings of the two sides", () => {
  it.each([
    ["", "", "Automatic"],
    ["", "windows-1250", "Windows-1250"],
    ["gbk", "gbk", "GBK"],
    ["koi8-r", "big5", "KOI8-R, Big5"],
  ])("%s and %s", (before, after, expected) => {
    expect(encodingsText(before, after)).toBe(expected);
  });
});
