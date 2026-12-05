// The words of the GitHub sign-in (G-01). Rust keeps the token and the device
// code: the page gets only the user code, the address and the accounts. All of
// it is shown as text, never as markup.

/** One GitHub account (from Rust). It has no token. */
export interface GithubAccount {
  user_id: number;
  login: string;
  signed_in: boolean;
  selected: boolean;
}

/** What Rust gives to start a sign-in. */
export interface SignInStart {
  user_code: string;
  verification_uri: string;
  expires_in: number;
}

/** The address where a person types the code on GitHub. */
export const GITHUB_DEVICE_URL = "https://github.com/login/device";

/** One line about an account: its login, whether it is selected, and whether
 * it is signed in. */
export function describeAccount(a: GithubAccount): string {
  const parts = [];
  if (a.selected) parts.push("selected");
  parts.push(a.signed_in ? "signed in" : "signed out, sign in again");
  return `${a.login}: ${parts.join(", ")}`;
}

/** Show the address that GitHub gives only when it is on github.com.
 * Otherwise the page shows the known address. */
export function verificationUrlIsGithub(url: string): boolean {
  return url.startsWith("https://github.com/");
}

/** The user code as the page shows it: letters, digits and hyphens only. */
export function formatUserCode(code: string): string {
  return code
    .toUpperCase()
    .replace(/[^A-Z0-9-]/g, "")
    .slice(0, 16);
}

export function expiryText(seconds: number): string {
  const minutes = Math.max(1, Math.round(seconds / 60));
  return `The code expires in ${minutes} ${minutes === 1 ? "minute" : "minutes"}.`;
}

/** The line after a sign-in that did not finish. */
export function signInMessage(error: unknown, cancelled: boolean): string {
  if (cancelled) return "Sign-in cancelled. Nothing was stored.";
  const text = error instanceof Error ? error.message : String(error);
  return `Sign-in stopped: ${text.replace(/\.$/, "")}.`;
}

/** What a cancel did (from Rust). */
export interface CancelOutcome {
  /** The sign-in had already finished: the account is saved and selected. */
  already_signed_in: boolean;
}

/** The line after a cancel. Rust says whether the sign-in had already
 * finished, so the line is true in both cases. */
export function cancelMessage(alreadySignedIn: boolean): string {
  return alreadySignedIn
    ? "The sign-in had already finished before the cancel: the account is signed in and selected."
    : signInMessage(null, true);
}
