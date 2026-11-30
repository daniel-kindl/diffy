/** Return a status message, or the Markdown when it needs manual copy. */
export async function copyFindingMarkdown(
  read: () => Promise<string>,
  write: (text: string) => Promise<void>,
  empty: string,
  isCurrent: () => boolean,
): Promise<string | undefined> {
  const text = await read();
  if (!isCurrent()) return undefined;
  if (text === "") return empty;
  try {
    await write(text);
    return isCurrent() ? "Copied to the clipboard." : undefined;
  } catch {
    return isCurrent() ? text : undefined;
  }
}
