import { describe, expect, it } from "vitest";
import { hunksKey, scrollToRestore, stateToRestore, viewKey, type ViewMemory } from "./viewMemory";

const memory = (key: string, scrollTop: number, hunks = "h"): ViewMemory => ({
  key,
  scrollTop,
  hunks,
  expanded: [
    [1, 20],
    [3, 40],
  ],
  cursor: { side: "right", line: 42 },
});

describe("viewMemory", () => {
  it("builds a key from the sources and the mode", () => {
    expect(viewKey(["a", "b"], false)).toBe("split|a|b");
    expect(viewKey(["a", undefined], true)).toBe("unified|a|");
    expect(viewKey(["a", "b"], true)).not.toBe(viewKey(["a", "b"], false));
  });

  it("restores the scroll for the same place", () => {
    const key = viewKey(["a", "b"], false);
    expect(scrollToRestore(memory(key, 420), key)).toBe(420);
  });

  it("starts at the top for another place, or with nothing remembered", () => {
    const key = viewKey(["a", "b"], false);
    expect(scrollToRestore(memory(viewKey(["a", "c"], false), 420), key)).toBe(0);
    expect(scrollToRestore(memory(viewKey(["a", "b"], true), 420), key)).toBe(0);
    expect(scrollToRestore(undefined, key)).toBe(0);
    expect(scrollToRestore(memory(key, 0), key)).toBe(0);
  });

  it("names the changes by their positions", () => {
    const h = [
      { base: { start: 1, end: 2 }, head: { start: 1, end: 3 } },
      { base: { start: 9, end: 9 }, head: { start: 10, end: 11 } },
    ];
    expect(hunksKey(h)).toBe("1-2:1-3,9-9:10-11");
    expect(hunksKey([])).toBe("");
    expect(hunksKey(h)).not.toBe(hunksKey(h.slice(0, 1)));
  });

  it("restores the expanded runs and the cursor only for the same place and changes", () => {
    const key = viewKey(["a", "b"], false);
    expect(stateToRestore(memory(key, 0), key, "h")).toEqual({
      expanded: [
        [1, 20],
        [3, 40],
      ],
      cursor: { side: "right", line: 42 },
    });
    const none = { expanded: [], cursor: null };
    expect(stateToRestore(memory(key, 0, "other"), key, "h")).toEqual(none);
    expect(stateToRestore(memory(viewKey(["a", "c"], false), 0), key, "h")).toEqual(none);
    expect(stateToRestore(undefined, key, "h")).toEqual(none);
  });

  it("restores a text selection with the cursor, and hunksKey tells an ignored hunk apart", () => {
    const key = viewKey(["a", "b"], false);
    const selection = { line: 10, column: 3, endLine: 12, endColumn: 8 };
    const kept = {
      key,
      scrollTop: 0,
      hunks: "h",
      expanded: [],
      cursor: { side: "right" as const, line: 12, selection },
    };
    expect(stateToRestore(kept, key, "h").cursor?.selection).toEqual(selection);
    // The selection goes with the places when the changes differ.
    expect(stateToRestore(kept, key, "other").cursor).toBeNull();
    const plain = [{ base: { start: 1, end: 1 }, head: { start: 1, end: 2 } }];
    expect(hunksKey(plain)).not.toBe(hunksKey([{ ...plain[0]!, ignored: true }]));
  });
});
