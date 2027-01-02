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

/** What a comparison of two folders says before the path of a side that it cannot show. */
const FOLDER_NOTE = /^(?:No file|Symbolic link): /;

/** The revision and the path of a side. The name of a file can also have a colon: a label
 * that is the path of the other side has no revision. */
function splitLabel(label: string, other: string): { revision?: string; path: string } {
  if (FOLDER_NOTE.test(label)) return { path: label.replace(FOLDER_NOTE, "") };
  const [, revision, path] = REVISION.exec(label) ?? [];
  if (revision === undefined || path === undefined) return { path: label };
  return REVISION.exec(other)?.[2] === label ? { path: label } : { revision, path };
}

/** The last part of a path, or the whole name when it has no part. */
function lastPart(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** The name of the open comparison. Two files with other names show both. */
export function titleText(labels: readonly string[]): string {
  if (labels.length > 0 && labels.every((l) => l.startsWith(PASTED))) return PASTED;
  const [base = "", head = ""] = labels;
  const [before, after] = [splitLabel(base, head), splitLabel(head, base)];
  const compared = lastPart(comparedPath([before.path, after.path]));
  // A file of a repository can have another name before, and a new file has no other side.
  const git = before.revision !== undefined || after.revision !== undefined;
  const names = [lastPart(before.path), lastPart(after.path)];
  const same = labels.includes("/dev/null") || git || names[0] === names[1];
  return visibleName(same ? compared : names.join(" → "));
}

/** The folder of the open file, beside its name. Two files of different folders have none. */
export function folderText(labels: readonly string[]): string {
  const [base = "", head = ""] = labels;
  if (labels.some((l) => l.startsWith(PASTED))) return "";
  const sides = [splitLabel(base, head), splitLabel(head, base)];
  const paths = sides.map(({ path }) => path);
  const folderOf = (path: string): string => /^(.*)[\\/]/.exec(path)?.[1] ?? "";
  const git = sides.some(({ revision }) => revision !== undefined);
  const folder = folderOf(comparedPath(paths));
  const one = git || labels.includes("/dev/null") || paths.every((p) => folderOf(p) === folder);
  return one ? visibleName(folder) : "";
}

/** Where a side comes from. The bar names the file, so a side of a repository says only its
 * revision, unless the file had another name there. */
function originText(label: string, other: string): string {
  if (label === "/dev/null") return "No file";
  const own = splitLabel(label, other);
  const beside = splitLabel(other, label);
  if (own.path !== beside.path && other !== "/dev/null") return visibleName(label);
  if (own.revision === "HEAD") return "Last commit";
  if (own.revision !== undefined) {
    return visibleName(own.revision.replace(/^([0-9a-f]{7})[0-9a-f]{33}$/, "$1"));
  }
  return beside.revision === undefined ? visibleName(label) : "Working copy";
}

function encodingNotes(side: SideSource): string {
  return [
    ...(side.encoding === "UTF-8" ? [] : [side.encoding]),
    ...(side.first_error === null ? [] : [`invalid bytes from offset ${String(side.first_error)}`]),
  ].join(", ");
}

/** The source of a side. The encoding shows only when it is not the usual one. */
export function sourceText(side: SideSource | undefined, other = ""): string {
  if (!side || side.label.startsWith(PASTED)) return "";
  const notes = encodingNotes(side);
  return `${originText(side.label, other)}${notes === "" ? "" : ` (${notes})`}`;
}

/** What stands beside the version of a side in a repository: the path, when the file had
 * another name there, and the encoding. */
export function besideVersion(side: SideSource | undefined, other = ""): string {
  if (!side) return "";
  const own = splitLabel(side.label, other).path;
  const renamed = other !== "" && own !== splitLabel(other, side.label).path;
  return [...(renamed ? [visibleName(own)] : []), encodingNotes(side)]
    .filter((text) => text !== "")
    .join(", ");
}

/** `at` is the index of the change at the caret, or null before the first one. */
export function changeText(at: number | null, total: number): string {
  if (total === 0) return "No changes";
  if (at !== null) return `${String(at + 1)} of ${String(total)}`;
  return total === 1 ? "1 change" : `${String(total)} changes`;
}
