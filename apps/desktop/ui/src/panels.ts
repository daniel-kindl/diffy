// The panels beside the comparison: Options, Sessions and Review. One is open at a
// time. Its close button and Escape close it, and the focus goes back to the menu.

/** The button of the menu that opens a panel, and the panel. */
const PANELS = [
  ["options-open", "options-panel"],
  ["sessions-open", "sessions-panel"],
  ["review-open", "review-panel"],
] as const;

/** Close the open panel. The focus goes to the menu when it was in the panel. */
export function closePanels(doc: Document = document): void {
  for (const [, id] of PANELS) {
    const panel = doc.getElementById(id);
    if (!panel || panel.hidden) continue;
    const inside = panel.contains(doc.activeElement);
    panel.hidden = true;
    if (inside) doc.getElementById("more-open")?.focus();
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
