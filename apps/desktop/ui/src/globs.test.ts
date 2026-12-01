import { describe, expect, it } from "vitest";
import { errorText, isGlobError, parseGlobs, storedGlobs } from "./globs";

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

  it("tells an error about the patterns from another listing error", () => {
    expect(isGlobError("Generated file patterns: the pattern [ is not valid")).toBe(true);
    expect(isGlobError("the repository is locked")).toBe(false);
    expect(errorText("plain")).toBe("plain");
    expect(errorText(new Error("x"))).toBe("Error: x");
  });
});
