import { describe, expect, it } from "vitest";
import { buildTree } from "./tree";

const paths = (xs: string[]) => buildTree(xs, (p) => p);

describe("buildTree", () => {
  it("groups files by folder and keeps the order of the input", () => {
    const t = paths(["README.md", "docs/x.md", "src/a.rs", "src/b.rs", "src/ui/m.ts"]);
    expect(t.count).toBe(5);
    expect(t.files.map((f) => f.name)).toEqual(["README.md"]);
    expect(t.folders.map((f) => [f.name, f.count])).toEqual([
      ["docs", 1],
      ["src", 3],
    ]);
    const src = t.folders[1];
    expect(src?.files.map((f) => f.name)).toEqual(["a.rs", "b.rs"]);
    expect(src?.folders.map((f) => f.name)).toEqual(["ui"]);
  });

  it("shows a chain of single folders as one path", () => {
    const t = paths(["a/b/c/x.rs", "a/b/c/y.rs"]);
    expect(t.folders).toHaveLength(1);
    expect(t.folders[0]?.name).toBe("a/b/c");
    expect(t.folders[0]?.count).toBe(2);
    expect(t.folders[0]?.files.map((f) => f.name)).toEqual(["x.rs", "y.rs"]);
  });

  it("adds the folders that hold no file", () => {
    const t = buildTree(["a/f"], (p) => p, ["a/void", "z/deep"]);
    expect(t.count).toBe(1);
    expect(t.folders.map((f) => [f.name, f.count])).toEqual([
      ["a", 1],
      ["z/deep", 0],
    ]);
    expect(t.folders[0]?.folders[0]).toMatchObject({ path: "a/void", count: 0 });
  });

  it("does not merge a folder that also holds a file or a second folder", () => {
    const t = paths(["a/f.rs", "a/b/g.rs", "a/c/h.rs"]);
    expect(t.folders[0]?.name).toBe("a");
    expect(t.folders[0]?.folders.map((f) => f.name)).toEqual(["b", "c"]);
  });

  it("keeps the item and skips an empty path", () => {
    const items = [
      { path: "src/w.rs", id: 1 },
      { path: "", id: 2 },
    ];
    const t = buildTree(items, (i) => i.path);
    expect(t.folders[0]?.name).toBe("src");
    expect(t.folders[0]?.files[0]?.item.id).toBe(1);
    expect(t.count).toBe(1);
  });

  it("splits only on a slash: a backslash is a character of a name", () => {
    const t = paths(["a\\b.txt", "dir/c\\d.txt"]);
    expect(t.files.map((f) => f.name)).toEqual(["a\\b.txt"]);
    expect(t.folders[0]?.files.map((f) => f.name)).toEqual(["c\\d.txt"]);
  });

  it("gives each folder its full path, also after a merge", () => {
    const t = paths(["a/b/c/x.rs", "a/b/c/y.rs", "z/q.rs"]);
    expect(t.folders.map((f) => [f.name, f.path])).toEqual([
      ["a/b/c", "a/b/c"],
      ["z", "z"],
    ]);
    const u = paths(["a/f.rs", "a/b/c/g.rs"]);
    expect(u.folders[0]?.folders[0]).toMatchObject({ name: "b/c", path: "a/b/c", count: 1 });
  });

  it("counts a merged chain whose inner folder has files and folders", () => {
    const t = paths(["a/b/f.rs", "a/b/c/g.rs"]);
    expect(t.folders[0]).toMatchObject({ name: "a/b", count: 2 });
    expect(t.folders[0]?.files.map((f) => f.name)).toEqual(["f.rs"]);
    expect(t.folders[0]?.folders[0]?.name).toBe("c");
  });

  it("shows a file and a folder of the same name side by side", () => {
    const t = paths(["a", "a/b.rs"]);
    expect(t.files.map((f) => f.name)).toEqual(["a"]);
    expect(t.folders[0]?.name).toBe("a");
  });

  it("is empty for no files", () => {
    const t = paths([]);
    expect(t).toEqual({ name: "", path: "", count: 0, folders: [], files: [] });
  });
});
