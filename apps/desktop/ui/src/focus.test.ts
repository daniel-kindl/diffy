import { describe, expect, it } from "vitest";
import { focusLeaves } from "./focus";

describe("the focus of a part of the page", () => {
  const inside = { closest: () => null };
  const part = { contains: (e: unknown) => e === inside } as unknown as HTMLElement;
  const to = (relatedTarget: unknown) => ({ relatedTarget }) as FocusEvent;

  it("leaves only for another control of the window", () => {
    expect(focusLeaves(part, to({ closest: () => null }))).toBe(true);
    expect(focusLeaves(part, to(inside))).toBe(false);
    expect(focusLeaves(part, to(null)), "the window lost the focus").toBe(false);
    expect(focusLeaves(part, to({ closest: () => ({}) })), "a dialog opened").toBe(false);
  });
});
