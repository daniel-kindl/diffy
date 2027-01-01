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
  /** What runs now. */
  busy?: Busy;
}

/** A wait of unknown length, or a download. `percent` is null for an unknown size. */
export type Busy = { kind: "wait" } | { kind: "download"; percent: number | null };

export const CHECKING: UpdateView = {
  text: "Checking for updates",
  canInstall: false,
  busy: { kind: "wait" },
};
export const DOWNLOADING: UpdateView = {
  text: "Downloading the update",
  canInstall: false,
  busy: { kind: "download", percent: null },
};
// The signature is checked after the download, so an install is not certain yet.
const INSTALLING: UpdateView = {
  text: "Verifying and installing the update",
  canInstall: false,
  busy: { kind: "wait" },
};

/** What to show for the progress of this install, or null for any other value. */
export function progressView(value: unknown, attempt: number): UpdateView | null {
  if (typeof value !== "object" || value === null) return null;
  const { attempt: of, phase, percent } = value as Record<string, unknown>;
  if (of !== attempt) return null;
  if (phase === "installing") return INSTALLING;
  if (phase !== "downloading") return null;
  const known = typeof percent === "number" ? percent : null;
  return { ...DOWNLOADING, busy: { kind: "download", percent: known } };
}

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
