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
}

export function providerName(provider: string): string {
  return provider === "onedev" ? "OneDev" : provider;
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
  if (project.trim() === "") return "Type the path of the project, for example team/app.";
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

/** The line that says which comparison an opened pull request shows. */
export function describeOpened(number: number, revisions: PullRequestRevisions): string {
  const short = (id: string) => id.slice(0, 12);
  return `Showing pull request #${number}: the changes from the merge base ${short(revisions.base)} to ${short(revisions.head)}.`;
}
