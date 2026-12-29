// The wrap of long lines: when the text wraps, and how the two sides stay level with it.

import { gaps, type Hunk } from "./hunks";

export type WrapMode = "text" | "always" | "never";

export function parseWrap(value: string | null | undefined): WrapMode {
  return value === "always" || value === "never" ? value : "text";
}

const TEXT_EXTENSIONS = new Set(["md", "markdown", "mdx", "txt", "rst", "adoc", "org", "tex"]);
const TEXT_NAMES = new Set(["README", "LICENSE", "COPYING", "NOTICE", "CHANGELOG"]);

/** Does the text of this file wrap? In code the end of a line has a meaning of its own, so
 * only a file of prose wraps by itself. */
export function wraps(mode: WrapMode, path: string): boolean {
  if (mode !== "text") return mode === "always";
  const name = path.split(/[\\/]/).pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot < 0 ? TEXT_NAMES.has(name) : TEXT_EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

/** The columns that a line can take at most, for a quick no: a tab counts in full, and a
 * character outside ASCII can be two columns wide. */
export function widest(line: string, tabSize: number): number {
  let width = 0;
  for (let i = 0; i < line.length; i++) {
    const code = line.charCodeAt(i);
    width += code === 9 ? tabSize : code > 126 ? 2 : 1;
  }
  return width;
}

/** Blank space after a row of one side. */
export interface Space {
  side: "base" | "head";
  /** Beside one wrapped row, or beside the rows that only the other side has. */
  kind: "row" | "gap";
  afterLine: number;
  height: number;
}

/** The height that each wrapped row has above the height of one line, by its 1-based row. */
export type Extra = ReadonlyMap<number, number>;

/**
 * The blank space that keeps the rows level: after the shorter side of each change, and
 * after a row that wraps to fewer lines than the row beside it. In a change, row k of one
 * side is beside row k of the other one.
 */
export function levels(
  hunks: readonly Hunk[],
  extra: { base: Extra; head: Extra },
  lineHeight: number,
): Space[] {
  const out: Space[] = [];
  const baseRows = [...extra.base.keys()].sort((a, b) => a - b);
  const headRows = [...extra.head.keys()].sort((a, b) => a - b);
  // The rows leave their list when the walk passes them.
  const upTo = (rows: number[], last: number): number => {
    const end = rows.findIndex((row) => row > last);
    return end < 0 ? rows.length : end;
  };
  // `count` rows that are beside each other, from the 0-based rows `base` and `head`.
  const paired = (base: number, head: number, count: number): void => {
    const offsets = new Set<number>();
    for (const row of baseRows.splice(0, upTo(baseRows, base + count))) offsets.add(row - base);
    for (const row of headRows.splice(0, upTo(headRows, head + count))) offsets.add(row - head);
    for (const k of [...offsets].sort((a, b) => a - b)) {
      const more = (extra.base.get(base + k) ?? 0) - (extra.head.get(head + k) ?? 0);
      if (more > 0) out.push({ side: "head", kind: "row", afterLine: head + k, height: more });
      if (more < 0) out.push({ side: "base", kind: "row", afterLine: base + k, height: -more });
    }
  };
  // The rows of the longer side of a change that have nothing beside them.
  const alone = (rows: number[], last: number, of: Extra): number =>
    rows.splice(0, upTo(rows, last)).reduce((sum, row) => sum + (of.get(row) ?? 0), 0);
  let base = 0;
  let head = 0;
  for (const h of hunks) {
    paired(base, head, h.base.start - base);
    paired(
      h.base.start,
      h.head.start,
      Math.min(h.base.end - h.base.start, h.head.end - h.head.start),
    );
    for (const gap of gaps([h])) {
      const height =
        gap.side === "head"
          ? alone(baseRows, h.base.end, extra.base)
          : alone(headRows, h.head.end, extra.head);
      out.push({
        side: gap.side,
        kind: "gap",
        afterLine: gap.afterLine,
        height: gap.lines * lineHeight + height,
      });
    }
    base = h.base.end;
    head = h.head.end;
  }
  paired(base, head, Infinity);
  return out;
}
