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
  /** Why Publish would refuse it, or null. The dialog names it and leaves it
   * unchosen. */
  refused: string | null;
  /** Carried from the review of earlier commits (O-05). Publish looks for the
   * copy that an earlier review of the pull request published, but only for the
   * reviews in this database. */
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
  const how =
    f.refused !== null
      ? `not published: ${f.refused}`
      : f.inline
        ? // OneDev decides at send time: a line outside its diff hunks goes as
          // a pull request comment (Q70), so the preview cannot promise "inline".
          "inline comment if OneDev can place it, else a pull request comment"
        : "pull request comment";
  return `${f.path} ${lines}, ${f.severity}, ${f.category}: ${how}`;
}

/** Whether a finding is chosen when the dialog opens. A carried finding is not:
 * the earlier review can have published it, maybe from another database, where
 * Publish does not find that copy. The person can still choose it. */
export function checkedAtFirst(f: { carried: boolean }): boolean {
  return !f.carried;
}

/** Whether a OneDev finding is chosen when the dialog opens. A carried
 * finding is not (see checkedAtFirst), and a finding that Rust would refuse is
 * not: describeFinding says why. */
export function onedevCheckedAtFirst(f: PreviewFinding): boolean {
  return checkedAtFirst(f) && f.refused === null;
}

/** The note shown next to a carried finding, or null. It names the provider. */
export function carriedNote(
  f: { carried: boolean; outdated: boolean },
  provider: "OneDev" | "GitHub" = "OneDev",
): string | null {
  if (!f.carried) return null;
  const outdated = f.outdated ? " Outdated: its lines changed or its file is gone." : "";
  return `From earlier commits.${outdated} It can already be on ${provider}.`;
}

