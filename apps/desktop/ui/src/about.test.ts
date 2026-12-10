import { describe, expect, it } from "vitest";
import { channelText, detailsText, kindText, readAbout, shortCommit } from "./about";

const COMMIT = "0123456789abcdef0123456789abcdef01234567";
const ANSWER = {
  build: { version: "0.1.0", commit: COMMIT, date: "2026-12-10", kind: "release" },
  os: "linux",
  arch: "x86_64",
  channel: "prerelease",
  channel_note: null,
  data: {
    Ok: {
      mode: "portable",
      folder: "/apps/diffy-data",
      database: "/apps/diffy-data/diffy.db",
      settings: "/apps/diffy-data/diffy.toml",
      log: "/apps/diffy-data/diffy.log",
    },
  },
};

describe("about", () => {
  it("reads the answer of Rust", () => {
    const view = readAbout(ANSWER);
    expect(view?.version).toBe("0.1.0");
    expect(view?.kind).toBe("release");
    expect(view?.channel).toBe("prerelease");
    expect(view?.paths?.log).toBe("/apps/diffy-data/diffy.log");
    expect(readAbout(null)).toBeUndefined();
    expect(readAbout({ build: {} })).toBeUndefined();
  });

  it("names the build kind, the commit and the channel", () => {
    expect(kindText("release")).toBe("Release build");
    expect(kindText("local")).toBe("Local build, not a release");
    expect(kindText("ci")).toBe("CI build, not a release");
    expect(shortCommit(COMMIT)).toBe("0123456789ab");
    expect(shortCommit("")).toBe("Unknown");
    const view = readAbout(ANSWER);
    expect(view && channelText(view)).toBe("Pre-release channel");
    const none = readAbout({
      ...ANSWER,
      channel: null,
      channel_note: "A developer build does not check for updates.",
    });
    expect(none && channelText(none)).toBe("A developer build does not check for updates.");
  });

  it("copies the version, the build, the system and the paths", () => {
    const view = readAbout(ANSWER);
    expect(view && detailsText(view)).toBe(
      [
        "Diffy 0.1.0",
        `Build: release, commit ${COMMIT}, 2026-12-10`,
        "System: linux x86_64",
        "Update channel: prerelease",
        "Data mode: portable",
        "Data folder: /apps/diffy-data",
        "Database: /apps/diffy-data/diffy.db",
        "Settings: /apps/diffy-data/diffy.toml",
        "Log: /apps/diffy-data/diffy.log",
        "",
      ].join("\n"),
    );
  });

  it("says why there is no data folder or channel", () => {
    const view = readAbout({
      ...ANSWER,
      build: { ...ANSWER.build, commit: "", kind: "local" },
      channel: null,
      channel_note: "A developer build does not check for updates.",
      data: { Err: "The portable data folder cannot be written." },
    });
    expect(view?.paths).toBeUndefined();
    expect(view && detailsText(view)).toBe(
      [
        "Diffy 0.1.0",
        "Build: local, commit unknown, 2026-12-10",
        "System: linux x86_64",
        "Update channel: none (A developer build does not check for updates.)",
        "Data folder: none (The portable data folder cannot be written.)",
        "",
      ].join("\n"),
    );
  });
});
