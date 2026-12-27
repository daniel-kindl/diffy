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
  it("keeps names of any script, and the joiners that they need", () => {
    for (const name of ["src/main.rs", "קובץ.txt", "می\u200Cخواهم.md", "👩\u200D💻.png", "a b"]) {
      expect(visibleName(name)).toBe(name);
    }
  });
});
