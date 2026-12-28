// Monaco themes whose syntax colors have enough contrast on every background
// that a line can have in a diff: the plain editor, and the added, removed,
// modified and collapsed lines. Monaco's own `vs` and `vs-dark` colors do not
// (a keyword on a modified line is 3.1:1 in `vs-dark`), so each color is moved
// towards black (light) or white (dark) until it passes WCAG AA, 4.5:1.
import { ensureContrast } from "./contrast";

export interface LineBackgrounds {
  plain: string;
  added: string;
  removed: string;
  modified: string;
  collapsed: string;
}

/** Monaco's base colors for the token names that its basic grammars use. */
const BASE_LIGHT: Record<string, string> = {
  comment: "#008000",
  string: "#a31515",
  "string.escape": "#ee0000",
  keyword: "#0000ff",
  number: "#098658",
  regexp: "#811f3f",
  type: "#267f99",
  tag: "#800000",
  "attribute.name": "#e50000",
  "attribute.value": "#0451a5",
  variable: "#001080",
  predefined: "#795e26",
  delimiter: "#000000",
  operator: "#000000",
  invalid: "#cd3131",
  constant: "#dd0000",
  annotation: "#808080",
  metatag: "#e00000",
  key: "#863b00",
};

const BASE_DARK: Record<string, string> = {
  comment: "#6a9955",
  string: "#ce9178",
  "string.escape": "#d7ba7d",
  keyword: "#569cd6",
  number: "#b5cea8",
  regexp: "#d16969",
  type: "#4ec9b0",
  tag: "#569cd6",
  "attribute.name": "#9cdcfe",
  "attribute.value": "#ce9178",
  variable: "#9cdcfe",
  predefined: "#dcdcaa",
  delimiter: "#d4d4d4",
  operator: "#d4d4d4",
  invalid: "#f44747",
  constant: "#569cd6",
  annotation: "#cc6666",
  metatag: "#dd6a6f",
  key: "#9cdcfe",
};

export const MIN_CONTRAST = 4.5;

interface ThemeData {
  base: "vs" | "vs-dark";
  inherit: false;
  rules: { token: string; foreground?: string; fontStyle?: string }[];
  colors: Record<string, string>;
}

const strip = (hex: string) => hex.replace("#", "");

/** The colors of the change marks beside the scroll bar. They are not text. */
interface ChangeMarks {
  added: string;
  removed: string;
  modified: string;
}

export function buildTheme(dark: boolean, bg: LineBackgrounds, marks?: ChangeMarks): ThemeData {
  const all = [bg.plain, bg.added, bg.removed, bg.modified, bg.collapsed];
  const towards = dark ? "white" : "black";
  const fix = (c: string) => ensureContrast(c, all, MIN_CONTRAST, towards);
  const base = dark ? BASE_DARK : BASE_LIGHT;
  const brackets = dark ? ["#ffd700", "#da70d6", "#179fff"] : ["#0431fa", "#319331", "#7b3814"];
  const bracketColors = Object.fromEntries(
    [...brackets, ...brackets].map((color, i) => [
      `editorBracketHighlight.foreground${i + 1}`,
      fix(color),
    ]),
  );
  return {
    base: dark ? "vs-dark" : "vs",
    // A more specific inherited rule such as string.sql would bypass the
    // corrected color of its parent token. Keep only checked text colors.
    inherit: false,
    rules: [
      ...Object.entries(base).map(([token, color]) => ({ token, foreground: strip(fix(color)) })),
      { token: "emphasis", fontStyle: "italic" },
      { token: "strong", fontStyle: "bold" },
    ],
    colors: {
      "editor.background": bg.plain,
      ...(marks && {
        "editorOverviewRuler.addedForeground": marks.added,
        "editorOverviewRuler.deletedForeground": marks.removed,
        "editorOverviewRuler.modifiedForeground": marks.modified,
      }),
      "editor.foreground": fix(dark ? "#d4d4d4" : "#000000"),
      // Retain these non-token defaults from the two standalone base themes.
      "editor.inactiveSelectionBackground": dark ? "#3a3d41" : "#e5ebf1",
      "editor.selectionHighlightBackground": dark ? "#add6ff26" : "#add6ff4d",
      "editorIndentGuide.background1": dark ? "#404040" : "#d3d3d3",
      "editorIndentGuide.activeBackground1": dark ? "#707070" : "#939393",
      // Bracket colorization is separate from the token rules. Retain the
      // original three-color cycle and correct it as well.
      ...bracketColors,
      "editorBracketHighlight.unexpectedBracket.foreground": fix("#ff1212"),
      // The line numbers are text too. The gutter marks are drawn by our CSS.
      "editorLineNumber.foreground": fix(dark ? "#858585" : "#71717a"),
      "editorLineNumber.activeForeground": fix(dark ? "#c6c6c6" : "#3f3f46"),
    },
  };
}

/**
 * True when every CSS token value was read. An empty value means that the
 * stylesheet is not applied yet (the module script can run before it). A value
 * that is not a plain color, such as a system color in forced colors, is not
 * empty and is fine. A theme that is built from empty values would give every
 * line the plain surface, and then a color that is only safe on that surface
 * could stay on a changed line.
 */
export function tokensApplied(values: readonly string[]): boolean {
  return values.every((v) => v.trim() !== "");
}

/** A #rrggbb value, or undefined for anything else (transparent, a system color). */
export function asHex(value: string): string | undefined {
  const v = value.trim().toLowerCase();
  return /^#[0-9a-f]{6}$/.test(v) ? v : undefined;
}
