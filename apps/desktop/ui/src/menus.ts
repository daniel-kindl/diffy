// The disclosures of the toolbar (#482): Options, Sessions and Profile.
//
// Each one is a native <details> with a <summary>, so it opens with a click,
// Enter or Space, and a screen reader knows whether it is expanded. They hold
// fields and buttons, not menu items, so they are disclosures, not ARIA menus.
// This adds what <details> does not do: one open at a time, Escape closes (and
// gives the focus back to the button when the focus was in the panel), and a
// click outside closes. When the focus moves to a control outside, the panel
// closes, so it never covers the focused control (WCAG 2.4.11). A dialog that a
// disclosure opens keeps it open, so the dialog can give the focus back.

/** Make the disclosures of the page behave as one group. */
export function setUpMenus(doc: Document = document): void {
  const menus = [...doc.querySelectorAll<HTMLDetailsElement>("details.menu")];
  if (menus.length === 0) return;

  for (const menu of menus) {
    menu.addEventListener("toggle", () => {
      if (!menu.open) return;
      for (const other of menus) if (other !== menu) other.open = false;
    });
    // No target (a click on the panel padding, another window) keeps it open.
    menu.addEventListener("focusout", (e) => {
      const next = e.relatedTarget;
      if (!(next instanceof Element) || menu.contains(next) || next.closest("dialog")) return;
      menu.open = false;
    });
  }

  doc.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    // Escape in a dialog closes the dialog only.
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
