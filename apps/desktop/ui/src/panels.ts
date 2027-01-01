// Options, the panel beside the comparison. Its close button and Escape close it, and the
// focus goes back to the menu that opened it.

/** Close the panel. The focus goes back when it was in the panel. */
export function closePanel(doc: Document = document): void {
  const panel = doc.getElementById("options-panel");
  if (!panel || panel.hidden) return;
  const inside = panel.contains(doc.activeElement);
  panel.hidden = true;
  if (inside) doc.getElementById("more-open")?.focus();
}

/** Whether the focus goes from a part of the page to another control of the window. */
export function focusLeaves(part: HTMLElement, e: FocusEvent): boolean {
  const next = e.relatedTarget as Element | null;
  return next !== null && !part.contains(next) && !next.closest("dialog");
}

interface PanelHooks {
  /** Whether the panel lies over the comparison. */
  narrow(): boolean;
  opened(): void;
}

export function setUpPanel(hooks: PanelHooks, doc: Document = document): void {
  const panel = doc.getElementById("options-panel");
  if (!panel) return;
  doc.getElementById("options-open")?.addEventListener("click", () => {
    panel.hidden = false;
    hooks.opened();
    // The first control after the close button: that is what the person came for.
    const controls = panel.querySelectorAll<HTMLElement>(
      "button:not([data-close]):not(:disabled), select:not(:disabled), input",
    );
    const first = Array.from(controls).find((c) => c.offsetParent !== null);
    (first ?? panel.querySelector<HTMLElement>("[data-close]"))?.focus();
  });
  panel.querySelector("[data-close]")?.addEventListener("click", () => closePanel(doc));
  // A panel over the comparison must not cover a control that gets the focus
  // (WCAG 2.4.11).
  panel.addEventListener("focusout", (e) => {
    if (!panel.hidden && hooks.narrow() && focusLeaves(panel, e)) panel.hidden = true;
  });
  panel.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    e.stopPropagation();
    closePanel(doc);
  });
}
