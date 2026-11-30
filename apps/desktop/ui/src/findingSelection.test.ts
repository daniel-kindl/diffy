import { describe, expect, it } from "vitest";
import { selectedIdsForRefresh } from "./findingSelection";

describe("selectedIdsForRefresh", () => {
  it("preserves selected findings that remain in the current review", () => {
    expect(selectedIdsForRefresh([1, 2, 3], [1, 3])).toEqual([1, 3]);
  });

  it("drops IDs that are no longer available", () => {
    expect(selectedIdsForRefresh([2], [1, 2])).toEqual([2]);
  });
});
