import { describe, expect, it } from "vitest";
import { parseGlobs, storedGlobs } from "./globs";

describe("globs", () => {
  it("makes one pattern of each non-blank line", () => {
    expect(parseGlobs("*.gen.ts\n  dist/**  \r\n\n\t\n**/*.min.js")).toEqual([
      "*.gen.ts",
      "dist/**",
      "**/*.min.js",
    ]);
    expect(parseGlobs("")).toEqual([]);
  });

  it("reads an empty text when nothing is stored", () => {
    expect(storedGlobs(null)).toBe("");
    expect(storedGlobs("a\nb")).toBe("a\nb");
  });
});
