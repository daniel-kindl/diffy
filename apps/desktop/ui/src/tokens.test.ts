import { describe, expect, it } from "vitest";
import { contrast } from "./contrast";

import { css, darkAttr, darkMedia, light, style, themes } from "./testing/tokensCss";

// [foreground, background, minimum ratio]
const TEXT: [string, string, number][] = [
  ["s-text", "s-canvas", 4.5],
  ["s-text-muted", "s-canvas", 4.5],
  ["s-on-accent", "s-accent", 4.5],
  ["s-success", "s-surface", 4.5],
  ["s-danger", "s-surface", 4.5],
  ["s-warning", "s-surface", 4.5],
  ["s-text", "s-selection", 4.5],
  ["s-accent", "s-chrome", 4.5],
  ["s-danger", "s-removed-bg", 4.5],
  ["s-text", "s-surface", 4.5],
  ["s-text", "s-surface-raised", 4.5],
  ["s-text-muted", "s-surface", 4.5],
  ["s-text-muted", "s-surface-raised", 4.5],
  ["s-added-fg", "s-added-bg", 4.5],
  ["s-removed-fg", "s-removed-bg", 4.5],
  ["s-modified-fg", "s-modified-bg", 4.5],
  ["c-bar-fg", "c-bar-bg", 4.5],
  ["c-explorer-fg", "c-explorer-bg", 4.5],
  ["c-explorer-muted", "c-explorer-bg", 4.5],
  ["s-text", "s-chrome-hover", 4.5],
  ["s-text-muted", "s-chrome-hover", 4.5],
  ["s-danger", "s-chrome", 4.5],
  ["s-success", "s-chrome-hover", 4.5],
  ["c-mark-added", "c-chrome-hover", 4.5],
  ["c-mark-removed", "c-chrome-hover", 4.5],
  ["c-mark-modified", "c-chrome-hover", 4.5],
  ["c-mark-added", "c-line-added-bg", 4.5],
  ["c-mark-removed", "c-line-removed-bg", 4.5],
];
// Essential boundaries and the focus ring need 3:1 (WCAG 2.2 non-text contrast).
// `s-border` is the boundary of a control. The quiet divider `s-separator` is
// not an essential boundary, so it has no minimum (spec 15 Border, #479).
const NON_TEXT: [string, string, number][] = [
  ["s-border", "s-canvas", 3],
  ["s-border", "s-surface", 3],
  ["s-border", "s-surface-raised", 3],
  ["s-accent", "s-canvas", 3],
  ["s-accent", "s-surface", 3],
  ["s-focus", "s-canvas", 3],
  ["s-focus", "s-surface", 3],
  ["s-focus", "s-surface-raised", 3],
  ["c-button-border", "c-bar-bg", 3],
  ["s-focus", "s-chrome-hover", 3],
  ["c-field-border", "c-explorer-bg", 3],
  ["c-explorer-muted", "c-chrome-hover", 3],
  ["c-focus-ring", "c-explorer-bg", 3],
];

describe.each(Object.entries(themes))("%s theme", (_name, resolve) => {
  it.each(TEXT)("text %s on %s is at least %f:1", (fg, bg, min) => {
    expect(contrast(resolve(fg), resolve(bg))).toBeGreaterThanOrEqual(min);
  });
  it.each(NON_TEXT)("boundary %s on %s is at least %f:1", (fg, bg, min) => {
    expect(contrast(resolve(fg), resolve(bg))).toBeGreaterThanOrEqual(min);
  });
});

// Monaco draws its own text: black in the light theme, #d4d4d4 in the dark theme
// (its `vs` and `vs-dark` themes). It sits on our line backgrounds, so the pair
// is checked here.
const MONACO_TEXT = { light: "#000000", dark: "#d4d4d4" } as const;
describe.each(Object.entries(themes))("Monaco text on the %s line backgrounds", (name, resolve) => {
  it.each([
    "c-line-added-bg",
    "c-line-removed-bg",
    "c-word-added-bg",
    "c-word-removed-bg",
    "c-line-collapsed-bg",
  ])("%s is at least 4.5:1", (bg) => {
    expect(contrast(MONACO_TEXT[name as "light" | "dark"], resolve(bg))).toBeGreaterThanOrEqual(
      4.5,
    );
  });
});

