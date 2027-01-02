import { describe, expect, it } from "vitest";
import { movedIndex } from "./optionList";
import { firstActive } from "./versionPicker";
import { ageText, groupsOf, isFrozen, sideText, type Side, type Versions } from "./versions";

const DAY = 86400;
const NOW = 1000 * DAY;
const A = "aaaaaaa000000000000000000000000000000000";
const B = "bbbbbbb000000000000000000000000000000000";
const VERSIONS: Versions = {
  worktrees: [{ folder: "/p/app", name: "app", branch: "main" }],
  branches: [
    { name: "main", reference: "refs/heads/main", time: NOW },
    { name: "feat/coupons", reference: "refs/heads/feat/coupons", time: NOW - DAY },
  ],
  commits: [
    { id: A, subject: "Add coupons" },
    { id: B, subject: "First version" },
  ],
  tags: [{ name: "v1.0.0", reference: "refs/tags/v1.0.0", time: NOW - 20 * DAY }],
};
const head = (name: string, time = NOW) => ({ name, reference: `refs/heads/${name}`, time });
const OPEN: Side = { kind: "working_copy", folder: null, path: "/p/app" };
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
  it("does not mark the working copy that is left as the one that is gone", () => {
    const current = (path: string) =>
      groupsOf(VERSIONS, { ...OPEN, path }, "", NOW)
        .flatMap((g) => g.rows)
        .filter((r) => r.current)
        .map((r) => r.text);
    expect(current("/p/app")).toEqual(["Working copy"]);
    expect(current("/p/gone")).toEqual([]);
  });
  it("names each working copy when there is more than one", () => {
    const worktrees = [
      ...VERSIONS.worktrees,
      { folder: "/p/app-fix", name: "app-fix", branch: "fix/price" },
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
    // Each side marks its own one when two are compared.
    const fix: Side = { kind: "working_copy", folder: "app-fix", path: "/p/app-fix" };
    const rows = groupsOf({ ...VERSIONS, worktrees }, fix, "", NOW).flatMap((g) => g.rows);
    expect(rows.filter((r) => r.current).map((r) => r.text)).toEqual(["app-fix"]);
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
    expect(current({ kind: "commit", name: "refs/heads/main", id: "aaaaaaa" })).toEqual(["main"]);
    expect(current({ kind: "commit", name: B, id: "bbbbbbb" })).toEqual(["First version"]);
  });
  it("keeps a branch and a tag with the same name apart", () => {
    const tags = [{ name: "main", reference: "refs/tags/main", time: NOW }];
    const rows = groupsOf({ ...VERSIONS, tags }, OPEN, "main", NOW).flatMap((g) => g.rows);
    expect(rows.map((r) => r.choice)).toEqual([
      { kind: "revision", name: "refs/heads/main" },
      { kind: "revision", name: "refs/tags/main" },
    ]);
  });
  it("takes what the person typed before a newer name that only has it", () => {
    const branches = Array.from({ length: 30 }, (_, i) => head(`main-${String(i)}`));
    branches.push(head("main", NOW - DAY), head("ahead-HEAD"), head(`fix-${B.slice(0, 7)}`));
    const commits = [
      ...VERSIONS.commits,
      { id: "c".repeat(40), subject: "Undo HEAD~2 and refs/heads/main and refs/heads/gone" },
    ];
    const enter = (typed: string) => {
      const rows = groupsOf({ ...VERSIONS, branches, commits }, OPEN, typed, NOW).flatMap(
        (g) => g.rows,
      );
      return rows[firstActive(rows, typed)]?.choice;
    };
    expect(enter("main")).toEqual({ kind: "revision", name: "refs/heads/main" });
    expect(enter("refs/heads/main")).toEqual({ kind: "revision", name: "refs/heads/main" });
    expect(enter("refs/heads/gone")).toEqual({ kind: "revision", name: "refs/heads/gone" });
    expect(enter("HEAD~2")).toEqual({ kind: "revision", name: "HEAD~2" });
    expect(enter("HEAD")).toEqual({ kind: "revision", name: "HEAD" });
    expect(enter(B.slice(0, 7))).toEqual({ kind: "revision", name: B });
    expect(enter("main-")).toEqual({ kind: "revision", name: "refs/heads/main-0" });
    expect(enter("")).toEqual({ kind: "working_copy", folder: null });
  });
  it("takes a short id for the start of an id and never for a part of one", () => {
    const other = { id: "051b09f91222a900000000000000000000000000", subject: "Another commit" };
    const versions = { ...VERSIONS, commits: [other, ...VERSIONS.commits] };
    const chosen = (typed: string) => {
      const rows = groupsOf(versions, OPEN, typed, NOW).flatMap((group) => group.rows);
      return rows[firstActive(rows, typed)]?.choice;
    };
    // Git knows more commits than the list has.
    expect(chosen("1222a9")).toEqual({ kind: "revision", name: "1222a9" });
    expect(chosen("051b")).toEqual({ kind: "revision", name: other.id });
    const branches = [head("feature/add4-x")];
    const inName = groupsOf({ ...versions, branches }, OPEN, "add4", NOW).flatMap((g) => g.rows);
    const reference = "refs/heads/feature/add4-x";
    expect(inName[firstActive(inName, "add4")]?.choice).toEqual({
      kind: "revision",
      name: reference,
    });
    // A word of a subject with the letters of an id is still a word.
    const named = { ...VERSIONS, commits: [{ id: A, subject: "Say 1222a9 in a subject" }] };
    const rows = groupsOf(named, OPEN, "1222a9", NOW).flatMap((group) => group.rows);
    expect(rows[firstActive(rows, "1222a9")]?.choice).toEqual({ kind: "revision", name: "1222a9" });
  });

  it("is short until the person types, and a new repository has no last commit", () => {
    const branches = Array.from({ length: 30 }, (_, i) => head(`b${String(i)}`));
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
    [{ kind: "working_copy", folder: "app-fix", path: "/p/app-fix" }, "Working copy", "app-fix"],
    [{ kind: "last_commit" }, "Last commit", ""],
    [{ kind: "commit", name: "HEAD", id: "aaaaaaa" }, "Last commit", "aaaaaaa"],
    [{ kind: "commit", name: "main", id: "aaaaaaa" }, "main", "aaaaaaa"],
    [{ kind: "commit", name: "refs/heads/feat/a", id: "aaaaaaa" }, "feat/a", "aaaaaaa"],
    [{ kind: "commit", name: "refs/tags/v1", id: "aaaaaaa" }, "v1", "aaaaaaa"],
    [{ kind: "commit", name: "refs/remotes/origin/main", id: "aaaaaaa" }, "origin/main", "aaaaaaa"],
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
