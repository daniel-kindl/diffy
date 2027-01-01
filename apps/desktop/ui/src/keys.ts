// Keyboard controls (C-06). The mapping is a pure function, so it is tested
// without a browser. Tab is never bound: Monaco's tab focus mode (Q58) and the
// browser keep Tab for moving focus, so there is no keyboard trap.

type Action = "nextChange" | "previousChange" | "find" | "goToLine" | "switchSide";

export interface KeyInfo {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

export function actionFor(e: KeyInfo): Action | undefined {
  const primary = e.ctrlKey || e.metaKey;
  if (e.key === "F3" && !primary && !e.altKey) return e.shiftKey ? "previousChange" : "nextChange";
  if (e.altKey && !primary && !e.shiftKey) {
    if (e.key === "ArrowDown") return "nextChange";
    if (e.key === "ArrowUp") return "previousChange";
  }
  if (primary && !e.altKey && !e.shiftKey) {
    if (e.key.toLowerCase() === "f") return "find";
    if (e.key.toLowerCase() === "g") return "goToLine";
  }
  if (e.key === "F6" && !primary && !e.altKey && !e.shiftKey) return "switchSide";
  return undefined;
}

/** Alt+PageDown goes to the next changed file of the list and Alt+PageUp to the
 * previous one: Alt with an arrow does the same for the changes in a file. */
export function fileStep(e: KeyInfo): 1 | -1 | undefined {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return undefined;
  if (e.key === "PageDown") return 1;
  return e.key === "PageUp" ? -1 : undefined;
}

/** The steps of a review: Alt+R marks the file, Alt+A adds a finding and Alt+N opens the
 * next file that is not reviewed. AltGr types a character: it is Ctrl+Alt on Windows. */
export function reviewStep(e: KeyInfo): "mark" | "add" | "next" | undefined {
  if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return undefined;
  return ({ r: "mark", a: "add", n: "next" } as const)[e.key.toLowerCase() as "r" | "a" | "n"];
}

/** Ctrl+B (Cmd+B on a Mac keyboard) closes and opens the file list. */
export function togglesFiles(e: KeyInfo): boolean {
  return (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "b";
}

/** Ctrl+, (Cmd+, on a Mac keyboard) opens the Settings (A-03), as in other
 * desktop apps. */
export function opensSettings(e: KeyInfo): boolean {
  return (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key === ",";
}
