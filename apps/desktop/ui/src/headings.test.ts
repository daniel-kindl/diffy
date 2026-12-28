import { describe, expect, it } from "vitest";
import { changeText, sourceText, titleText } from "./headings";

describe("titleText", () => {
  it.each([
    [["HEAD:src/main.rs", "src/main.rs"], "main.rs"],
    [["HEAD:src/old.rs", "src/new.rs"], "new.rs"],
    [["/tmp/git-blob-1/main.rs", "/dev/null"], "main.rs"],
    [["C:\\a\\x.txt", "C:\\b\\x.txt"], "x.txt"],
    [["/a/old.txt", "/a/new.txt"], "old.txt → new.txt"],
    [["Pasted text (before)", "Pasted text (after)"], "Pasted text"],
  ])("names %j", (labels, title) => {
    expect(titleText(labels)).toBe(title);
  });
  it("shows a character that reorders a name", () => {
    expect(titleText(["/a/a\u202Etxt.exe", "/b/a\u202Etxt.exe"])).toBe("a[U+202E]txt.exe");
  });
});

describe("sourceText", () => {
  const side = { label: "/a/x.txt", encoding: "UTF-8", first_error: null };
  it("leaves out the usual encoding", () => {
    expect(sourceText(side)).toBe("/a/x.txt");
  });
  it("says another encoding and invalid bytes", () => {
    expect(sourceText({ ...side, encoding: "UTF-16LE" })).toBe("/a/x.txt (UTF-16LE)");
    expect(sourceText({ ...side, first_error: 7 })).toBe("/a/x.txt (invalid bytes from offset 7)");
  });
  it("is empty for pasted text and for no side", () => {
    expect(sourceText({ ...side, label: "Pasted text (before)" })).toBe("");
    expect(sourceText(undefined)).toBe("");
  });
});

describe("changeText", () => {
  it("counts the changes, then says which one the caret is at", () => {
    expect(changeText(null, 0)).toBe("No changes");
    expect(changeText(null, 1)).toBe("1 change");
    expect(changeText(null, 3)).toBe("3 changes");
    expect(changeText(1, 3)).toBe("2 of 3");
  });
});
