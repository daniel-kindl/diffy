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
}

export interface Preview {
  server: string;
  project: string;
  number: number;
  base: string;
  head: string;
  findings: PreviewFinding[];
  resolved_skipped: number;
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
