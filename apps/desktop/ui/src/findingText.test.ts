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
};

describe("finding line", () => {
  it("shows the fields of a finding", () => {
    expect(describeReviewFinding(f)).toBe("major tests a.txt:2-3 check it");
  });
  it("shows a character that reorders the path", () => {
    expect(describeReviewFinding({ ...f, path: "a\u202Etxt.exe" })).toContain(
      " a[U+202E]txt.exe:2-3",
    );
  });
  it("tags a resolved finding", () => {
    expect(describeReviewFinding({ ...f, resolved: true })).toBe(
      "Resolved: major tests a.txt:2-3 check it",
    );
  });
});
