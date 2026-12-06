import { describe, expect, it } from "vitest";
import {
  canRetry,
  carriedNote,
  checkedAtFirst,
  describeArmed,
  describeChoice,
  describeFinding,
  onedevCheckedAtFirst,
  describeResult,
  describeReviewResult,
  describeReviewState,
  describeSkipped,
  describeTarget,
  publishInput,
  reviewButtonLabel,
  reviewInput,
  reviewStatusAfter,
  summarize,
  describeGithubAction,
  describeGithubResult,
  describePlacement,
  eventChoices,
  githubCheckedAtFirst,
  githubPublishInput,
  needsTwoPresses,
  ownNote,
  publishButtonLabel,
  summarizeGithub,
  reconcileInput,
  describeReconcile,
  describeReconcileResult,
  offersCheck,
  type GithubFinding,
  type GithubPreview,
  type GithubPublishResult,
  type GithubResultItem,
  type Preview,
  type PreviewFinding,
  type PublishResultItem,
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
  refused: null,
  carried: false,
  outdated: false,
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
  review: { can_review: true, status: "pending", reason: null },
};

describe("publish text", () => {
  it("names the pull request, the project and the server", () => {
    expect(describeTarget(preview)).toBe("Pull request #5 of team/app on https://h.example");
  });

  it("says how each finding would be posted, and that OneDev decides where an inline one goes", () => {
    // OneDev places a line comment only inside its own diff hunks, and only at send time.
    expect(describeFinding(f(7))).toBe(
      "src/a.rs lines 1 to 2, major, correctness: inline comment if OneDev can place it, else a pull request comment",
    );
    expect(describeFinding(f(8, { inline: false, start_line: 3, end_line: 3 }))).toBe(
      "src/a.rs line 3, major, correctness: pull request comment",
    );
  });

  it("leaves a carried finding unchosen, with a note that it can already be on OneDev", () => {
    expect(checkedAtFirst(f(1))).toBe(true);
    expect(checkedAtFirst(f(2, { carried: true }))).toBe(false);
    expect(carriedNote(f(1))).toBeNull();
    expect(carriedNote(f(2, { carried: true }))).toBe(
      "From earlier commits. It can already be on OneDev.",
    );
    expect(carriedNote(f(3, { carried: true, outdated: true }))).toBe(
      "From earlier commits. Outdated: its lines changed or its file is gone. It can already be on OneDev.",
    );
  });

  it("names a finding that Publish would refuse and leaves it unchosen", () => {
    const why = "the text leaves a code block (``` or ~~~) open before the marker";
    expect(describeFinding(f(1, { refused: why }))).toBe(
      `src/a.rs lines 1 to 2, major, correctness: not published: ${why}`,
    );
    expect(describeFinding(f(2, { inline: false, refused: why }))).toContain("not published");
    expect(onedevCheckedAtFirst(f(1))).toBe(true);
    expect(onedevCheckedAtFirst(f(2, { refused: why }))).toBe(false);
    expect(onedevCheckedAtFirst(f(3, { carried: true }))).toBe(false);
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

  it("says when a published finding was found from earlier commits and not sent", () => {
    const earlier: PublishResultItem = {
      id: 3,
      status: "published",
      remote_id: "900",
      reason: "it is on OneDev already by a review of earlier commits: it was not sent again",
    };
    expect(describeResult(earlier)).toBe(
      "Finding 3: published, it is on OneDev already by a review of earlier commits: it was not sent again.",
    );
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

describe("review actions", () => {
  it("says the user's status, or why there is no approve", () => {
    const r = (status: string) => ({ can_review: true, status, reason: null });
    expect(describeReviewState(r("pending"))).toBe("Your review of this pull request is pending.");
    expect(describeReviewState(r("approved"))).toBe("You approved this pull request.");
    expect(describeReviewState(r("requested_changes"))).toBe(
      "You requested changes on this pull request.",
    );
    expect(
      describeReviewState({ can_review: false, status: "none", reason: "you are not a reviewer" }),
    ).toBe("you are not a reviewer");
    expect(describeReviewState({ can_review: false, status: "none", reason: null })).toContain(
      "not available",
    );
  });

  it("labels a button and says that the second press sends", () => {
    expect(reviewButtonLabel("approve", false)).toBe("Approve");
    expect(reviewButtonLabel("request_changes", false)).toBe("Request changes");
    expect(reviewButtonLabel("approve", true)).toBe("Press again to approve");
    expect(reviewButtonLabel("request_changes", true)).toBe("Press again to request changes");
    expect(describeArmed("approve")).toBe("Press again to approve. Nothing is sent until then.");
  });

  it("sends the pull request and the action and nothing else", () => {
    expect(reviewInput(preview, "approve")).toEqual({
      url: "https://h.example",
      project: "team/app",
      number: 5,
      action: "approve",
    });
    expect(Object.keys(reviewInput(preview, "request_changes")).sort()).toEqual([
      "action",
      "number",
      "project",
      "url",
    ]);
  });

  it("says each result in words", () => {
    const r = (status: string, reason: string | null = null) => ({ status, reason });
    expect(describeReviewResult("approve", r("done"))).toBe("You approved the pull request.");
    expect(describeReviewResult("request_changes", r("done"))).toBe(
      "You requested changes on the pull request.",
    );
    expect(describeReviewResult("approve", r("already_done"))).toContain("Nothing was sent");
    expect(describeReviewResult("approve", r("not_reviewer"))).toContain("not a reviewer");
    expect(describeReviewResult("approve", r("token_refused"))).toContain("Add a new token");
    const failed = describeReviewResult("approve", r("failed", "not confirmed: 500"));
    expect(failed).toContain("Not done: not confirmed: 500");
    expect(failed).toContain("Check the pull request on the server");
  });

  it("changes the shown status only when the action is done or was already so", () => {
    const r = (status: string) => ({ status, reason: null });
    expect(reviewStatusAfter("approve", r("done"), "pending")).toBe("approved");
    expect(reviewStatusAfter("request_changes", r("already_done"), "approved")).toBe(
      "requested_changes",
    );
    expect(reviewStatusAfter("approve", r("failed"), "pending")).toBe("pending");
    expect(reviewStatusAfter("approve", r("token_refused"), "pending")).toBe("pending");
  });
});

const gf = (id: number, over: Partial<GithubFinding> = {}): GithubFinding => ({
  id,
  path: "src/a.rs",
  start_line: 2,
  end_line: 3,
  severity: "major",
  category: "correctness",
  notes: "n",
  digest: `d${id}`,
  place: "inline",
  place_text: "inline comment on the head side, lines 2 to 3",
  carried: false,
  outdated: false,
  ...over,
});
const gp: GithubPreview = {
  account: "octocat",
  target: "github.com/octo-org/app #5",
  url: "https://github.com",
  project: "octo-org/app",
  number: 5,
  head: "a".repeat(40),
  short_head: "aaaaaaaaaaaa",
  own_pull_request: false,
  events: ["comment", "request_changes", "approve"],
  findings: [
    gf(1),
    gf(2, {
      place: "body",
      place_text: "in the review body: its lines are not in the diff that GitHub shows",
    }),
  ],
  resolved_skipped: 0,
};

describe("GitHub review text", () => {
  it("says the account, the pull request, the head, the event and the count", () => {
    expect(describeGithubAction(gp, null, 2)).toBe(
      "As octocat on github.com/octo-org/app #5 at commit aaaaaaaaaaaa: choose an event. 2 findings.",
    );
    expect(describeGithubAction(gp, "request_changes", 2)).toBe(
      "As octocat on github.com/octo-org/app #5 at commit aaaaaaaaaaaa: Request changes with 2 findings.",
    );
    expect(describeGithubAction(gp, "comment", 1)).toBe(
      "As octocat on github.com/octo-org/app #5 at commit aaaaaaaaaaaa: Comment with 1 finding.",
    );
  });

  it("offers the events that Rust gives, and none is chosen", () => {
    expect(eventChoices(gp)).toEqual([
      { event: "comment", label: "Comment" },
      { event: "request_changes", label: "Request changes" },
      { event: "approve", label: "Approve" },
    ]);
    const own = { ...gp, own_pull_request: true, events: ["comment"] };
    expect(eventChoices(own)).toEqual([{ event: "comment", label: "Comment" }]);
    expect(ownNote(own)).toBe(
      "This is your own pull request: GitHub lets you comment, not approve or request changes.",
    );
    expect(ownNote(gp)).toBeNull();
    // An event that the page does not know is not offered.
    expect(eventChoices({ ...gp, events: ["comment", "dismiss"] })).toHaveLength(1);
  });

  it("says where each finding goes", () => {
    expect(describePlacement(gf(1))).toBe(
      "src/a.rs lines 2 to 3, major, correctness: inline comment on the head side, lines 2 to 3",
    );
    expect(describePlacement(gf(3, { start_line: 4, end_line: 4, path: "<b>x</b>" }))).toContain(
      "<b>x</b> line 4,",
    );
  });

  it("leaves a finding that Rust would refuse unchecked, and names why", () => {
    const refused = gf(4, {
      place: "unsupported",
      place_text: "not published: the note holds a Diffy marker",
    });
    expect(githubCheckedAtFirst(refused)).toBe(false);
    expect(githubCheckedAtFirst(gf(1))).toBe(true);
    expect(githubCheckedAtFirst(gf(5, { carried: true }))).toBe(false);
    expect(describePlacement(refused)).toContain(": not published: the note holds a Diffy marker");
  });

  it("names the provider in the note of a carried finding", () => {
    expect(carriedNote(f(2, { carried: true }), "GitHub")).toBe(
      "From earlier commits. It can already be on GitHub.",
    );
    expect(checkedAtFirst(gf(1, { carried: true }))).toBe(false);
  });

  it("builds the request with the event, the head and the account of the preview", () => {
    expect(githubPublishInput(gp, "approve", new Set([2]))).toEqual({
      url: "https://github.com",
      project: "octo-org/app",
      number: 5,
      event: "approve",
      head: "a".repeat(40),
      account: "octocat",
      findings: [{ id: 2, digest: "d2" }],
    });
  });

  it("asks for a second press for Approve and Request changes only", () => {
    expect(publishButtonLabel(null, false)).toBe("Publish");
    expect(publishButtonLabel("comment", false)).toBe("Publish");
    expect(publishButtonLabel("approve", false)).toBe("Publish");
    expect(publishButtonLabel("approve", true)).toBe("Press again to approve");
    expect(publishButtonLabel("request_changes", true)).toBe("Press again to request changes");
    expect(needsTwoPresses("comment")).toBe(false);
    expect(needsTwoPresses("approve")).toBe(true);
    expect(needsTwoPresses("request_changes")).toBe(true);
  });

  it("says each result and the summary", () => {
    const r = (id: number, status: string, reason: string | null = null): GithubResultItem => ({
      id,
      status,
      review_id: status === "published" || status === "already" ? "80" : null,
      reason,
    });
    expect(describeGithubResult(r(1, "published"))).toBe("Finding 1: published.");
    expect(describeGithubResult(r(1, "already"))).toBe(
      "Finding 1: on GitHub already. It was not sent again.",
    );
    expect(describeGithubResult(r(1, "unknown", "no answer"))).toBe(
      "Finding 1: unknown, no answer.",
    );
    expect(describeGithubResult(r(1, "failed", "x"))).toBe("Finding 1: not published, x.");
    expect(describeGithubResult(r(1, "unsupported", "too long"))).toBe(
      "Finding 1: not published, too long.",
    );
    const d = (results: GithubResultItem[], over: Partial<GithubPublishResult> = {}) => ({
      results,
      sent: true,
      signed_out: false,
      wait: null,
      note: null,
      ...over,
    });
    expect(summarizeGithub(d([r(1, "published"), r(2, "already")]))).toBe("2 of 2 are on GitHub.");
    expect(summarizeGithub(d([r(1, "unknown")]))).toBe(
      "0 of 1 are on GitHub. The result of 1 is unknown: publish again and Diffy checks first.",
    );
    expect(summarizeGithub(d([r(1, "failed")], { signed_out: true }))).toBe(
      "GitHub did not accept the token: sign in to GitHub again in Servers. 0 of 1 are on GitHub.",
    );
  });
});

describe("GitHub sync and reconcile", () => {
  const r = (id: number, status: string, reason: string | null = null): GithubResultItem => ({
    id,
    status,
    review_id: null,
    reason,
  });
  const d = (results: GithubResultItem[], over: Partial<GithubPublishResult> = {}) => ({
    results,
    sent: false,
    signed_out: false,
    wait: null,
    note: null,
    ...over,
  });

  it("describes a finding that waits for the quiet time", () => {
    expect(describeGithubResult(r(3, "waiting", "it was not sent"))).toBe(
      "Finding 3: not sent yet, it was not sent.",
    );
    expect(summarizeGithub(d([r(1, "waiting")], { wait: "in 2 minutes" }))).toBe(
      "0 of 1 are on GitHub. Nothing was sent: the last Publish got no clear answer. Publish again in 2 minutes, or Check GitHub.",
    );
  });

  it("adds the note of a push after the send", () => {
    const text = summarizeGithub(
      d([r(1, "published")], { sent: true, note: "its comments may show as outdated" }),
    );
    expect(text).toBe("1 of 1 are on GitHub. its comments may show as outdated");
  });

  it("offers Check GitHub after a lost answer or in the quiet time only", () => {
    expect(offersCheck(d([r(1, "unknown")]))).toBe(true);
    expect(offersCheck(d([r(1, "waiting")]))).toBe(true);
    expect(offersCheck(d([r(1, "published"), r(2, "failed")]))).toBe(false);
  });

  it("builds the check input with no event", () => {
    const p: GithubPreview = {
      account: "octocat",
      target: "github.com/o/r #5",
      url: "https://github.com",
      project: "o/r",
      number: 5,
      head: "h",
      short_head: "h",
      own_pull_request: false,
      events: ["comment"],
      findings: [
        {
          id: 1,
          path: "a",
          start_line: 1,
          end_line: 1,
          severity: "major",
          category: "bug",
          notes: "",
          digest: "d1",
          place: "inline",
          place_text: "x",
          carried: false,
          outdated: false,
        },
      ],
      resolved_skipped: 0,
    };
    const input = reconcileInput(p, new Set([1]));
    expect(input).toEqual({
      url: "https://github.com",
      project: "o/r",
      number: 5,
      head: "h",
      account: "octocat",
      findings: [{ id: 1, digest: "d1" }],
    });
    expect("event" in input).toBe(false);
  });

  it("says what Check GitHub found, and that it sent nothing", () => {
    expect(describeReconcileResult(r(1, "already"))).toBe("Finding 1: on GitHub.");
    expect(describeReconcileResult(r(2, "missing"))).toBe("Finding 2: not on GitHub.");
    expect(describeReconcileResult(r(3, "waiting", "wait"))).toBe(
      "Finding 3: not on GitHub yet, wait.",
    );
    expect(describeReconcileResult(r(4, "failed", "a person must look"))).toBe(
      "Finding 4: a person must look.",
    );
    const all = { results: [r(1, "already")], unknown: false, wait: null };
    expect(describeReconcile(all)).toBe("Checked GitHub: 1 of 1 are on GitHub. Nothing was sent.");
    const quiet = {
      results: [r(1, "already"), r(2, "missing")],
      unknown: true,
      wait: "in 2 minutes",
    };
    expect(describeReconcile(quiet)).toBe(
      "Checked GitHub: 1 of 2 are on GitHub. Nothing was sent. GitHub can still show the last review: check again or publish again in 2 minutes.",
    );
    const after = { results: [r(2, "missing")], unknown: true, wait: null };
    expect(describeReconcile(after)).toBe(
      "Checked GitHub: 0 of 1 are on GitHub. Nothing was sent. Publish again to send what is not on GitHub.",
    );
  });
});
