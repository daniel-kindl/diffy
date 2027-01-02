// The disclosures of the page (#482): the menu of the bar and the filter of the list.
//
// Each one is a native <details> with a <summary>, so it opens with a click,
// Enter or Space, and a screen reader knows whether it is expanded. They hold
// fields and buttons, not menu items, so they are disclosures, not ARIA menus.
// This adds what <details> does not do: one open at a time, Escape closes (and
// gives the focus back to the button when the focus was in the panel), and a
// click outside closes. When the focus moves to a control outside, the panel
// closes, so it never covers the focused control (WCAG 2.4.11). A dialog that a
// disclosure opens keeps it open, so the dialog can give the focus back. A button of
// the menu closes it first, with `closeForDialog`. The panel stays inside the window.

/**
 * Close an open disclosure because one of its buttons opens a dialog. The focus goes
 * to the button of the disclosure first: a dialog gives the focus back to the element
 * that had it, and a control in a closed panel cannot take it.
 */
export function closeForDialog(menu: HTMLDetailsElement | null): void {
  if (!menu?.open) return;
  menu.querySelector("summary")?.focus();
  menu.open = false;
}

/** A panel keeps this height in the shortest window, so a control still fits in it. */
const MIN_PANEL_HEIGHT = 96;
/** The space between the panel and the edge of the window. */
const PANEL_MARGIN = 8;

/** The height that a panel can have below `top`, when `bottom` cuts it off. */
export function panelHeight(top: number, bottom: number): number {
  return Math.max(MIN_PANEL_HEIGHT, Math.floor(bottom - top - PANEL_MARGIN));
}

/** How far a panel moves so that it is between `start` and `end`. Its start comes first. */
export function panelShift(left: number, right: number, start: number, end: number): number {
  return Math.max(start - left, Math.min(0, end - right));
}

/** Keep the panel of an open disclosure inside the window and the part that cuts it off. It
 * scrolls when it is longer. */
function fitPanel(menu: HTMLDetailsElement): void {
  const panel = menu.querySelector<HTMLElement>(".menu-panel");
  if (!menu.open || !panel) return;
  const stage = menu.closest(".stage")?.getBoundingClientRect();
  const bottom = Math.min(window.innerHeight, stage?.bottom ?? window.innerHeight);
  const height = panelHeight(panel.getBoundingClientRect().top, bottom);
  panel.style.maxHeight = `${String(height)}px`;
  panel.style.translate = "";
  if (stage) panel.style.maxWidth = `${String(Math.floor(stage.width - 2 * PANEL_MARGIN))}px`;
  const box = panel.getBoundingClientRect();
  const start = (stage?.left ?? 0) + PANEL_MARGIN;
  const end = (stage?.right ?? window.innerWidth) - PANEL_MARGIN;
  panel.style.translate = `${String(panelShift(box.left, box.right, start, end))}px`;
}

/** Make the disclosures of the page behave as one group. */
export function setUpMenus(doc: Document = document): void {
  const menus = [...doc.querySelectorAll<HTMLDetailsElement>("details.menu")];
  if (menus.length === 0) return;

  for (const menu of menus) {
    // Each button of a menu of actions does its work and closes the menu. The focus is on
    // the button of the menu first, so a dialog gives it back to a control that shows.
    if (menu.classList.contains("actions")) {
      menu.addEventListener(
        "click",
        (e) => {
          if (e.target instanceof Element && e.target.closest(".menu-panel button"))
            closeForDialog(menu);
        },
        { capture: true },
      );
    }
    menu.addEventListener("toggle", () => {
      if (!menu.open) return;
      for (const other of menus) if (other !== menu) other.open = false;
      fitPanel(menu);
    });
    // No target (a click on the panel padding, another window) keeps it open.
    menu.addEventListener("focusout", (e) => {
      const next = e.relatedTarget;
      if (!(next instanceof Element) || menu.contains(next) || next.closest("dialog")) return;
      menu.open = false;
    });
  }

  window.addEventListener("resize", () => {
    for (const menu of menus) fitPanel(menu);
  });

  doc.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    if (e.target instanceof Element && e.target.closest("dialog")) return;
    const menu = menus.find((m) => m.open);
    if (!menu) return;
    const inside = doc.activeElement instanceof Element && menu.contains(doc.activeElement);
    menu.open = false;
    if (inside) menu.querySelector("summary")?.focus();
  });

  // Capture, so that a control which stops the event (the editor) still closes it.
  doc.addEventListener(
    "pointerdown",
    (e) => {
      const target = e.target;
      if (!(target instanceof Element) || target.closest("dialog")) return;
      for (const menu of menus) if (menu.open && !menu.contains(target)) menu.open = false;
    },
    { capture: true },
  );
}
