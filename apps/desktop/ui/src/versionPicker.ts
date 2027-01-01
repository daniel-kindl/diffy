// The picker of one side: a disclosure with a search field and the versions in groups.
import { setUpOptionList } from "./optionList";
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
  // Only the answer for the newest opening counts.
  let opening = 0;

  const options = setUpOptionList<Row>(
    field,
    list,
    (node, row) => {
      node.dataset["current"] = String(row.current);
      const text = document.createElement("span");
      text.textContent = row.text;
      text.title = row.text;
      const beside = document.createElement("span");
      beside.textContent = row.detail;
      node.append(text, beside);
    },
    (row) => choose(row.choice),
  );

  const draw = (): void => {
    const groups = versions && side ? groupsOf(versions, side, field.value, Date.now() / 1000) : [];
    const rows = groups.flatMap((group) => group.rows);
    options.show(groups, firstActive(rows, field.value));
  };

  menu.addEventListener("toggle", () => {
    if (!menu.open) return;
    const mine = ++opening;
    field.value = "";
    error.textContent = "";
    versions = null;
    list.ariaBusy = "true";
    draw();
    field.focus();
    const loaded = load();
    void loaded
      .catch(() => null)
      .then(() => {
        if (mine === opening) list.ariaBusy = "false";
      });
    loaded.then(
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
