import { describe, expect, it } from "vitest";
import { movedIndex } from "./versionPicker";
import { ageText, groupsOf, isFrozen, sideText, type Side, type Versions } from "./versions";

const DAY = 86400;
const NOW = 1000 * DAY;
const A = "aaaaaaa000000000000000000000000000000000";
const B = "bbbbbbb000000000000000000000000000000000";
const VERSIONS: Versions = {
  worktrees: [{ folder: "/p/app", name: "app", branch: "main", open: true }],
  branches: [
    { name: "main", time: NOW },
    { name: "feat/coupons", time: NOW - DAY },
  ],
  commits: [
    { id: A, subject: "Add coupons" },
    { id: B, subject: "First version" },
  ],
  tags: [{ name: "v1.0.0", time: NOW - 20 * DAY }],
};
const OPEN: Side = { kind: "working_copy", folder: null };
const shown = (versions: Versions, side: Side, typed = "") =>
  groupsOf(versions, side, typed, NOW).map(({ title, rows }) => [
    title,
    ...rows.map((r) => r.text),
  ]);

describe("the list of versions", () => {
  it("starts with the usual choices, then has the names of the repository", () => {
    expect(shown(VERSIONS, OPEN)).toEqual([
      ["", "Review uncommitted work", "Working copy", "Last commit"],
      ["Branches", "main", "feat/coupons"],
      ["Commits", "Add coupons", "First version"],
      ["Tags", "v1.0.0"],
    ]);
  });
  it("names each working copy when there is more than one", () => {
    const worktrees = [
      ...VERSIONS.worktrees,
      { folder: "/p/app-fix", name: "app-fix", branch: "fix/price", open: false },
    ];
    const groups = groupsOf({ ...VERSIONS, worktrees }, OPEN, "", NOW);
    expect(groups[0]?.rows.map((r) => r.text)).toEqual(["Review uncommitted work", "Last commit"]);
    expect(groups[1]?.title).toBe("Working copies");
    expect(groups[1]?.rows).toMatchObject([
      { text: "app", detail: "main", current: true },
      {
        text: "app-fix",
        detail: "fix/price",
        current: false,
        choice: { kind: "working_copy", folder: "/p/app-fix" },
      },
    ]);
  });
  it("finds a name, a subject and an id, and offers the typed text as a revision", () => {
    expect(shown(VERSIONS, OPEN, "coup")).toEqual([
      ["Branches", "feat/coupons"],
      ["Commits", "Add coupons"],
      ["Revision", "coup"],
    ]);
    expect(shown(VERSIONS, OPEN, "bbbb")).toEqual([
      ["Commits", "First version"],
      ["Revision", "bbbb"],
    ]);
    expect(shown(VERSIONS, OPEN, " HEAD~2 ")).toEqual([["Revision", "HEAD~2"]]);
    // The name itself is not offered two times.
    expect(shown(VERSIONS, OPEN, "v1.0.0")).toEqual([["Tags", "v1.0.0"]]);
  });
  it("marks what the side shows", () => {
    const current = (side: Side) =>
      groupsOf(VERSIONS, side, "", NOW)
        .flatMap((g) => g.rows)
        .filter((r) => r.current)
        .map((r) => r.text);
    expect(current(OPEN)).toEqual(["Working copy"]);
    expect(current({ kind: "last_commit" })).toEqual(["Last commit"]);
    expect(current({ kind: "commit", name: "main", id: "aaaaaaa" })).toEqual(["main"]);
    expect(current({ kind: "commit", name: B, id: "bbbbbbb" })).toEqual(["First version"]);
  });
  it("is short until the person types, and a new repository has no last commit", () => {
    const branches = Array.from({ length: 30 }, (_, i) => ({ name: `b${String(i)}`, time: NOW }));
    const many = { ...VERSIONS, branches };
    const rows = (typed: string) =>
      groupsOf(many, OPEN, typed, NOW).find((g) => g.title === "Branches")?.rows.length;
    expect([rows(""), rows("b")]).toEqual([5, 20]);
    const none = { ...VERSIONS, branches: [], commits: [], tags: [] };
    expect(shown(none, OPEN)).toEqual([["", "Review uncommitted work", "Working copy"]]);
  });
});

describe("the text of a side", () => {
  it.each([
    [OPEN, "Working copy", ""],
    [{ kind: "working_copy", folder: "app-fix" }, "Working copy", "app-fix"],
    [{ kind: "last_commit" }, "Last commit", ""],
    [{ kind: "commit", name: "HEAD", id: "aaaaaaa" }, "Last commit", "aaaaaaa"],
    [{ kind: "commit", name: "main", id: "aaaaaaa" }, "main", "aaaaaaa"],
    [{ kind: "commit", name: A, id: "aaaaaaa" }, "aaaaaaa", ""],
    [{ kind: "commit", name: "", id: "aaaaaaa" }, "aaaaaaa", ""],
  ] as [Side, string, string][])("of %j is %s", (side, name, detail) => {
    expect(sideText(side)).toEqual({ name, detail });
  });
  it("only two commits are frozen", () => {
    const commit: Side = { kind: "commit", name: "main", id: "aaaaaaa" };
    expect(isFrozen({ before: commit, after: commit })).toBe(true);
    expect(isFrozen({ before: commit, after: OPEN })).toBe(false);
    expect(isFrozen({ before: OPEN, after: commit })).toBe(false);
  });
});

it.each([
  [0, "today"],
  [1, "yesterday"],
  [6, "6 days ago"],
  [7, "last week"],
  [21, "3 weeks ago"],
  [45, "last month"],
  [800, "2 years ago"],
  // The clock of another computer can be ahead.
  [-3, "today"],
])("%i days back is %s", (days, text) => {
  expect(ageText(NOW - days * DAY, NOW)).toBe(text);
});

it("the arrows go around the list", () => {
  expect(movedIndex("ArrowDown", 2, 3)).toBe(0);
  expect(movedIndex("ArrowUp", 0, 3)).toBe(2);
  expect(movedIndex("ArrowDown", 0, 3)).toBe(1);
  expect(movedIndex("a", 0, 3)).toBeNull();
  expect(movedIndex("ArrowDown", 0, 0)).toBeNull();
});
