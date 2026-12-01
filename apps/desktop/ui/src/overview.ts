// The review overview (R-06): progress, unresolved findings and anchors that no
// longer fit. Rust counts. The page only says it.
export interface Overview {
  files_total: number;
  files_reviewed: number;
  findings_total: number;
  findings_unresolved: number;
  blockers_unresolved: number;
  outdated: number;
  progress_percent: number;
  review_key: number;
}

const plural = (n: number, one: string, many: string): string =>
  `${String(n)} ${n === 1 ? one : many}`;

/** One line for the status region and the screen reader. */
export function overviewText(o: Overview): string {
  const progress =
    o.files_total === 0
      ? "No changed files."
      : `${String(o.files_reviewed)} of ${plural(o.files_total, "file", "files")} reviewed (${String(o.progress_percent)}%).`;
  if (o.findings_total === 0) return `${progress} No findings.`;
  const parts = [`${plural(o.findings_unresolved, "unresolved finding", "unresolved findings")}`];
  if (o.blockers_unresolved > 0) {
    parts.push(plural(o.blockers_unresolved, "blocker", "blockers"));
  }
  if (o.outdated > 0) parts.push(`${String(o.outdated)} no longer fit the file`);
  return `${progress} ${parts.join(", ")}.`;
}
