import { describe, expect, it } from "vitest";
import { projectGroups, projectStatus, type Project } from "./projects";

const project = (name: string, branch: string | null, more: Partial<Project> = {}): Project => ({
  id: name,
  name,
  place: `~/work/${name}`,
  branch,
  linked: false,
  ...more,
});
const SHOP = project("shop", "main");
const FIX = project("shop-fix", "fix/cart", { linked: true });
const BLOG = project("blog", "main", { place: "~/shop-sites/blog" });
const FOUND = [BLOG, SHOP, FIX];
const names = (typed: string, recent: Project[] = []) =>
  projectGroups(recent, FOUND, typed).map(({ title, rows }) => [title, rows.map((r) => r.name)]);

describe("the projects of the start screen", () => {
  it("has the recent ones first, with the branch that the search found", () => {
    const recent = [project("shop", null), project("gone", null)];
    const groups = projectGroups(recent, FOUND, " ");
    expect(groups.map(({ title, rows }) => [title, rows.map((r) => r.branch)])).toEqual([
      ["Recent", ["main", null]],
      ["Projects", ["main", "main", "fix/cart"]],
    ]);
    expect(groups[1]?.rows.map((r) => r.linked)).toEqual([false, false, true]);
  });

  it("finds each word in the name, the folder or the branch, the name first", () => {
    expect(names("shop")).toEqual([["Projects", ["shop", "shop-fix", "blog"]]]);
    expect(names("CART shop")).toEqual([["Projects", ["shop-fix"]]]);
    expect(names("nothing")).toEqual([]);
  });

  it("finds a recent project that the search does not know, and each one once", () => {
    const recent = [project("shop", null), project("shop-old", null)];
    expect(names("shop", recent)).toEqual([["Projects", ["shop-old", "shop", "shop-fix", "blog"]]]);
  });

  it("says why the list has no row", () => {
    expect(projectStatus([], "", true)).toBe("Looking for projects…");
    expect(projectStatus([], " ", false)).toBe("No projects");
    expect(projectStatus([], "x", false)).toBe("No match");
    expect(projectStatus(projectGroups([], FOUND, ""), "", false)).toBe("");
  });
});
