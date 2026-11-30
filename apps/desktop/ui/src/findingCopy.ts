/** Return a status message, or the Markdown when it needs manual copy. */
export async function copyFindingMarkdown(
  read: () => Promise<string>,
  write: (text: string) => Promise<void>,
  empty: string,
): Promise<string> {
  const text = await read();
  if (text === "") return empty;
  try {
    await write(text);
    return "Copied to the clipboard.";
  } catch {
    return text;
  }
}
