// The words above a comparison: the name of the file, the source of each side
// and the count of the changes.
import { comparedPath } from "./language";
import { visibleName } from "./visibleName";

export interface SideSource {
  label: string;
  encoding: string;
  first_error: number | null;
}

const PASTED = "Pasted text";
/** A revision of Git before a path. One letter is a drive of Windows. */
const REVISION = /^([^/\\:]{2,}):(.+)$/;

/** The last part of a path without its revision, or the whole name when it has no part. */
function lastPart(label: string): string {
  const path = REVISION.exec(label)?.[2] ?? label;
  return path.split(/[\\/]/).pop() || path;
}

/** The name of the open comparison. Two files with other names show both. */
export function titleText(labels: readonly string[]): string {
  if (labels.length > 0 && labels.every((l) => l.startsWith(PASTED))) return PASTED;
  const compared = lastPart(comparedPath(labels));
  const [before = "", after = ""] = labels.map(lastPart);
  // The Git side has the revision before the path, and a new file has no other side.
  const same = labels.includes("/dev/null") || REVISION.test(labels[0] ?? "");
  return visibleName(same || before === after ? compared : `${before} → ${after}`);
}

/** Where a side comes from. The bar names the file, so a side of a repository says only its
 * revision, unless the file had another name there. */
function originText(label: string, other: string): string {
  const [, revision, path] = REVISION.exec(label) ?? [];
  const otherPath = REVISION.exec(other)?.[2];
  if (revision !== undefined && path !== undefined) {
    if (path !== (otherPath ?? other) && other !== "/dev/null") return visibleName(label);
    if (revision === "HEAD") return "Last commit";
    return visibleName(/^[0-9a-f]{40}$/.test(revision) ? revision.slice(0, 7) : revision);
  }
  return otherPath === label ? "Working copy" : visibleName(label);
}

/** The source of a side. The encoding shows only when it is not the usual one. */
export function sourceText(side: SideSource | undefined, other = ""): string {
  if (!side || side.label.startsWith(PASTED)) return "";
  const notes = [
    ...(side.encoding === "UTF-8" ? [] : [side.encoding]),
    ...(side.first_error === null ? [] : [`invalid bytes from offset ${String(side.first_error)}`]),
  ];
  return `${originText(side.label, other)}${notes.length > 0 ? ` (${notes.join(", ")})` : ""}`;
}

/** `at` is the index of the change at the caret, or null before the first one. */
export function changeText(at: number | null, total: number): string {
  if (total === 0) return "No changes";
  if (at !== null) return `${String(at + 1)} of ${String(total)}`;
  return total === 1 ? "1 change" : `${String(total)} changes`;
}
