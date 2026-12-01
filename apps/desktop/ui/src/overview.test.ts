import { describe, expect, it } from "vitest";
import { overviewText, type Overview } from "./overview";

const base: Overview = {
  files_total: 5,
  files_reviewed: 3,
  findings_total: 0,
  findings_unresolved: 0,
  blockers_unresolved: 0,
  outdated: 0,
  progress_percent: 60,
  review_key: 1,
};

describe("overviewText", () => {
  it("says the progress and that there are no findings", () => {
    expect(overviewText(base)).toBe("3 of 5 files reviewed (60%). No findings.");
  });

  it("says the unresolved findings, the blockers and the outdated anchors", () => {
    expect(
      overviewText({
        ...base,
        findings_total: 4,
        findings_unresolved: 3,
        blockers_unresolved: 1,
        outdated: 2,
      }),
    ).toBe(
      "3 of 5 files reviewed (60%). 3 unresolved findings, 1 blocker, 2 no longer fit the file.",
    );
  });

  it("uses the singular and leaves out a zero count", () => {
    expect(
      overviewText({
        ...base,
        files_total: 1,
        files_reviewed: 1,
        progress_percent: 100,
        findings_total: 2,
        findings_unresolved: 1,
      }),
    ).toBe("1 of 1 file reviewed (100%). 1 unresolved finding.");
  });

  it("says there are no changed files", () => {
    expect(
      overviewText({ ...base, files_total: 0, files_reviewed: 0, progress_percent: 100 }),
    ).toBe("No changed files. No findings.");
  });
});
