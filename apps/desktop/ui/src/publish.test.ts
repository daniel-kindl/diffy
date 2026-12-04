import { describe, expect, it } from "vitest";
import {
  canRetry,
  describeChoice,
  describeFinding,
  describeResult,
  describeSkipped,
  describeTarget,
  publishInput,
  summarize,
  type Preview,
  type PreviewFinding,
} from "./publish";

const f = (id: number, over: Partial<PreviewFinding> = {}): PreviewFinding => ({
  id,
  path: "src/a.rs",
  start_line: 1,
  end_line: 2,
  severity: "major",
  category: "correctness",
  notes: "n",
  digest: `d${id}`,
  inline: true,
  ...over,
});
const preview: Preview = {
  server: "https://h.example",
  project: "team/app",
  number: 5,
  base: "b",
  head: "h",
  findings: [f(7), f(8, { inline: false, start_line: 3, end_line: 3 }), f(9)],
  resolved_skipped: 1,
};

describe("publish text", () => {
  it("names the pull request, the project and the server", () => {
    expect(describeTarget(preview)).toBe("Pull request #5 of team/app on https://h.example");
  });

  it("says how each finding would be posted", () => {
    expect(describeFinding(f(7))).toBe("src/a.rs lines 1 to 2, major, correctness: inline comment");
    expect(describeFinding(f(8, { inline: false, start_line: 3, end_line: 3 }))).toBe(
      "src/a.rs line 3, major, correctness: pull request comment",
    );
  });

  it("keeps markup in a path as text", () => {
    expect(describeFinding(f(1, { path: "<b>x</b>.rs" }))).toContain("<b>x</b>.rs");
  });

  it("says how many resolved findings are left out", () => {
    expect(describeSkipped(preview)).toBe("1 resolved finding is not published.");
    expect(describeSkipped({ ...preview, resolved_skipped: 3 })).toBe(
      "3 resolved findings are not published.",
    );
    expect(describeSkipped({ ...preview, resolved_skipped: 0 })).toBeNull();
  });

  it("counts what will be sent", () => {
    expect(describeChoice(0, 0)).toBe("There is no finding to publish.");
    expect(describeChoice(0, 3)).toBe("Choose at least one finding to publish.");
    expect(describeChoice(1, 3)).toBe("1 finding will be sent.");
    expect(describeChoice(2, 3)).toBe("2 findings will be sent.");
  });
});

describe("publish request", () => {
  it("sends only the checked findings, in the order of the preview, with their digests", () => {
    const input = publishInput(preview, new Set([9, 7]));
    expect(input).toEqual({
      url: "https://h.example",
      project: "team/app",
      number: 5,
      findings: [
        { id: 7, digest: "d7" },
        { id: 9, digest: "d9" },
      ],
    });
  });

  it("sends nothing for an id that is not in the preview", () => {
    expect(publishInput(preview, new Set([99])).findings).toEqual([]);
  });

  it("has no publication id: Rust keeps it", () => {
    expect(Object.keys(publishInput(preview, new Set([7])))).not.toContain("attempt");
  });
});

describe("publish results", () => {
  const ok = { id: 7, status: "published", remote_id: "1", reason: null };
  const bad = { id: 8, status: "failed", remote_id: null, reason: "connection reset" };
  const no = { id: 9, status: "unsupported", remote_id: null, reason: "the file is binary" };

  it("describes each result in words", () => {
    expect(describeResult(ok)).toBe("Finding 7: published.");
    expect(describeResult(no)).toBe("Finding 9: not published, the file is binary.");
    expect(describeResult(bad)).toContain("failed, connection reset");
    expect(describeResult(bad)).toContain("Publishing again is safe");
  });

  it("summarizes the run and puts a refused token first", () => {
    expect(summarize({ results: [ok], token_refused: false })).toBe("1 of 1 published.");
    expect(summarize({ results: [ok, bad], token_refused: false })).toBe(
      "1 of 2 published, 1 not.",
    );
    expect(summarize({ results: [ok], token_refused: true })).toMatch(
      /^The server refused the token\. Add a new token in Servers, then publish again\. 1 of 1/,
    );
  });

  it("offers a retry only when something failed or the token was refused", () => {
    expect(canRetry({ results: [ok, no], token_refused: false })).toBe(false);
    expect(canRetry({ results: [ok, bad], token_refused: false })).toBe(true);
    expect(canRetry({ results: [ok], token_refused: true })).toBe(true);
  });
});