/** What the dialog says about the findings that are not offered. */
export function describeSkipped(p: { resolved_skipped: number }): string | null {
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
      // A reason says that it was found from earlier commits and not sent.
      return r.reason ? `Finding ${r.id}: published, ${r.reason}.` : `Finding ${r.id}: published.`;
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

// ---- A GitHub review (G-04) ----

/** The event of a GitHub review, as the page sends it. */
export type GithubEvent = "comment" | "request_changes" | "approve";

export interface GithubFinding {
  id: number;
  path: string;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
  digest: string;
  /** `inline`, `body`, or `unsupported`: Rust would refuse it. */
  place: "inline" | "body" | "unsupported" | string;
  /** Where it goes, in words from Rust. */
  place_text: string;
  carried: boolean;
  outdated: boolean;
}

/** What Rust shows before a GitHub review is sent. It has no token. */
export interface GithubPreview {
  account: string;
  target: string;
  url: string;
  project: string;
  number: number;
  head: string;
  short_head: string;
  own_pull_request: boolean;
  events: string[];
  findings: GithubFinding[];
  resolved_skipped: number;
}

export interface GithubResultItem {
  id: number;
  status:
    "published" | "already" | "unsupported" | "failed" | "unknown" | "waiting" | "missing" | string;
  review_id: string | null;
  reason: string | null;
}

export interface GithubPublishResult {
  results: GithubResultItem[];
  sent: boolean;
  signed_out: boolean;
  /** In the quiet time after a lost answer: when Publish can send, in words. */
  wait: string | null;
  /** A note from Rust, for example that the head moved after the send. */
  note: string | null;
}

/** What Check GitHub sends: the publish input with no event. It never posts. */
export interface ReconcileInput {
  url: string;
  project: string;
  number: number;
  head: string;
  account: string;
  findings: { id: number; digest: string }[];
}

/** What Check GitHub found. */
export interface ReconcileResult {
  results: GithubResultItem[];
  /** A create call got no clear answer, and it is not cleared yet. */
  unknown: boolean;
  /** In the quiet time, with a finding not on GitHub: when to try again. */
  wait: string | null;
}

export interface GithubPublishInput {
  url: string;
  project: string;
  number: number;
  event: GithubEvent;
  head: string;
  account: string;
  findings: { id: number; digest: string }[];
}

const EVENT_LABEL: Record<GithubEvent, string> = {
  comment: "Comment",
  request_changes: "Request changes",
  approve: "Approve",
};

function isEvent(e: string): e is GithubEvent {
  return e in EVENT_LABEL;
}

/** The events that the dialog offers, in the order that Rust gives. */
export function eventChoices(p: GithubPreview): { event: GithubEvent; label: string }[] {
  return p.events.filter(isEvent).map((event) => ({ event, label: EVENT_LABEL[event] }));
}

/** Why only Comment is offered, or null. */
export function ownNote(p: GithubPreview): string | null {
  return p.own_pull_request
    ? "This is your own pull request: GitHub lets you comment, not approve or request changes."
    : null;
}

function count(n: number): string {
  return n === 1 ? "1 finding" : `${n} findings`;
}

/** The exact target and action, shown before anything is sent (spec 16). */
export function describeGithubAction(
  p: GithubPreview,
  event: GithubEvent | null,
  chosen: number,
): string {
  const who = `As ${p.account} on ${p.target} at commit ${p.short_head}`;
  if (event === null) return `${who}: choose an event. ${count(chosen)}.`;
  return `${who}: ${EVENT_LABEL[event]} with ${count(chosen)}.`;
}

/** Whether a GitHub finding is chosen when the dialog opens. A carried
 * finding is not (see checkedAtFirst), and a finding that Rust would refuse is
 * not: place_text says why. */
export function githubCheckedAtFirst(f: GithubFinding): boolean {
  return checkedAtFirst(f) && f.place !== "unsupported";
}

/** Where one finding goes, as text (it is shown as text, never markup). */
export function describePlacement(f: GithubFinding): string {
  const lines =
    f.start_line === f.end_line ? `line ${f.start_line}` : `lines ${f.start_line} to ${f.end_line}`;
  return `${f.path} ${lines}, ${f.severity}, ${f.category}: ${f.place_text}`;
}

/** The request for the checked findings, with the event, and the head and the
 * account that the preview showed: Rust refuses it when either changed. */
export function githubPublishInput(
  p: GithubPreview,
  event: GithubEvent,
  checked: ReadonlySet<number>,
): GithubPublishInput {
  return {
    url: p.url,
    project: p.project,
    number: p.number,
    event,
    head: p.head,
    account: p.account,
    findings: p.findings
      .filter((f) => checked.has(f.id))
      .map((f) => ({ id: f.id, digest: f.digest })),
  };
}

/** Approve and Request changes need a second press; Comment does not. */
export function needsTwoPresses(event: GithubEvent): boolean {
  return event !== "comment";
}

/** The text of the Publish button. An armed button says that a second press sends. */
export function publishButtonLabel(event: GithubEvent | null, armed: boolean): string {
  if (event === null || !armed || !needsTwoPresses(event)) return "Publish";
  return `Press again to ${EVENT_LABEL[event].toLowerCase()}`;
}

/** One line for each result of a GitHub review. */
export function describeGithubResult(r: GithubResultItem): string {
  switch (r.status) {
    case "published":
      return `Finding ${r.id}: published.`;
    case "already":
      return `Finding ${r.id}: on GitHub already. It was not sent again.`;
    case "unknown":
      return `Finding ${r.id}: unknown, ${r.reason ?? "GitHub gave no clear answer"}.`;
    case "waiting":
      return `Finding ${r.id}: not sent yet, ${r.reason ?? "try again later"}.`;
    default:
      return `Finding ${r.id}: not published, ${r.reason ?? "unknown reason"}.`;
  }
}

/** The summary of a GitHub review. A refused token comes first. */
export function summarizeGithub(r: GithubPublishResult): string {
  const on = r.results.filter((x) => x.status === "published" || x.status === "already").length;
  const unknown = r.results.filter((x) => x.status === "unknown").length;
  let text = `${on} of ${r.results.length} are on GitHub.`;
  if (unknown > 0) {
    text += ` The result of ${unknown} is unknown: publish again and Diffy checks first.`;
  }
  if (r.wait !== null) {
    text += ` Nothing was sent: the last Publish got no clear answer. Publish again ${r.wait}, or Check GitHub.`;
  }
  if (r.note !== null) text += ` ${r.note}`;
  return r.signed_out
    ? `GitHub did not accept the token: sign in to GitHub again in Servers. ${text}`
    : text;
}

/** Whether the dialog offers Check GitHub: an answer was lost, or a finding
 * waits for the quiet time after a lost answer. */
export function offersCheck(r: GithubPublishResult): boolean {
  return r.results.some((x) => x.status === "unknown" || x.status === "waiting");
}

/** The input of Check GitHub for the checked findings. It has no event. */
export function reconcileInput(p: GithubPreview, checked: ReadonlySet<number>): ReconcileInput {
  return {
    url: p.url,
    project: p.project,
    number: p.number,
    head: p.head,
    account: p.account,
    findings: p.findings
      .filter((f) => checked.has(f.id))
      .map((f) => ({ id: f.id, digest: f.digest })),
  };
}

/** One line for each finding that Check GitHub looked for. */
export function describeReconcileResult(r: GithubResultItem): string {
  switch (r.status) {
    case "already":
      return `Finding ${r.id}: on GitHub.`;
    case "missing":
      return `Finding ${r.id}: not on GitHub.`;
    case "waiting":
      return `Finding ${r.id}: not on GitHub yet, ${r.reason ?? "check again later"}.`;
    default:
      return `Finding ${r.id}: ${r.reason ?? "a person must look"}.`;
  }
}

/** The summary of Check GitHub. It always says that nothing was sent. */
export function describeReconcile(r: ReconcileResult): string {
  const on = r.results.filter((x) => x.status === "already").length;
  let text = `Checked GitHub: ${on} of ${r.results.length} are on GitHub. Nothing was sent.`;
  if (r.wait !== null) {
    text += ` GitHub can still show the last review: check again or publish again ${r.wait}.`;
  } else if (r.results.some((x) => x.status === "missing")) {
    text += " Publish again to send what is not on GitHub.";
  }
  return text;
}
