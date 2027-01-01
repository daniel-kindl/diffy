// What the review overview (R-06) adds to the file list and the list of findings: the
// findings whose lines are not in the file any more. Rust counts them.
export interface Overview {
  outdated: number;
}

/** The text above the findings. Empty when each one still fits its file. */
export function outdatedText({ outdated }: Overview): string {
  if (outdated === 0) return "";
  return outdated === 1
    ? "1 finding no longer fits its file"
    : `${String(outdated)} findings no longer fit their files`;
}
