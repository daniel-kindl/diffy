import { describe, expect, it, vi } from "vitest";
import { closeForDialog, panelHeight, panelShift } from "./menus";

function menu(open: boolean) {
  const order: string[] = [];
  const summary = { focus: vi.fn(() => order.push(`focus while open=${String(details.open)}`)) };
  const details = { open, querySelector: () => summary };
  return { details: details as unknown as HTMLDetailsElement, order };
}

describe("closeForDialog", () => {
  it("gives the focus to the button of the disclosure, then closes it", () => {
    const { details, order } = menu(true);
    closeForDialog(details);
    expect(order).toEqual(["focus while open=true"]);
    expect(details.open).toBe(false);
  });

  it("leaves the focus alone when the disclosure is closed", () => {
    const { details, order } = menu(false);
    closeForDialog(details);
    closeForDialog(null);
    expect(order).toEqual([]);
  });
});

it.each([
  ["fits", 300, 600, 0],
  ["goes over the end", 700, 1084, -92],
  ["goes over the start", 180, 400, 28],
  ["is wider than the place", 100, 1100, 108],
])("a panel that %s", (_, left, right, shift) => {
  expect(panelShift(left, right, 208, 992)).toBe(shift);
});

describe("panelHeight", () => {
  it("ends the panel above the edge of the window", () => {
    expect(panelHeight(93, 241)).toBe(140);
    expect(panelHeight(93.5, 720)).toBe(618);
  });

  it("keeps room for a control in a very short window", () => {
    expect(panelHeight(190, 200)).toBe(96);
  });
});
