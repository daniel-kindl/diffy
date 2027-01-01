import { expect, it } from "vitest";
import log from "../../../../CHANGELOG.md?raw";
import { dateText, pieces, readChangelog } from "./changelog";

it("reads the versions with their changes", () => {
  const text = `# Changelog

For the writer.

## [Unreleased]

## [1.1.0] - 2026-12-28

Two words
on two lines.

### Added

- One
- **Two**

### Fixed

- Three
`;
  expect(readChangelog(text)).toEqual([
    { name: "Unreleased", date: "", intro: "", changes: {} },
    {
      name: "1.1.0",
      date: "2026-12-28",
      intro: "Two words on two lines.",
      changes: { Added: ["One", "**Two**"], Fixed: ["Three"] },
    },
  ]);
});

it("keeps the changes of a kind that comes twice", () => {
  const text = "## [1.0.0] - 2026-12-27\n### Added\n- A\n### Fixed\n- B\n### Added\n- C\n";
  expect(readChangelog(text)[0]?.changes).toEqual({ Added: ["A", "C"], Fixed: ["B"] });
});

it("refuses a line that it would lose", () => {
  for (const line of ["### New", "#### Added", "### Added\n\nA text"])
    expect(() => readChangelog(`## [1.0.0] - 2026-12-27\n${line}\n`)).toThrow(/line \d+/);
});

it("has a changelog that a person can read", () => {
  const versions = readChangelog(log);
  expect(versions[0]?.name).toBe("Unreleased");
  for (const { name, date, intro, changes } of versions) {
    expect(date !== "", name).toBe(name !== "Unreleased");
    const lines = Object.values(changes).flat();
    if (name !== "Unreleased") expect(intro !== "" || lines.length > 0, name).toBe(true);
    // One short sentence, and no number of an issue.
    for (const line of lines) {
      expect(line.length, line).toBeLessThanOrEqual(120);
      expect(line, "no number of an issue and no link").not.toMatch(/#\d|\]\(/);
    }
  }
});

it("writes a date in words", () => {
  expect(dateText("2026-12-29")).toBe("29 December 2026");
  expect(dateText("")).toBe("");
});

it("finds the bold words and the code", () => {
  expect(pieces("Click **+** in `git difftool`.")).toEqual([
    { tag: undefined, text: "Click " },
    { tag: "strong", text: "+" },
    { tag: undefined, text: " in " },
    { tag: "code", text: "git difftool" },
    { tag: undefined, text: "." },
  ]);
});
