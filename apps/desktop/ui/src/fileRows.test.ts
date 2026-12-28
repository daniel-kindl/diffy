import { describe, expect, it } from "vitest";
import { buildTree } from "./tree";
import { flatRows, rowWindow, treeRows } from "./fileRows";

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

describe("flatRows", () => {
  it("keeps the order of the list and puts the folder after the name", () => {
    const rows = flatRows(["src/ui/m.ts", "README.md"], (p) => p);
    expect(rows).toMatchObject([
      { name: "m.ts", folder: "src/ui", level: 1, posinset: 1, setsize: 2, item: "src/ui/m.ts" },
      { name: "README.md", folder: "", level: 1, posinset: 2, setsize: 2, item: "README.md" },
    ]);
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
