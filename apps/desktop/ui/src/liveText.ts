// The words of the live control (L-05). The status is one of four: live,
// paused, stale or error. A pause that has changes waiting says so.
export interface Live {
  status: "live" | "paused" | "stale" | "error";
  /** The pause flag. The status can say "error" while the refresh is paused. */
  paused: boolean;
  waiting: boolean;
  error: string | null;
}

export function liveText(l: Live): string {
  switch (l.status) {
    case "live":
      return "Live";
    case "stale":
      return "Stale: reading the changes";
    case "paused":
      return l.waiting ? "Paused: changes are waiting" : "Paused";
    case "error":
      return `Error: ${l.error ?? "the refresh failed"}. The last result is shown.${l.paused ? " The refresh is paused." : ""}`;
  }
}

/** The label of the button: it offers the other state. */
export function liveButtonText(l: Live): string {
  return l.paused ? "Resume live" : "Pause live";
}
