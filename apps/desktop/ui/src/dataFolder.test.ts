import { describe, expect, it } from "vitest";
import { dataFolderProblem } from "./dataFolder";

describe("data folder", () => {
  it("says nothing when there is a data folder", () => {
    expect(
      dataFolderProblem(
        { mode: "app_data", path: "/home/a/.local/share/dev.diffy.app" },
        undefined,
      ),
    ).toBe("");
    expect(dataFolderProblem({ mode: "portable", path: "/apps/diffy-data" }, undefined)).toBe("");
  });

  it("shows the reason of Rust when there is no data folder", () => {
    const reason =
      "The portable data folder /apps/diffy-data cannot be written (denied). Diffy saves no sessions, reviews or profiles in this run.";
    expect(dataFolderProblem(undefined, reason)).toBe(reason);
  });

  it("takes any other answer as no data folder", () => {
    for (const bad of [
      undefined,
      null,
      "portable",
      { mode: "other", path: "/a" },
      { mode: "portable" },
    ]) {
      expect(dataFolderProblem(bad, undefined)).toContain("saves no sessions");
    }
    expect(dataFolderProblem(undefined, new Error("ipc"))).toBe("Error: ipc");
  });
});
