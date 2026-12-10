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

  it("says where the data is and how to change it", () => {
    const app = dataFolderText(
      { mode: "app_data", path: "/home/a/.local/share/dev.diffy.app" },
      undefined,
    );
    expect(app.mode).toContain("app data folder");
    expect(app.path).toBe("/home/a/.local/share/dev.diffy.app");
    expect(app.hint).toContain("create a folder named diffy-data");
    const portable = dataFolderText({ mode: "portable", path: "/apps/diffy-data" }, undefined);
    expect(portable.mode).toContain("Portable");
    expect(portable.hint).toContain("move the diffy-data folder away");
    const none = dataFolderText(undefined, "The portable data folder cannot be written.");
    expect(none).toEqual({
      mode: "None in this run.",
      path: "",
      hint: "The portable data folder cannot be written. The settings last until Diffy closes.",
    });
    expect(dataFolderText({ mode: "x" }, undefined).hint).toContain("Diffy has no data folder.");
  });
});
