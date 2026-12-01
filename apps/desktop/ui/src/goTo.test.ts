import { describe, expect, it } from "vitest";
import { describeGoTo, parseLine } from "./goTo";

describe("go to line", () => {
  it("accepts a whole number of at least 1", () => {
    expect(parseLine("42")).toBe(42);
    expect(parseLine(" 7 ")).toBe(7);
    for (const bad of ["", "0", "-3", "1.5", "abc", "1e3", "1234567890", "0x10"]) {
      expect(parseLine(bad)).toBeUndefined();
    }
  });

  it("says nothing on success and names the side on a miss", () => {
    expect(describeGoTo("ok", 3, "right")).toBeUndefined();
    expect(describeGoTo("outside", 99, "left")).toBe("The base side has no line 99.");
    expect(describeGoTo("outside", 99, "right")).toBe("The head side has no line 99.");
  });

  it("tells how to show a line inside a collapsed run", () => {
    expect(describeGoTo("hidden", 50, "right")).toBe(
      'Line 50 is inside a collapsed run. Choose "Context: all lines" to show it.',
    );
  });
});
