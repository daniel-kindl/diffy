// The versions that a side of a repository can have, and what the page says about them.
import { visibleName } from "./visibleName";

/** One side of the open repository, as Rust gives it. */
export type Side =
  | { kind: "working_copy"; folder: string | null; path: string }
  | { kind: "last_commit" }
  | { kind: "commit"; name: string; id: string };

export interface Sides {
  /** The name of the folder. */
  project: string;
  /** The branch of the folder, or its commit without one. */
  branch: string | null;
  before: Side;
  after: Side;
}

/** `reference` is the full name: a branch and a tag can share the short one. */
interface Named {
  name: string;
  reference: string;
  time: number;
}

/** What a side can be, as Rust lists it: the newest first. */
export interface Versions {
  worktrees: { folder: string; name: string; branch: string }[];
  branches: Named[];
  commits: { id: string; subject: string }[];
  tags: Named[];
}

/** What the person chose, as Rust takes it. `uncommitted` sets both sides. */
export type Choice =
  | { kind: "uncommitted" }
  | { kind: "working_copy"; folder: string | null }
  | { kind: "revision"; name: string };

export interface Row {
  text: string;
  /** What tells it from the others: an id, a branch or a time. */
  detail: string;
  choice: Choice;
  current: boolean;
  /** It is what the person typed, and not only a text that has it. */
  exact: boolean;
}

export interface Group {
  title: string;
  rows: Row[];
}

const ID_LENGTH = 7;
/** The rows of a group before the person types, and after. */
const SHORT = 5;
const LONG = 20;

/** `refs/heads/main` is `main` for a person. */
function shortName(name: string): string {
  return name.replace(/^refs\/(?:heads|tags|remotes)\//, "");
}

/** A text that can only be a revision, such as `HEAD~2`, `@{1}`, `refs/heads/main`, an id or
 * the answer of `git describe`. */
const EXPRESSION = /^(?:HEAD|@)$|[~^:]|@\{|^(?:refs|heads|tags|remotes)\/|(?:^|-g)[0-9a-f]{7,40}$/;
/** A shorter id. With letters or digits alone, it is more likely a word or a number. */
const SHORT_ID = /^(?=.*\d)(?=.*[a-f])[0-9a-f]{4,6}$/;
/** Git takes no shorter id. */
const SHORTEST_ID = 4;

/** The name of a side and what stands beside it. */
export function sideText(side: Side): { name: string; detail: string } {
  switch (side.kind) {
    case "working_copy":
      return { name: "Working copy", detail: visibleName(side.folder ?? "") };
    case "last_commit":
      return { name: "Last commit", detail: "" };
    case "commit":
      if (side.name === "HEAD") return { name: "Last commit", detail: side.id };
      // An id that the person typed or chose says nothing that the short one does not.
      return side.name === "" || side.name.startsWith(side.id)
        ? { name: side.id, detail: "" }
        : { name: visibleName(shortName(side.name)), detail: side.id };
  }
}

/** Two commits never change, and a working copy does. */
export function isFrozen({ before, after }: Pick<Sides, "before" | "after">): boolean {
  return before.kind !== "working_copy" && after.kind !== "working_copy";
}

const DAY = 86400;
const STEPS: readonly (readonly [number, Intl.RelativeTimeFormatUnit])[] = [
  [365, "year"],
  [30, "month"],
  [7, "week"],
  [1, "day"],
];
const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

/** How long ago a time was, in days or more. Both are seconds since 1970. */
export function ageText(time: number, now: number): string {
  const days = Math.max(0, Math.floor((now - time) / DAY));
  const [size, unit] = STEPS.find(([step]) => days >= step) ?? [1, "day" as const];
  return relative.format(-Math.floor(days / size), unit);
}

/** The rows for what the person typed. A text that no row has word for word can still be a
 * revision, such as `HEAD~2`, so it is a row too. */
export function groupsOf(versions: Versions, side: Side, typed: string, now: number): Group[] {
  const query = typed.trim();
  const words = query.toLowerCase().split(/\s+/);
  const most = query === "" ? SHORT : LONG;
  const fits = (...texts: string[]): boolean => {
    const all = texts.join(" ").toLowerCase();
    return words.every((word) => all.includes(word));
  };
  const named = (name: string): boolean => side.kind === "commit" && side.name === name;
  const revision = (name: string): Choice => ({ kind: "revision", name });
  const is = ({ name, reference }: Pick<Named, "name" | "reference">): boolean =>
    name === query || reference === query;
  const refs = (list: Named[]): Row[] =>
    list
      .filter(({ name, reference }) => fits(name) || reference === query)
      // The name itself is never cut off by newer ones that only have it.
      .sort((a, b) => Number(is(b)) - Number(is(a)))
      .slice(0, most)
      .map(({ name, reference, time }) => ({
        text: visibleName(name),
        detail: ageText(time, now),
        choice: revision(reference),
        current: named(reference),
        exact: is({ name, reference }),
      }));

  const shownHere = side.kind === "working_copy";
  const linked = versions.worktrees.length > 1;
  const worktrees: Row[] = versions.worktrees
    .filter(({ name, branch }) => fits("working copy", name, branch))
    .map(({ folder, name, branch }) => ({
      text: visibleName(name),
      detail: visibleName(branch),
      choice: { kind: "working_copy", folder },
      current: shownHere && side.path === folder,
      exact: false,
    }));
  const usual: Row[] = [
    {
      text: "Review uncommitted work",
      detail: "",
      choice: { kind: "uncommitted" },
      current: false,
      exact: false,
    },
  ];
  // The group of the working copies has it with its name when there are more.
  if (!linked) {
    usual.push({
      text: "Working copy",
      detail: "",
      choice: { kind: "working_copy", folder: null },
      // The side can have one that is gone.
      current: shownHere && versions.worktrees.every(({ folder }) => folder === side.path),
      exact: false,
    });
  }
  // A new repository has no commit to compare with.
  const [newest] = versions.commits;
  if (newest) {
    usual.push({
      text: "Last commit",
      detail: newest.id.slice(0, ID_LENGTH),
      choice: revision("HEAD"),
      current: side.kind === "last_commit" || named("HEAD"),
      exact: false,
    });
  }
  const commits = versions.commits
    .filter(({ id, subject }) => fits(subject) || id.startsWith(query.toLowerCase()))
    .slice(0, most)
    .map(({ id, subject }) => ({
      text: visibleName(subject) || id.slice(0, ID_LENGTH),
      detail: id.slice(0, ID_LENGTH),
      choice: revision(id),
      current: named(id),
      exact: query.length >= SHORTEST_ID && id.startsWith(query.toLowerCase()),
    }));
  const groups: Group[] = [
    { title: "", rows: usual.filter(({ text }) => fits(text)) },
    { title: "Working copies", rows: linked ? worktrees : [] },
    { title: "Branches", rows: refs(versions.branches) },
    { title: "Commits", rows: commits },
    { title: "Tags", rows: refs(versions.tags) },
  ];
  const known = [...versions.branches, ...versions.tags].some(is);
  const listed = versions.commits.some(({ id }) => id === query);
  if (query !== "" && !known && !listed) {
    // A branch or a tag with the text in its name is what the person looks for.
    const inName = [...versions.branches, ...versions.tags].some(({ name }) => fits(name));
    const row = {
      text: visibleName(query),
      detail: "",
      choice: revision(query),
      current: false,
      exact: EXPRESSION.test(query) || (!inName && SHORT_ID.test(query.toLowerCase())),
    };
    groups.push({ title: "Revision", rows: [row] });
  }
  return groups.filter(({ rows }) => rows.length > 0);
}
