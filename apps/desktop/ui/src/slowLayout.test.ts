import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { layoutWhenAtRest, WIDTH_DELAY_MS, type Size } from "./slowLayout";

describe("the layout of a long wrapped file", () => {
  const pane = { clientWidth: 800, clientHeight: 600, dataset: {} as DOMStringMap };
  let sizes: Size[];
  let resized: () => void;
  let stop: () => void;
  const disconnect = vi.fn();
  class Observer {
    constructor(callback: ResizeObserverCallback) {
      resized = () => {
        callback([], this);
      };
    }
    observe = vi.fn();
    unobserve = vi.fn();
    disconnect = disconnect;
  }
  const start = (width: number) => {
    Object.assign(pane, { clientWidth: width, clientHeight: 600 });
    stop = layoutWhenAtRest(pane as unknown as HTMLElement, (size) => sizes.push(size), Observer);
  };
  const resize = (width: number, height = 600) => {
    Object.assign(pane, { clientWidth: width, clientHeight: height });
    resized();
  };
  beforeEach(() => {
    vi.useFakeTimers();
    sizes = [];
    start(800);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.clearAllMocks();
  });

  it("gives the height at once and the width once, after the drag", () => {
    for (const width of [790, 780, 770]) {
      resize(width, 500);
      vi.advanceTimersByTime(WIDTH_DELAY_MS - 1);
    }
    expect(sizes).toEqual(Array(3).fill({ width: 800, height: 500 }));
    expect(pane.dataset["waits"]).toBe("true");
    vi.advanceTimersByTime(1);
    expect(sizes.at(-1)).toEqual({ width: 770, height: 500 });
    expect(sizes).toHaveLength(4);
    expect(pane.dataset["waits"]).toBe("false");
  });

  it("does not measure again when the drag ends at the first width", () => {
    resize(790);
    resize(800);
    vi.runAllTimers();
    expect(sizes).toEqual(Array(2).fill({ width: 800, height: 600 }));
  });

  it("gives a pane that was hidden its width at once", () => {
    start(0);
    resize(700);
    expect(sizes).toEqual([{ width: 700, height: 600 }]);
  });

  it("keeps the size while the pane is hidden", () => {
    resize(0, 0);
    vi.runAllTimers();
    expect(sizes).toEqual([]);
    resize(800);
    expect(sizes).toEqual([{ width: 800, height: 600 }]);
  });

  it("gives no size after the stop", () => {
    resize(790);
    stop();
    vi.runAllTimers();
    expect(sizes).toHaveLength(1);
    expect(disconnect).toHaveBeenCalledOnce();
  });
});
