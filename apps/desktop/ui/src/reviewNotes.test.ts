import { describe, expect, it } from "vitest";
import type { Hunk } from "./hunks";
import { headLine, linesText, rowBeside, rowForLine } from "./reviewNotes";

const hunk = (base: [number, number], head: [number, number]): Hunk => ({
  base: { start: base[0], end: base[1] },
  head: { start: head[0], end: head[1] },
});

describe("the lines of a finding", () => {
  it("says one line or a range", () => {
    expect(linesText({ start: 4, end: 4 })).toBe("Line 4");
    expect(linesText({ start: 4, end: 6 })).toBe("Lines 4–6");
  });

  it("takes the new line for a line from before", () => {
    // Line 3 becomes lines 3 and 4, and lines 8 and 9 go away.
    const hunks = [hunk([2, 3], [2, 4]), hunk([7, 9], [8, 8])];
    expect([1, 2, 3, 4, 7].map((n) => headLine(n, hunks))).toEqual([1, 2, 3, 5, 8]);
    // The line above the place of the deletion.
    expect([8, 9].map((n) => headLine(n, hunks))).toEqual([8, 8]);
    expect(headLine(10, hunks)).toBe(9);
  });

  it("stays in a file that has no line any more", () => {
    expect(headLine(5, [hunk([0, 9], [0, 0])])).toBe(1);
  });
});

describe("the place of a card", () => {
  it("is the row of the line, or the row of the fold that hides it", () => {
    const numbers = [1, 2, null, 10, 11];
    expect([1, 2, 5, 10, 11].map((n) => rowForLine(numbers, n))).toEqual([1, 2, 3, 4, 5]);
    // The file got shorter after the finding.
    expect(rowForLine(numbers, 40)).toBe(5);
    expect(rowForLine([], 1)).toBe(1);
    // The rows of deleted lines, as the one column has them.
    expect(rowForLine([1, 0, 0, 2, null, 9], 1)).toBe(1);
    expect(rowForLine([null, 7, 0, 8], 3)).toBe(1);
  });

  it("is at the same height on the other side", () => {
    const hunks = [hunk([2, 3], [2, 5]), hunk([6, 9], [8, 8])];
    expect([1, 2, 3, 4, 5, 6, 8].map((row) => rowBeside(row, hunks))).toEqual([
      1, 2, 3, 3, 3, 4, 6,
    ]);
    expect(rowBeside(9, hunks)).toBe(10);
  });
});
