// A name that comes from a file, as text that cannot pretend to be another name.

// Control characters, line separators, and characters that have no width or that
// change the direction of the text. The two joiners (U+200C and U+200D) are not
// here: names in some scripts and emoji need them.
const HIDDEN = /[\p{Cc}\u061C\u200B\u200E\u200F\u2028-\u202E\u2060\u2066-\u2069\uFEFF]/gu;

/** The name with each hidden character as its code, as the editor shows it. */
export function visibleName(name: string): string {
  return name.replace(
    HIDDEN,
    (c) => `[U+${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}]`,
  );
}
