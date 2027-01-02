import { describe, expect, it } from "vitest";
import { changeText, folderText, noteText, sourceText, titleText } from "./headings";

describe("titleText", () => {
  it.each([
    [["HEAD:src/main.rs", "src/main.rs"], "main.rs"],
    [["HEAD:src/old.rs", "src/new.rs"], "new.rs"],
    [["README.md", "HEAD:README.md"], "README.md"],
    [["HEAD:docs:notes.md", "docs:notes.md"], "docs:notes.md"],
    [["docs:notes.md", "HEAD:docs:notes.md"], "docs:notes.md"],
    [["main:docs:notes.md", "HEAD:docs:notes.md"], "docs:notes.md"],
    [["abcdef0:README.md", "abcdef1:README.md"], "README.md"],
    [["/tmp/git-blob-1/main.rs", "/dev/null"], "main.rs"],
    [["C:\\a\\x.txt", "C:\\b\\x.txt"], "x.txt"],
    [["/a/old.txt", "/a/new.txt"], "old.txt → new.txt"],
    [["/a/x.txt", "No file: /b/x.txt"], "x.txt"],
    [["No file: C:\\a\\x.txt", "C:\\b\\x.txt"], "x.txt"],
    [["Symbolic link: /a/x.txt", "/b/x.txt"], "x.txt"],
    [["Pasted text (before)", "Pasted text (after)"], "Pasted text"],
  ])("names %j", (labels, title) => {
    expect(titleText(labels)).toBe(title);
  });
  it("shows a character that reorders a name", () => {
    expect(titleText(["/a/a\u202Etxt.exe", "/b/a\u202Etxt.exe"])).toBe("a[U+202E]txt.exe");
  });
});

describe("sourceText", () => {
  it.each([
    ["HEAD:src/a.ts", "src/a.ts", "Last commit"],
    ["src/a.ts", "HEAD:src/a.ts", "Working copy"],
    ["docs:notes.md", "HEAD:docs:notes.md", "Working copy"],
    ["HEAD:docs:notes.md", "docs:notes.md", "Last commit"],
    ["added.ts", "/dev/null", "added.ts"],
    ["main~1:src/a.ts", "main:src/a.ts", "main~1"],
    ["0123456789abcdef0123456789abcdef01234567:a.ts", "a.ts", "0123456"],
    ["HEAD:src/old.ts", "src/new.ts", "HEAD:src/old.ts"],
    ["src/new.ts", "HEAD:src/old.ts", "src/new.ts"],
    ["HEAD:gone.ts", "/dev/null", "Last commit"],
    ["/dev/null", "added.ts", "No file"],
    ["C:\\a\\x.txt", "C:\\b\\x.txt", "C:\\a\\x.txt"],
    ["No file: /b/x.txt", "/a/x.txt", "No file: /b/x.txt"],
    ["/a/x.txt", "No file: /b/x.txt", "/a/x.txt"],
  ])("says where %s beside %s comes from", (label, other, text) => {
    expect(sourceText(label, other)).toBe(text);
  });
  it("is empty for pasted text and for no side", () => {
    expect(sourceText("Pasted text (before)")).toBe("");
    expect(sourceText(undefined)).toBe("");
  });
});

describe("the note beside the name of the file", () => {
  const sides = (base: string, head: string, error: number | null = null) => [
    { label: base, first_error: null },
    { label: head, first_error: error },
  ];
  it.each([
    [["HEAD:src/a.ts", "src/a.ts"], ""],
    [["HEAD:src/a.ts", "src/b.ts"], "Before: src/a.ts"],
    [["src/b.ts", "HEAD:src/a.ts"], "Before: src/b.ts"],
    [["/dev/null", "src/b.ts"], ""],
    [["HEAD:src/a.ts", "/dev/null"], ""],
  ] as const)("of %j in a repository is %s", ([base, head], note) => {
    expect(noteText(sides(base, head), true, true)).toBe(note);
  });
  it("has no path for two files, because the bar has both", () => {
    expect(noteText(sides("/x/a.ts", "/x/b.ts"), false, true)).toBe("");
  });
  it("names the side with invalid bytes, but not in a binary file", () => {
    const wrong = sides("HEAD:a.ts", "a.ts", 7);
    expect(noteText(wrong, true, true)).toBe("After: invalid bytes from offset 7");
    expect(noteText(wrong, true, false)).toBe("");
    expect(noteText([], true, true)).toBe("");
  });
});

describe("changeText", () => {
  it("counts the changes, then says which one the caret is at", () => {
    expect(changeText(null, 0)).toBe("No changes");
    expect(changeText(null, 1)).toBe("1 change");
    expect(changeText(null, 3)).toBe("3 changes");
    expect(changeText(1, 3)).toBe("2 of 3");
    expect(changeText(0, 1, true)).toBe("Only line endings");
    expect(changeText(null, 0, true)).toBe("Only line endings");
  });
});

describe("the folder of the open file", () => {
  it.each([
    [["HEAD:src/ui/a.rs", "src/ui/a.rs"], "src/ui"],
    [["HEAD:a.rs", "a.rs"], ""],
    [["0123456:old/a.rs", "89abcde:new/a.rs"], "new"],
    [["/dev/null", "/tmp/x/new.txt"], "/tmp/x"],
    [["/tmp/x/a.txt", "/tmp/x/b.txt"], "/tmp/x"],
    [["C:\\x\\a.txt", "C:\\x\\b.txt"], "C:\\x"],
    // Two folders: the bar cannot name one of them.
    [["/tmp/x/a.txt", "/tmp/y/a.txt"], ""],
    [["Pasted text (before)", "Pasted text (after)"], ""],
    [["/a/sub/x.txt", "No file: /b/sub/x.txt"], ""],
    [["No file: /a/x.txt", "/b/x.txt"], ""],
    [["Symbolic link: /a/x.txt", "/b/x.txt"], ""],
    [[], ""],
  ])("of %j is %s", (labels, folder) => {
    expect(folderText(labels)).toBe(folder);
  });
});
