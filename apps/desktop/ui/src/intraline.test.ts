import { describe, expect, it } from "vitest";
import { parseMode, rowMarks, type LineMarks } from "./intraline";

const marks: LineMarks[] = [
  { side: "base", line: 12, ranges: [[4, 5]] },
  {
    side: "head",
    line: 12,
    ranges: [
      [4, 9],
      [11, 12],
    ],
  },
  { side: "head", line: 90, ranges: [[0, 1]] },
];

describe("intraline", () => {
  it("maps the marks of one side to rows", () => {
    // Rows 1 and 2 are a marker and line 11; row 3 is line 12.
    const numbers = [null, 11, 12];
    expect(rowMarks(marks, "base", numbers)).toEqual([{ row: 3, start: 4, end: 5 }]);
    expect(rowMarks(marks, "head", numbers)).toEqual([
      { row: 3, start: 4, end: 9 },
      { row: 3, start: 11, end: 12 },
    ]);
  });

  it("drops a mark whose line is folded away", () => {
    expect(rowMarks(marks, "head", [null, 11, 12])).toHaveLength(2);
    expect(rowMarks(marks, "head", [])).toEqual([]);
  });

  it("falls back to word for an unknown stored mode", () => {
    expect(parseMode("character")).toBe("character");
    expect(parseMode("off")).toBe("off");
    expect(parseMode("x")).toBe("word");
    expect(parseMode(null)).toBe("word");
  });
});
