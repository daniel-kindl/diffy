// The line of one finding in the findings list. Pure, so it is tested without a page.

export interface ReviewFindingText {
  path: string;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
  resolved: boolean;
  /** A carried finding that stayed on the earlier commits (O-05). */
  outdated: boolean;
}

/** The text of a finding, with a tag for a resolved and for an outdated one. */
export function describeReviewFinding(f: ReviewFindingText): string {
  const tags = `${f.resolved ? "Resolved: " : ""}${f.outdated ? "Outdated: " : ""}`;
  return `${tags}${f.severity} ${f.category} ${f.path}:${String(f.start_line)}-${String(f.end_line)} ${f.notes}`;
}
