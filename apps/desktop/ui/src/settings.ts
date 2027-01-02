// The settings of Diffy (A-02). Rust keeps them in `diffy.toml` in the data
// folder. The page asks for them at start, and sends each change.

import { parseGlobs } from "./globs";
import { parseMode, type IntralineMode } from "./intraline";
import { isFixed, isShortcut, SHORTCUTS, type ShortcutKeys } from "./keys";
import { clampWidth } from "./listWidth";
import { parsePreference, type ThemePreference } from "./theme";
import { parseWrap, type WrapMode } from "./wrap";

export interface Settings {
  theme: ThemePreference;
  view: "side_by_side" | "unified";
  context_lines: number;
  intraline: IntralineMode;
  /** Whether long lines wrap: in files of prose, always or never. */
  wrap: WrapMode;
  /** The next rows of a wrapped line start at its indent. */
  wrap_indent: boolean;
  /** Every line shows, also the ones far from a change. */
  all_lines: boolean;
  /** The whitespace that the view ignores: exact (none), trailing, amount or all. */
  whitespace: string;
  ignore_blank_lines: boolean;
  ignore_cr: boolean;
  generated_globs: string[];
  /** The width of the file list in pixels. */
  list_width: number;
  /** The keys of each action that has other keys than the default. */
  keys: ShortcutKeys;
  check_updates: boolean;
  log_level: string;
}

export interface SettingsView {
  settings: Settings;
  warnings: string[];
}

export const DEFAULT_SETTINGS: Settings = {
  theme: "system",
  view: "side_by_side",
  context_lines: 3,
  intraline: "word",
  wrap: "always",
  wrap_indent: true,
  all_lines: false,
  whitespace: "exact",
  ignore_blank_lines: false,
  ignore_cr: false,
  generated_globs: [],
  list_width: 288,
  keys: {},
  check_updates: true,
  log_level: "info",
};

function readKeys(value: unknown): ShortcutKeys {
  const all = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
  const keys: ShortcutKeys = {};
  for (const { id } of SHORTCUTS) {
    const chosen = all[id];
    if (typeof chosen === "string" && isShortcut(chosen) && !isFixed(chosen)) keys[id] = chosen;
  }
  return keys;
}

/** The answer of `get_settings` or `change_settings`. A value that is not
 * valid gets its default, so the page never stops on a bad answer. */
export function readSettingsView(value: unknown): SettingsView {
  const v = (typeof value === "object" && value !== null ? value : {}) as Record<string, unknown>;
  const s = (typeof v.settings === "object" && v.settings !== null ? v.settings : {}) as Record<
    string,
    unknown
  >;
  const d = DEFAULT_SETTINGS;
  const text = (x: unknown): string | null => (typeof x === "string" ? x : null);
  const flag = (x: unknown, other: boolean): boolean => (typeof x === "boolean" ? x : other);
  const context = typeof s.context_lines === "number" ? s.context_lines : d.context_lines;
  return {
    settings: {
      theme: parsePreference(text(s.theme)),
      view: s.view === "unified" ? "unified" : "side_by_side",
      context_lines:
        Number.isInteger(context) && context >= 0 && context <= 50 ? context : d.context_lines,
      intraline: parseMode(text(s.intraline)),
      wrap: parseWrap(text(s.wrap)),
      wrap_indent: flag(s.wrap_indent, d.wrap_indent),
      all_lines: flag(s.all_lines, d.all_lines),
      whitespace: ["exact", "trailing", "amount", "all"].includes(String(s.whitespace))
        ? String(s.whitespace)
        : d.whitespace,
      ignore_blank_lines: flag(s.ignore_blank_lines, d.ignore_blank_lines),
      ignore_cr: flag(s.ignore_cr, d.ignore_cr),
      generated_globs: Array.isArray(s.generated_globs)
        ? s.generated_globs.filter((g): g is string => typeof g === "string")
        : d.generated_globs,
      list_width: typeof s.list_width === "number" ? clampWidth(s.list_width) : d.list_width,
      keys: readKeys(s.keys),
      check_updates: flag(s.check_updates, d.check_updates),
      log_level: text(s.log_level) ?? d.log_level,
    },
    warnings: Array.isArray(v.warnings)
      ? v.warnings.filter((w): w is string => typeof w === "string")
      : [],
  };
}

/** The keys of the browser storage that older versions used for the settings. */
export const BROWSER_KEYS = {
  theme: "diffy.theme",
  intraline: "diffy.intraline",
  globs: "diffy.generatedGlobs",
} as const;

/** The settings that an older version kept in the browser storage, for the
 * move into `diffy.toml`, or `undefined` when there are none. */
export function browserSettings(
  read: (key: string) => string | null,
): { theme?: string; intraline?: string; generated_globs?: string[] } | undefined {
  // A storage that gives something other than a text has no value.
  const get = (key: string): string | null => {
    const v: unknown = read(key);
    return typeof v === "string" ? v : null;
  };
  const theme = get(BROWSER_KEYS.theme);
  const intraline = get(BROWSER_KEYS.intraline);
  const globs = get(BROWSER_KEYS.globs);
  if (theme === null && intraline === null && globs === null) return undefined;
  return {
    ...(theme === null ? {} : { theme }),
    ...(intraline === null ? {} : { intraline }),
    ...(globs === null ? {} : { generated_globs: parseGlobs(globs) }),
  };
}
