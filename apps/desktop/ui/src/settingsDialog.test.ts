import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS } from "./settings";
import { dataFolderText, parseSection, parseWhole, resetChange } from "./settingsDialog";

describe("settings dialog", () => {
  it("resets each part to the defaults of its settings only", () => {
    expect(resetChange("comparison")).toEqual({
      view: DEFAULT_SETTINGS.view,
      wrap: "always",
      wrap_indent: true,
      all_lines: false,
      context_lines: 3,
      intraline: "word",
      whitespace: "exact",
      ignore_blank_lines: false,
      ignore_cr: false,
    });
    expect(resetChange("files")).toEqual({ list_width: 288, generated_globs: [] });
    expect(resetChange("shortcuts")).toEqual({ keys: {} });
    expect(resetChange("app")).toEqual({
      theme: "system",
      check_updates: true,
      log_level: "info",
    });
  });

  it("gives every setting a part, so each one has a reset", () => {
    const parts = (["comparison", "files", "shortcuts", "app"] as const).map(resetChange);
    expect(Object.keys(Object.assign({}, ...parts) as object).sort()).toEqual(
      Object.keys(DEFAULT_SETTINGS).sort(),
    );
  });

  it("reads the part of a tab", () => {
    expect(parseSection("files")).toBe("files");
    expect(parseSection("other")).toBeUndefined();
    expect(parseSection(undefined)).toBeUndefined();
  });

  it("accepts the context lines from 0 to 50 only", () => {
    expect(parseWhole("0", 0, 50)).toEqual({ value: 0 });
    expect(parseWhole(" 50 ", 0, 50)).toEqual({ value: 50 });
    for (const bad of ["", "51", "-1", "2.5", "3e1", "abc"]) {
      expect(parseWhole(bad, 0, 50)).toEqual({ error: "Enter a whole number from 0 to 50." });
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
