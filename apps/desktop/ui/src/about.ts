// The About page (A-04): the answer of the `about` command and the text that
// Copy details puts on the clipboard. It holds no file content.

export interface AboutPaths {
  mode: "app_data" | "portable";
  folder: string;
  database: string;
  settings: string;
  log: string;
}

export interface AboutView {
  version: string;
  commit: string;
  date: string;
  kind: "release" | "ci" | "local";
  os: string;
  arch: string;
  channel: "stable" | "prerelease" | undefined;
  channelNote: string | undefined;
  paths: AboutPaths | undefined;
  pathsError: string | undefined;
}

const text = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);

/** The answer of Rust, or undefined when it is not an About answer. */
export function readAbout(answer: unknown): AboutView | undefined {
  if (typeof answer !== "object" || answer === null) return undefined;
  const a = answer as Record<string, unknown>;
  const build = (typeof a.build === "object" && a.build !== null ? a.build : {}) as Record<
    string,
    unknown
  >;
  const version = text(build.version);
  if (version === undefined) return undefined;
  const kind = build.kind === "release" || build.kind === "ci" ? build.kind : "local";
  const channel = a.channel === "stable" || a.channel === "prerelease" ? a.channel : undefined;
  let paths: AboutPaths | undefined;
  let pathsError: string | undefined;
  const data = (typeof a.data === "object" && a.data !== null ? a.data : {}) as Record<
    string,
    unknown
  >;
  const ok = (typeof data.Ok === "object" && data.Ok !== null ? data.Ok : undefined) as
    Record<string, unknown> | undefined;
  if (
    ok &&
    (ok.mode === "app_data" || ok.mode === "portable") &&
    [ok.folder, ok.database, ok.settings, ok.log].every((p) => typeof p === "string")
  ) {
    paths = {
      mode: ok.mode,
      folder: ok.folder as string,
      database: ok.database as string,
      settings: ok.settings as string,
      log: ok.log as string,
    };
  } else {
    pathsError = text(data.Err) ?? "Diffy has no data folder.";
  }
  return {
    version,
    commit: text(build.commit) ?? "",
    date: text(build.date) ?? "",
    kind,
    os: text(a.os) ?? "",
    arch: text(a.arch) ?? "",
    channel,
    channelNote: text(a.channel_note),
    paths,
    pathsError,
  };
}

export function kindText(kind: AboutView["kind"]): string {
  switch (kind) {
    case "release":
      return "Release build";
    case "ci":
      return "CI build, not a release";
    default:
      return "Local build, not a release";
  }
}

/** The first 12 characters of the commit, or "Unknown". */
export function shortCommit(commit: string): string {
  return commit === "" ? "Unknown" : commit.slice(0, 12);
}

export function channelText(view: AboutView): string {
  if (view.channel === "prerelease") return "Pre-release channel";
  if (view.channel === "stable") return "Stable channel";
  return view.channelNote ?? "This build does not check for updates.";
}

export function modeText(mode: AboutPaths["mode"]): string {
  return mode === "portable"
    ? "Portable: the diffy-data folder next to the app."
    : "The app data folder of the system.";
}

/** The details for a bug report: the version, the build, the system and the
 * paths. */
export function detailsText(view: AboutView): string {
  const lines = [
    `Diffy ${view.version}`,
    `Build: ${view.kind}, commit ${view.commit === "" ? "unknown" : view.commit}, ${view.date}`,
    `System: ${view.os} ${view.arch}`,
    `Update channel: ${view.channel ?? `none (${channelText(view)})`}`,
  ];
  if (view.paths) {
    lines.push(
      `Data mode: ${view.paths.mode}`,
      `Data folder: ${view.paths.folder}`,
      `Database: ${view.paths.database}`,
      `Settings: ${view.paths.settings}`,
      `Log: ${view.paths.log}`,
    );
  } else {
    lines.push(`Data folder: none (${view.pathsError ?? "unknown"})`);
  }
  return lines.join("\n") + "\n";
}
