import { describe, expect, it } from "vitest";
import { outdatedText } from "./overview";

describe("outdatedText", () => {
  it("counts the findings whose lines are gone, and says nothing without one", () => {
    expect(outdatedText({ outdated: 0 })).toBe("");
    expect(outdatedText({ outdated: 1 })).toBe("1 finding no longer fits its file");
    expect(outdatedText({ outdated: 2 })).toBe("2 findings no longer fit their files");
  });
});
