import { describe, expect, it } from "vitest";
import { comparedPath, languageOf, PLAIN_TEXT } from "./language";

describe("languageOf", () => {
  it("maps known extensions, case-insensitively", () => {
    expect(languageOf("src/main.rs")).toBe("rust");
    expect(languageOf("a/b/App.TSX")).toBe("typescript");
    expect(languageOf("C:\\x\\y.json")).toBe("json");
  });

  it("maps known file names", () => {
    expect(languageOf("docker/Dockerfile")).toBe("dockerfile");
  });

  it.each(["notes.xyz", ".gitignore", "LICENSE", ""])("shows %j as plain text", (path) => {
    expect(languageOf(path)).toBe(PLAIN_TEXT);
  });
});

describe("comparedPath", () => {
  it("is the path of the new side", () => {
    expect(comparedPath(["old/a.js", "new/a.ts"])).toBe("new/a.ts");
  });

  it("is the path of the old side when git difftool shows a deleted file", () => {
    expect(comparedPath(["/tmp/git-blob-1/main.rs", "/dev/null"])).toBe("/tmp/git-blob-1/main.rs");
  });

  it("is the path of the new side for a new file", () => {
    expect(comparedPath(["/dev/null", "src/main.rs"])).toBe("src/main.rs");
  });

  it("is empty when nothing is compared", () => {
    expect(comparedPath([])).toBe("");
  });
});
