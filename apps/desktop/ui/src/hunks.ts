/** A canonical hunk from Rust. Lines are 0-based and the end is exclusive. */
export interface Hunk {
  base: { start: number; end: number };
  head: { start: number; end: number };
  /** Blank lines only, and the view ignores blank lines: kept for alignment, not marked. */
  ignored?: boolean;
}

type ChangeKind = "added" | "removed" | "modified";

export interface LineDecoration {
  /** 1-based, as Monaco numbers lines. */
  startLine: number;
  endLine: number;
  kind: "added" | "removed";
}

export function kindOf(h: Hunk): ChangeKind {
  const removed = h.base.end - h.base.start;
  const added = h.head.end - h.head.start;
  if (removed === 0) return "added";
  if (added === 0) return "removed";
  return "modified";
}

/** The decorations for the two editors: what Before loses and what After gains. A pure insertion has no base line. */
export function decorations(hunks: readonly Hunk[]): {
  left: LineDecoration[];
  right: LineDecoration[];
} {
  const left: LineDecoration[] = [];
  const right: LineDecoration[] = [];
  for (const h of hunks) {
    if (h.ignored) continue;
    if (h.base.end > h.base.start) {
      left.push({ startLine: h.base.start + 1, endLine: h.base.end, kind: "removed" });
    }
    if (h.head.end > h.head.start) {
      right.push({ startLine: h.head.start + 1, endLine: h.head.end, kind: "added" });
    }
  }
  return { left, right };
}

/** The next or previous start in the sorted `starts`, wrapping around. */
export function nextStart(
  starts: readonly number[],
  current: number,
  direction: 1 | -1,
): number | undefined {
  if (starts.length === 0) return undefined;
  if (direction === 1) return starts.find((s) => s > current) ?? starts[0];
  return [...starts].reverse().find((s) => s < current) ?? starts[starts.length - 1];
}

/** The 1-based line of the head side where each marked change starts. */
export function hunkStarts(hunks: readonly Hunk[]): number[] {
  return hunks.filter((h) => !h.ignored).map((h) => h.head.start + 1);
}

/** The index of the last start at or above `line`, or null above the first one. */
export function changeAt(starts: readonly number[], line: number): number | null {
  const before = starts.filter((s) => s <= line).length;
  return before === 0 ? null : before - 1;
}

interface Gap {
  /** The editor that needs blank space: the side with fewer lines in the hunk. */
  side: "base" | "head";
  /** The 1-based line after which the blank space goes. 0 is above the first line. */
  afterLine: number;
  /** The height of the gap in lines. */
  lines: number;
}

/**
 * The blank space that aligns the two editors (C-05). A hunk with 2 removed
 * and 5 added lines gives the base editor a gap of 3 lines after its last
 * hunk line, so the next unchanged line is at the same height on both sides.
 */
export function gaps(hunks: readonly Hunk[]): Gap[] {
  const out: Gap[] = [];
  for (const h of hunks) {
    const removed = h.base.end - h.base.start;
    const added = h.head.end - h.head.start;
    if (removed < added) out.push({ side: "base", afterLine: h.base.end, lines: added - removed });
    if (added < removed) out.push({ side: "head", afterLine: h.head.end, lines: removed - added });
  }
  return out;
}

/**
 * What a screen reader hears for the line of the caret (Q85): the side, the line
 * number as shown, and the kind of change. The line is 1-based and the hunks are
 * in 0-based lines of the file, as Rust gives them. A hunk of blank lines that
 * the view ignores is named so, since the page does not mark it.
 */
export function describeCaret(side: "base" | "head", line: number, hunks: readonly Hunk[]): string {
  const name = side === "base" ? "Before" : "After";
  const at = line - 1;
  const hit = hunks.find((h) => {
    const r = side === "base" ? h.base : h.head;
    return at >= r.start && at < r.end;
  });
  if (!hit) return `${name}, line ${String(line)}, unchanged`;
  if (hit.ignored) return `${name}, line ${String(line)}, blank lines ignored`;
  return `${name}, line ${String(line)}, ${kindOf(hit)}`;
}

/**
 * The lines of the head side where text was only removed: the line that follows it.
 * That side has no line of the change, and its ruler still shows a stripe there.
 */
export function removedAt(hunks: readonly Hunk[], lineCount: number): number[] {
  return hunks
    .filter((h) => !h.ignored && kindOf(h) === "removed")
    .map((h) => Math.min(h.head.start + 1, lineCount));
}
