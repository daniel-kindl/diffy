// The words of the servers dialog (O-01, Q86). The version and the user name
// come from the server, so the page only ever shows them as text.
export interface ServerInstance {
  url: string;
  provider: string;
  version: string;
  user: string;
  signed_in: boolean;
  /** The address is plain http: the token goes in clear text. */
  plain_http: boolean;
  /** A OneDev server older than the tested version, or with a version that
   * Diffy cannot read (Q17, Q95). */
  old_version: boolean;
}

/** The newest stable OneDev that Diffy was tested with. It is the same as
 * `TESTED_VERSION` in Rust, and a Rust test checks this line. */
export const TESTED_ONEDEV_VERSION = "17.2.4";

export function providerName(provider: string): string {
  if (provider === "onedev") return "OneDev";
  if (provider === "github") return "GitHub";
  return provider;
}

/** The server value of GitHub in the pull requests dialog. Rust sends a
 * GitHub call for this value only. */
export const GITHUB_SERVER = "https://github.com";

export function isGithub(url: string): boolean {
  return url === GITHUB_SERVER;
}

/** The text of the GitHub entry in the server list: which account the calls
 * use. The login comes from GitHub, so the option shows it as text only. */
export function githubServerLabel(
  accounts: { login: string; signed_in: boolean; selected: boolean }[],
): string {
  const selected = accounts.find((a) => a.selected);
  if (!selected) return "GitHub (no account is selected)";
  return selected.signed_in
    ? `GitHub (signed in as ${selected.login})`
    : `GitHub (${selected.login} is signed out)`;
}

/** The example in the project field for this server. */
export function projectPlaceholder(server: string): string {
  return isGithub(server) ? "owner/repository" : "team/app";
}

/** One line about a server: its kind, its version and who is signed in. */
export function describeServer(i: ServerInstance): string {
  const who = i.signed_in ? `signed in as ${i.user}` : "signed out, add a new token";
  return `${providerName(i.provider)} ${i.version}, ${who}`;
}

/** The warning for a plain http address, or null. The list always shows it. */
export function plainHttpNote(i: ServerInstance): string | null {
  return i.plain_http ? "Plain http: the token is sent in clear text." : null;
}

/** The warning for a OneDev server older than the tested version, or null.
 * The server works, but Diffy supports only the latest stable OneDev. */
export function oldVersionNote(i: ServerInstance): string | null {
  return i.old_version ? `Diffy supports only OneDev ${TESTED_ONEDEV_VERSION} or later.` : null;
}

/** What is missing before the form is sent, or null. Rust checks the rest. */
export function addProblem(url: string, token: string): string | null {
  if (url.trim() === "") return "Type the address of the server.";
  if (token.trim() === "") return "Type the access token.";
  return null;
}

/** One pull request of the list. The title comes from the server: text only. */
export interface PullRequestInfo {
  number: number;
  title: string;
  open: boolean;
}

/** The most pull requests that one page has. */
export const PULL_REQUEST_PAGE = 100;

export function describePullRequest(p: PullRequestInfo): string {
  return `#${p.number} ${p.title} (${p.open ? "open" : "closed"})`;
}

/** What is missing before the list is asked for, or null. Rust checks the rest. */
export function listProblem(server: string, project: string): string | null {
  if (server === "") return "Choose a server. Add one in Servers first.";
  if (project.trim() === "") {
    return isGithub(server)
      ? "Type the GitHub repository as owner/repository, for example octo-org/app."
      : "Type the path of the project, for example team/app.";
  }
  return null;
}

/** A full page may be followed by another one. */
export function hasNextPage(count: number): boolean {
  return count >= PULL_REQUEST_PAGE;
}

