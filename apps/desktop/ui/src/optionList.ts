// A search field with a list of options in groups. The field is a combobox (ARIA 1.2): it
// keeps the focus, and the arrows move in the list.

/** The index after a key, or null for a key that does not move in the list. */
export function movedIndex(key: string, at: number, count: number): number | null {
  if (count === 0) return null;
  if (key === "ArrowDown") return (at + 1) % count;
  if (key === "ArrowUp") return at <= 0 ? count - 1 : at - 1;
  return null;
}

export interface OptionList<Row> {
  /** Show the groups, with one row active. */
  show(groups: { title: string; rows: Row[] }[], active: number): void;
  /** The row that Enter takes. */
  active(): Row | undefined;
}

export function setUpOptionList<Row>(
  field: HTMLInputElement,
  list: HTMLElement,
  /** Fill the element of a row. */
  fill: (node: HTMLElement, row: Row) => void,
  choose: (row: Row) => void,
): OptionList<Row> {
  let options: { node: HTMLElement; row: Row }[] = [];
  let active = 0;

  const activate = (index: number): void => {
    active = index;
    options.forEach(({ node }, i) => node.setAttribute("aria-selected", String(i === index)));
    const node = options[index]?.node;
    if (node) field.setAttribute("aria-activedescendant", node.id);
    else field.removeAttribute("aria-activedescendant");
    node?.scrollIntoView({ block: "nearest" });
  };

  field.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const index = movedIndex(e.key, active, options.length);
    if (index !== null) {
      e.preventDefault();
      activate(index);
    } else if (e.key === "Enter") {
      e.preventDefault();
      const option = options[active];
      if (option) choose(option.row);
    }
  });

  return {
    show(groups, next) {
      options = [];
      list.replaceChildren(
        ...groups.map(({ title, rows }) => {
          const group = document.createElement("div");
          group.setAttribute("role", "group");
          group.setAttribute("aria-label", title || "Suggested");
          if (title !== "") {
            const heading = document.createElement("p");
            heading.setAttribute("aria-hidden", "true");
            heading.textContent = title;
            group.append(heading);
          }
          for (const row of rows) {
            const node = document.createElement("div");
            node.id = `${list.id}-${String(options.length)}`;
            node.className = "option";
            node.setAttribute("role", "option");
            fill(node, row);
            // The field keeps the focus, so a press does not close a picker.
            node.addEventListener("pointerdown", (e) => e.preventDefault());
            node.addEventListener("click", () => choose(row));
            options.push({ node, row });
            group.append(node);
          }
          return group;
        }),
      );
      activate(next);
    },
    active: () => options[active]?.row,
  };
}
