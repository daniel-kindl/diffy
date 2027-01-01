/** Whether the focus goes from a part of the page to another control of the window. */
export function focusLeaves(part: HTMLElement, e: FocusEvent): boolean {
  const next = e.relatedTarget as Element | null;
  return next !== null && !part.contains(next) && !next.closest("dialog");
}
