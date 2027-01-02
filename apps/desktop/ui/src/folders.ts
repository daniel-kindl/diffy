// A comparison of two folders (FD-01): what Rust lists, and the texts of the page.

export interface FolderFile {
  path: string;
  status: string;
}

export interface FolderInfo {
  /** The paths of the two folders. */
  base: string;
  head: string;
  /** The file that a restored session had open, until a file is open. */
  restored: { path: string; line: number } | null;
  /** The folders that hold nothing on either side. */
  folders: FolderFile[];
  /** What a file says besides its status, by path. */
  notes: Record<string, string>;
  state: { kind: string; done: number; total: number; message: string | null };
  problems: number;
  first_problem: string | null;
  gitignore: boolean;
  whitespace: string;
  ignore_cr: boolean;
  ignore_blank_lines: boolean;
}

/** The statuses that only two folders have, with their names. */
export const FOLDER_STATUSES: readonly (readonly [string, string])[] = [
  ["identical", "Identical"],
  ["equivalent", "Equal, bytes differ"],
  ["unreadable", "Not compared"],
];

/** The name of a status, for example "Added". */
export function statusName(status: string): string {
  const own = FOLDER_STATUSES.find(([key]) => key === status);
  return own ? own[1] : `${status.charAt(0).toUpperCase()}${status.slice(1)}`;
}

const MARKS: Record<string, string> = {
  added: "+",
  deleted: "-",
  modified: "~",
  renamed: "\u203a",
  conflict: "!",
  identical: "=",
  equivalent: "\u2248",
  unreadable: "!",
};

/** The mark of a status in the list. The gutter of the editors has the same ones. */
export function statusMark(status: string): string {
  return MARKS[status] ?? "?";
}

/** The accessible name of a file in the list: the status, the name and the review. */
export function fileRowName(
  file: { status: string; reviewed: boolean },
  name: string,
  facts: RowFacts = {},
): string {
  const { added = 0, removed = 0, findings = 0 } = facts;
  return [
    statusName(file.status),
    name,
    ...(file.reviewed ? ["reviewed"] : []),
    ...(added > 0 ? [`${String(added)} added`] : []),
    ...(removed > 0 ? [`${String(removed)} removed`] : []),
    ...(findings > 0 ? [`${String(findings)} ${findings === 1 ? "finding" : "findings"}`] : []),
  ].join(", ");
}

/** What a file row of a repository says besides its name. */
export interface RowFacts {
  added?: number;
  removed?: number;
  /** The findings that are not resolved. */
  findings?: number;
}

/** Does a file with this status have a difference, or can it have one? */
export function hasDifference(status: string): boolean {
  return status !== "identical" && status !== "equivalent";
}

/** The order of the counts in a folder row: the differences first. */
const ORDER = ["added", "deleted", "modified", "renamed", "unreadable", "equivalent", "identical"];

/** The counts of the files under each folder at any depth, by folder path. */
export function countByFolder(files: readonly FolderFile[]): Map<string, Map<string, number>> {
  const all = new Map<string, Map<string, number>>();
  for (const f of files) {
    for (let at = f.path.lastIndexOf("/"); at > 0; at = f.path.lastIndexOf("/", at - 1)) {
      const folder = f.path.slice(0, at);
      let counts = all.get(folder);
      if (!counts) {
        counts = new Map();
        all.set(folder, counts);
      }
      counts.set(f.status, (counts.get(f.status) ?? 0) + 1);
    }
  }
  return all;
}

/** The text of the counts, for example "1 added, 2 identical". */
export function countsText(counts: ReadonlyMap<string, number> | undefined): string {
  return ORDER.filter((s) => counts?.has(s))
    .map((s) => `${String(counts?.get(s) ?? 0)} ${statusName(s).toLowerCase()}`)
    .join(", ");
}

export function isRunning(info: FolderInfo): boolean {
  return info.state.kind === "listing" || info.state.kind === "comparing";
}

/** The progress of a run, or an empty text when none runs. */
export function progressText(info: FolderInfo): string {
  const { kind, done, total } = info.state;
  if (kind === "listing") return `${String(done)} files and folders found`;
  if (kind === "comparing") return `${String(done)} of ${String(total)} files compared`;
  return "";
}

/** What a run came to, for the status line. */
export function resultText(info: FolderInfo): string {
  if (isRunning(info)) return "Comparing the folders…";
  if (info.state.kind === "stopped") return "The comparison was stopped.";
  if (info.state.kind === "failed") {
    return `The folders were not compared: ${info.state.message ?? "unknown error"}`;
  }
  if (info.problems === 0) return "";
  const paths = info.problems === 1 ? "1 path" : `${String(info.problems)} paths`;
  return `${paths} could not be read. The first: ${info.first_problem ?? ""}`;
}
