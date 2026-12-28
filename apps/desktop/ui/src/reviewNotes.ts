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
