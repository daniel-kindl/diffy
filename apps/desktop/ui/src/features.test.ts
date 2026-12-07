import { describe, expect, it } from "vitest";
import { LOCAL_ONLY, REMOTE_ENTRY_IDS, readFeatures, shownRemoteEntries } from "./features";

describe("app features", () => {
  it("reads the answer of Rust", () => {
    expect(readFeatures({ remote: true })).toEqual({ remote: true });
    expect(readFeatures({ remote: false })).toEqual({ remote: false });
  });

  it("is local only for any other answer", () => {
    for (const bad of [undefined, null, "remote", {}, { remote: "true" }, { remote: 1 }, []]) {
      expect(readFeatures(bad)).toEqual(LOCAL_ONLY);
    }
  });

  it("shows the Servers and Pull requests buttons only with the remote review", () => {
    expect(REMOTE_ENTRY_IDS).toEqual(["servers-open", "prs-open"]);
    expect(shownRemoteEntries({ remote: true })).toEqual(["servers-open", "prs-open"]);
    expect(shownRemoteEntries(LOCAL_ONLY)).toEqual([]);
  });
});
