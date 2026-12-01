// The words of the session controls (C-08). A missing or changed file is said
// in plain words, never hidden.
export interface Restore {
  restored: boolean;
  left: "unchanged" | "changed" | "missing";
  right: "unchanged" | "changed" | "missing";
  left_path: string;
  right_path: string;
  view: string;
  intraline: string;
  collapse: boolean;
  /** The first visible head line to scroll to, 0 for the top. */
  scroll_line: number;
}

export function baseName(path: string): string {
  return path.split(/[\\/]/).pop() ?? path;
}

/** A default name for a saved session: the two file names and the time. */
export function sessionName(left: string, right: string, now: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const when = `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(now.getHours())}:${pad(now.getMinutes())}`;
  // Rust accepts 100 characters: shorten a long file name, never the time.
  const short = (name: string) => (name.length > 30 ? `${name.slice(0, 29)}…` : name);
  return `${short(baseName(left))} ↔ ${short(baseName(right))} (${when})`;
}

export function describeRestore(r: Restore): string {
  const problems: string[] = [];
  for (const [side, status, path] of [
    ["Base", r.left, r.left_path],
    ["Head", r.right, r.right_path],
  ] as const) {
    if (status === "missing") problems.push(`${side} file is missing: ${path}`);
    if (status === "changed") problems.push(`${side} file changed since it was saved: ${path}`);
  }
  if (!r.restored) return `The session was not restored. ${problems.join(". ")}.`;
  if (problems.length === 0) return "Session restored.";
  return `Session restored with the current files. ${problems.join(". ")}.`;
}
