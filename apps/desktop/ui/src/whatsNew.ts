import {
  KINDS,
  dateText,
  pieces,
  readChangelog,
  type Kind,
  type Piece,
  type Version,
} from "./changelog";
import { icon } from "./icon";

// The page What's new: the changes of this build, and below them the earlier versions.

const ICONS: Record<Kind, string> = {
  Security: "security",
  Added: "new",
  Changed: "up-change",
  Fixed: "check",
  Removed: "close",
};

function element(tag: string, className: string, ...content: (Node | string)[]): HTMLElement {
  const node = document.createElement(tag);
  if (className) node.className = className;
  node.append(...content);
  return node;
}

function markdown(text: string): (Node | string)[] {
  return pieces(text).map((p: Piece) => (p.tag ? element(p.tag, "", p.text) : p.text));
}

function row(kind: Kind, label: string, change: string): HTMLElement {
  const mark = element("span", "change-mark", icon(ICONS[kind]));
  mark.dataset["kind"] = kind;
  mark.title = label;
  const name = element("span", "sr-only", `${label}: `);
  return element("li", "row", mark, element("p", "row-name", name, ...markdown(change)));
}

/** The changes of a version. Many fixes are one row that opens. */
function changeRows(version: Version): HTMLElement {
  const list = element("ul", "rows");
  for (const [kind, label] of KINDS) {
    const rows = (version.changes[kind] ?? []).map((change) => row(kind, label, change));
    if (kind !== "Fixed" || rows.length < 3) {
      list.append(...rows);
      continue;
    }
    const mark = element("span", "change-mark", icon(ICONS[kind]));
    mark.dataset["kind"] = kind;
    const summary = element(
      "summary",
      "row",
      mark,
      element("span", "row-name", `${String(rows.length)} fixes`),
      icon("down"),
    );
    list.append(
      element("li", "", element("details", "fixes", summary, element("ul", "", ...rows))),
    );
  }
  return list;
}

const isEmpty = (version: Version): boolean => Object.keys(version.changes).length === 0;

/** Fill the page. Only a build that is not a release shows what is not released. */
export function drawWhatsNew(page: HTMLElement, changelog: string, released: boolean): void {
  const [now, ...earlier] = readChangelog(changelog).filter(
    (version) => version.date !== "" || (!released && !isEmpty(version)),
  );
  if (!now) return;
  const head = element(
    "div",
    "version-head",
    element("h3", "", now.date === "" ? "Next version" : now.name),
    element("span", "version-tag", "Installed"),
    element("span", "version-date", dateText(now.date)),
  );
  const old = earlier.map((version) => {
    const summary = element(
      "summary",
      "row",
      element("span", "row-name", version.name),
      element("span", "row-value", dateText(version.date)),
      icon("down"),
    );
    const text = isEmpty(version) ? [element("p", "version-intro", version.intro)] : [];
    return element(
      "li",
      "",
      element("details", "", summary, ...text, ...(isEmpty(version) ? [] : [changeRows(version)])),
    );
  });
  page.replaceChildren(
    head,
    changeRows(now),
    element("div", "page-section", element("h3", "", "Earlier")),
    element("ul", "rows earlier", ...old),
  );
}
