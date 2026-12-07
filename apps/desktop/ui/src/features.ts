// Which optional features the Rust side of this build has (Q96). The page asks
// once at start. v0.1 is local only, so the remote review is off unless Rust
// says that it is built.

export interface AppFeatures {
  /** GitHub and OneDev review: the Cargo feature `remote`. */
  remote: boolean;
}

export const LOCAL_ONLY: AppFeatures = { remote: false };

/** The buttons that open the remote review. They start hidden in the page. The
 * other remote controls appear only after a pull request is open. */
export const REMOTE_ENTRY_IDS = ["servers-open", "prs-open"];

/** The answer of `list_app_features`. Any other value is local only. */
export function readFeatures(value: unknown): AppFeatures {
  if (typeof value !== "object" || value === null) return LOCAL_ONLY;
  const remote = (value as { remote?: unknown }).remote;
  return typeof remote === "boolean" ? { remote } : LOCAL_ONLY;
}

/** The entry buttons to show. */
export function shownRemoteEntries(f: AppFeatures): string[] {
  return f.remote ? [...REMOTE_ENTRY_IDS] : [];
}
