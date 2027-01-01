// The Settings page (A-03): the logic that does not need the page.

import { DEFAULT_SETTINGS, type Settings } from "./settings";

export type Section = "appearance" | "view" | "app";

const SECTION_KEYS: Record<Section, (keyof Settings)[]> = {
  appearance: ["theme"],
  view: ["view", "context_lines", "intraline", "wrap", "generated_globs", "list_width"],
  app: ["check_updates", "log_level"],
};

export const SECTION_NAMES: Record<Section, string> = {
  appearance: "Appearance",
  view: "Comparison",
  app: "App",
};

export function parseSection(value: string | undefined): Section | undefined {
  return value === "appearance" || value === "view" || value === "app" ? value : undefined;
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
