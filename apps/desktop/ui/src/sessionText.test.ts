import { describe, expect, it } from "vitest";
import { baseName, describeRestore, sessionName, type Restore } from "./sessionText";

const ok: Restore = {
  restored: true,
  left: "unchanged",
  right: "unchanged",
  left_path: "/a/one.txt",
  right_path: "C:\\b\\two.txt",
  view: "side",
  intraline: "word",
  collapse: true,
  scroll_line: 0,
};

describe("session text", () => {
  it("names a session from the file names and the time", () => {
    expect(baseName("C:\\b\\two.txt")).toBe("two.txt");
    expect(sessionName("/a/one.txt", "C:\\b\\two.txt", new Date(2026, 0, 5, 9, 7))).toBe(
      "one.txt ↔ two.txt (2026-01-05 09:07)",
    );
  });

  it("says nothing extra when both files are unchanged", () => {
    expect(describeRestore(ok)).toBe("Session restored.");
  });

  it("names a changed file", () => {
    expect(describeRestore({ ...ok, right: "changed" })).toBe(
      "Session restored with the current files. Head file changed since it was saved: C:\\b\\two.txt.",
    );
  });

  it("says that a missing file stops the restore", () => {
    expect(describeRestore({ ...ok, restored: false, left: "missing", right: "changed" })).toBe(
      "The session was not restored. Base file is missing: /a/one.txt. Head file changed since it was saved: C:\\b\\two.txt.",
    );
  });

  it("keeps a name within 100 characters for long file names", () => {
    const long = "quarterly_financial_report_final_v2_with_a_long_tail.txt";
    const name = sessionName(`/a/${long}`, `/b/${long}`, new Date(2026, 0, 5, 9, 7));
    expect(name.length).toBeLessThan(100);
  });
});
