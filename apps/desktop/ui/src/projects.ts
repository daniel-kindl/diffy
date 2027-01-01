// The projects of the start screen: what the list shows for a search.

/** A project or a worktree, as Rust lists it. `place` is for the eye only. */
export interface Project {
  id: string;
  name: string;
  place: string;
  branch: string | null;
  /** It is a worktree of the project before it. */
  linked: boolean;
}

export interface ProjectGroup {
  title: string;
  rows: Project[];
}

/** With nothing typed: the recent projects, then all. Else the ones that have each word,
 * and first the ones that have them in the name. */
export function projectGroups(recent: Project[], found: Project[], typed: string): ProjectGroup[] {
  const known = new Map(found.map((project) => [project.id, project]));
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  const has = (text: string): boolean => words.every((word) => text.toLowerCase().includes(word));
  const groups: ProjectGroup[] =
    words.length === 0
      ? [
          // The search knows the branch.
          {
            title: "Recent",
            rows: recent.map((p) => ({ ...(known.get(p.id) ?? p), linked: false })),
          },
          { title: "Projects", rows: found },
        ]
      : [
          {
            title: "Projects",
            rows: [...recent.filter(({ id }) => !known.has(id)), ...found]
              .filter(({ name, place, branch }) => has(`${name} ${place} ${branch ?? ""}`))
              .sort((a, b) => Number(has(b.name)) - Number(has(a.name)))
              .map((project) => ({ ...project, linked: false })),
          },
        ];
  return groups.filter(({ rows }) => rows.length > 0);
}

/** What the list says when it has no row, or while Diffy still looks. */
export function projectStatus(groups: ProjectGroup[], typed: string, looking: boolean): string {
  if (looking) return "Looking for projects…";
  if (groups.length > 0) return "";
  return typed.trim() === "" ? "No projects" : "No match";
}
