import { describe, expect, it } from "vitest";
import { Confirm, MIN_CONFIRM_DELAY_MS } from "./confirm";

describe("Confirm", () => {
  it("arms on the first press and confirms on a later press of the same id", () => {
    const c = new Confirm();
    expect(c.press(7, 0)).toBe("arm");
    expect(c.armedId).toBe(7);
    expect(c.press(7, MIN_CONFIRM_DELAY_MS)).toBe("confirm");
    expect(c.armedId).toBeUndefined();
  });

  it("ignores a press that comes too fast, and keeps the arm", () => {
    const c = new Confirm();
    c.press(7, 1000);
    expect(c.press(7, 1000 + MIN_CONFIRM_DELAY_MS - 1)).toBe("ignore");
    expect(c.armedId).toBe(7);
    expect(c.press(7, 1000 + MIN_CONFIRM_DELAY_MS)).toBe("confirm");
  });

  it("arms the other id when the id changed, and never confirms it at once", () => {
    const c = new Confirm();
    c.press(7, 0);
    expect(c.press(8, 5000)).toBe("arm");
    expect(c.armedId).toBe(8);
    expect(c.press(7, 6000)).toBe("arm");
  });

  it("needs a new arm after a disarm or a confirm", () => {
    const c = new Confirm();
    c.press(7, 0);
    c.disarm();
    expect(c.press(7, 5000)).toBe("arm");
    c.press(7, 6000);
    expect(c.press(7, 7000)).toBe("arm");
  });
});
