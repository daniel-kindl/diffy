import { describe, expect, it } from "vitest";
import type { Hunk } from "./hunks";
import { levels, parseWrap, widest, wraps } from "./wrap";

describe("wraps", () => {
  it.each([
    ["text", "docs/guide.md", true],
    ["text", "README", true],
    ["text", "a/notes.TXT", true],
    ["text", "src/main.rs", false],
    ["text", "Makefile", false],
    ["always", "src/main.rs", true],
    ["never", "docs/guide.md", false],
  ] as const)("%s, %s", (mode, path, expected) => {
    expect(wraps(mode, path)).toBe(expected);
  });

  it("takes the default for a value that it does not know", () => {
    expect(["always", "never", "text", "loud", null].map(parseWrap)).toEqual([
      "always",
      "never",
      "text",
      "always",
      "always",
    ]);
  });
});

describe("widest", () => {
  it("counts a tab in full and a wide character as two", () => {
    expect(widest("ab", 4)).toBe(2);
    expect(widest("\tab", 4)).toBe(6);
    expect(widest("漢字", 4)).toBe(4);
  });
});

describe("levels", () => {
  const none = new Map<number, number>();
  // Base lines 3-4 become head lines 3-6.
  const hunks: Hunk[] = [{ base: { start: 2, end: 4 }, head: { start: 2, end: 6 } }];

  it("fills only the shorter side of a change when no row wraps", () => {
    expect(levels(hunks, { base: none, head: none }, 22)).toEqual([
      { side: "base", kind: "gap", afterLine: 4, height: 44 },
    ]);
  });

  it("fills beside a row that wraps to more lines", () => {
    const extra = {
      base: new Map([
        [1, 22],
        [3, 44],
        [5, 66],
      ]),
      head: new Map([
        [1, 22],
        [3, 66],
      ]),
    };
    expect(levels(hunks, extra, 22)).toEqual([
      { side: "base", kind: "row", afterLine: 3, height: 22 },
      { side: "base", kind: "gap", afterLine: 4, height: 44 },
      { side: "head", kind: "row", afterLine: 7, height: 66 },
    ]);
  });

  it("counts the wrapped rows that have nothing beside them", () => {
    expect(levels(hunks, { base: none, head: new Map([[6, 22]]) }, 22)).toEqual([
      { side: "base", kind: "gap", afterLine: 4, height: 66 },
    ]);
  });
});
