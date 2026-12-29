type FindingCopyResult =
  | { kind: "empty"; message: string }
  | { kind: "copied"; message: string }
  | { kind: "manual"; markdown: string };

/** Copy current Markdown, or return an explicit result for the current review.
 *
 * `write` starts before the Markdown is here: WebKit allows the clipboard only in the
 * event of the click, and an answer of Rust comes after it. A promise that rejects
 * leaves the clipboard as it is. */
export async function copyFindingMarkdown(
  read: () => Promise<string>,
  write: (text: Promise<string>) => Promise<void>,
  empty: string,
  isCurrent: () => boolean,
): Promise<FindingCopyResult | undefined> {
  const markdown = read();
  const wanted = markdown.then((text) => {
    if (text === "" || !isCurrent()) throw new Error("nothing to copy");
    return text;
  });
  // A write that fails before it reads the text leaves nobody to see this.
  wanted.catch(() => undefined);
  const written = write(wanted).then(
    () => true,
    () => false,
  );
  const text = await markdown;
  if (!isCurrent()) return undefined;
  if (text === "") return { kind: "empty", message: empty };
  const copied = await written;
  if (!isCurrent()) return undefined;
  return copied
    ? { kind: "copied", message: "Copied to the clipboard." }
    : { kind: "manual", markdown: text };
}

/** Write a text that comes later. Call it in the event of the click.
 *
 * In WebKit, Monaco starts a write of its own on each click (its
 * `installWebKitWriteTextWorkaround`), and a new write cancels the one before. So this
 * one starts after the handlers of the click. A timer keeps the permission of the click,
 * and an answer of Rust does not. */
export function writeClipboard(text: Promise<string>): Promise<void> {
  return new Promise((done, failed) => {
    setTimeout(() => {
      writeNow(text).then(done, failed);
    });
  });
}

async function writeNow(text: Promise<string>): Promise<void> {
  try {
    const blob = text.then((t) => new Blob([t], { type: "text/plain" }));
    blob.catch(() => undefined);
    await navigator.clipboard.write([new ClipboardItem({ "text/plain": blob })]);
  } catch {
    // An engine that takes no promise can still allow a write after the answer.
    await navigator.clipboard.writeText(await text);
  }
}
