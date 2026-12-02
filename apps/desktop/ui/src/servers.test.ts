import { describe, expect, it } from "vitest";
import {
  addProblem,
  describeServer,
  plainHttpNote,
  providerName,
  type ServerInstance,
} from "./servers";

const inst: ServerInstance = {
  url: "https://h.example",
  provider: "onedev",
  version: "17.2.4",
  user: "ada",
  signed_in: true,
  plain_http: false,
};

describe("servers text", () => {
  it("names the kind, the version and the user", () => {
    expect(describeServer(inst)).toBe("OneDev 17.2.4, signed in as ada");
  });

  it("says in words that a server is signed out and what to do", () => {
    expect(describeServer({ ...inst, signed_in: false })).toBe(
      "OneDev 17.2.4, signed out, add a new token",
    );
  });

  it("keeps an unknown kind as it is, and does not read markup", () => {
    expect(providerName("other")).toBe("other");
    const text = describeServer({ ...inst, user: "<img src=x onerror=alert(1)>" });
    expect(text).toContain("<img src=x onerror=alert(1)>");
  });

  it("warns for a plain http address only", () => {
    expect(plainHttpNote({ ...inst, plain_http: true })).toContain("clear text");
    expect(plainHttpNote(inst)).toBeNull();
  });

  it("asks for the address and then the token", () => {
    expect(addProblem("  ", "t")).toBe("Type the address of the server.");
    expect(addProblem("https://h", " ")).toBe("Type the access token.");
    expect(addProblem("https://h", "t")).toBeNull();
  });
});
