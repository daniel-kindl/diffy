// The filters of the changed-file list (R-02). The page sends a value, and Rust
// checks it: an empty value means no filter.
const STATUSES = [
  "added",
  "modified",
  "deleted",
  "renamed",
  "conflict",
  // Only a comparison of two folders has these.
  "identical",
  "equivalent",
  "unreadable",
] as const;

/** The status to send, or null for all. An unknown value is no filter. */
export function parseStatus(value: string): (typeof STATUSES)[number] | null {
  return STATUSES.find((s) => s === value) ?? null;
}

/** "yes" for the reviewed files, "no" for the others, anything else for all. */
export function parseReviewed(value: string): boolean | null {
  if (value === "yes") return true;
  if (value === "no") return false;
  return null;
}
