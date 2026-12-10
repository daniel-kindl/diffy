import { describe, expect, it } from "vitest";
import { isGlobError, parseGlobs } from "./globs";

describe("globs", () => {
  it("makes one pattern of each non-blank line", () => {
    expect(parseGlobs("*.gen.ts\n  dist/**  \r\n\n\t\n**/*.min.js")).toEqual([
      "*.gen.ts",
      "dist/**",
      "**/*.min.js",
    ]);
    expect(parseGlobs("")).toEqual([]);
  });

  it("tells an error about the patterns from another listing error", () => {
    expect(isGlobError("Generated file patterns: the pattern [ is not valid")).toBe(true);
    expect(isGlobError("the repository is locked")).toBe(false);
  });
});
