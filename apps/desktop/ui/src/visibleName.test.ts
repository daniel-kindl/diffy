import { describe, expect, it } from "vitest";
import { visibleName } from "./visibleName";

describe("a name on the page", () => {
  it("shows a character that hides or reorders the text as its code", () => {
    // Without the codes, the browser shows the first name as "invoice-exe.txt".
    expect(visibleName("invoice-\u202Etxt.exe")).toBe("invoice-[U+202E]txt.exe");
    expect(visibleName("a\u2066b\u2069\u200Bc\u200Fd\uFEFF")).toBe(
      "a[U+2066]b[U+2069][U+200B]c[U+200F]d[U+FEFF]",
    );
    expect(visibleName("a\nb\u0007\u0085")).toBe("a[U+000A]b[U+0007][U+0085]");
  });
  it("shows a real marker in a name as another name", () => {
    expect(visibleName("a[U+202E]b")).toBe("a[U+005B]U+202E]b");
    expect(visibleName("a[U+202E]b")).not.toBe(visibleName("a\u202Eb"));
    expect(visibleName("a[0] [U+x].md")).toBe("a[0] [U+x].md");
  });
  it("shows each character that Unicode calls ignorable, except joiners and variation selectors", () => {
    const missed: string[] = [];
    for (let code = 0; code <= 0x10ffff; code++) {
      if (code >= 0xd800 && code <= 0xdfff) continue;
      const c = String.fromCodePoint(code);
      if (!/\p{Default_Ignorable_Code_Point}/u.test(c)) continue;
      const needed = /[\u200C\u200D]|\p{Variation_Selector}/u.test(c);
      const shown = `[U+${code.toString(16).toUpperCase().padStart(4, "0")}]`;
      if (visibleName(c) !== (needed ? c : shown)) missed.push(shown);
    }
    expect(missed).toEqual([]);
  });
  it("keeps names of any script, and the joiners that they need", () => {
    for (const name of [
      "src/main.rs",
      "קובץ.txt",
      "می\u200Cخواهم.md",
      "👩\u200D💻.png",
      "❤\uFE0F.md",
      "a b",
    ]) {
      expect(visibleName(name)).toBe(name);
    }
  });
});
