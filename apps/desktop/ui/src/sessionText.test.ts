import { describe, expect, it } from "vitest";
import { baseName, describeRestore, sessionName, storedName, type Restore } from "./sessionText";

const ok: Restore = {
  restored: true,
  left: "unchanged",
  right: "unchanged",
  left_path: "/a/one.txt",
  right_path: "C:\\b\\two.txt",
  view: "side",
  intraline: "word",
  collapse: true,
  context_lines: 3,
  show_generated: false,
  generated_globs: [],
  scroll_line: 0,
  repository: false,
  folders: false,
  search: "",
  status: null,
  revisions: false,
  selected_file: null,
  note: null,
};

describe("session text", () => {
  it("names a session from the file names and the time", () => {
    expect(baseName("C:\\b\\two.txt")).toBe("two.txt");
    expect(sessionName("/a/one.txt", "C:\\b\\two.txt", new Date(2026, 0, 5, 9, 7))).toBe(
      "one.txt ↔ two.txt (2026-01-05 09:07)",
    );
  });

  it("names a session of a new or a deleted file from its one name", () => {
    const now = new Date(2026, 0, 5, 9, 7);
    expect(sessionName("/dev/null", "/a/new.txt", now)).toBe("new.txt (2026-01-05 09:07)");
    expect(sessionName("/a/old.txt", "/dev/null", now)).toBe("old.txt (2026-01-05 09:07)");
  });

  it("trims a new name as Rust does", () => {
    expect(storedName(" \u0085\tinvoice\u00A0\n")).toBe("invoice");
    expect(storedName("\uFEFFinvoice ")).toBe("\uFEFFinvoice");
  });

  it("says nothing extra when both files are unchanged", () => {
    expect(describeRestore(ok)).toBe("Session restored.");
  });

  it("names a changed file", () => {
    expect(describeRestore({ ...ok, right: "changed" })).toBe(
      "Session restored with the current files. After: the file changed since it was saved: C:\\b\\two.txt.",
    );
  });

  it("says that a missing file stops the restore", () => {
    expect(describeRestore({ ...ok, restored: false, left: "missing", right: "changed" })).toBe(
      "The session was not restored. Before: the file is missing: /a/one.txt. After: the file changed since it was saved: C:\\b\\two.txt.",
    );
  });

  it("keeps a name within 100 characters for long file names", () => {
    const long = "quarterly_financial_report_final_v2_with_a_long_tail.txt";
    const name = sessionName(`/a/${long}`, `/b/${long}`, new Date(2026, 0, 5, 9, 7));
    expect(name.length).toBeLessThan(100);
  });

  it("names the session of a changed file of a repository", () => {
    expect(sessionName("HEAD:src/lib.rs", "src/lib.rs", new Date(2026, 0, 5, 9, 7))).toBe(
      "lib.rs in a repository (2026-01-05 09:07)",
    );
    for (const [left, right] of [
      ["worktree:lib.rs", "lib.rs"],
      ["src/lib.rs", "HEAD:src/lib.rs"],
      ["1a2b3c4:old.rs", "5d6e7f8:lib.rs"],
    ] as const)
      expect(sessionName(left, right, new Date(2026, 0, 5, 9, 7))).toBe(
        "lib.rs in a repository (2026-01-05 09:07)",
      );
  });

  it("says what a restore of two folders did", () => {
    const folders = { ...ok, folders: true, left_path: "/x/old", right_path: "/x/new" };
    expect(describeRestore(folders)).toBe("Folders restored: /x/old ↔ /x/new.");
    expect(describeRestore({ ...folders, note: "A saved folder is now a link" })).toBe(
      "Folders restored: /x/old ↔ /x/new. A saved folder is now a link.",
    );
    expect(describeRestore({ ...folders, restored: false, right: "missing" })).toBe(
      "The session was not restored. After: the folder is missing: /x/new.",
    );
  });

  it("says what a repository restore did", () => {
    const repo = {
      ...ok,
      repository: true,
      left_path: "/home/me/project",
      right_path: "/home/me/project",
    };
    expect(describeRestore(repo)).toBe("Repository restored: /home/me/project.");
    expect(describeRestore({ ...repo, note: "a.rs is no longer changed" })).toBe(
      "Repository restored: /home/me/project. a.rs is no longer changed.",
    );
    expect(
      describeRestore({
        ...repo,
        restored: false,
        left: "missing",
        note: "The repository folder is missing: /gone",
      }),
    ).toBe("The session was not restored. The repository folder is missing: /gone.");
  });
});
