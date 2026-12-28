// The panels beside the comparison: Options and the findings of a review. One is open at a
// time. Its close button and Escape close it, and the focus goes back to the button that opened it.

/** The button that opens a panel, the panel, and the button that gets the focus after it. */
const PANELS = [
  ["options-open", "options-panel", "more-open"],
  ["findings-open", "review-panel", "findings-open"],
] as const;

/** Close the open panel. The focus goes back when it was in the panel. */
export function closePanels(doc: Document = document): void {
  for (const [, id, back] of PANELS) {
    const panel = doc.getElementById(id);
    if (!panel || panel.hidden) continue;
    const inside = panel.contains(doc.activeElement);
    panel.hidden = true;
    if (!inside) continue;
    doc.getElementById(back)?.focus();
    // The button can be away: the review closes together with its panel.
    if (back !== "more-open" && doc.activeElement !== doc.getElementById(back)) {
      doc.getElementById("more-open")?.focus();
    }
  }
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

export function setUpPanels(hooks: PanelHooks, doc: Document = document): void {
  for (const [button, id] of PANELS) {
    const panel = doc.getElementById(id);
    if (!panel) continue;
    doc.getElementById(button)?.addEventListener("click", () => {
      closePanels(doc);
      panel.hidden = false;
      hooks.opened();
      // The first control after the close button: that is what the person came for.
      const controls = panel.querySelectorAll<HTMLElement>(
        "button:not([data-close]):not(:disabled), select:not(:disabled), input",
      );
      const first = Array.from(controls).find((c) => c.offsetParent !== null);
      (first ?? panel.querySelector<HTMLElement>("[data-close]"))?.focus();
    });
    panel.querySelector("[data-close]")?.addEventListener("click", () => closePanels(doc));
    // A panel over the comparison must not cover a control that gets the focus
    // (WCAG 2.4.11).
    panel.addEventListener("focusout", (e) => {
      if (!panel.hidden && hooks.narrow() && focusLeaves(panel, e)) panel.hidden = true;
    });
    panel.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.stopPropagation();
      closePanels(doc);
    });
  }
}
