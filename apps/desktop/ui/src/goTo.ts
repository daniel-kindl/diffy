// The go to line control (C-06). The number is the one the view shows for a
// side, not a row of the editor.
import type { GoToResult } from "./editor";

/** A whole number of at least 1, or undefined. */
export function parseLine(text: string): number | undefined {
  const t = text.trim();
  if (!/^\d{1,9}$/.test(t)) return undefined;
  const n = Number(t);
  return n >= 1 ? n : undefined;
}

export function sideName(side: "left" | "right"): string {
  return side === "left" ? "Before" : "After";
}

/** The message for a failed go to line, or undefined when it worked. */
export function describeGoTo(
  result: GoToResult,
  line: number,
  side: "left" | "right",
): string | undefined {
  switch (result) {
    case "ok":
      return undefined;
    case "outside":
      return `${sideName(side)} has no line ${String(line)}.`;
    case "hidden":
      return `Line ${String(line)} is inside a collapsed run. Turn on "Show all lines" in the options to see it.`;
  }
}
