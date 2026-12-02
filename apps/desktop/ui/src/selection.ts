// A text selection across a refresh (L-04). The editor knows rows; a refresh can
// fold other runs, so the selection is kept as lines of a side (the numbers that
// the person sees) and put back on the rows of the new load.

/** A selection by the lines of one side. The anchor is where it started. */
export interface SelectionRange {
  /** The 1-based line number and column where the selection started. */
  line: number;
  column: number;
  /** The 1-based line number and column where it ends: the cursor. */
  endLine: number;
  endColumn: number;
}

export interface Pos {
  row: number;
  column: number;
}

/**
 * The selection as lines of a side, or `undefined` when there is none or an end
 * is on a row with no line (a marker row of a folded run). Known limits: a
 * caret alone keeps its line and not its column; in the unified view a selection
 * from a removed row to an added row has no line of one side for an end, so only
 * the cursor line is kept; only the editor that has the focus is remembered.
 */
export function selectionToLines(
  anchor: Pos,
  cursor: Pos,
  lineOfRow: (row: number) => number | null | undefined,
): SelectionRange | undefined {
  if (anchor.row === cursor.row && anchor.column === cursor.column) return undefined;
  const line = lineOfRow(anchor.row);
  const endLine = lineOfRow(cursor.row);
  if (line == null || endLine == null) return undefined;
  return { line, column: anchor.column, endLine, endColumn: cursor.column };
}

/**
 * The selection on the rows of a new load, or `undefined` when an end line is
 * not shown now (it is in a run that is folded, or the line is gone).
 */
export function selectionToRows(
  selection: SelectionRange,
  rowOfLine: (line: number) => number | undefined,
): { anchor: Pos; cursor: Pos } | undefined {
  const anchorRow = rowOfLine(selection.line);
  const cursorRow = rowOfLine(selection.endLine);
  if (anchorRow === undefined || cursorRow === undefined) return undefined;
  return {
    anchor: { row: anchorRow, column: selection.column },
    cursor: { row: cursorRow, column: selection.endColumn },
  };
}
