import { beforeEach, describe, expect, it, vi } from "vitest";
import { closePanels, setUpPanels } from "./panels";

class Part extends EventTarget {
  hidden = false;
  offsetParent: object | null = {};
  focus = vi.fn();
  constructor(
    readonly close?: Part,
    readonly controls: Part[] = [],
  ) {
    super();
  }
  querySelector() {
    return this.close ?? null;
  }
  querySelectorAll() {
    return this.controls;
  }
  contains(other: unknown) {
    return other === this.close || this.controls.includes(other as Part);
  }
}

const press = (part: Part) => part.dispatchEvent(new Event("click"));
let narrow = false;
const opened = vi.fn();
let parts: Record<string, Part>;
let doc: { activeElement: unknown; getElementById(id: string): Part | null };

beforeEach(() => {
  const panel = () => Object.assign(new Part(new Part(), [new Part()]), { hidden: true });
  parts = {
    "options-open": new Part(),
    "options-panel": panel(),
    "findings-open": new Part(),
    "review-panel": panel(),
    "more-open": new Part(),
  };
  doc = { activeElement: null, getElementById: (id) => parts[id] ?? null };
  narrow = false;
  opened.mockClear();
  setUpPanels({ narrow: () => narrow, opened }, doc as unknown as Document);
});
const part = (id: string) => parts[id] as Part;

describe("panels", () => {
  it("shows one panel at a time and focuses its first control", () => {
    press(part("options-open"));
    expect(part("options-panel").hidden).toBe(false);
    expect(part("options-panel").controls[0]?.focus).toHaveBeenCalled();
    press(part("findings-open"));
    expect(part("options-panel").hidden).toBe(true);
    expect(part("review-panel").hidden).toBe(false);
  });

  it("closes with its button or Escape, and the focus goes to the menu", () => {
    press(part("options-open"));
    doc.activeElement = part("options-panel").close;
    press(part("options-panel").close as Part);
    expect(part("options-panel").hidden).toBe(true);
    expect(part("more-open").focus).toHaveBeenCalledTimes(1);

    press(part("options-open"));
    doc.activeElement = part("options-panel").controls[0];
    part("options-panel").dispatchEvent(Object.assign(new Event("keydown"), { key: "Escape" }));
    expect(part("options-panel").hidden).toBe(true);
    expect(part("more-open").focus).toHaveBeenCalledTimes(2);
  });

  it("leaves the focus alone when it is not in the panel", () => {
    press(part("options-open"));
    closePanels(doc as unknown as Document);
    expect(part("more-open").focus).not.toHaveBeenCalled();
  });

  it("says that a panel opens", () => {
    press(part("options-open"));
    expect(opened).toHaveBeenCalledTimes(1);
  });

  it("closes when the focus leaves it in a narrow window only", () => {
    const leave = (to: Part | null) =>
      part("options-panel").dispatchEvent(
        Object.assign(new Event("focusout"), { relatedTarget: to }),
      );
    const outside = Object.assign(new Part(), { closest: () => null });
    press(part("options-open"));
    leave(outside);
    expect(part("options-panel").hidden).toBe(false);

    narrow = true;
    leave(null);
    leave(part("options-panel").controls[0] as Part);
    expect(part("options-panel").hidden).toBe(false);
    leave(outside);
    expect(part("options-panel").hidden).toBe(true);
    expect(part("more-open").focus).not.toHaveBeenCalled();
  });
});
