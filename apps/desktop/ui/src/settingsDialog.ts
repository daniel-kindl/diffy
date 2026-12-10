// The Settings dialog (A-03): the logic that does not need the page.

import { DEFAULT_SETTINGS, type Settings } from "./settings";

export type Section = "appearance" | "view" | "app";

const SECTION_KEYS: Record<Section, (keyof Settings)[]> = {
  appearance: ["theme"],
  view: ["view", "context_lines", "intraline", "generated_globs"],
  app: ["check_updates", "log_level"],
};

export const SECTION_NAMES: Record<Section, string> = {
  appearance: "Appearance",
  view: "View",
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

/** The context lines of the field: a whole number from 0 to 50. */
export function parseContextLines(text: string): { value: number } | { error: string } {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return { error: "Enter a whole number from 0 to 50." };
  const value = Number(trimmed);
  return value <= 50 ? { value } : { error: "Enter a whole number from 0 to 50." };
}

export interface DataFolderText {
  mode: string;
  path: string;
  hint: string;
}

/** What the App section says about the data folder (A-01). */
export function dataFolderText(answer: unknown, failed: unknown): DataFolderText {
  if (failed === undefined && typeof answer === "object" && answer !== null) {
    const v = answer as Record<string, unknown>;
    if (typeof v.path === "string") {
      if (v.mode === "portable") {
        return {
          mode: "Portable: the diffy-data folder next to the app.",
          path: v.path,
          hint: "To use the app data folder of the system, move the diffy-data folder away, then start Diffy again.",
        };
      }
      if (v.mode === "app_data") {
        return {
          mode: "The app data folder of the system.",
          path: v.path,
          hint: "To make this copy portable, create a folder named diffy-data next to the app, then start Diffy again.",
        };
      }
    }
  }
  const reason = typeof failed === "string" && failed !== "" ? failed : "Diffy has no data folder.";
  return {
    mode: "None in this run.",
    path: "",
    hint: `${reason} The settings last until Diffy closes.`,
  };
}
