// The findings of a review at their lines (#652): which lines a new finding is for, and
// the card that shows a finding below its last line.

import type { Hunk } from "./hunks";

export interface LineRange {
  start: number;
  end: number;
}

interface CardFinding {
  id: number;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
}

/** "Line 4" or "Lines 4–6". */
export function linesText({ start, end }: LineRange): string {
  return start === end ? `Line ${String(start)}` : `Lines ${String(start)}–${String(end)}`;
}

/**
 * The 1-based line after the change that stands beside a line from before it. A finding
 * is always at the lines of the new version. A line that is gone gives the line that took
 * its place, or else the one above the place.
 */
export function headLine(baseLine: number, hunks: readonly Hunk[]): number {
  let shift = 0;
  const at = baseLine - 1;
  for (const { base, head } of hunks) {
    if (at < base.start) break;
    if (at < base.end) {
      const lines = head.end - head.start;
      return lines === 0
        ? Math.max(1, head.start)
        : head.start + Math.min(at - base.start, lines - 1) + 1;
    }
    shift = head.end - base.end;
  }
  return Math.max(1, baseLine + shift);
}

/** The hunks with the two sides changed: for a comparison that the person swapped. */
export function flipped(hunks: readonly Hunk[]): Hunk[] {
  return hunks.map(({ base, head, ...rest }) => ({ ...rest, base: head, head: base }));
}

/**
 * The lines that each row of an editor stands for, in a file of `total` lines. A row of
 * folded lines stands for all of them. `numbers` has the line of each row, null for a
 * fold, and 0 for a row with no line of this file.
 */
export function rowRanges(
  numbers: readonly (number | null)[],
  total: number,
): (LineRange | undefined)[] {
  const inFile = (line: number) => Math.max(1, Math.min(line, total));
  let before = 0;
  return numbers.map((n, i) => {
    if (n === 0) return undefined;
    if (n !== null) {
      before = n;
      return { start: inFile(n), end: inFile(n) };
    }
    const next = numbers.slice(i + 1).find((later) => later !== null && later > 0);
    return { start: inFile(before + 1), end: inFile((next ?? total + 1) - 1) };
  });
}

/** The lines of the reviewed file for the rows of the other file in its own editor. */
export function rangesBeside(
  ranges: readonly (LineRange | undefined)[],
  total: number,
  hunks: readonly Hunk[],
): LineRange[] {
  const line = (n: number) => Math.max(1, Math.min(headLine(n, hunks), total));
  return ranges.map((r) => ({ start: line(r?.start ?? 1), end: line(r?.end ?? 1) }));
}

/** The lines for a selection of rows. An editor can have an empty row after the last line. */
export function linesOfRows(ranges: readonly LineRange[], rows: LineRange): LineRange {
  const at = (row: number) => ranges[Math.min(row, ranges.length) - 1];
  const start = at(rows.start)?.start ?? 1;
  return { start, end: Math.max(start, at(rows.end)?.end ?? start) };
}

/**
 * Where lines are after their file changed, or undefined when that is not certain. What
 * stands before or after the whole change moves with it. Inside it, the same text must
 * be there exactly once.
 */
export function movedLines(
  before: readonly string[],
  after: readonly string[],
  at: LineRange,
): LineRange | undefined {
  const least = Math.min(before.length, after.length);
  let top = 0;
  while (top < least && before[top] === after[top]) top++;
  if (at.end <= top) return at;
  let bottom = 0;
  const same = () => before[before.length - 1 - bottom] === after[after.length - 1 - bottom];
  while (bottom < least - top && same()) bottom++;
  const shift = after.length - before.length;
  if (at.start > before.length - bottom) return { start: at.start + shift, end: at.end + shift };
  const text = before.slice(at.start - 1, at.end);
  const found = after.flatMap((_, i) =>
    text.every((line, k) => after[i + k] === line) ? [i] : [],
  );
  const [first] = found;
  if (first === undefined || found.length > 1) return undefined;
  return { start: first + 1, end: first + text.length };
}

/**
 * The 1-based row of the editor for a line of its side. `numbers` has the line of each
 * row, and null for a row of folded lines. A line in a fold gives the row of the fold,
 * and a line after the end gives the last row.
 */
export function rowForLine(numbers: readonly (number | null)[], line: number): number {
  const later = numbers.findIndex((n) => n !== null && n >= line);
  if (later < 0) return Math.max(1, numbers.length);
  return numbers[later] === line ? later + 1 : Math.max(1, later);
}

/** The row of the other editor that is beside a row, by the hunks in rows. */
export function rowBeside(row: number, hunks: readonly Hunk[]): number {
  let shift = 0;
  for (const { base, head } of hunks) {
    if (row <= head.start) break;
    if (row <= head.end) return base.start + Math.min(row - head.start, base.end - base.start);
    shift = base.end - head.end;
  }
  return row + shift;
}

const capital = (word: string): string => word.charAt(0).toUpperCase() + word.slice(1);

/** The card of a finding: its severity, its category, its notes and Resolve. */
export function findingCard(f: CardFinding, resolve: () => void): HTMLElement {
  const lines = linesText({ start: f.start_line, end: f.end_line });
  const card = document.createElement("article");
  card.className = "finding-card";
  card.dataset["severity"] = f.severity;
  card.setAttribute("aria-label", `Finding, ${lines.toLowerCase()}`);
  const head = document.createElement("div");
  head.className = "finding-head";
  const severity = document.createElement("strong");
  severity.textContent = capital(f.severity);
  const facts = document.createElement("span");
  facts.textContent = `${capital(f.category)}, ${lines.toLowerCase()}`;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "quiet";
  button.textContent = "Resolve";
  button.dataset["finding"] = String(f.id);
  button.setAttribute("aria-label", `Resolve the finding at ${lines.toLowerCase()}`);
  button.addEventListener("click", resolve);
  head.append(severity, facts, button);
  const notes = document.createElement("p");
  notes.textContent = f.notes;
  card.append(head, notes);
  return card;
}
