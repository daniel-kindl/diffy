// Collapse of the unchanged runs in the side-by-side view (C-05, Q82). Each
// long unchanged run becomes one marker row on both sides. An unchanged run has
// the same length on both sides, so the marker rows stay aligned. A change is
// never hidden.
import { DEFAULT_CONTEXT, splitLines } from "./unified";
import type { Hunk } from "./hunks";

export interface Marker {
  /** The 1-based row of the marker in both editors. */
  line: number;
  /** The index of the unchanged run, to expand it. */
  run: number;
}

export interface Collapsed {
  base: string;
  head: string;
  /** The hunks in the rows of the collapsed texts. */
  hunks: Hunk[];
  /** For each row: the original 1-based line number, or null for a marker. */
  baseNumbers: (number | null)[];
  headNumbers: (number | null)[];
  markers: Marker[];
}

export function collapseSideBySide(
  base: string,
  head: string,
  hunks: readonly Hunk[],
  context: number = DEFAULT_CONTEXT,
  expanded: ReadonlySet<number> = new Set(),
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
    const before = first ? 0 : context;
    const after = last ? 0 : context;
    const hidden = length - before - after;
    const collapse = hidden > 1 && !expanded.has(index);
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
      markers.push({ line: outA.length, run: index });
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
