// The words of the session controls (C-08). A missing or changed file is said
// in plain words, never hidden.
import { visibleName } from "./visibleName";

export interface Restore {
  restored: boolean;
  left: "unchanged" | "changed" | "missing";
  right: "unchanged" | "changed" | "missing";
  left_path: string;
  right_path: string;
  view: string;
  intraline: string;
  collapse: boolean;
  /** The context lines, the generated-file visibility and the glob patterns of the profile. */
  context_lines: number;
  show_generated: boolean;
  generated_globs: string[];
  /** The first visible head line to scroll to, 0 for the top. */
  scroll_line: number;
  /** The session is a repository review: the paths are the repository. */
  repository: boolean;
  /** The session is a comparison of two folders: the paths are the folders. */
  folders: boolean;
  /** The search text and the status filter of two folders. */
  search: string;
  status: string | null;
  /** The restored repository shows two revisions, not the worktree. */
  revisions: boolean;
  /** The changed file that the review had selected, if it is still changed. */
  selected_file: string | null;
  /** A thing to tell the person, for example a file that is no longer changed. */
  note: string | null;
}

export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** A default name for a saved session: the two file or folder names and the time. */
export function sessionName(left: string, right: string, now: Date): string {
  // A version of a file of a repository: HEAD:<path>, <commit>:<path> or worktree:<path>.
  const version = /^(?:HEAD|worktree|[0-9a-f]{7,40}):/;
  const repo = version.test(left) || version.test(right);
  const file = version.test(right) && !version.test(left) ? left : right;
  const pad = (n: number) => String(n).padStart(2, "0");
  const when = `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`;
  // Rust accepts 100 characters: shorten a long file name, never the time.
  const short = (name: string) => (name.length > 30 ? `${name.slice(0, 29)}…` : name);
  if (right === "") return `${short(left)} (${when})`;
  if (repo) return `${short(baseName(file.replace(version, "")))} in a repository (${when})`;
  // A new or a deleted file has a name on one side only.
  if (left === "/dev/null") return `${short(baseName(right))} (${when})`;
  if (right === "/dev/null") return `${short(baseName(left))} (${when})`;
  return `${short(baseName(left))} ↔ ${short(baseName(right))} (${when})`;
}

/** The name as Rust stores it. `trim()` of the page also removes U+FEFF; Rust keeps it. */
export function storedName(name: string): string {
  return name.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
}

export function describeRestore(r: Restore): string {
  if (r.repository) {
    const note = r.note ? ` ${visibleName(r.note)}.` : "";
    if (!r.restored) return `The session was not restored.${note}`;
    return `Repository restored: ${visibleName(r.left_path)}.${note}`;
  }
  const what = r.folders ? "folder" : "file";
  const problems: string[] = [];
  for (const [side, status, source] of [
    ["Before", r.left, r.left_path],
    ["After", r.right, r.right_path],
  ] as const) {
    const path = visibleName(source);
    if (status === "missing") problems.push(`${side}: the ${what} is missing: ${path}`);
    if (status === "changed")
      problems.push(`${side}: the ${what} changed since it was saved: ${path}`);
  }
  if (!r.restored) return `The session was not restored. ${problems.join(". ")}.`;
  if (r.folders) {
    const note = r.note ? ` ${visibleName(r.note)}.` : "";
    return `Folders restored: ${visibleName(r.left_path)} ↔ ${visibleName(r.right_path)}.${note}`;
  }
  if (problems.length === 0) return "Session restored.";
  return `Session restored with the current files. ${problems.join(". ")}.`;
}