/** The line under the list: how many, which ones, and that more may exist. */
export function listSummary(count: number, offset = 0): string {
  if (count === 0) return offset === 0 ? "No pull request found." : "No more pull requests.";
  const more = hasNextPage(count) ? " More may exist." : "";
  if (offset === 0) {
    const noun = count === 1 ? "pull request" : "pull requests";
    return hasNextPage(count)
      ? `The first ${count} pull requests are shown.${more}`
      : `${count} ${noun}.`;
  }
  return `Pull requests ${offset + 1} to ${offset + count}.${more}`;
}

/** The two commits that a pull request is reviewed between (from Rust). */
export interface PullRequestRevisions {
  base: string;
  head: string;
}

/** What to say when the address field is empty. */
export function addressProblem(text: string): string | null {
  return text.trim() === ""
    ? "Paste the address of a pull request. Examples: https://github.com/owner/repository/pull/5 and https://server/team/app/~pulls/5."
    : null;
}

/** What a check for new commits found. `shown` is the comparison that is open,
 * `now` is what the server and the repository say today. Only the two commits
 * are compared: a title or a comment that changed is not a new commit. */
export function describeNewCommits(
  number: number,
  shown: PullRequestRevisions,
  now: PullRequestRevisions,
): string {
  const short = (id: string) => id.slice(0, 12);
  if (shown.base === now.base && shown.head === now.head) {
    return `No new commits: pull request #${number} is still at ${short(shown.head)}.`;
  }
  const what =
    shown.head === now.head
      ? `The target branch changed: the merge base is now ${short(now.base)} (it was ${short(shown.base)})`
      : `The pull request is now at ${short(now.head)} (it was at ${short(shown.head)})`;
  return `Pull request #${number} has changed. ${what}. Press Open new commits to review them. Your findings come with them.`;
}

/** Whether a check found other commits than the ones that are shown. */
export function hasNewCommits(shown: PullRequestRevisions, now: PullRequestRevisions): boolean {
  return shown.base !== now.base || shown.head !== now.head;
}

/** What Open new commits did (from Rust). */
export interface NewCommits extends PullRequestRevisions {
  moved: number;
  outdated: number;
  skipped: number;
}

/** The line after Open new commits: what is shown, and what happened to the
 * findings of the earlier review. */
export function describeCarried(number: number, r: NewCommits): string {
  const parts = [`Showing pull request #${number} at ${r.head.slice(0, 12)}.`];
  const findings = (n: number) => (n === 1 ? "1 finding" : `${n} findings`);
  if (r.moved > 0) parts.push(`${findings(r.moved)} moved to the new commits.`);
  if (r.outdated === 1) {
    parts.push(
      "1 finding is outdated: its lines changed or its file is gone, so it stays on the earlier commits.",
    );
  } else if (r.outdated > 1) {
    parts.push(
      `${r.outdated} findings are outdated: their lines changed or their files are gone, so they stay on the earlier commits.`,
    );
  }
  if (r.skipped > 0) {
    parts.push(
      `${findings(r.skipped)} ${r.skipped === 1 ? "was" : "were"} already in this review.`,
    );
  }
  if (parts.length === 1) parts.push("There were no findings to move.");
  return parts.join(" ");
}

/** The offer to carry the findings of the last review of a pull request
 * (from Rust, Q94). */
export interface CarryOffer {
  /** The head of the last review. */
  from_head: string;
  /** The findings that the open review does not have yet. */
  findings: number;
}

/** The line that offers to carry the findings of the last review. */
export function describeCarryOffer(offer: CarryOffer): string {
  const n = offer.findings;
  const what = n === 1 ? "1 finding" : `${n} findings`;
  return `The review of ${offer.from_head.slice(0, 12)} has ${what} that this review does not have. Press Carry findings to add ${n === 1 ? "it" : "them"}.`;
}

/** The line that says which comparison an opened pull request shows. */
export function describeOpened(number: number, revisions: PullRequestRevisions): string {
  const short = (id: string) => id.slice(0, 12);
  return `Showing pull request #${number}: the changes from the merge base ${short(revisions.base)} to ${short(revisions.head)}.`;
}
