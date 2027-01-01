// The versions that a side of a repository can have, and what the page says about them.
import { visibleName } from "./visibleName";

/** One side of the open repository, as Rust gives it. */
export type Side =
  | { kind: "working_copy"; folder: string | null }
  | { kind: "last_commit" }
  | { kind: "commit"; name: string; id: string };

export interface Sides {
  before: Side;
  after: Side;
}

/** What a side can be, as Rust lists it: the newest first. */
export interface Versions {
  worktrees: { folder: string; name: string; branch: string; open: boolean }[];
  branches: { name: string; time: number }[];
  commits: { id: string; subject: string }[];
  tags: { name: string; time: number }[];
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
}

export interface Group {
  title: string;
  rows: Row[];
}

const ID_LENGTH = 7;
/** The rows of a group before the person types, and after. */
const SHORT = 5;
const LONG = 20;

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
        : { name: visibleName(side.name), detail: side.id };
  }
}

/** Two commits never change, and a working copy does. */
export function isFrozen({ before, after }: Sides): boolean {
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
  const refs = (list: Versions["branches"]): Row[] =>
    list
      .filter(({ name }) => fits(name))
      .slice(0, most)
      .map(({ name, time }) => ({
        text: visibleName(name),
        detail: ageText(time, now),
        choice: revision(name),
        current: named(name),
      }));

  const shownHere = side.kind === "working_copy";
  const linked = versions.worktrees.length > 1;
  const worktrees: Row[] = versions.worktrees
    .filter(({ name, branch }) => fits("working copy", name, branch))
    .map(({ folder, name, branch, open }) => ({
      text: visibleName(name),
      detail: visibleName(branch),
      choice: { kind: "working_copy", folder },
      current: shownHere && open,
    }));
  const usual: Row[] = [
    {
      text: "Review uncommitted work",
      detail: "",
      choice: { kind: "uncommitted" },
      current: false,
    },
  ];
  // The group of the working copies has it with its name when there are more.
  if (!linked) {
    usual.push({
      text: "Working copy",
      detail: "",
      choice: { kind: "working_copy", folder: null },
      current: shownHere,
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
    });
  }
  const commits = versions.commits
    .filter(({ id, subject }) => fits(subject, id))
    .slice(0, most)
    .map(({ id, subject }) => ({
      text: visibleName(subject) || id.slice(0, ID_LENGTH),
      detail: id.slice(0, ID_LENGTH),
      choice: revision(id),
      current: named(id),
    }));
  const groups: Group[] = [
    { title: "", rows: usual.filter(({ text }) => fits(text)) },
    { title: "Working copies", rows: linked ? worktrees : [] },
    { title: "Branches", rows: refs(versions.branches) },
    { title: "Commits", rows: commits },
    { title: "Tags", rows: refs(versions.tags) },
  ];
  const known = groups.some(({ rows }) =>
    rows.some(({ choice }) => choice.kind === "revision" && choice.name === query),
  );
  if (query !== "" && !known) {
    const row = { text: visibleName(query), detail: "", choice: revision(query), current: false };
    groups.push({ title: "Revision", rows: [row] });
  }
  return groups.filter(({ rows }) => rows.length > 0);
}
