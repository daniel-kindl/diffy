import { describe, expect, it } from "vitest";
import {
  cancelMessage,
  describeAccount,
  expiryText,
  formatUserCode,
  signInMessage,
  verificationUrlIsGithub,
  type GithubAccount,
} from "./github";

const account: GithubAccount = {
  user_id: 583231,
  login: "octocat",
  signed_in: true,
  selected: true,
};

describe("GitHub accounts text", () => {
  it("describes an account by its state", () => {
    expect(describeAccount(account)).toBe("octocat: selected, signed in");
    expect(describeAccount({ ...account, selected: false })).toBe("octocat: signed in");
    expect(describeAccount({ ...account, signed_in: false })).toBe(
      "octocat: selected, signed out, sign in again",
    );
  });

  it("shows only an address on github.com", () => {
    expect(verificationUrlIsGithub("https://github.com/login/device")).toBe(true);
    expect(verificationUrlIsGithub("http://github.com/login/device")).toBe(false);
    expect(verificationUrlIsGithub("https://github.com.evil.example/login/device")).toBe(false);
    expect(verificationUrlIsGithub("https://evil.example/https://github.com/")).toBe(false);
    expect(verificationUrlIsGithub("javascript:alert(1)")).toBe(false);
  });

  it("keeps only the letters, digits and hyphen of a user code", () => {
    expect(formatUserCode("WDJB-MJHT")).toBe("WDJB-MJHT");
    expect(formatUserCode(" wdjb-mjht ")).toBe("WDJB-MJHT");
    expect(formatUserCode("<b>AB</b>")).toBe("BABB");
    expect(formatUserCode("A".repeat(40))).toHaveLength(16);
  });

  it("says when the code expires", () => {
    expect(expiryText(900)).toBe("The code expires in 15 minutes.");
    expect(expiryText(60)).toBe("The code expires in 1 minute.");
    expect(expiryText(30)).toBe("The code expires in 1 minute.");
  });

  it("gives one message for each way the sign-in ends", () => {
    expect(signInMessage("anything", true)).toBe("Sign-in cancelled. Nothing was stored.");
    expect(signInMessage("you did not authorize Diffy on GitHub. Nothing was stored", false)).toBe(
      "Sign-in stopped: you did not authorize Diffy on GitHub. Nothing was stored.",
    );
    expect(
      signInMessage("the code expired before you authorized Diffy: sign in again", false),
    ).toBe("Sign-in stopped: the code expired before you authorized Diffy: sign in again.");
    expect(signInMessage(new Error("GitHub could not be reached: timeout"), false)).toBe(
      "Sign-in stopped: GitHub could not be reached: timeout.",
    );
    expect(signInMessage("GitHub answered with the status 500.", false)).toBe(
      "Sign-in stopped: GitHub answered with the status 500.",
    );
  });

  it("says what a cancel did, and claims nothing for an unknown sign-in", () => {
    expect(cancelMessage("stopped")).toBe("Sign-in cancelled. Nothing was stored.");
    expect(cancelMessage("signed_in")).toBe(
      "The sign-in had already finished before the cancel: the account is signed in and selected.",
    );
    expect(cancelMessage("unknown")).toBe("Sign-in cancelled.");
  });

  it("shows the finish error after a cancel, so an entry that can hold the token is named", () => {
    const error =
      "the account could not be saved in the database, and the credential store did not take back the new token. The entry github:5 can hold it: sign in again, or delete the entry in the credential store";
    const text = cancelMessage("failed", error);
    expect(text).toBe(`The sign-in had already stopped before the cancel: ${error}.`);
    expect(text).not.toContain("Nothing was stored");
    // An answer without its error still claims no save.
    expect(cancelMessage("failed")).toBe("Sign-in cancelled.");
  });
});
