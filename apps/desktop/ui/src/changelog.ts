// The changes of each version, from CHANGELOG.md. The page What's new and the release script
// (scripts/local/release.mjs) read it, so a version has one text. Node runs this file as it
// is: use only syntax that it can strip.

export type Kind = "Security" | "Added" | "Changed" | "Fixed" | "Removed";

/** The kinds in the order that a person reads them, each with its name for them. */
export const KINDS: readonly (readonly [Kind, string])[] = [
  ["Security", "Security"],
  ["Added", "New"],
  ["Changed", "Better"],
  ["Fixed", "Fixed"],
  ["Removed", "Removed"],
];

export interface Version {
  /** "Unreleased" for the changes after the last release. */
  name: string;
  /** As in "2026-12-29", and "" when it is not released. */
  date: string;
  intro: string;
  /** Markdown, one line for each change. */
  changes: Partial<Record<Kind, string[]>>;
}

/** Read the versions. An error names the line that has another form. */
export function readChangelog(text: string): Version[] {
  const versions: Version[] = [];
  let version: Version | undefined;
  let changes: string[] | undefined;
  for (const [index, line] of text.split(/\r?\n/).entries()) {
    const heading = /^## \[([^\]]+)\](?: - (\d{4}-\d{2}-\d{2}))?$/.exec(line);
    if (heading) {
      version = { name: heading[1] ?? "", date: heading[2] ?? "", intro: "", changes: {} };
      versions.push(version);
      changes = undefined;
      continue;
    }
    // What comes before the first version is for the writer.
    if (!version || line === "") continue;
    const kind = KINDS.find(([name]) => line === `### ${name}`)?.[0];
    // A kind can come twice, for example after a merge.
    if (kind) changes = version.changes[kind] ??= [];
    else if (changes && line.startsWith("- ")) changes.push(line.slice(2));
    else if (!changes && !line.startsWith("#")) version.intro = `${version.intro} ${line}`.trim();
    else throw new Error(`CHANGELOG.md, line ${String(index + 1)}: not a change or a heading`);
  }
  return versions;
}

/** "29 December 2026". */
export function dateText(date: string): string {
  return date === ""
    ? ""
    : new Date(date).toLocaleDateString("en-GB", { dateStyle: "long", timeZone: "UTC" });
}

export interface Piece {
  tag: "strong" | "code" | undefined;
  text: string;
}

/** The bold words and the code of a change. The file has no other Markdown in one. */
export function pieces(change: string): Piece[] {
  return change
    .split(/(\*\*[^*]+\*\*|`[^`]+`)/)
    .filter((part) => part !== "")
    .map((part) =>
      part.startsWith("**")
        ? { tag: "strong", text: part.slice(2, -2) }
        : part.startsWith("`")
          ? { tag: "code", text: part.slice(1, -1) }
          : { tag: undefined, text: part },
    );
}
