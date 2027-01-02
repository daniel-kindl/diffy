// The findings of a review at their lines (#652): which lines a new finding is for, and
// the card that shows a finding below its last line.

import type { Hunk } from "./hunks";
import { icon } from "./icon";
import { visibleName } from "./visibleName";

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
 * What a row of an editor stands for: its lines in the reviewed file, or else its lines in
 * the other file. A row of folded lines stands for all of them.
 */
export interface FileRow {
  own?: LineRange | undefined;
  other?: LineRange | undefined;
}

/**
 * The lines of the reviewed file for a selection of rows. An editor can have an empty row
 * after the last line. `hunks` go from the other file to the reviewed one, which has
 * `total` lines.
 */
export function linesOfRows(
  rows: readonly FileRow[],
  selected: LineRange,
  total: number,
  hunks: readonly Hunk[],
): LineRange {
  const at = (row: number, end: "start" | "end"): number => {
    const { own, other } = rows[Math.min(row, rows.length) - 1] ?? {};
    const line = own ? own[end] : other ? headLine(other[end], hunks) : 1;
    return Math.max(1, Math.min(line, total));
  };
  const start = at(selected.start, "start");
  return { start, end: Math.max(start, at(selected.end, "end")) };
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
  // An empty file has no line, and its finding is at line 1.
  if (at.end > before.length) return undefined;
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
 * The 1-based row of the editor for a line of the reviewed file. A line in a fold gives the
 * row of the fold, and a line after the end gives the last row.
 */
export function rowForLine(rows: readonly FileRow[], line: number): number {
  const at = rows.findIndex(({ own }) => own !== undefined && own.end >= line);
  if (at < 0) return Math.max(1, rows.length);
  return (rows[at]?.own?.start ?? 0) <= line ? at + 1 : Math.max(1, at);
}

/** If a row is this line and not a fold that has it: the card then needs no line number. */
export function rowIsLine(rows: readonly FileRow[], row: number, line: number): boolean {
  const own = rows[row - 1]?.own;
  return own?.start === line && own.end === line;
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

/** What a row of the findings list can do. */
interface FindingActions<F> {
  open: (finding: F) => void;
  toggle: (finding: F) => void;
}

interface ListedFinding extends CardFinding {
  path: string;
  resolved: boolean;
}

/** The findings under the names of their files, and the buttons of the rows in their order.
 * `data-row` names a button again after the list is made new. */
export function findingGroups<F extends ListedFinding>(
  findings: readonly F[],
  actions: FindingActions<F>,
): { groups: HTMLElement[]; buttons: HTMLButtonElement[] } {
  const files = new Map<string, F[]>();
  for (const f of findings) files.set(f.path, [...(files.get(f.path) ?? []), f]);
  const buttons: HTMLButtonElement[] = [];
  const groups = [...files].map(([path, rows]) => {
    const cut = path.lastIndexOf("/");
    const group = document.createElement("section");
    group.setAttribute("aria-label", visibleName(path));
    const heading = document.createElement("h2");
    heading.textContent = visibleName(path.slice(cut + 1));
    if (cut > 0) {
      const folder = document.createElement("span");
      folder.textContent = ` ${visibleName(path.slice(0, cut))}`;
      heading.append(folder);
    }
    const list = document.createElement("ul");
    list.append(
      ...[...rows]
        .sort((a, b) => a.start_line - b.start_line)
        .map((f) => {
          const { row, open, toggle } = findingRow(f);
          open.addEventListener("click", () => actions.open(f));
          toggle.addEventListener("click", () => actions.toggle(f));
          buttons.push(open, toggle);
          return row;
        }),
    );
    group.append(heading, list);
    return group;
  });
  return { groups, buttons };
}

function findingRow(f: ListedFinding): Record<"open" | "toggle", HTMLButtonElement> & {
  row: HTMLLIElement;
} {
  const lines = linesText({ start: f.start_line, end: f.end_line });
  const row = document.createElement("li");
  row.className = "finding-row";
  row.dataset["severity"] = f.severity;
  const open = document.createElement("button");
  open.type = "button";
  open.className = "quiet finding-open";
  open.dataset["row"] = `${String(f.id)} open`;
  const severity = document.createElement("strong");
  severity.textContent = capital(f.severity);
  const at = document.createElement("span");
  at.className = "finding-line";
  at.textContent = ` ${lines}`;
  const notes = document.createElement("span");
  notes.className = "finding-notes";
  notes.textContent = f.notes;
  const category = document.createElement("span");
  category.className = "finding-category";
  category.textContent = ` ${capital(f.category)} `;
  open.append(severity, at, category, notes);
  const toggle = document.createElement("button");
  toggle.type = "button";
  toggle.className = "quiet finding-toggle";
  toggle.dataset["row"] = `${String(f.id)} toggle`;
  toggle.title = f.resolved ? "Reopen" : "Resolve";
  const name = visibleName(f.path.slice(f.path.lastIndexOf("/") + 1));
  toggle.setAttribute(
    "aria-label",
    `${toggle.title} the finding at ${name}, ${lines.toLowerCase()}`,
  );
  toggle.append(icon(f.resolved ? "reopen" : "check"));
  row.append(open, toggle);
  return { row, open, toggle };
}

/** The card of a finding: its severity, its category, its notes, Edit and Resolve. */
export function findingCard(
  f: CardFinding,
  { edit, resolve }: { edit: () => void; resolve: () => void },
): HTMLElement {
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
  facts.textContent = capital(f.category);
  // The editor hides the number of one line while the card is right below that line.
  const at = document.createElement("span");
  at.className = f.end_line > f.start_line ? "" : "finding-line";
  at.textContent = `, ${lines.toLowerCase()}`;
  facts.append(at);
  const change = document.createElement("button");
  change.type = "button";
  change.className = "quiet";
  change.append(icon("edit"));
  change.dataset["finding"] = `${String(f.id)} edit`;
  change.title = "Edit";
  change.setAttribute("aria-label", `Edit the finding at ${lines.toLowerCase()}`);
  change.addEventListener("click", edit);
  const button = document.createElement("button");
  button.type = "button";
  button.append(icon("check"), "Resolve");
  button.dataset["finding"] = String(f.id);
  button.setAttribute("aria-label", `Resolve the finding at ${lines.toLowerCase()}`);
  button.addEventListener("click", resolve);
  head.append(severity, facts, change, button);
  const notes = document.createElement("p");
  notes.textContent = f.notes;
  card.append(head, notes);
  return card;
}
