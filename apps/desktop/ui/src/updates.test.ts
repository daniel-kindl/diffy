import { describe, expect, it } from "vitest";
import { INSTALLING, installFailedText, readCheck, updateView } from "./updates";

describe("update check answer", () => {
  it("reads each answer of Rust", () => {
    expect(readCheck({ state: "current" })).toEqual({ state: "current" });
    expect(readCheck({ state: "available", version: "0.0.3" })).toEqual({
      state: "available",
      version: "0.0.3",
    });
    expect(readCheck({ state: "available", version: "0.0.3" })).toEqual({
      state: "available",
      version: "0.0.3",
    });
    expect(readCheck({ state: "disabled", reason: "No key." })).toEqual({
      state: "disabled",
      reason: "No key.",
    });
    expect(readCheck({ state: "failed", message: "offline" })).toEqual({
      state: "failed",
      message: "offline",
    });
  });

  it("takes any other answer as a failed check, so it never offers an install", () => {
    for (const bad of [
      undefined,
      null,
      "available",
      {},
      { state: "available" },
      { state: "available", version: 3 },
      { state: "disabled" },
      { state: "failed", message: 1 },
      { state: "other" },
    ]) {
      const check = readCheck(bad);
      expect(check.state).toBe("failed");
      expect(updateView(check, true).canInstall).toBe(false);
    }
  });
});

describe("update view", () => {
  it("offers the install of a newer version, also after the check at start", () => {
    const check = readCheck({ state: "available", version: "0.0.3" });
    for (const manual of [true, false]) {
      expect(updateView(check, manual)).toEqual({
        text: "Diffy 0.0.3 is available.",
        canInstall: true,
      });
    }
  });

  it("says nothing after the check at start unless there is an update", () => {
    for (const answer of [
      { state: "current" },
      { state: "disabled", reason: "This build has no update key." },
      { state: "failed", message: "error sending request" },
    ]) {
      expect(updateView(readCheck(answer), false)).toEqual({ text: "", canInstall: false });
    }
  });

  it("says each result of a check that the user started", () => {
    expect(updateView({ state: "current" }, true)).toEqual({
      text: "Diffy is up to date.",
      canInstall: false,
    });
    expect(
      updateView({ state: "disabled", reason: "This build has no update key." }, true),
    ).toEqual({
      text: "This build has no update key.",
      canInstall: false,
    });
    expect(updateView({ state: "failed", message: "error sending request" }, true)).toEqual({
      text: "The update check failed: error sending request",
      canInstall: false,
    });
  });

  it("says that the last update did not install (Q77)", () => {
    expect(updateView({ state: "current" }, false, "0.0.3")).toEqual({
      text: "The update to Diffy 0.0.3 did not install. Check for updates to try again.",
      canInstall: false,
    });
    expect(updateView({ state: "available", version: "0.0.3" }, false, "0.0.3")).toEqual({
      text: "The update to Diffy 0.0.3 did not install. Diffy 0.0.3 is available.",
      canInstall: true,
    });
  });

  it("has the texts of the install", () => {
    expect(INSTALLING).toBe(
      "Downloading and checking Diffy. It restarts when the update is installed.",
    );
    expect(installFailedText("bad signature")).toBe("bad signature Nothing was changed.");
  });
});
