// A name that comes from a file, as text that cannot pretend to be another name.

// Control characters, line separators, and the characters that a reader cannot see
// or that change the direction of the text (the default ignorable characters of
// Unicode). The two joiners (U+200C and U+200D) and the variation selectors are not
// here: some scripts and emoji need them. `misleads` in report.rs has the same list.
const HIDDEN =
  /[\p{Cc}\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180E\u200B\u200E\u200F\u2028-\u202E\u2060-\u206F\u3164\uFEFF\uFFA0\uFFF0-\uFFFB\u{1BCA0}-\u{1BCA3}\u{1D173}-\u{1D17A}\u{E0000}-\u{E00FF}\u{E01F0}-\u{E0FFF}]/gu;

// A bracket that starts a real "[U+202E]" in a name. It becomes a code too, so
// this name does not look like one with the hidden character.
const MARKER = /\[(?=U\+[0-9A-F]{4,6}\])/g;

const code = (c: string) =>
  `[U+${(c.codePointAt(0) ?? 0).toString(16).toUpperCase().padStart(4, "0")}]`;

/**
 * The name with each hidden character as its code, as the editor shows it. Call it
 * once for a name: a second call changes the codes.
 */
export function visibleName(name: string): string {
  return name.replace(MARKER, code).replace(HIDDEN, code);
}
