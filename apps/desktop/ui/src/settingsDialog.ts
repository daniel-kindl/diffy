// The Settings page (A-03): the logic that does not need the page.

import { DEFAULT_SETTINGS, type Settings } from "./settings";

export type Section = "comparison" | "files" | "shortcuts" | "app";

const SECTION_KEYS: Record<Section, (keyof Settings)[]> = {
  comparison: [
    "view",
    "wrap",
    "wrap_indent",
    "all_lines",
    "context_lines",
    "intraline",
    "whitespace",
    "ignore_blank_lines",
    "ignore_cr",
  ],
  files: ["list_width", "generated_globs"],
  shortcuts: ["keys"],
  app: ["theme", "check_updates", "log_level"],
};

export const SECTION_NAMES: Record<Section, string> = {
  comparison: "Comparison",
  files: "Files",
  shortcuts: "Shortcuts",
  app: "App",
};

export function parseSection(value: string | undefined): Section | undefined {
  return value !== undefined && value in SECTION_KEYS ? (value as Section) : undefined;
}

/** The change that gives each setting of `section` its default. */
export function resetChange(section: Section): Partial<Settings> {
  const change: Partial<Settings> = {};
  for (const key of SECTION_KEYS[section]) {
    Object.assign(change, { [key]: DEFAULT_SETTINGS[key] });
  }
  return change;
}

/** The number of a field: a whole number from `min` to `max`. */
export function parseWhole(
  text: string,
  min: number,
  max: number,
): { value: number } | { error: string } {
  const value = /^\d+$/.test(text.trim()) ? Number(text) : NaN;
  return value >= min && value <= max
    ? { value }
    : { error: `Enter a whole number from ${String(min)} to ${String(max)}.` };
}

export interface DataFolderText {
  path: string;
  error: string;
}

/** What the App section says about the data folder (A-01). */
export function dataFolderText(answer: unknown, failed: unknown): DataFolderText {
  if (failed === undefined && typeof answer === "object" && answer !== null) {
    const { path } = answer as Record<string, unknown>;
    if (typeof path === "string") return { path, error: "" };
  }
  const reason = typeof failed === "string" && failed !== "" ? failed : "Diffy has no data folder.";
  return { path: "", error: `${reason} The settings last until Diffy closes.` };
}
