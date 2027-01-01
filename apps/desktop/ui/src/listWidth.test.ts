import { describe, expect, it } from "vitest";
import { clampWidth, widthForKey } from "./listWidth";

describe("the width of the file list", () => {
  it("stays between its limits, and is a whole number", () => {
    expect([10, 300.4, 5000].map(clampWidth)).toEqual([220, 300, 900]);
  });

  it("changes with the arrows, and goes to its limits with Home and End", () => {
    expect(["ArrowLeft", "ArrowRight", "Home", "End"].map((k) => widthForKey(k, 300))).toEqual([
      284, 316, 220, 900,
    ]);
    expect(widthForKey("ArrowRight", 895)).toBe(900);
    expect(widthForKey("a", 300)).toBeUndefined();
  });
});
