// The unified view (C-05): one editor with the removed lines before the added
// lines of each hunk. It comes from the same canonical hunks as the
// side-by-side view, so the views never disagree.
import type { Hunk } from "./hunks";
import type { LineRange } from "./reviewNotes";

type UnifiedKind = "context" | "removed" | "added" | "collapsed";

interface UnifiedLine {
  kind: UnifiedKind;
  text: string;
  /** 1-based line numbers in the base and in the head. */
  base: number | null;
  head: number | null;
  /** The lines of each file that a collapsed line stands for. */
  folded?: { base: LineRange; head: LineRange };
}

/** Split text into lines. A final newline does not make an empty last line. */
export function splitLines(text: string): string[] {
  if (text === "") return [];
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  return lines;
}

export function unifiedLines(base: string, head: string, hunks: readonly Hunk[]): UnifiedLine[] {
  const a = splitLines(base);
  const b = splitLines(head);
  const out: UnifiedLine[] = [];
  let i = 0;
  let j = 0;
  for (const h of hunks) {
    while (i < h.base.start) {
      out.push({ kind: "context", text: a[i] ?? "", base: i + 1, head: j + 1 });
      i++;
      j++;
    }
    if (h.ignored) {
      // Blank lines only: shown as context, with the head text.
      const n = h.base.end - h.base.start;
      for (let k = 0; j < h.head.end; k++, j++) {
        out.push({
          kind: "context",
          text: b[j] ?? "",
          base: k < n ? h.base.start + k + 1 : null,
          head: j + 1,
        });
      }
      i = h.base.end;
      continue;
    }
    for (; i < h.base.end; i++) {
      out.push({ kind: "removed", text: a[i] ?? "", base: i + 1, head: null });
    }
    for (; j < h.head.end; j++) {
      out.push({ kind: "added", text: b[j] ?? "", base: null, head: j + 1 });
    }
  }
  while (i < a.length) {
    out.push({ kind: "context", text: a[i] ?? "", base: i + 1, head: j + 1 });
    i++;
    j++;
  }
  return out;
}

/** The label of the line number column: the base and the head numbers. */
export function lineLabel(line: UnifiedLine | undefined): string {
  if (!line) return "";
  return `${line.base?.toString() ?? ""} ${line.head?.toString() ?? ""}`.trim().replace(" ", " | ");
}

/** The 1-based line numbers where a run of changed lines starts. */
export function changeStarts(lines: readonly UnifiedLine[]): number[] {
  const starts: number[] = [];
  lines.forEach((l, i) => {
    const changed = (k: UnifiedKind | undefined) => k === "removed" || k === "added";
    if (changed(l.kind) && (i === 0 || !changed(lines[i - 1]?.kind))) starts.push(i + 1);
  });
  return starts;
}

/** The most unchanged lines that stay visible around a change. Q82 default. */
export const DEFAULT_CONTEXT = 3;

/** The first and the last line of one file in a run. */
function extent(run: readonly UnifiedLine[], side: "base" | "head"): LineRange {
  const numbers = run.flatMap((l) => l[side] ?? []);
  return { start: numbers[0] ?? 1, end: numbers.at(-1) ?? 1 };
}

/**
 * Collapse each run of unchanged lines that is more than `2 * context` long into
 * one marker line, and keep `context` lines next to each change. A change is
 * never hidden. With no change at all, the whole text is one collapsed run.
 */
export function collapseUnchanged(
  lines: readonly UnifiedLine[],
  context = DEFAULT_CONTEXT,
): UnifiedLine[] {
  const out: UnifiedLine[] = [];
  let i = 0;
  while (i < lines.length) {
    if (lines[i]?.kind !== "context") {
      out.push(lines[i] as UnifiedLine);
      i++;
      continue;
    }
    let end = i;
    while (end < lines.length && lines[end]?.kind === "context") end++;
    const before = i === 0 ? 0 : context;
    const after = end === lines.length ? 0 : context;
    const hidden = end - i - before - after;
    if (hidden > 1) {
      out.push(...lines.slice(i, i + before));
      const run = lines.slice(i + before, end - after);
      out.push({
        kind: "collapsed",
        text: `${String(hidden)} unchanged lines`,
        base: null,
        head: null,
        folded: { base: extent(run, "base"), head: extent(run, "head") },
      });
      out.push(...lines.slice(end - after, end));
    } else {
      out.push(...lines.slice(i, end));
    }
    i = end;
  }
  return out;
}
