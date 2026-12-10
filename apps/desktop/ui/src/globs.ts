// The user's glob patterns for generated files (Q81), one pattern on each
// line. Rust checks each pattern. The page only trims the lines and keeps them.
export function parseGlobs(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== "");
}

/** The stored text, or an empty text when the storage gave nothing usable. */
export function storedGlobs(value: string | null): string {
  return typeof value === "string" ? value : "";
}

/** The start of each error of Rust about the patterns (ipc.rs GLOB_ERROR_PREFIX). */
const GLOB_ERROR_PREFIX = "Generated file patterns: ";

/** Does a listing error come from the patterns? Another error is not about them. */
export function isGlobError(message: string): boolean {
  return message.startsWith(GLOB_ERROR_PREFIX);
}
