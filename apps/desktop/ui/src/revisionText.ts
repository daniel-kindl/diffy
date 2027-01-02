/** What the similarity rename search did (Q67), as Rust reports it. */
export interface RenameOutcome {
  renames: number;
  /** The old and the new path of each one. */
  paths: [string, string][];
  complete: boolean;
  cancelled: boolean;
  not_applicable: boolean;
}

/** The sentence about the search. */
export function renameText(o: RenameOutcome): string {
  if (o.not_applicable) return "";
  if (o.cancelled) return "The search for renames stopped.";
  // Nobody asked for the search, so it says nothing when it changes nothing.
  if (o.renames === 0 && o.complete) return "";
  const found =
    o.renames === 0
      ? "No renamed file with changes was found."
      : o.renames === 1
        ? "1 renamed file with changes was found."
        : `${String(o.renames)} renamed files with changes were found.`;
  return o.complete ? found : `${found} The search reached its limit and may have missed some.`;
}
