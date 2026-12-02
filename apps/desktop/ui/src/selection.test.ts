import { describe, expect, it } from "vitest";
import { selectionToLines, selectionToRows } from "./selection";

// Rows 1 to 4 show the lines 10, 11, a marker row and 40.
const lines = [10, 11, null, 40];
const lineOfRow = (row: number) => lines[row - 1];
const rowOfLine = (line: number) => {
  const i = lines.indexOf(line);
  return i < 0 ? undefined : i + 1;
};

describe("selectionToLines", () => {
  it("keeps the lines and the columns of a selection, also a backward one", () => {
    expect(selectionToLines({ row: 1, column: 3 }, { row: 2, column: 5 }, lineOfRow)).toEqual({
      line: 10,
      column: 3,
      endLine: 11,
      endColumn: 5,
    });
    expect(selectionToLines({ row: 4, column: 1 }, { row: 1, column: 2 }, lineOfRow)).toEqual({
      line: 40,
      column: 1,
      endLine: 10,
      endColumn: 2,
    });
  });

  it("has no selection for a cursor alone or for an end on a marker row", () => {
    expect(selectionToLines({ row: 2, column: 4 }, { row: 2, column: 4 }, lineOfRow)).toBe(
      undefined,
    );
    expect(selectionToLines({ row: 1, column: 1 }, { row: 3, column: 1 }, lineOfRow)).toBe(
      undefined,
    );
  });
});

describe("selectionToRows", () => {
  it("puts a selection on the rows of the new load", () => {
    const sel = { line: 10, column: 3, endLine: 40, endColumn: 2 };
    expect(selectionToRows(sel, rowOfLine)).toEqual({
      anchor: { row: 1, column: 3 },
      cursor: { row: 4, column: 2 },
    });
    // The same lines on other rows, as after another fold.
    expect(selectionToRows(sel, (l) => (l === 10 ? 7 : l === 40 ? 9 : undefined))).toEqual({
      anchor: { row: 7, column: 3 },
      cursor: { row: 9, column: 2 },
    });
  });

  it("gives nothing when an end line is not shown now", () => {
    expect(selectionToRows({ line: 10, column: 1, endLine: 25, endColumn: 1 }, rowOfLine)).toBe(
      undefined,
    );
  });
});
