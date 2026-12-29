// Collapse of the unchanged runs in the side-by-side view (C-05, Q82). Each
// long unchanged run becomes one marker row on both sides. An unchanged run has
// the same length on both sides, so the marker rows stay aligned. A change is
// never hidden.
import { DEFAULT_CONTEXT, splitLines } from "./unified";
import type { Hunk } from "./hunks";
import type { LineRange } from "./reviewNotes";

interface Marker {
  /** The 1-based row of the marker in the editor of each side. The rows differ after
   * a change that has more lines on one side. */
  rows: { base: number; head: number };
  /** The index of the unchanged run, to expand it. */
  run: number;
  /** The lines that the marker hides, as the first 1-based line of each side and the count. */
  hidden: { base: number; head: number; count: number };
}

interface Collapsed {
  base: string;
  head: string;
  /** The hunks in the rows of the collapsed texts. */
  hunks: Hunk[];
  /** For each row: the original 1-based line number, or null for a marker. */
  baseNumbers: (number | null)[];
  headNumbers: (number | null)[];
  markers: Marker[];
}

/** The lines that one click on a marker shows at each end that is beside a change. */
export const EXPAND_STEP = 20;

/** `expanded` has the lines that are open at each end of a run, by the index of the run. */
export function collapseSideBySide(
  base: string,
  head: string,
  hunks: readonly Hunk[],
  context: number = DEFAULT_CONTEXT,
  expanded: ReadonlyMap<number, number> = new Map(),
): Collapsed {
  const a = splitLines(base);
  const b = splitLines(head);
  const outA: string[] = [];
  const outB: string[] = [];
  const numA: (number | null)[] = [];
  const numB: (number | null)[] = [];
  const markers: Marker[] = [];
  const outHunks: Hunk[] = [];
  let i = 0;
  let j = 0;
  let run = 0;

  const unchanged = (length: number, first: boolean, last: boolean): void => {
    const index = run++;
    // The run opens beside a change. A text with no change opens from its start.
    const open = expanded.get(index) ?? 0;
    const before = (first ? 0 : context) + (first && !last ? 0 : open);
    const after = last ? 0 : context + open;
    const hidden = length - before - after;
    const collapse = hidden > 1;
    const keepBefore = collapse ? before : length;
    const keepAfter = collapse ? after : 0;
    const row = (k: number) => {
      outA.push(a[i + k] ?? "");
      outB.push(b[j + k] ?? "");
      numA.push(i + k + 1);
      numB.push(j + k + 1);
    };
    for (let k = 0; k < keepBefore; k++) row(k);
    if (collapse) {
      const text = `${String(hidden)} unchanged lines`;
      outA.push(text);
      outB.push(text);
      numA.push(null);
      numB.push(null);
      markers.push({
        rows: { base: outA.length, head: outB.length },
        run: index,
        hidden: { base: i + keepBefore + 1, head: j + keepBefore + 1, count: hidden },
      });
      for (let k = length - keepAfter; k < length; k++) row(k);
    }
    i += length;
    j += length;
  };

  for (const h of hunks) {
    unchanged(h.base.start - i, run === 0, false);
    const start = { base: outA.length, head: outB.length };
    for (; i < h.base.end; i++) {
      outA.push(a[i] ?? "");
      numA.push(i + 1);
    }
    for (; j < h.head.end; j++) {
      outB.push(b[j] ?? "");
      numB.push(j + 1);
    }
    outHunks.push({
      base: { start: start.base, end: outA.length },
      head: { start: start.head, end: outB.length },
      ...(h.ignored ? { ignored: true } : {}),
    });
  }
  unchanged(a.length - i, run === 0, true);
  const text = (lines: string[]) => (lines.length === 0 ? "" : `${lines.join("\n")}\n`);
  return {
    base: text(outA),
    head: text(outB),
    hunks: outHunks,
    baseNumbers: numA,
    headNumbers: numB,
    markers,
  };
}

/** The line beside the marker of a run, at its change. It is on the base side when the change
 * has no lines in the head. `step` goes from the marker to that line. */
export function besideMarker(
  { markers, baseNumbers, headNumbers }: Collapsed,
  run: number,
): { side: "base" | "head"; row: number; line: number; step: 1 | -1 } | undefined {
  const rows = markers.find((m) => m.run === run)?.rows;
  if (!rows) return undefined;
  // The first run has its change below the marker, the others have one above it.
  const step = rows.base === 1 && rows.head === 1 ? 1 : -1;
  for (const [side, numbers] of [
    ["head", headNumbers],
    ["base", baseNumbers],
  ] as const) {
    const row = rows[side] + step;
    const line = numbers[row - 1];
    if (line != null) return { side, row, line, step };
  }
  return undefined;
}

/** The lines that each row of one side stands for: a marker stands for all that it hides. */
export function rowLines(
  numbers: readonly (number | null)[],
  markers: readonly Marker[],
  side: "base" | "head",
): LineRange[] {
  const hidden = new Map(markers.map((m) => [m.rows[side], m.hidden]));
  return numbers.map((n, i) => {
    const fold = hidden.get(i + 1);
    const start = fold?.[side] ?? n ?? 1;
    return { start, end: start + (fold?.count ?? 1) - 1 };
  });
}

/** The marker that hides a 1-based line of one side, if a marker does. */
export function markerHiding(
  markers: readonly Marker[],
  side: "base" | "head",
  line: number,
): Marker | undefined {
  return markers.find((m) => {
    const first = m.hidden[side];
    return line >= first && line < first + m.hidden.count;
  });
}

/** The 1-based row that shows a 1-based line, or undefined when no row does. */
export function rowOf(numbers: readonly (number | null)[], line: number): number | undefined {
  const i = numbers.indexOf(line);
  return i < 0 ? undefined : i + 1;
}

/** The first line number at or after `row` (1-based), skipping rows that have none. */
export function firstNumberFrom(numbers: readonly (number | null)[], row: number): number | null {
  for (let i = Math.max(row - 1, 0); i < numbers.length; i++) {
    const n = numbers[i];
    if (n != null) return n;
  }
  return null;
}

/** The 1-based row that shows `line`, or the first row that shows a later line. */
export function rowAtOrAfter(numbers: readonly (number | null)[], line: number): number | null {
  const i = numbers.findIndex((n) => n != null && n >= line);
  return i < 0 ? null : i + 1;
}
