import { describe, expect, it } from "vitest";
import { languageOf, PLAIN_TEXT } from "./language";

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
