// Text and request building for the Publish dialog (O-04). Pure functions: the
// dialog in main.ts only shows what these return. Nothing here sends a request.

export interface PreviewFinding {
  id: number;
  path: string;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
  digest: string;
  inline: boolean;
  /** Carried from the review of earlier commits (O-05). The marker check does not
   * find a copy that the earlier review published. */
  carried: boolean;
  /** A carried finding that stayed on the earlier commits: its lines changed or
   * its file is gone. The same rule as the findings list. */
  outdated: boolean;
}

/** What the user may do about the review of the pull request itself (Q71). */
export interface ReviewInfo {
  can_review: boolean;
  status: "pending" | "approved" | "requested_changes" | "none" | string;
  reason: string | null;
}

export type ReviewAction = "approve" | "request_changes";

export interface ReviewResult {
  status: "done" | "already_done" | "not_reviewer" | "token_refused" | "failed" | string;
  reason: string | null;
}

export interface Preview {
  server: string;
  project: string;
  number: number;
  base: string;
  head: string;
  findings: PreviewFinding[];
  resolved_skipped: number;
  review: ReviewInfo;
}

export interface PublishResultItem {
  id: number;
  status: "published" | "unsupported" | "failed" | string;
  remote_id: string | null;
  reason: string | null;
}

export interface PublishResult {
  results: PublishResultItem[];
  token_refused: boolean;
}

export interface PublishInput {
  url: string;
  project: string;
  number: number;
  findings: { id: number; digest: string }[];
}

/** The title of the dialog body: where the findings would go. */
export function describeTarget(p: Preview): string {
  return `Pull request #${p.number} of ${p.project} on ${p.server}`;
}

/** How one finding would be posted, as text (it is shown as text, never markup). */
export function describeFinding(f: PreviewFinding): string {
  const lines =
    f.start_line === f.end_line ? `line ${f.start_line}` : `lines ${f.start_line} to ${f.end_line}`;
  const how = f.inline ? "inline comment" : "pull request comment";
  return `${f.path} ${lines}, ${f.severity}, ${f.category}: ${how}`;
}

/** Whether a finding is chosen when the dialog opens. A carried finding is not:
 * the earlier review can have published it, and the marker check of this review
 * does not find that copy. The person can still choose it. */
export function checkedAtFirst(f: PreviewFinding): boolean {
  return !f.carried;
}

/** The note shown next to a carried finding, or null. */
export function carriedNote(f: PreviewFinding): string | null {
  if (!f.carried) return null;
  const outdated = f.outdated ? " Outdated: its lines changed or its file is gone." : "";
  return `From earlier commits.${outdated} It can already be on OneDev.`;
}

/** What the dialog says about the findings that are not offered. */
export function describeSkipped(p: Preview): string | null {
  if (p.resolved_skipped === 0) return null;
  return p.resolved_skipped === 1
    ? "1 resolved finding is not published."
    : `${p.resolved_skipped} resolved findings are not published.`;
}

/** The count line above the button, so the person knows what Publish will send. */
export function describeChoice(chosen: number, total: number): string {
  if (total === 0) return "There is no finding to publish.";
  if (chosen === 0) return "Choose at least one finding to publish.";
  return chosen === 1 ? "1 finding will be sent." : `${chosen} findings will be sent.`;
}

/** The request for the findings that are checked, in the order of the preview.
 * Each carries the digest of the preview, so a finding that changed since is
 * refused by Rust and not sent. */
export function publishInput(p: Preview, checked: ReadonlySet<number>): PublishInput {
  return {
    url: p.server,
    project: p.project,
    number: p.number,
    findings: p.findings
      .filter((f) => checked.has(f.id))
      .map((f) => ({ id: f.id, digest: f.digest })),
  };
}

/** One line for each result. */
export function describeResult(r: PublishResultItem): string {
  switch (r.status) {
    case "published":
      return `Finding ${r.id}: published.`;
    case "unsupported":
      return `Finding ${r.id}: not published, ${r.reason ?? "the server cannot take it"}.`;
    default:
      return `Finding ${r.id}: failed, ${r.reason ?? "unknown reason"}. Publishing again is safe: what arrived is found and not sent twice.`;
  }
}

/** The summary of a whole run. It names a refused token first, because nothing
 * after it was sent. */
export function summarize(r: PublishResult): string {
  const done = r.results.filter((x) => x.status === "published").length;
  const bad = r.results.length - done;
  const counts =
    bad === 0
      ? `${done} of ${r.results.length} published.`
      : `${done} of ${r.results.length} published, ${bad} not.`;
  return r.token_refused
    ? `The server refused the token. Add a new token in Servers, then publish again. ${counts}`
    : counts;
}

/** Whether the person should be offered a retry: some finding failed. */
export function canRetry(r: PublishResult): boolean {
  return r.token_refused || r.results.some((x) => x.status === "failed");
}

/** What the dialog says about the review of the pull request. With no right to
 * review, it says why: Diffy does not add the user as a reviewer. */
export function describeReviewState(r: ReviewInfo): string {
  if (!r.can_review) return r.reason ?? "Approve and request changes are not available.";
  switch (r.status) {
    case "approved":
      return "You approved this pull request.";
    case "requested_changes":
      return "You requested changes on this pull request.";
    default:
      return "Your review of this pull request is pending.";
  }
}

const VERB: Record<ReviewAction, string> = {
  approve: "approve",
  request_changes: "request changes",
};

/** The text of a review button. An armed button says that a second press sends. */
export function reviewButtonLabel(action: ReviewAction, armed: boolean): string {
  const verb = VERB[action];
  const first = verb.charAt(0).toUpperCase() + verb.slice(1);
  return armed ? `Press again to ${verb}` : first;
}

/** The line shown after the first press: nothing is sent until the second. */
export function describeArmed(action: ReviewAction): string {
  return `Press again to ${VERB[action]}. Nothing is sent until then.`;
}

export interface ReviewInput {
  url: string;
  project: string;
  number: number;
  action: ReviewAction;
}

export function reviewInput(p: Preview, action: ReviewAction): ReviewInput {
  return { url: p.server, project: p.project, number: p.number, action };
}

/** The line after an action. A failure says what to do next. */
export function describeReviewResult(action: ReviewAction, r: ReviewResult): string {
  switch (r.status) {
    case "done":
      return action === "approve"
        ? "You approved the pull request."
        : "You requested changes on the pull request.";
    case "already_done":
      return "You already have this status on the pull request. Nothing was sent.";
    case "not_reviewer":
      return "You are not a reviewer of this pull request. Nothing was sent.";
    case "token_refused":
      return "The server refused the token. Add a new token in Servers, then try again.";
    default:
      return `Not done: ${r.reason ?? "unknown reason"}. Check the pull request on the server before you try again.`;
  }
}

/** The review state after a result: what the dialog shows as the user's status. */
export function reviewStatusAfter(action: ReviewAction, r: ReviewResult, before: string): string {
  if (r.status === "done" || r.status === "already_done") {
    return action === "approve" ? "approved" : "requested_changes";
  }
  return before;
}
