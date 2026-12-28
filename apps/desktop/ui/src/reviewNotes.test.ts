import { describe, expect, it } from "vitest";
import type { Hunk } from "./hunks";
import { collapseSideBySide, rowLines } from "./collapse";
import {
  flipped,
  headLine,
  linesOfRows,
  linesText,
  movedLines,
  rowBeside,
  rowForLine,
  rowIsLine,
  type FileRow,
  type LineRange,
} from "./reviewNotes";
import { collapseUnchanged, unifiedLines } from "./unified";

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

describe("the lines of selected rows", () => {
  const textOf = (count: number) =>
    Array.from({ length: count }, (_, i) => `line ${String(i + 1)}\n`).join("");
  const own = (ranges: LineRange[]): FileRow[] => ranges.map((range) => ({ own: range }));

  // 120 lines with changes at 20 and at 80: the rows are a fold of 1–16, the lines 17–23, a
  // fold of 24–76, 77–83 and a fold of 84–120.
  const text = textOf(120);
  const hunks = [hunk([19, 20], [19, 20]), hunk([79, 80], [79, 80])];
  const { headNumbers, markers } = collapseSideBySide(text, text, hunks);
  const rows = own(rowLines(headNumbers, markers, "head"));
  const rowOfLine = (line: number) => headNumbers.indexOf(line) + 1;
  const lines = (start: number, end: number) => linesOfRows(rows, { start, end }, 120, []);
  const last = headNumbers.length;

  it("has all the lines of a fold", () => {
    expect(headNumbers.flatMap((n, i) => (n === null ? [i + 1] : []))).toEqual([1, 9, last]);
    // The editor has an empty row after the last one.
    expect(lines(1, last + 1)).toEqual({ start: 1, end: 120 });
    expect(lines(rowOfLine(19), last + 1)).toEqual({ start: 19, end: 120 });
    expect(lines(last, last)).toEqual({ start: 84, end: 120 });
    expect(lines(last + 1, last + 1)).toEqual({ start: 84, end: 120 });
    expect(lines(rowOfLine(22), 9)).toEqual({ start: 22, end: 76 });
    expect(lines(rowOfLine(22), rowOfLine(23))).toEqual({ start: 22, end: 23 });
  });

  it("tells a line from the fold that hides it", () => {
    expect(rowIsLine(rows, rowForLine(rows, 20), 20)).toBe(true);
    expect(rowIsLine(rows, rowForLine(rows, 5), 5)).toBe(false);
    expect(rowIsLine(rows, rowForLine(rows, 16), 16)).toBe(false);
  });
  it("knows each of two folds with only a deletion between them", () => {
    // Line 20 of 60 goes away, and no line shows beside the change.
    const [before, after] = [textOf(60), textOf(59)];
    const removed = [hunk([19, 20], [19, 19])];
    const folds = [
      { start: 1, end: 19 },
      { start: 20, end: 59 },
    ];
    const side = collapseSideBySide(before, after, removed, 0);
    expect(rowLines(side.headNumbers, side.markers, "head")).toEqual(folds);
    expect([5, 19, 20, 40].map((line) => rowForLine(own(folds), line))).toEqual([1, 1, 2, 2]);
    const column = collapseUnchanged(unifiedLines(before, after, removed), 0);
    expect(column.map((l) => l.folded?.head)).toEqual([folds[0], undefined, folds[1]]);
    expect(column.map((l) => l.folded?.base)).toEqual([
      { start: 1, end: 19 },
      undefined,
      { start: 21, end: 60 },
    ]);
  });

  it("is in the file, also when that is empty or has no fold", () => {
    const all = { start: 1, end: 3 };
    expect(linesOfRows([], all, 0, [])).toEqual({ start: 1, end: 1 });
    expect(linesOfRows(own(rowLines([1, 2, 3], [], "head")), all, 2, [])).toEqual({
      start: 1,
      end: 2,
    });
  });

  it("gives the new lines for rows of the old file, and the other way after a swap", () => {
    // Line 2 goes away, and two lines come after line 4.
    const changes = [hunk([1, 2], [1, 1]), hunk([4, 4], [3, 5])];
    const beside = (count: number, total: number, toOwn: typeof changes) =>
      Array.from({ length: count }, (_, i) => {
        const other = rowLines([i + 1], [], "base").map((range) => ({ other: range }));
        return linesOfRows(other, { start: 1, end: 1 }, total, toOwn).start;
      });
    expect(beside(5, 6, changes)).toEqual([1, 1, 2, 3, 6]);
    expect(beside(6, 5, flipped(changes))).toEqual([1, 3, 4, 4, 4, 5]);
  });
});

describe("the lines after a refresh", () => {
  const before = ["a", "b", "}", "c", "d", "}"];
  const moved = (after: string[], start: number, end = start) =>
    movedLines(before, after, { start, end });

  it("stay before a change and move after it", () => {
    expect(moved(["a", "b", "}", "c", "d", "}", "e"], 2, 3)).toEqual({ start: 2, end: 3 });
    expect(moved(["x", "}", "y", ...before], 3)).toEqual({ start: 6, end: 6 });
    expect(moved(["d", "}"], 5, 6)).toEqual({ start: 1, end: 2 });
  });

  it("follow a text that is there once in the change, and no other", () => {
    expect(moved(["x", "b", "}", "c", "y"], 2, 4)).toEqual({ start: 2, end: 4 });
    expect(moved(["x", "}", "}", "y"], 3)).toBeUndefined();
    expect(moved(["a", "b", "}", "changed", "d", "}"], 4)).toBeUndefined();
    expect(moved([], 1)).toBeUndefined();
    // The finding of an empty file is at line 1, which the file did not have.
    expect(movedLines([], ["x", "y"], { start: 1, end: 1 })).toBeUndefined();
  });
});

describe("the place of a card", () => {
  it("is the row of the line, or the row of the fold that hides it", () => {
    const row = (start: number, end = start): FileRow => ({ own: { start, end } });
    const rows = [row(1), row(2), row(3, 9), row(10), row(11)];
    expect([1, 2, 5, 10, 11].map((n) => rowForLine(rows, n))).toEqual([1, 2, 3, 4, 5]);
    // The file got shorter after the finding.
    expect(rowForLine(rows, 40)).toBe(5);
    expect(rowForLine([], 1)).toBe(1);
    // The rows of deleted lines, as the one column has them.
    const deleted: FileRow = { other: { start: 2, end: 2 } };
    expect(rowForLine([row(1), deleted, deleted, row(2)], 1)).toBe(1);
    expect(rowForLine([row(1, 6), row(7), deleted, row(8)], 3)).toBe(1);
    // A fold directly before a deleted line.
    expect(rowForLine([row(1, 19), deleted, row(20, 59)], 5)).toBe(1);
    expect(rowForLine([row(1, 19), deleted, row(20, 59)], 40)).toBe(3);
  });

  it("is at the same height on the other side", () => {
    const hunks = [hunk([2, 3], [2, 5]), hunk([6, 9], [8, 8])];
    expect([1, 2, 3, 4, 5, 6, 8].map((row) => rowBeside(row, hunks))).toEqual([
      1, 2, 3, 3, 3, 4, 6,
    ]);
    expect(rowBeside(9, hunks)).toBe(10);
  });
});
