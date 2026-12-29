// The place of the user across a refresh (L-04). A refresh loads the same
// comparison again. The scroll position stays when it is the same comparison in
// the same view, and starts at the top when it is another one. The expanded
// runs and the cursor stay only when the changes are the same too, because a
// run number means another run when the hunks differ.
import type { Hunk } from "./hunks";
import type { SelectionRange } from "./selection";

export interface Cursor {
  side: "left" | "right";
  /** The 1-based line number of that side, not an editor row. */
  line: number;
  /** A text selection that started or ended here, as lines of the same side. */
  selection?: SelectionRange;
}

/** The runs that the person opened, with the lines that show at each end of a run. */
export type Expanded = readonly (readonly [run: number, lines: number])[];

export interface ViewMemory {
  key: string;
  scrollTop: number;
  /** The identity of the hunks that the expanded runs and the cursor belong to. */
  hunks: string;
  expanded: Expanded;
  cursor: Cursor | null;
}

/** What makes two loads the same place: the two sources and the view mode. */
export function viewKey(labels: readonly (string | undefined)[], unified: boolean): string {
  return `${unified ? "unified" : "split"}|${labels.map((l) => l ?? "").join("|")}`;
}

/** The identity of the changes: two loads with the same hunks fold the same runs. */
export function hunksKey(hunks: readonly Hunk[]): string {
  return hunks
    .map(
      (h) => `${h.base.start}-${h.base.end}:${h.head.start}-${h.head.end}${h.ignored ? "i" : ""}`,
    )
    .join(",");
}

/** The scroll to restore for a new load, or 0 when it is another place. */
export function scrollToRestore(memory: ViewMemory | undefined, key: string): number {
  return memory && memory.key === key && memory.scrollTop > 0 ? memory.scrollTop : 0;
}

/** The expanded runs and the cursor to restore, or nothing when the changes differ. */
export function stateToRestore(
  memory: ViewMemory | undefined,
  key: string,
  hunks: string,
): { expanded: Expanded; cursor: Cursor | null } {
  if (memory && memory.key === key && memory.hunks === hunks) {
    return { expanded: memory.expanded, cursor: memory.cursor };
  }
  return { expanded: [], cursor: null };
}