// The semantic values of spec section 15 (#479). Border is the separator; the
// boundary of a control is darker, so it reaches 3:1. The accent, the focus and the
// selection are the violet of the logo (#688).
const SPEC_15: Record<string, { light: string; dark: string }> = {
  "s-canvas": { dark: "#18181B", light: "#FAFAFA" },
  "s-surface": { dark: "#202024", light: "#FFFFFF" },
  "s-surface-raised": { dark: "#27272A", light: "#F4F4F5" },
  "s-separator": { dark: "#3F3F46", light: "#D4D4D8" },
  "s-text": { dark: "#FAFAFA", light: "#18181B" },
  "s-text-muted": { dark: "#A1A1AA", light: "#52525B" },
  "s-accent": { dark: "#B9A8FF", light: "#5B3DF5" },
  "s-focus": { dark: "#CFC4FF", light: "#4527D6" },
  "s-selection": { dark: "#3A3162", light: "#E6E1FE" },
  "s-success": { dark: "#86D99B", light: "#166534" },
  "s-danger": { dark: "#FCA5A5", light: "#B91C1C" },
  "s-warning": { dark: "#FCD34D", light: "#92400E" },
  "s-added-bg": { dark: "#183526", light: "#DCFCE7" },
  "s-added-fg": { dark: "#86D99B", light: "#166534" },
  "s-removed-bg": { dark: "#3D2025", light: "#FEE2E2" },
  "s-removed-fg": { dark: "#FCA5A5", light: "#B91C1C" },
  "s-modified-bg": { dark: "#382F1C", light: "#FEF3C7" },
  "s-modified-fg": { dark: "#FCD34D", light: "#92400E" },
};
describe.each(Object.entries(themes))("spec 15 values, %s theme", (name, resolve) => {
  it.each(Object.keys(SPEC_15))("%s", (token) => {
    const want = SPEC_15[token]?.[name as "light" | "dark"] ?? "";
    expect(resolve(token).toUpperCase()).toBe(want);
  });
});

describe("type, spacing and radius tokens", () => {
  it("style.css takes fonts and sizes from tokens, not literal values", () => {
    expect(style).not.toMatch(/system-ui|Cascadia|Consolas/);
    expect(style).not.toMatch(/font(-size)?:[^;]*\b\d+px/);
  });
  it("the type scale grows by at least 1.125 at each step", () => {
    const sizes = ["t-size-sm", "t-size-md", "t-size-lg", "t-size-xl"].map((t) =>
      parseFloat(light.get(t) ?? "0"),
    );
    for (let i = 1; i < sizes.length; i++) {
      expect((sizes[i] ?? 0) / (sizes[i - 1] ?? 1)).toBeGreaterThanOrEqual(1.125);
    }
  });
  it("a control is at least 24 px high (WCAG 2.5.8)", () => {
    expect(parseFloat(light.get("control-height") ?? "0") * 16).toBeGreaterThanOrEqual(24);
  });
});

describe("contrast", () => {
  it("measures the known extremes and rejects a low pair", () => {
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrast("#777777", "#888888")).toBeLessThan(3);
  });
});

describe("token structure", () => {
  it("the dark theme is the same for the system rule and the manual override", () => {
    expect([...darkAttr].sort()).toEqual([...darkMedia].sort());
    expect(darkMedia.size).toBeGreaterThan(5);
  });

  it("components use only semantic tokens, and semantic tokens only primitives or values", () => {
    for (const [name, value] of light) {
      const ref = /^var\(--([\w-]+)\)$/.exec(value)?.[1];
      if (name.startsWith("c-") && ref) expect(ref.startsWith("s-")).toBe(true);
      if (name.startsWith("s-") && ref) expect(ref.startsWith("p-")).toBe(true);
    }
  });

  it("lets the system adjust Monaco comparison colors only in forced colors mode", () => {
    expect(style).toMatch(
      /@media \(forced-colors: active\)\s*\{[^}]*\.monaco-editor\s*\{[^}]*forced-color-adjust: auto !important;/,
    );
  });

  it("gives a primary button a border in forced colors", () => {
    const forced = css.slice(css.indexOf("@media (forced-colors: active)"));
    expect(forced).toContain("--c-button-primary-border: ButtonText");
    expect(style).toContain("border-color: var(--c-button-primary-border)");
  });

  it("shows a pressed button in the bar in forced colors", () => {
    const forced = style.slice(style.indexOf("@media (forced-colors: active)"));
    expect(forced).toMatch(
      /\.bar button\[aria-pressed="true"\][^{}]*\{[^}]*forced-color-adjust: none;[^}]*background: Highlight;/,
    );
  });

  it("keeps the look of a pressed button in the bar under the pointer", () => {
    // The hover rule of a quiet button is as specific, so the pressed rules name the hover too.
    const pressed =
      /\.bar button\[aria-pressed="true"\],\s*\.bar button\[aria-pressed="true"\]:hover:not\(:disabled\) \{/g;
    expect(style.match(pressed)).toHaveLength(2);
  });

  it("forced colors drop the line backgrounds, so the gutter marks carry the meaning", () => {
    const forced = css.slice(css.indexOf("@media (forced-colors: active)"));
    expect(forced).toContain("--c-line-added-bg: transparent");
    for (const mark of ['content: "+"', 'content: "-"']) {
      expect(style).toContain(mark);
    }
  });
});
