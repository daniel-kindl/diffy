// The marks inside a changed line pair (C-04). Rust gives the marks by the
// original line number of each side. A view that folds rows maps them to rows.
export interface LineMarks {
  side: "base" | "head";
  /** 1-based, in the text of that side. */
  line: number;
  /** UTF-16 offsets from the line start. */
  ranges: [number, number][];
}

export interface RowMark {
  /** 1-based row in the editor. */
  row: number;
  /** 0-based start and end offsets in the row. */
  start: number;
  end: number;
}

export type IntralineMode = "off" | "word" | "character";

export function parseMode(value: string | null): IntralineMode {
  return value === "off" || value === "character" ? value : "word";
}

/**
 * The marks of one side as row marks. `numbers[row - 1]` is the original line
 * number of a row, or null for a row with no line of that side. A mark whose
 * line is not shown (a folded row) is dropped.
 */
export function rowMarks(
  marks: readonly LineMarks[],
  side: "base" | "head",
  numbers: readonly (number | null)[],
): RowMark[] {
  const rows = new Map<number, number>();
  numbers.forEach((n, i) => {
    if (n !== null && !rows.has(n)) rows.set(n, i + 1);
  });
  return marks.flatMap((m) => {
    const row = m.side === side ? rows.get(m.line) : undefined;
    return row === undefined ? [] : m.ranges.map(([start, end]) => ({ row, start, end }));
  });
}
