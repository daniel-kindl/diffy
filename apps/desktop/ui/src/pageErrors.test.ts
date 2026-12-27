import { describe, expect, it } from "vitest";
import { isHarmless } from "./pageErrors";

describe("isHarmless", () => {
  it("knows the resize message of each engine", () => {
    expect(isHarmless("ResizeObserver loop completed with undelivered notifications.")).toBe(true);
    expect(isHarmless("ResizeObserver loop limit exceeded")).toBe(true);
  });

  it("keeps a real failure", () => {
    expect(isHarmless("Uncaught TypeError: ResizeObserver is not a constructor")).toBe(false);
  });
});
