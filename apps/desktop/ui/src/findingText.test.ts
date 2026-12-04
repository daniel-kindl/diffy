import { describe, expect, it } from "vitest";
import { describeReviewFinding } from "./findingText";

const f = {
  path: "a.txt",
  start_line: 2,
  end_line: 3,
  severity: "major",
  category: "tests",
  notes: "check it",
  resolved: false,
  outdated: false,
};

describe("finding line", () => {
  it("shows the fields of a finding", () => {
    expect(describeReviewFinding(f)).toBe("major tests a.txt:2-3 check it");
  });
  it("tags a resolved and an outdated finding", () => {
    expect(describeReviewFinding({ ...f, resolved: true })).toBe(
      "Resolved: major tests a.txt:2-3 check it",
    );
    expect(describeReviewFinding({ ...f, outdated: true })).toBe(
      "Outdated: major tests a.txt:2-3 check it",
    );
    expect(describeReviewFinding({ ...f, resolved: true, outdated: true })).toBe(
      "Resolved: Outdated: major tests a.txt:2-3 check it",
    );
  });
});
