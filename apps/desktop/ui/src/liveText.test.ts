import { describe, expect, it } from "vitest";
import { liveButtonText, liveText, type Live } from "./liveText";

const live = (
  status: Live["status"],
  waiting = false,
  error: string | null = null,
  paused = status === "paused",
): Live => ({
  status,
  paused,
  waiting,
  error,
});

describe("live text", () => {
  it("says each of the four states", () => {
    expect(liveText(live("live"))).toBe("Live");
    expect(liveText(live("stale"))).toBe("Stale: reading the changes");
    expect(liveText(live("paused"))).toBe("Paused");
    expect(liveText(live("error", false, "boom"))).toBe("Error: boom. The last result is shown.");
  });

  it("says when a pause has changes waiting, and when an error has no reason", () => {
    expect(liveText(live("paused", true))).toBe("Paused: changes are waiting");
    expect(liveText(live("error"))).toBe("Error: the refresh failed. The last result is shown.");
  });

  it("offers the other state on the button", () => {
    expect(liveButtonText(live("live"))).toBe("Pause live");
    expect(liveButtonText(live("stale"))).toBe("Pause live");
    expect(liveButtonText(live("paused", true))).toBe("Resume live");
    expect(liveButtonText(live("error"))).toBe("Pause live");
    // An error can hide a pause: the button must still offer the resume.
    expect(liveButtonText(live("error", false, "boom", true))).toBe("Resume live");
    expect(liveText(live("error", false, "boom", true))).toBe(
      "Error: boom. The last result is shown. The refresh is paused.",
    );
  });
});
