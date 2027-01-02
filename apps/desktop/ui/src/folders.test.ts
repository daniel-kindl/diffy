import { describe, expect, it } from "vitest";
import {
  countByFolder,
  countsText,
  progressText,
  resultText,
  fileRowName,
  statusMark,
  statusName,
  type FolderInfo,
} from "./folders";

const info = (change: Partial<FolderInfo>): FolderInfo => ({
  base: "/old",
  head: "/new",
  restored: null,
  folders: [],
  notes: {},
  state: { kind: "done", done: 0, total: 0, message: null },
  problems: 0,
  first_problem: null,
  gitignore: false,
  whitespace: "exact",
  ignore_cr: false,
  ignore_blank_lines: false,
  ...change,
});
const state = (kind: string, done = 0, total = 0, message: string | null = null) =>
  info({ state: { kind, done, total, message } });

describe("the counts of a folder", () => {
  it("count each file in every folder above it", () => {
    const counts = countByFolder([
      { path: "top", status: "added" },
      { path: "a/x", status: "identical" },
      { path: "a/b/y", status: "added" },
      { path: "a/b/z", status: "identical" },
    ]);
    expect([...counts.keys()].sort()).toEqual(["a", "a/b"]);
    expect(countsText(counts.get("a"))).toBe("1 added, 2 identical");
    expect(countsText(counts.get("a/b"))).toBe("1 added, 1 identical");
    expect(countsText(undefined)).toBe("");
  });
});

describe("the texts of a folder comparison", () => {
  it("name each status", () => {
    expect(statusName("added")).toBe("Added");
    expect(statusName("equivalent")).toBe("Equal, bytes differ");
    expect(statusName("unreadable")).toBe("Not compared");
  });

  it("tell the progress only while a run goes", () => {
    expect(progressText(state("listing", 12))).toBe("12 files and folders found");
    expect(progressText(state("comparing", 1, 2))).toBe("1 of 2 files compared");
    expect(progressText(state("done"))).toBe("");
  });

  it("say how the run ended", () => {
    expect(resultText(state("listing"))).toBe("Comparing the folders…");
    expect(resultText(state("stopped"))).toBe("The comparison was stopped.");
    expect(resultText(state("failed", 0, 0, "gone"))).toBe("The folders were not compared: gone");
    expect(resultText(state("done"))).toBe("");
    expect(resultText(info({ problems: 1, first_problem: "x" }))).toBe(
      "1 path could not be read. The first: x",
    );
  });
});

describe("fileRowName", () => {
  it("separates the status, the name and the review", () => {
    expect(fileRowName({ status: "modified", reviewed: false }, "calc.py")).toBe(
      "Modified, calc.py",
    );
    expect(fileRowName({ status: "added", reviewed: true }, "new.py")).toBe(
      "Added, new.py, reviewed",
    );
  });
  it("says and marks a merge conflict", () => {
    expect(fileRowName({ status: "conflict", reviewed: false }, "calc.py")).toBe(
      "Conflict, calc.py",
    );
    expect(statusMark("conflict")).toBe("!");
  });
  it("says the lines and the findings after the review", () => {
    const facts = { added: 12, removed: 1, findings: 2 };
    expect(fileRowName({ status: "modified", reviewed: true }, "calc.py", facts)).toBe(
      "Modified, calc.py, reviewed, 12 added, 1 removed, 2 findings",
    );
  });
});
