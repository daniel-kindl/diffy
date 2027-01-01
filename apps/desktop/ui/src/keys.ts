// The shortcuts (C-06). The mapping is a pure function, so it is tested without a browser.
// A person can change each one in Settings. Tab is never bound: Monaco's tab focus mode
// (Q58) and the browser keep Tab for moving focus, so there is no keyboard trap.

export interface KeyInfo {
  key: string;
  code?: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** The actions with their keys, in the order of Settings. `settings.rs` has the same ids. */
export const SHORTCUTS = [
  { id: "next_change", name: "Next change", keys: "F3" },
  { id: "previous_change", name: "Previous change", keys: "Shift+F3" },
  { id: "next_file", name: "Next file", keys: "Alt+Page Down" },
  { id: "previous_file", name: "Previous file", keys: "Alt+Page Up" },
  { id: "mark_reviewed", name: "Mark as reviewed", keys: "Alt+R" },
  { id: "next_to_review", name: "Next file to review", keys: "Alt+N" },
  { id: "add_finding", name: "Add finding", keys: "Alt+A" },
  { id: "copy_findings", name: "Copy findings", keys: "Alt+C" },
  { id: "swap_sides", name: "Swap sides", keys: "Alt+S" },
  { id: "one_column", name: "One column", keys: "Alt+1" },
  { id: "wrap_lines", name: "Wrap long lines", keys: "Alt+W" },
  { id: "file_list", name: "Close the file list", keys: "Ctrl+B" },
  { id: "new_comparison", name: "New comparison", keys: "Ctrl+T" },
  { id: "close_comparison", name: "Close comparison", keys: "Ctrl+W" },
  { id: "settings", name: "Settings", keys: "Ctrl+," },
] as const;

export type ShortcutId = (typeof SHORTCUTS)[number]["id"];
/** The keys that a person chose, for each action that has other keys than the default. */
export type ShortcutKeys = Partial<Record<ShortcutId, string>>;

/** The keys that stay as they are, because every program has them or Monaco needs them. */
const FIXED: Record<string, string> = {
  "Ctrl+F": "Find",
  "Ctrl+G": "Go to line",
  F6: "Switch the side",
  "Ctrl+A": "Select all",
  "Ctrl+C": "Copy",
  "Ctrl+V": "Paste",
  "Ctrl+X": "Cut",
  "Ctrl+Y": "Redo",
  "Ctrl+Shift+Z": "Redo",
  "Ctrl+Z": "Undo",
  "Alt+F4": "Close the window",
};

export function isFixed(keys: string): boolean {
  return keys in FIXED;
}

/** The name of the key in a shortcut, or undefined for a key that has none. */
function keyName(e: KeyInfo): string | undefined {
  const code = e.code ?? "";
  // The digit row types other characters in many layouts, for example in Czech.
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^[a-z]$/i.test(e.key)) return e.key.toUpperCase();
  if (/^F([1-9]|1[0-2])$/.test(e.key)) return e.key;
  if (e.key === "PageUp") return "Page Up";
  if (e.key === "PageDown") return "Page Down";
  // Dvorak and AZERTY have a comma at the place of a letter: the character counts.
  if (/^[!-~]$/.test(e.key)) return e.key;
  // A layout with another script, for example Cyrillic, has the letter as the place only.
  return /^Key[A-Z]$/.test(code) ? code.slice(3) : undefined;
}

/** Whether `keys` is a shortcut: a function key, or Ctrl or Alt with another key. Both
 * together are AltGr on Windows, which types a character. `settings.rs` has the same rule. */
export function isShortcut(keys: string): boolean {
  return /^((Ctrl|Alt)\+)?(Shift\+)?F([1-9]|1[0-2])$|^(Ctrl|Alt)\+(Shift\+)?(Page Up|Page Down|[!-*,-`{-~])$/.test(
    keys,
  );
}

/** The shortcut of an event, or undefined when it is none. Cmd counts as Ctrl. */
export function pressedKeys(e: KeyInfo): string | undefined {
  const name = keyName(e);
  if (name === undefined) return undefined;
  const held = [
    ...(e.ctrlKey || e.metaKey ? ["Ctrl"] : []),
    ...(e.altKey ? ["Alt"] : []),
    ...(e.shiftKey ? ["Shift"] : []),
  ];
  const keys = [...held, name].join("+");
  return isShortcut(keys) ? keys : undefined;
}

export function isModifier(key: string): boolean {
  return ["Control", "Alt", "AltGraph", "Shift", "Meta"].includes(key);
}

let chosen: ShortcutKeys = {};
export function setShortcuts(keys: ShortcutKeys): void {
  chosen = keys;
}

export function defaultKeys(id: ShortcutId): string {
  return SHORTCUTS.find((s) => s.id === id)?.keys ?? "";
}
export function keysOf(id: ShortcutId): string {
  return chosen[id] ?? defaultKeys(id);
}

/** The action of the keys. When a file by hand gives the keys of another action to one, the
 * choice of the person wins over the default. */
export function shortcutOf(e: KeyInfo): ShortcutId | undefined {
  const keys = pressedKeys(e);
  if (keys === undefined || isFixed(keys)) return undefined;
  const found =
    SHORTCUTS.find((s) => chosen[s.id] === keys) ?? SHORTCUTS.find((s) => keysOf(s.id) === keys);
  return found?.id;
}

/** The name of another action than `id` that has the keys. */
export function ownerOf(keys: string, id: ShortcutId): string | undefined {
  return FIXED[keys] ?? SHORTCUTS.find((s) => s.id !== id && keysOf(s.id) === keys)?.name;
}

/** The keys as `aria-keyshortcuts` names them. */
export function ariaKeys(keys: string): string {
  const named = keys.replace("Page ", "Page");
  if (!named.startsWith("Ctrl+")) return named;
  const rest = named.slice("Ctrl+".length);
  return `Control+${rest} Meta+${rest}`;
}

type Action = "nextChange" | "previousChange" | "find" | "goToLine" | "switchSide";

/** The actions that an open comparison handles itself. */
export function actionFor(e: KeyInfo): Action | undefined {
  const shortcut = shortcutOf(e);
  if (shortcut === "next_change") return "nextChange";
  if (shortcut === "previous_change") return "previousChange";
  const primary = e.ctrlKey || e.metaKey;
  if (e.altKey && !primary && !e.shiftKey) {
    if (e.key === "ArrowDown") return "nextChange";
    if (e.key === "ArrowUp") return "previousChange";
  }
  const fixed = { "Ctrl+F": "find", "Ctrl+G": "goToLine", F6: "switchSide" } as const;
  return fixed[pressedKeys(e) as keyof typeof fixed];
}
