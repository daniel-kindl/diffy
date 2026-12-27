/**
 * Is this error of the page no failure? The browser says that the size of an element
 * changed again while it told the page about sizes. It tells the page the rest in the
 * next frame, so nothing is lost. The editors cause it when they get their first size.
 */
export function isHarmless(message: string): boolean {
  return message.startsWith("ResizeObserver loop");
}
