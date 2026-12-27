// The text of the update check (spec section 17). Rust selects the channel and
// checks the signature (Q50). The page only shows the result and asks the user
// before an install.

type UpdateCheck =
  | { state: "current" }
  | { state: "available"; version: string }
  | { state: "disabled"; reason: string }
  | { state: "failed"; message: string };

export interface UpdateView {
  /** The status text. Empty: say nothing. */
  text: string;
  /** Show the Install and restart button. */
  canInstall: boolean;
}

export const INSTALLING =
  "Downloading and checking Diffy. It restarts when the update is installed.";

const UNEXPECTED: UpdateCheck = {
  state: "failed",
  message: "Diffy did not understand the answer.",
};

/** The answer of `check_for_update`. Any other value is a failed check. */
export function readCheck(value: unknown): UpdateCheck {
  if (typeof value !== "object" || value === null) return UNEXPECTED;
  const v = value as Record<string, unknown>;
  switch (v.state) {
    case "current":
      return { state: "current" };
    case "available":
      if (typeof v.version !== "string") return UNEXPECTED;
      return { state: "available", version: v.version };
    case "disabled":
      return typeof v.reason === "string" ? { state: "disabled", reason: v.reason } : UNEXPECTED;
    case "failed":
      return typeof v.message === "string" ? { state: "failed", message: v.message } : UNEXPECTED;
    default:
      return UNEXPECTED;
  }
}

/** What to show after a check. `manual` is true when the user started the
 * check: only then does a check without an update say anything. `notInstalled`
 * is the target of an update that did not install at the last start (Q77). */
export function updateView(check: UpdateCheck, manual: boolean, notInstalled?: string): UpdateView {
  const lost =
    notInstalled === undefined ? undefined : `The update to Diffy ${notInstalled} did not install.`;
  if (check.state === "available") {
    const text = `Diffy ${check.version} is available.`;
    return { text: lost === undefined ? text : `${lost} ${text}`, canInstall: true };
  }
  if (lost !== undefined && !manual) {
    return { text: `${lost} Check for updates to try again.`, canInstall: false };
  }
  if (!manual) return { text: "", canInstall: false };
  switch (check.state) {
    case "current":
      return { text: "Diffy is up to date.", canInstall: false };
    case "disabled":
      return { text: check.reason, canInstall: false };
    case "failed":
      return { text: `The update check failed: ${check.message}`, canInstall: false };
  }
}

/** The text of an install that failed. The updater changed nothing (Q55). */
export function installFailedText(error: string): string {
  return `${error.trim().replace(/\.$/, "")}. Nothing was changed.`;
}
