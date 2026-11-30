import { describe, expect, it, vi } from "vitest";
import { copyFindingMarkdown } from "./findingCopy";

function deferred<T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: Error) => void;
} {
  let resolve!: (value: T) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

describe("copyFindingMarkdown", () => {
  it("copies only the Markdown returned by the requested export", async () => {
    const write = vi.fn(async (_text: string) => {});
    const markdown = "- **Major** `src/lib.rs:4`";
    const status = await copyFindingMarkdown(
      async () => markdown,
      write,
      "No selected findings.",
      () => true,
    );
    expect(write).toHaveBeenCalledExactlyOnceWith(markdown);
    expect(status).toEqual({ kind: "copied", message: "Copied to the clipboard." });
  });

  it("preserves clipboard contents if there is nothing to export", async () => {
    const write = vi.fn(async (_text: string) => {});
    expect(
      await copyFindingMarkdown(
        async () => "",
        write,
        "No selected findings.",
        () => true,
      ),
    ).toEqual({ kind: "empty", message: "No selected findings." });
    expect(write).not.toHaveBeenCalled();
  });

  it("does not write the clipboard or return status after the review changes during the IPC read", async () => {
    const read = deferred<string>();
    const write = vi.fn(async (_text: string) => {});
    let current = true;
    const result = copyFindingMarkdown(
      () => read.promise,
      write,
      "Nothing to copy.",
      () => current,
    );

    current = false;
    read.resolve("Notes from the old review.");

    expect(await result).toBeUndefined();
    expect(write).not.toHaveBeenCalled();
  });

  it("does not return old Markdown if the review changes before clipboard denial", async () => {
    const clipboard = deferred<void>();
    let current = true;
    const write = vi.fn(() => clipboard.promise);
    const result = copyFindingMarkdown(
      async () => "Notes from the old review.",
      write,
      "Nothing to copy.",
      () => current,
    );
    await Promise.resolve();
    expect(write).toHaveBeenCalled();

    current = false;
    clipboard.reject(new Error("clipboard denied"));

    expect(await result).toBeUndefined();
  });

  it("returns the Markdown for manual copy when clipboard access fails", async () => {
    const markdown = "- **Minor** Check this.";
    const write = vi.fn(async (_text: string) => {
      throw new Error("clipboard denied");
    });
    expect(
      await copyFindingMarkdown(
        async () => markdown,
        write,
        "No selected findings.",
        () => true,
      ),
    ).toEqual({ kind: "manual", markdown });
  });
});
