import { describe, expect, it } from "vitest";
import {
  addProblem,
  addressProblem,
  describeCarried,
  describeCarryOffer,
  describeNewCommits,
  hasNewCommits,
  describeOpened,
  describePullRequest,
  hasNextPage,
  describeServer,
  githubServerLabel,
  GITHUB_SERVER,
  isGithub,
  listProblem,
  projectPlaceholder,
  listSummary,
  oldVersionNote,
  plainHttpNote,
  providerName,
  PULL_REQUEST_PAGE,
  type ServerInstance,
} from "./servers";

const inst: ServerInstance = {
  url: "https://h.example",
  provider: "onedev",
  version: "17.2.4",
  user: "ada",
  signed_in: true,
  plain_http: false,
  old_version: false,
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

  it("warns for a OneDev server older than the tested version only", () => {
    expect(oldVersionNote({ ...inst, version: "11.0.0", old_version: true })).toBe(
      "Diffy supports only OneDev 17.2.4 or later.",
    );
    expect(oldVersionNote(inst)).toBeNull();
  });

  it("asks for the address and then the token", () => {
    expect(addProblem("  ", "t")).toBe("Type the address of the server.");
    expect(addProblem("https://h", " ")).toBe("Type the access token.");
    expect(addProblem("https://h", "t")).toBeNull();
  });
});

describe("pull request list text", () => {
  it("shows the number, the title as text and the state", () => {
    expect(describePullRequest({ number: 5, title: "Fix it", open: true })).toBe(
      "#5 Fix it (open)",
    );
    expect(describePullRequest({ number: 4, title: "<b>x</b>", open: false })).toBe(
      "#4 <b>x</b> (closed)",
    );
  });

  it("asks for the server and then the project", () => {
    expect(listProblem("", "a/b")).toBe("Choose a server. Add one in Servers first.");
    expect(listProblem("https://h", "  ")).toBe(
      "Type the path of the project, for example team/app.",
    );
    expect(listProblem("https://h", "team/app")).toBeNull();
  });

  it("counts the pull requests and says when only the first page is shown", () => {
    expect(listSummary(0)).toBe("No pull request found.");
    expect(listSummary(1)).toBe("1 pull request.");
    expect(listSummary(7)).toBe("7 pull requests.");
    expect(listSummary(PULL_REQUEST_PAGE)).toBe(
      "The first 100 pull requests are shown. More may exist.",
    );
    // A later page says which ones, and a page past the end says so.
    expect(listSummary(3, 100)).toBe("Pull requests 101 to 103.");
    expect(listSummary(PULL_REQUEST_PAGE, 100)).toBe("Pull requests 101 to 200. More may exist.");
    expect(listSummary(0, 100)).toBe("No more pull requests.");
    expect(hasNextPage(99)).toBe(false);
    expect(hasNextPage(100)).toBe(true);
  });
});

describe("address text", () => {
  it("asks for an address when the field is empty, and takes any other text to Rust", () => {
    expect(addressProblem("")).toContain("Paste the address of a pull request");
    expect(addressProblem("   ")).toContain("https://server/team/app/~pulls/5");
    expect(addressProblem("https://h.example/team/app/~pulls/5")).toBeNull();
    expect(addressProblem("nonsense")).toBeNull();
  });
});

describe("new commits text", () => {
  const a = { base: "a".repeat(40), head: "b".repeat(40) };
  it("says nothing changed when both commits are the same", () => {
    expect(describeNewCommits(5, a, { ...a })).toBe(
      "No new commits: pull request #5 is still at bbbbbbbbbbbb.",
    );
  });
  it("names the new head and the old one, and what to do", () => {
    const text = describeNewCommits(5, a, { base: a.base, head: "c".repeat(40) });
    expect(text).toContain("has changed");
    expect(text).toContain("now at cccccccccccc (it was at bbbbbbbbbbbb)");
    expect(text).toContain("Press Open new commits to review them. Your findings come with them.");
    expect(text).not.toContain("target branch");
  });
  it("names a moved merge base when the head is the same", () => {
    const text = describeNewCommits(5, a, { base: "d".repeat(40), head: a.head });
    expect(text).toContain(
      "The target branch changed: the merge base is now dddddddddddd (it was aaaaaaaaaaaa)",
    );
  });
});

