// The line of one finding in the findings list. Pure, so it is tested without a page.

import { visibleName } from "./visibleName";

interface ReviewFindingText {
  path: string;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
  resolved: boolean;
}

/** The text of a finding, with a tag for a resolved one. */
export function describeReviewFinding(f: ReviewFindingText): string {
  const tags = f.resolved ? "Resolved: " : "";
  return `${tags}${f.severity} ${f.category} ${visibleName(f.path)}:${String(f.start_line)}-${String(f.end_line)} ${f.notes}`;
}
