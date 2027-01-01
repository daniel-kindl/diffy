// The picker of one side: a disclosure with a search field and the versions in groups.
// The field is a combobox (ARIA 1.2): it keeps the focus, and the arrows move in the list.
import { groupsOf, sideText, type Choice, type Row, type Side, type Versions } from "./versions";

export interface VersionPicker {
  show(side: Side): void;
  /** The choice was refused: say why, beside the text to correct. */
  refuse(message: string): void;
  close(): void;
}

interface Backend {
  load: () => Promise<Versions | null>;
  choose: (choice: Choice) => void;
}

/** The row that Enter takes at first: what the person typed, or the first one that has it.
 * With nothing typed, it is what shows now. */
export function firstActive(rows: Row[], typed: string): number {
  const at = rows.findIndex((row) => (typed.trim() === "" ? row.current : row.exact));
  return Math.max(0, at);
}

/** The index after a key, or null for a key that does not move in the list. */
export function movedIndex(key: string, at: number, count: number): number | null {
  if (count === 0) return null;
  if (key === "ArrowDown") return (at + 1) % count;
  if (key === "ArrowUp") return at <= 0 ? count - 1 : at - 1;
  return null;
}

export function setUpVersionPicker(
  menu: HTMLDetailsElement,
  { load, choose }: Backend,
): VersionPicker | undefined {
  const button = menu.querySelector("summary");
  const name = menu.querySelector<HTMLElement>(".version-name");
  const detail = menu.querySelector<HTMLElement>(".version-detail");
  const field = menu.querySelector("input");
  const list = menu.querySelector<HTMLElement>("[role=listbox]");
  const error = menu.querySelector<HTMLElement>(".error");
  if (!button || !name || !detail || !field || !list || !error) return undefined;

  let side: Side | undefined;
  let versions: Versions | null = null;
  let options: { node: HTMLElement; choice: Choice }[] = [];
  let active = 0;
  // Only the answer for the newest opening counts.
  let opening = 0;

  const activate = (index: number): void => {
    active = index;
    options.forEach(({ node }, i) => node.setAttribute("aria-selected", String(i === index)));
    const node = options[index]?.node;
    if (node) field.setAttribute("aria-activedescendant", node.id);
    else field.removeAttribute("aria-activedescendant");
    node?.scrollIntoView({ block: "nearest" });
  };

  const draw = (): void => {
    options = [];
    const groups = versions && side ? groupsOf(versions, side, field.value, Date.now() / 1000) : [];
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
          node.className = "version-option";
          node.setAttribute("role", "option");
          node.dataset["current"] = String(row.current);
          const text = document.createElement("span");
          text.textContent = row.text;
          text.title = row.text;
          const beside = document.createElement("span");
          beside.textContent = row.detail;
          node.append(text, beside);
          // The field keeps the focus, so a press does not close the picker.
          node.addEventListener("pointerdown", (e) => e.preventDefault());
          node.addEventListener("click", () => choose(row.choice));
          options.push({ node, choice: row.choice });
          group.append(node);
        }
        return group;
      }),
    );
    activate(
      firstActive(
        groups.flatMap(({ rows }) => rows),
        field.value,
      ),
    );
  };

  menu.addEventListener("toggle", () => {
    if (!menu.open) return;
    const mine = ++opening;
    field.value = "";
    error.textContent = "";
    versions = null;
    draw();
    field.focus();
    load().then(
      (found) => {
        if (mine !== opening) return;
        versions = found;
        draw();
      },
      (e: unknown) => {
        if (mine === opening) error.textContent = String(e);
      },
    );
  });
  field.addEventListener("input", () => {
    error.textContent = "";
    draw();
  });
  field.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const index = movedIndex(e.key, active, options.length);
    if (index !== null) {
      e.preventDefault();
      activate(index);
    } else if (e.key === "Enter") {
      e.preventDefault();
      const option = options[active];
      if (option) choose(option.choice);
    }
  });

  return {
    show(next) {
      side = next;
      const text = sideText(next);
      name.textContent = text.name;
      detail.textContent = text.detail;
      button.title = [text.name, text.detail].filter((t) => t !== "").join(" ");
    },
    refuse(message) {
      error.textContent = message;
    },
    close() {
      if (!menu.open) return;
      const inside = menu.contains(document.activeElement);
      menu.open = false;
      if (inside) button.focus();
    },
  };
}
