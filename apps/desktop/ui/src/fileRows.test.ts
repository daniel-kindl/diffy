import { describe, expect, it } from "vitest";
import { buildTree } from "./tree";
import { groupedRows, REVIEWED, rowsMoved, rowWindow, treeRows } from "./fileRows";

const tree = (xs: string[]) => buildTree(xs, (p) => p);
const shape = (rows: ReturnType<typeof treeRows<string>>) =>
  rows.map((r) =>
    r.kind === "folder"
      ? `${"  ".repeat(r.level - 1)}${r.name}/ ${r.open ? "open" : "closed"} ${String(r.posinset)}/${String(r.setsize)}`
      : `${"  ".repeat(r.level - 1)}${r.name} ${String(r.posinset)}/${String(r.setsize)}`,
  );

describe("treeRows", () => {
  it("lists the folders before the files of each folder, at their depth", () => {
    const rows = treeRows(tree(["README.md", "src/a.rs", "src/ui/m.ts", "src/b.rs"]), new Set());
    expect(shape(rows)).toEqual([
      "src/ open 1/2",
      "  ui/ open 1/3",
      "    m.ts 1/1",
      "  a.rs 2/3",
      "  b.rs 3/3",
      "README.md 2/2",
    ]);
  });

  it("leaves out the rows under a closed folder, and only those", () => {
    const rows = treeRows(tree(["src/a.rs", "src/ui/m.ts", "z.md"]), new Set(["src/ui"]));
    expect(shape(rows)).toEqual(["src/ open 1/2", "  ui/ closed 1/2", "  a.rs 2/2", "z.md 2/2"]);
  });

  it("keeps the full path of a folder and the item of a file", () => {
    const rows = treeRows(tree(["a/b/x.rs"]), new Set());
    expect(rows[0]).toMatchObject({ kind: "folder", name: "a/b", path: "a/b", count: 1 });
    expect(rows[1]).toMatchObject({ kind: "file", name: "x.rs", item: "a/b/x.rs" });
  });

  it("makes one row for each file of a large list", () => {
    const paths = Array.from(
      { length: 24000 },
      (_, i) => `junk/d${String(Math.floor(i / 100))}/f${String(i)}.txt`,
    );
    const rows = treeRows(tree(paths), new Set());
    expect(rows.filter((r) => r.kind === "file")).toHaveLength(24000);
  });
});

describe("groupedRows", () => {
  const grouped = (xs: string[], reviewed: string[] = [], closed: string[] = []) =>
    groupedRows(
      xs,
      (p) => p,
      (p) => reviewed.includes(p),
      new Set(closed),
    );
  const FILES = ["README.md", "src/a.rs", "src/b.rs", "src/ui/m.ts", "src/z.rs"];

  it("has one heading for each folder, and its files below it", () => {
    expect(shape(grouped(FILES))).toEqual([
      "README.md 1/3",
      "src/ open 2/3",
      "  a.rs 1/3",
      "  b.rs 2/3",
      "  z.rs 3/3",
      "src/ui/ open 3/3",
      "  m.ts 1/1",
    ]);
  });

  it("lists a folder before the folders in it, also when its files come later", () => {
    const names = grouped(["a/b/x", "a/z", "a-b/y"]).flatMap((r) =>
      r.kind === "folder" ? [r.path] : [],
    );
    expect(names).toEqual(["a", "a/b", "a-b"]);
  });

  it("puts the reviewed files at the end, with their folder", () => {
    const rows = grouped(FILES, ["README.md", "src/ui/m.ts"]);
    expect(shape(rows)).toEqual([
      "src/ open 1/2",
      "  a.rs 1/3",
      "  b.rs 2/3",
      "  z.rs 3/3",
      "Reviewed/ open 2/2",
      "  README.md 1/2",
      "  m.ts 2/2",
    ]);
    expect(rows[1]).toMatchObject({ folder: "src", showsFolder: false, group: "src" });
    expect(rows.at(-1)).toMatchObject({ folder: "src/ui", showsFolder: true, group: REVIEWED });
  });

  it("leaves out the files of a closed heading, but not those of a folder in it", () => {
    const rows = grouped(FILES, ["src/z.rs"], ["src", REVIEWED]);
    expect(shape(rows)).toEqual([
      "README.md 1/4",
      "src/ closed 2/4",
      "src/ui/ open 3/4",
      "  m.ts 1/1",
      "Reviewed/ closed 4/4",
    ]);
    expect(rows[1]).toMatchObject({ count: 2 });
    expect(rows[4]).toMatchObject({ count: 1 });
  });
});

describe("rowsMoved", () => {
  const before = ["a", "b", "c", "d"];

  it("follows the first row in view when rows come or go above it", () => {
    expect(rowsMoved(before, ["a", "x", "y", "b", "c", "d"], 2)).toBe(2);
    expect(rowsMoved(before, ["b", "c", "d"], 2)).toBe(-1);
  });

  it("does not move for a change below the first row", () => {
    expect(rowsMoved(before, ["a", "b", "d", "x"], 1)).toBe(0);
  });

  it("puts the next row in the place of a row that is gone", () => {
    expect(rowsMoved(before, ["a", "c", "d"], 1)).toBe(0);
  });

  it("takes the row before when nothing below is left, and stays for a new list", () => {
    expect(rowsMoved(before, ["x", "a"], 2)).toBe(1);
    expect(rowsMoved(before, ["x"], 2)).toBe(0);
    expect(rowsMoved([], ["x"], 3)).toBe(0);
  });
});

describe("rowWindow", () => {
  const base = { rowHeight: 20, viewport: 400, listTop: 100, total: 1000, overscan: 5 };

  it("covers the rows in view and the overscan on each side", () => {
    // The list starts 100 px down the pane; at scroll 100 its top row is at the top.
    expect(rowWindow({ ...base, scrollTop: 100 })).toEqual({ start: 0, end: 25 });
    // At scroll 1100, rows 50 to 69 are in view.
    expect(rowWindow({ ...base, scrollTop: 1100 })).toEqual({ start: 45, end: 75 });
  });

  it("stays inside the list at both ends", () => {
    expect(rowWindow({ ...base, scrollTop: 0 })).toEqual({ start: 0, end: 20 });
    expect(rowWindow({ ...base, scrollTop: 100000 })).toEqual({ start: 1000, end: 1000 });
    expect(rowWindow({ ...base, total: 3, scrollTop: 0 })).toEqual({ start: 0, end: 3 });
  });

  it("draws the first rows when the size is not known yet", () => {
    // A hidden pane has no height: draw a first screen, not nothing and not all.
    expect(rowWindow({ ...base, viewport: 0, rowHeight: 0, scrollTop: 0 })).toEqual({
      start: 0,
      end: 60,
    });
  });
});
