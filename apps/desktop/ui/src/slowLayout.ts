/** The new width waits until the size has been the same for this time. */
export const WIDTH_DELAY_MS = 150;

export interface Size {
  width: number;
  height: number;
}

/** Give an editor the size of its pane. Each new width of wrapped text measures every line
 * again, and a long file blocks the page for that time at each step of a drag. So the height
 * follows at once, and the width when the drag rests. It gives a function that stops. */
export function layoutWhenAtRest(
  pane: HTMLElement,
  layout: (size: Size) => void,
  Observer: typeof ResizeObserver = ResizeObserver,
): () => void {
  let width = pane.clientWidth;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const apply = () => {
    layout({ width, height: pane.clientHeight });
    // An editor that is wider than its pane must not cover the other side.
    pane.dataset["waits"] = String(pane.clientWidth !== width);
  };
  const observer = new Observer(() => {
    clearTimeout(timer);
    // Nobody sees a pane without a width, and its text must not wrap to it.
    if (pane.clientWidth === 0) return;
    // A pane that was hidden shows now: it has no older width to keep.
    if (width === 0) width = pane.clientWidth;
    apply();
    if (pane.clientWidth === width) return;
    timer = setTimeout(() => {
      width = pane.clientWidth;
      apply();
    }, WIDTH_DELAY_MS);
  });
  observer.observe(pane);
  return () => {
    clearTimeout(timer);
    delete pane.dataset["waits"];
    observer.disconnect();
  };
}
