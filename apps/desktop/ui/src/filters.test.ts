import { describe, expect, it } from "vitest";
import { parseReviewed, parseStatus } from "./filters";

describe("file list filters", () => {
  it("reads a status, and treats anything else as all", () => {
    expect(parseStatus("added")).toBe("added");
    expect(parseStatus("renamed")).toBe("renamed");
    expect(parseStatus("conflict")).toBe("conflict");
    expect(parseStatus("")).toBeNull();
    expect(parseStatus("moved")).toBeNull();
  });

  it("reads the reviewed filter", () => {
    expect(parseReviewed("yes")).toBe(true);
    expect(parseReviewed("no")).toBe(false);
    expect(parseReviewed("")).toBeNull();
    expect(parseReviewed("maybe")).toBeNull();
  });
});
