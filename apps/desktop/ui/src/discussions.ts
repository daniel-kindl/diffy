// The words of the discussions of the open pull request: GitHub review
// threads (G-03) and OneDev code comments (O-03). Rust
// reads them and places them on the open comparison. The page shows the text
// of a comment as plain text, never as markup. A write names a thread only by
// its `id` (the ID of its first comment): Rust takes the other IDs from its own
// last read.

/** One comment (from Rust). */
export interface DiscussionComment {
  author: string;
  body: string;
}

/** One discussion (from Rust). It has no token and no REST ID. */
export interface Discussion {
  id: string;
  path: string;
  placement: "lines" | "file" | "listed";
  side: "base" | "head" | null;
  /** 1-based. Where it is shown, or for a listed one, where the provider says it was. */
  start_line: number | null;
  end_line: number | null;
  reason: string | null;
  moved: boolean;
  resolved: boolean;
  outdated: boolean;
  state_known: boolean;
  can_reply: boolean;
  can_resolve: boolean;
  can_reopen: boolean;
  comments: DiscussionComment[];
}

/** The discussions of a pull request (from Rust). */
export interface DiscussionsReply {
  /** Diffy writes only to GitHub discussions. */
  provider: "github" | "onedev";
  account: string;
  target: string;
  /** The list was cut: GitHub has more review comments than the 3,000 that
   * were read, or OneDev has more code comments than the 300 that were read. */
  comments_capped: boolean;
  /** GitHub has more review threads than the 3,000 that were read. Always
   * false for OneDev. */
  threads_capped: boolean;
  /** OneDev code comments that Diffy cannot read, and does not show: a comment
   * with no ID, a field that is missing or of another type, a mark or a range
   * that it cannot use, or a reply that it cannot read. A comment that is only
   * not at lines is listed. Always 0 for GitHub. */
  unreadable: number;
  discussions: Discussion[];
}

/** What a write did (from Rust). */
export interface WriteResult {
  outcome: "done" | "already" | "confirmed";
  message: string;
}

export type DiscussionAction = "reply" | "resolve" | "reopen";

/** The longest reply that Rust sends, in characters. */
export const MAX_REPLY_CHARS = 65_536;

const MARKER_START = "<!-- diffy:";
const MARKER_LINE = /^<!-- diffy:[^>]*-->$/;

function linesText(start: number | null, end: number | null, capital: boolean): string {
  if (start === null || end === null) return "";
  const word = start === end ? "line" : "lines";
  const w = capital ? word[0]!.toUpperCase() + word.slice(1) : word;
  return start === end ? `${w} ${end}` : `${w} ${start} to ${end}`;
}

/** Where the discussion is shown, in words. */
export function placementText(d: Discussion): string {
  if (d.placement === "file") return "Whole file";
  if (d.placement === "listed") {
    return d.reason ? `Not at lines here: ${d.reason}` : "Not at lines here";
  }
  return `${linesText(d.start_line, d.end_line, true)}, ${d.side ?? "head"} side`;
}

/** The states as words, so that no state relies on color alone. */
export function labels(d: Discussion): string[] {
  const out: string[] = [];
  if (d.resolved) out.push("Resolved");
  if (d.outdated) out.push("Outdated on GitHub");
  if (d.moved) out.push("On another commit");
  if (!d.state_known) out.push("State unknown, refresh");
  return out;
}

/** One line about a discussion. */
export function describeDiscussion(d: Discussion): string {
  const first = d.comments[0];
  const n = d.comments.length;
  const who = first ? `${first.author}, ${n} ${n === 1 ? "comment" : "comments"}` : "no comment";
  const extra = labels(d);
  return `${d.path}, ${placementText(d)}: ${who}${extra.length ? `. ${extra.join(". ")}` : ""}`;
}

const VERB: Record<DiscussionAction, string> = {
  reply: "Reply",
  resolve: "Resolve",
  reopen: "Reopen",
};

/** The exact target of a write: the action, the account, the pull request and
 * the lines. The confirm press shows it. */
