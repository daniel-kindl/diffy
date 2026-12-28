import { describe, expect, it } from "vitest";
import {
  decorations,
  describeCaret,
  gaps,
  removedAt,
  kindOf,
  changeAt,
  hunkStarts,
  nextStart,
  type Hunk,
} from "./hunks";

const hunks: Hunk[] = [
  { base: { start: 1, end: 1 }, head: { start: 1, end: 3 } },
  { base: { start: 5, end: 6 }, head: { start: 7, end: 7 } },
  { base: { start: 9, end: 10 }, head: { start: 10, end: 12 } },
];

describe("hunks", () => {
  it("names the change kind", () => {
    expect(hunks.map(kindOf)).toEqual(["added", "removed", "modified"]);
  });

  it("gives 1-based decorations and skips an empty side", () => {
    const d = decorations(hunks);
    expect(d.left).toEqual([
      { startLine: 6, endLine: 6, kind: "removed" },
      { startLine: 10, endLine: 10, kind: "modified" },
    ]);
    expect(d.right).toEqual([
      { startLine: 2, endLine: 3, kind: "added" },
      { startLine: 11, endLine: 12, kind: "modified" },
    ]);
  });

  it("moves to the next and previous hunk and wraps", () => {
    expect(nextStart(hunkStarts(hunks), 1, 1)).toBe(2);
    expect(nextStart(hunkStarts(hunks), 11, 1)).toBe(2);
    expect(nextStart(hunkStarts(hunks), 11, -1)).toBe(8);
    expect(nextStart(hunkStarts(hunks), 2, -1)).toBe(11);
    expect(nextStart(hunkStarts([]), 1, 1)).toBeUndefined();
  });
});

describe("gaps", () => {
  it("gives the shorter side blank space after the hunk", () => {
    expect(
      gaps([
        { base: { start: 1, end: 3 }, head: { start: 1, end: 6 } },
        { base: { start: 10, end: 14 }, head: { start: 13, end: 14 } },
      ]),
    ).toEqual([
      { side: "base", afterLine: 3, lines: 3 },
      { side: "head", afterLine: 14, lines: 3 },
    ]);
  });

  it("puts a pure insertion after the base line before it", () => {
    expect(gaps([{ base: { start: 4, end: 4 }, head: { start: 4, end: 6 } }])).toEqual([
      { side: "base", afterLine: 4, lines: 2 },
    ]);
  });

  it("has no gap for an equal replacement or no change", () => {
    expect(gaps([{ base: { start: 1, end: 2 }, head: { start: 1, end: 2 } }])).toEqual([]);
    expect(gaps([])).toEqual([]);
  });

  it("keeps the two sides at the same height after each hunk", () => {
    const hunks: Hunk[] = [
      { base: { start: 2, end: 3 }, head: { start: 2, end: 5 } },
      { base: { start: 8, end: 12 }, head: { start: 10, end: 11 } },
    ];
    let offsetBase = 0;
    let offsetHead = 0;
    for (const g of gaps(hunks)) {
      if (g.side === "base") offsetBase += g.lines;
      else offsetHead += g.lines;
    }
    const last = hunks[hunks.length - 1] as Hunk;
    // After the last hunk, the same line is at the same row on both sides.
    expect(last.base.end + offsetBase).toBe(last.head.end + offsetHead);
  });
});

describe("ignored hunks (blank lines only)", () => {
  const hunks: Hunk[] = [
    { base: { start: 1, end: 1 }, head: { start: 1, end: 3 }, ignored: true },
    { base: { start: 5, end: 6 }, head: { start: 7, end: 8 } },
  ];

  it("gives an ignored hunk no change mark", () => {
    const d = decorations(hunks);
    expect(d.left).toEqual([{ startLine: 6, endLine: 6, kind: "modified" }]);
    expect(d.right).toEqual([{ startLine: 8, endLine: 8, kind: "modified" }]);
  });

  it("still gives the blank space that aligns the two sides", () => {
    expect(gaps(hunks)).toContainEqual({ side: "base", afterLine: 1, lines: 2 });
  });

  it("skips an ignored hunk when it goes to the next change", () => {
    expect(nextStart(hunkStarts(hunks), 0, 1)).toBe(8);
    expect(nextStart(hunkStarts(hunks), 8, 1)).toBe(8);
    expect(nextStart(hunkStarts([hunks[0] as Hunk]), 0, 1)).toBeUndefined();
  });
});

describe("describeCaret", () => {
  const changes: Hunk[] = [
    { base: { start: 19, end: 20 }, head: { start: 19, end: 20 } },
    { base: { start: 33, end: 33 }, head: { start: 33, end: 34 } },
    { base: { start: 40, end: 42 }, head: { start: 41, end: 41 } },
    { base: { start: 50, end: 50 }, head: { start: 50, end: 51 }, ignored: true },
  ];

  it("names the side, the line and the kind of the change", () => {
    expect(describeCaret("head", 20, changes)).toBe("After, line 20, modified");
    expect(describeCaret("base", 20, changes)).toBe("Before, line 20, modified");
    expect(describeCaret("head", 34, changes)).toBe("After, line 34, added");
    expect(describeCaret("base", 41, changes)).toBe("Before, line 41, removed");
    expect(describeCaret("base", 42, changes)).toBe("Before, line 42, removed");
  });

  it("says unchanged for a line outside the hunks, and names a blank-line hunk that is ignored", () => {
    expect(describeCaret("head", 1, changes)).toBe("After, line 1, unchanged");
    expect(describeCaret("head", 21, changes)).toBe("After, line 21, unchanged");
    expect(describeCaret("base", 34, changes)).toBe("Before, line 34, unchanged");
    expect(describeCaret("head", 51, changes)).toBe("After, line 51, blank lines ignored");
  });
});

describe("changeAt", () => {
  it("gives the change at the caret or above it", () => {
    expect(changeAt([3, 8], 2)).toBeNull();
    expect(changeAt([3, 8], 3)).toBe(0);
    expect(changeAt([3, 8], 7)).toBe(0);
    expect(changeAt([3, 8], 20)).toBe(1);
    expect(changeAt([], 1)).toBeNull();
  });
});

describe("removedAt", () => {
  const removed = (at: number) => ({
    base: { start: at, end: at + 2 },
    head: { start: at, end: at },
  });

  it("gives the line after a removed text, also at the end of the file", () => {
    expect(removedAt([removed(0), removed(4), removed(9)], 9)).toEqual([1, 5, 9]);
  });

  it("leaves out other changes and ignored ones", () => {
    const added = { base: { start: 1, end: 1 }, head: { start: 1, end: 2 } };
    expect(removedAt([added, { ...removed(3), ignored: true }], 9)).toEqual([]);
  });
});
