import { describe, expect, it, vi } from "vitest";
import { copyFindingMarkdown } from "./findingCopy";

describe("copyFindingMarkdown", () => {
  it("copies only the Markdown returned by the requested export", async () => {
    const write = vi.fn(async (_text: string) => {});
    const markdown = "- **Major** `src/lib.rs:4`";
    const status = await copyFindingMarkdown(async () => markdown, write, "No selected findings.");
    expect(write).toHaveBeenCalledExactlyOnceWith(markdown);
    expect(status).toBe("Copied to the clipboard.");
  });

  it("preserves clipboard contents if there is nothing to export", async () => {
    const write = vi.fn(async (_text: string) => {});
    expect(await copyFindingMarkdown(async () => "", write, "No selected findings.")).toBe(
      "No selected findings.",
    );
    expect(write).not.toHaveBeenCalled();
  });

  it("returns the Markdown for manual copy when clipboard access fails", async () => {
    const markdown = "- **Minor** Check this.";
    const write = vi.fn(async (_text: string) => {
      throw new Error("clipboard denied");
    });
    expect(await copyFindingMarkdown(async () => markdown, write, "No selected findings.")).toBe(
      markdown,
    );
  });
});