export function describeWriteTarget(
  action: DiscussionAction,
  account: string,
  target: string,
  d: Discussion,
): string {
  const lines = d.placement === "file" ? "" : linesText(d.start_line, d.end_line, false);
  const where = lines ? `${d.path} ${lines}` : d.path;
  return `${VERB[action]} as ${account} on ${target}, ${where}`;
}

/** The text to show of a comment: a last line that is exactly a Diffy marker
 * (ADR 0003) is hidden. */
export function visibleBody(body: string): string {
  const lines = body.replace(/\r\n/g, "\n").trimEnd().split("\n");
  const last = lines[lines.length - 1];
  if (last !== undefined && MARKER_LINE.test(last)) lines.pop();
  return lines.join("\n").trimEnd();
}

/** Why a reply cannot be sent, as Rust checks it too. */
export function replyProblem(text: string): string | undefined {
  if (text.trim() === "") return "Type a reply first.";
  const n = [...text].length;
  if (n > MAX_REPLY_CHARS) {
    return `The reply has ${n} characters, and GitHub takes at most ${MAX_REPLY_CHARS}.`;
  }
  if (text.includes(MARKER_START)) {
    return "The reply holds a Diffy marker (<!-- diffy:), which is kept for published findings. Remove it.";
  }
  return undefined;
}

/** The text of an action button. An armed button asks for the second press. */
export function actionLabel(action: DiscussionAction, armed: boolean): string {
  return armed ? `Press again to ${action}` : VERB[action];
}

/** Why an action is off, or `undefined` when it is on. */
export function disabledReason(
  action: DiscussionAction,
  account: string,
  d: Discussion,
): string | undefined {
  if (!d.state_known) return "The state of this discussion is not known. Refresh the discussions.";
  const allowed = { reply: d.can_reply, resolve: d.can_resolve, reopen: d.can_reopen }[action];
  if (allowed) return undefined;
  const what = action === "reply" ? "reply to" : action;
  return `GitHub does not let ${account} ${what} this discussion.`;
}

/** The discussions grouped by path, in path order. */
export function byPath(list: readonly Discussion[]): [string, Discussion[]][] {
  const groups = new Map<string, Discussion[]>();
  for (const d of list) {
    const g = groups.get(d.path);
    if (g) g.push(d);
    else groups.set(d.path, [d]);
  }
  return [...groups.entries()].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

/** A line range that the editor marks. */
export interface LineMark {
  side: "base" | "head";
  start: number;
  end: number;
}

/** The placed lines of one file, for the marks in the editor. */
export function linesToMark(list: readonly Discussion[], path: string | undefined): LineMark[] {
  if (path === undefined) return [];
  return list.flatMap((d) =>
    d.path === path &&
    d.placement === "lines" &&
    d.side !== null &&
    d.start_line !== null &&
    d.end_line !== null
      ? [{ side: d.side, start: d.start_line, end: d.end_line }]
      : [],
  );
}

/** The line after a write: the message of Rust names the target. */
export function describeWriteResult(r: WriteResult): string {
  return r.message;
}

/** Why a OneDev discussion has no reply or resolve button. */
export const ONEDEV_READ_ONLY =
  "Diffy cannot reply to or resolve a OneDev discussion yet: do it in OneDev.";

/** Whether the page offers a reply, a resolve and a reopen. */
export function writesOffered(r: Pick<DiscussionsReply, "provider">): boolean {
  return r.provider === "github";
}

/** What a read did not get, with a space before it, or "" when it got all. */
export function cappedText(
  r: Pick<DiscussionsReply, "provider" | "comments_capped" | "threads_capped" | "unreadable">,
): string {
  if (r.provider === "onedev") {
    let out = "";
    if (r.comments_capped) out += " OneDev has more code comments: only the first 300 are shown.";
    if (r.unreadable === 1) {
      out += " 1 code comment is not shown: Diffy cannot read it.";
    } else if (r.unreadable > 1) {
      out += ` ${r.unreadable} code comments are not shown: Diffy cannot read them.`;
    }
    return out;
  }
  let out = "";
  if (r.comments_capped) {
    out += " GitHub has more review comments: only the first 3,000 are shown.";
  }
  if (r.threads_capped) {
    out +=
      " GitHub has more review threads: the state of the threads after the first 3,000 is not known.";
  }
  return out;
}
