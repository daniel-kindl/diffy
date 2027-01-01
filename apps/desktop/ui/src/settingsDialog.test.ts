import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS } from "./settings";
import { dataFolderText, parseContextLines, parseSection, resetChange } from "./settingsDialog";

describe("settings dialog", () => {
  it("resets each section to the defaults of its settings only", () => {
    expect(resetChange("appearance")).toEqual({ theme: "system" });
    expect(resetChange("view")).toEqual({
      view: DEFAULT_SETTINGS.view,
      context_lines: 3,
      intraline: "word",
      wrap: "always",
      generated_globs: [],
    });
    expect(resetChange("app")).toEqual({ check_updates: true, log_level: "info" });
  });

  it("reads the section of a reset button", () => {
    expect(parseSection("view")).toBe("view");
    expect(parseSection("other")).toBeUndefined();
    expect(parseSection(undefined)).toBeUndefined();
  });

  it("accepts the context lines from 0 to 50 only", () => {
    expect(parseContextLines("0")).toEqual({ value: 0 });
    expect(parseContextLines(" 50 ")).toEqual({ value: 50 });
    for (const bad of ["", "51", "-1", "2.5", "3e1", "abc"]) {
      expect(parseContextLines(bad)).toEqual({ error: "Enter a whole number from 0 to 50." });
    }
  });

  it("says where the data is, or why there is none", () => {
    expect(dataFolderText({ mode: "portable", path: "/apps/diffy-data" }, undefined)).toEqual({
      path: "/apps/diffy-data",
      error: "",
    });
    expect(dataFolderText(undefined, "The portable data folder cannot be written.")).toEqual({
      path: "",
      error: "The portable data folder cannot be written. The settings last until Diffy closes.",
    });
    expect(dataFolderText({ mode: "x" }, undefined).error).toContain("Diffy has no data folder.");
  });
});
