import { describe, expect, it } from "vitest";
import { renameText, type RenameOutcome } from "./revisionText";

const outcome = (o: Partial<RenameOutcome>): RenameOutcome => ({
  renames: 0,
  paths: [],
  complete: true,
  cancelled: false,
  not_applicable: false,
  ...o,
});

describe("renameText", () => {
  it("says what was found", () => {
    expect(renameText(outcome({}))).toBe("");
    expect(renameText(outcome({ complete: false }))).toBe(
      "No renamed file with changes was found. The search reached its limit and may have missed some.",
    );
    expect(renameText(outcome({ renames: 1 }))).toBe("1 renamed file with changes was found.");
    expect(renameText(outcome({ renames: 3 }))).toBe("3 renamed files with changes were found.");
  });

  it("says when the search reached its limit", () => {
    expect(renameText(outcome({ renames: 2, complete: false }))).toContain("may have missed some");
  });

  it("says when the search was cancelled, and nothing when there is nothing to search", () => {
    expect(renameText(outcome({ cancelled: true }))).toBe("The search for renames stopped.");
    expect(renameText(outcome({ not_applicable: true }))).toBe("");
  });
});
