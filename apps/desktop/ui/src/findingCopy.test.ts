import { afterEach, describe, expect, it, vi } from "vitest";
import { copyFindingMarkdown, writeClipboard } from "./findingCopy";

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

/** A clipboard that takes a text that comes later, as `writeClipboard` does. */
function clipboardWith(text: string): {
  text: () => string;
  write: (later: Promise<string>) => Promise<void>;
} {
  return {
    text: () => text,
    write: async (later) => {
      text = await later;
    },
  };
}

describe("copyFindingMarkdown", () => {
  it("copies only the Markdown returned by the requested export", async () => {
    const clipboard = clipboardWith("from before");
    const markdown = "- **Major** `src/lib.rs:4`";
    const status = await copyFindingMarkdown(
      async () => markdown,
      clipboard.write,
      "No selected findings.",
      () => true,
    );
    expect(clipboard.text()).toBe(markdown);
    expect(status).toEqual({ kind: "copied", message: "Copied to the clipboard." });
  });

  it("preserves clipboard contents if there is nothing to export", async () => {
    const clipboard = clipboardWith("from before");
    expect(
      await copyFindingMarkdown(
        async () => "",
        clipboard.write,
        "No selected findings.",
        () => true,
      ),
    ).toEqual({ kind: "empty", message: "No selected findings." });
    expect(clipboard.text()).toBe("from before");
  });

  it("does not write the clipboard or return status after the review changes during the IPC read", async () => {
    const read = deferred<string>();
    const clipboard = clipboardWith("from before");
    let current = true;
    const result = copyFindingMarkdown(
      () => read.promise,
      clipboard.write,
      "Nothing to copy.",
      () => current,
    );

    current = false;
    read.resolve("Notes from the old review.");

    expect(await result).toBeUndefined();
    expect(clipboard.text()).toBe("from before");
  });

  it("starts the write in the click, before the Markdown is read", async () => {
    const read = deferred<string>();
    const write = vi.fn(async (later: Promise<string>) => {
      await later;
    });
    const result = copyFindingMarkdown(
      () => read.promise,
      write,
      "Nothing to copy.",
      () => true,
    );
    expect(write).toHaveBeenCalledOnce();
    read.resolve("- **Minor** Check this.");
    expect(await result).toEqual({ kind: "copied", message: "Copied to the clipboard." });
  });

  it("reports a failed read and leaves the clipboard", async () => {
    const clipboard = clipboardWith("from before");
    const failed = copyFindingMarkdown(
      () => Promise.reject(new Error("no database")),
      clipboard.write,
      "Nothing to copy.",
      () => true,
    );
    await expect(failed).rejects.toThrow("no database");
    expect(clipboard.text()).toBe("from before");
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
    const write = vi.fn(async () => {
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

describe("writeClipboard", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("writes the text after the answer when the engine takes no promise", async () => {
    const writeText = vi.fn(async () => undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    await writeClipboard(Promise.resolve("notes"));
    expect(writeText).toHaveBeenCalledExactlyOnceWith("notes");
  });

  it("is not cancelled by a write that another handler of the click starts", async () => {
    // WebKit keeps only the newest write. Monaco starts one on each click.
    let cancel: (() => void) | undefined;
    const written: string[] = [];
    const write = async ([item]: { text: Promise<Blob> }[]) => {
      cancel?.();
      const cancelled = new Promise<never>((_, reject) => {
        cancel = () => reject(new Error("NotAllowedError"));
      });
      const blob = await Promise.race([item?.text, cancelled]);
      written.push((await blob?.text()) ?? "");
    };
    class Item {
      text: Promise<Blob>;
      constructor(types: Record<string, Promise<Blob>>) {
        this.text = types["text/plain"] ?? Promise.reject(new Error("no text"));
      }
    }
    vi.stubGlobal("ClipboardItem", Item);
    vi.stubGlobal("navigator", {
      clipboard: { write, writeText: async () => Promise.reject(new Error("NotAllowedError")) },
    });
    const copied = writeClipboard(Promise.resolve("notes"));
    write([new Item({ "text/plain": new Promise(() => undefined) })]).catch(() => undefined);
    await copied;
    expect(written).toEqual(["notes"]);
  });
});