describe("open new commits", () => {
  const a = { base: "a".repeat(40), head: "b".repeat(40) };
  it("offers the new commits only when a commit moved", () => {
    expect(hasNewCommits(a, { ...a })).toBe(false);
    expect(hasNewCommits(a, { ...a, head: "c".repeat(40) })).toBe(true);
    expect(hasNewCommits(a, { ...a, base: "d".repeat(40) })).toBe(true);
  });
  it("says what is shown and how many findings moved or are outdated", () => {
    const now = { base: a.base, head: "c".repeat(40) };
    expect(describeCarried(5, { ...now, moved: 2, outdated: 1, skipped: 0 })).toBe(
      "Showing pull request #5 at cccccccccccc. 2 findings moved to the new commits. 1 finding is outdated: its lines changed or its file is gone, so it stays on the earlier commits.",
    );
    expect(describeCarried(5, { ...now, moved: 1, outdated: 2, skipped: 0 })).toBe(
      "Showing pull request #5 at cccccccccccc. 1 finding moved to the new commits. 2 findings are outdated: their lines changed or their files are gone, so they stay on the earlier commits.",
    );
    expect(describeCarried(5, { ...now, moved: 0, outdated: 0, skipped: 0 })).toBe(
      "Showing pull request #5 at cccccccccccc. There were no findings to move.",
    );
    expect(describeCarried(5, { ...now, moved: 0, outdated: 0, skipped: 3 })).toBe(
      "Showing pull request #5 at cccccccccccc. 3 findings were already in this review.",
    );
    // The result of Carry findings: some moved, some were already there.
    expect(describeCarried(5, { ...now, moved: 1, outdated: 0, skipped: 4 })).toBe(
      "Showing pull request #5 at cccccccccccc. 1 finding moved to the new commits. 4 findings were already in this review.",
    );
  });
});

describe("carry offer text", () => {
  it("describeCarryOffer names the earlier head and the count", () => {
    expect(describeCarryOffer({ from_head: "b".repeat(40), findings: 3 })).toBe(
      "The review of bbbbbbbbbbbb has 3 findings that this review does not have. Press Carry findings to add them.",
    );
    expect(describeCarryOffer({ from_head: "b".repeat(40), findings: 1 })).toBe(
      "The review of bbbbbbbbbbbb has 1 finding that this review does not have. Press Carry findings to add it.",
    );
  });
});

describe("opened pull request text", () => {
  it("names the pull request and the two commits, shortened", () => {
    const text = describeOpened(5, { base: "a".repeat(40), head: "b".repeat(40) });
    expect(text).toBe(
      "Showing pull request #5: the changes from the merge base aaaaaaaaaaaa to bbbbbbbbbbbb.",
    );
  });
});

describe("GitHub in the pull requests dialog", () => {
  const account = { user_id: 1, login: "octocat", signed_in: true, selected: true };

  it("names GitHub as a kind of server", () => {
    expect(providerName("github")).toBe("GitHub");
  });

  it("knows the GitHub server by its URL only", () => {
    expect(GITHUB_SERVER).toBe("https://github.com");
    expect(isGithub("https://github.com")).toBe(true);
    expect(isGithub("https://h.example")).toBe(false);
    expect(isGithub("https://github.com.evil.example")).toBe(false);
  });

  it("labels the GitHub entry by the selected account", () => {
    expect(githubServerLabel([account])).toBe("GitHub (signed in as octocat)");
    expect(githubServerLabel([{ ...account, signed_in: false }])).toBe(
      "GitHub (octocat is signed out)",
    );
    expect(githubServerLabel([{ ...account, selected: false }])).toBe(
      "GitHub (no account is selected)",
    );
    expect(githubServerLabel([])).toBe("GitHub (no account is selected)");
    // The login is text: the option shows it, and never as markup.
    expect(githubServerLabel([{ ...account, login: "<b>x</b>" }])).toContain("<b>x</b>");
  });

  it("asks for owner/repository for GitHub and a project path for OneDev", () => {
    expect(listProblem(GITHUB_SERVER, " ")).toBe(
      "Type the GitHub repository as owner/repository, for example octo-org/app.",
    );
    expect(listProblem(GITHUB_SERVER, "octo-org/app")).toBeNull();
    expect(projectPlaceholder(GITHUB_SERVER)).toBe("owner/repository");
    expect(projectPlaceholder("https://h.example")).toBe("team/app");
  });

  it("names both address shapes when the address is empty", () => {
    expect(addressProblem("")).toBe(
      "Paste the address of a pull request. Examples: https://github.com/owner/repository/pull/5 and https://server/team/app/~pulls/5.",
    );
    expect(addressProblem("https://github.com/o/r/pull/5")).toBeNull();
  });
});
