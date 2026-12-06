import { describe, expect, it } from "vitest";
import {
  actionLabel,
  byPath,
  describeDiscussion,
  describeWriteResult,
  cappedText,
  describeWriteTarget,
  disabledReason,
  labels,
  linesToMark,
  MAX_REPLY_CHARS,
  ONEDEV_READ_ONLY,
  placementText,
  replyProblem,
  visibleBody,
  writesOffered,
  type Discussion,
} from "./discussions";

function discussion(over: Partial<Discussion> = {}): Discussion {
  return {
    id: "PRRC_a",
    path: "src/a.rs",
    placement: "lines",
    side: "head",
    start_line: 12,
    end_line: 12,
    reason: null,
    moved: false,
    resolved: false,
    outdated: false,
    state_known: true,
    can_reply: true,
    can_resolve: true,
    can_reopen: false,
    comments: [
      { author: "alice", body: "Why?" },
      { author: "bob", body: "Because." },
    ],
    ...over,
  };
}

describe("placementText", () => {
  it("names the lines and the side", () => {
    expect(placementText(discussion())).toBe("Line 12, head side");
    expect(placementText(discussion({ start_line: 10, side: "base" }))).toBe(
      "Lines 10 to 12, base side",
    );
  });

  it("names a file thread and a listed one with its reason", () => {
    expect(placementText(discussion({ placement: "file", start_line: null, end_line: null }))).toBe(
      "Whole file",
    );
    expect(
      placementText(
        discussion({
          placement: "listed",
          side: null,
          reason: "the lines changed after commit abc",
        }),
      ),
    ).toBe("Not at lines here: the lines changed after commit abc");
    expect(placementText(discussion({ placement: "listed", side: null, reason: null }))).toBe(
      "Not at lines here",
    );
  });
});

describe("labels", () => {
  it("says the states as words, not only color", () => {
    expect(labels(discussion())).toEqual([]);
    expect(
      labels(discussion({ resolved: true, outdated: true, moved: true, state_known: false })),
    ).toEqual(["Resolved", "Outdated on GitHub", "On another commit", "State unknown, refresh"]);
  });
});

describe("describeDiscussion", () => {
  it("gives the place, the first author, the count and the labels", () => {
    expect(describeDiscussion(discussion())).toBe(
      "src/a.rs, Line 12, head side: alice, 2 comments",
    );
    expect(
      describeDiscussion(discussion({ resolved: true, comments: [{ author: "a", body: "" }] })),
    ).toBe("src/a.rs, Line 12, head side: a, 1 comment. Resolved");
    expect(describeDiscussion(discussion({ comments: [] }))).toBe(
      "src/a.rs, Line 12, head side: no comment",
    );
  });
});

describe("describeWriteTarget", () => {
  it("names the action, the account, the pull request and the lines", () => {
    expect(describeWriteTarget("reply", "alice", "github.com/o/r #5", discussion())).toBe(
      "Reply as alice on github.com/o/r #5, src/a.rs line 12",
    );
    expect(
      describeWriteTarget("resolve", "alice", "github.com/o/r #5", discussion({ start_line: 10 })),
    ).toBe("Resolve as alice on github.com/o/r #5, src/a.rs lines 10 to 12");
    expect(
      describeWriteTarget(
        "reopen",
        "alice",
        "github.com/o/r #5",
        discussion({ placement: "file", start_line: null, end_line: null }),
      ),
    ).toBe("Reopen as alice on github.com/o/r #5, src/a.rs");
  });
});

describe("visibleBody", () => {
  it("hides a last line that is exactly a Diffy marker", () => {
    expect(visibleBody("A note.\n\n<!-- diffy:f=3 a=r0123 -->")).toBe("A note.");
    expect(visibleBody("A note.\r\n<!-- diffy:f=3 a=r0123 -->\n")).toBe("A note.");
  });

  it("hides the exact marker that the Rust writer makes", () => {
    // The Rust test the_page_hides_the_marker_that_the_writer_makes checks
    // that this string is what onedev::marker writes.
    expect(visibleBody("Fix it.\n\n<!-- diffy:f=F1 a=a1 -->")).toBe("Fix it.");
  });

  it("keeps a marker that is not the whole last line, and other text", () => {
    expect(visibleBody("> <!-- diffy:f=3 a=r1 -->")).toBe("> <!-- diffy:f=3 a=r1 -->");
    expect(visibleBody("<!-- diffy:f=3 a=r1 --> more")).toBe("<!-- diffy:f=3 a=r1 --> more");
    expect(visibleBody("<b>bold</b>")).toBe("<b>bold</b>");
  });
});

describe("replyProblem", () => {
  it("refuses an empty, a too long or a marked reply", () => {
    expect(replyProblem("  \n")).toBe("Type a reply first.");
    expect(replyProblem("x".repeat(MAX_REPLY_CHARS))).toBeUndefined();
    expect(replyProblem("é".repeat(MAX_REPLY_CHARS + 1))).toContain("at most 65536");
    expect(replyProblem("ok <!-- diffy:f=1 a=r1 -->")).toContain("marker");
    expect(replyProblem("Thanks.")).toBeUndefined();
  });

  it("counts characters, not UTF-16 units", () => {
    expect(replyProblem("😀".repeat(MAX_REPLY_CHARS))).toBeUndefined();
  });
});

