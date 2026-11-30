export type FindingCopyResult =
  | { kind: "empty"; message: string }
  | { kind: "copied"; message: string }
  | { kind: "manual"; markdown: string };

/** Copy current Markdown, or return an explicit result for the current review. */
export async function copyFindingMarkdown(
  read: () => Promise<string>,
  write: (text: string) => Promise<void>,
  empty: string,
  isCurrent: () => boolean,
): Promise<FindingCopyResult | undefined> {
  const text = await read();
  if (!isCurrent()) return undefined;
  if (text === "") return { kind: "empty", message: empty };
  try {
    await write(text);
    return isCurrent() ? { kind: "copied", message: "Copied to the clipboard." } : undefined;
  } catch {
    return isCurrent() ? { kind: "manual", markdown: text } : undefined;
  }
}