describe("actionLabel", () => {
  it("asks for a second press when armed", () => {
    expect(actionLabel("reply", false)).toBe("Reply");
    expect(actionLabel("reply", true)).toBe("Press again to reply");
    expect(actionLabel("resolve", true)).toBe("Press again to resolve");
    expect(actionLabel("reopen", false)).toBe("Reopen");
  });
});

describe("disabledReason", () => {
  it("says why an action is off", () => {
    expect(disabledReason("reply", "alice", discussion())).toBeUndefined();
    expect(disabledReason("reply", "alice", discussion({ can_reply: false }))).toBe(
      "GitHub does not let alice reply to this discussion.",
    );
    expect(disabledReason("resolve", "alice", discussion({ can_resolve: false }))).toBe(
      "GitHub does not let alice resolve this discussion.",
    );
    expect(disabledReason("reopen", "alice", discussion())).toBe(
      "GitHub does not let alice reopen this discussion.",
    );
    expect(disabledReason("reply", "alice", discussion({ state_known: false }))).toBe(
      "The state of this discussion is not known. Refresh the discussions.",
    );
  });
});

describe("byPath", () => {
  it("groups by path in path order and keeps the order inside a path", () => {
    const list = [
      discussion({ id: "1", path: "b.rs" }),
      discussion({ id: "2", path: "a.rs" }),
      discussion({ id: "3", path: "b.rs" }),
    ];
    expect(byPath(list).map(([p, ds]) => [p, ds.map((d) => d.id)])).toEqual([
      ["a.rs", ["2"]],
      ["b.rs", ["1", "3"]],
    ]);
  });
});

describe("linesToMark", () => {
  it("gives the placed lines of one file only", () => {
    const list = [
      discussion({ id: "1" }),
      discussion({ id: "2", side: "base", start_line: 3, end_line: 4 }),
      discussion({ id: "3", path: "other.rs" }),
      discussion({ id: "4", placement: "listed", side: null }),
      discussion({ id: "5", placement: "file", side: null, start_line: null, end_line: null }),
    ];
    expect(linesToMark(list, "src/a.rs")).toEqual([
      { side: "head", start: 12, end: 12 },
      { side: "base", start: 3, end: 4 },
    ]);
    expect(linesToMark(list, undefined)).toEqual([]);
  });
});

describe("describeWriteResult", () => {
  it("gives the message of Rust", () => {
    expect(describeWriteResult({ outcome: "done", message: "Replied as a on x." })).toBe(
      "Replied as a on x.",
    );
  });
});

describe("cappedText", () => {
  it("names what was cut, only when more exist", () => {
    expect(
      cappedText({
        provider: "github",
        unreadable: 0,
        comments_capped: false,
        threads_capped: false,
      }),
    ).toBe("");
    expect(
      cappedText({
        provider: "github",
        unreadable: 0,
        comments_capped: true,
        threads_capped: false,
      }),
    ).toBe(" GitHub has more review comments: only the first 3,000 are shown.");
    expect(
      cappedText({
        provider: "github",
        unreadable: 0,
        comments_capped: false,
        threads_capped: true,
      }),
    ).toBe(
      " GitHub has more review threads: the state of the threads after the first 3,000 is not known.",
    );
    expect(
      cappedText({
        provider: "github",
        unreadable: 0,
        comments_capped: true,
        threads_capped: true,
      }),
    ).toBe(
      " GitHub has more review comments: only the first 3,000 are shown. GitHub has more review threads: the state of the threads after the first 3,000 is not known.",
    );
  });
});

describe("OneDev discussions", () => {
  const onedev = { provider: "onedev" as const, threads_capped: false };

  it("say what was cut and what could not be read", () => {
    expect(cappedText({ ...onedev, comments_capped: false, unreadable: 0 })).toBe("");
    expect(cappedText({ ...onedev, comments_capped: true, unreadable: 0 })).toBe(
      " OneDev has more code comments: only the first 300 are shown.",
    );
    expect(cappedText({ ...onedev, comments_capped: false, unreadable: 1 })).toBe(
      " 1 code comment is not shown: Diffy cannot read where it is.",
    );
    expect(cappedText({ ...onedev, comments_capped: false, unreadable: 2 })).toBe(
      " 2 code comments are not shown: Diffy cannot read where they are.",
    );
  });

  it("offer no write, and say why", () => {
    expect(writesOffered({ provider: "github" })).toBe(true);
    expect(writesOffered({ provider: "onedev" })).toBe(false);
    expect(ONEDEV_READ_ONLY).toBe(
      "Diffy cannot reply to or resolve a OneDev discussion yet: do it in OneDev.",
    );
  });
});
