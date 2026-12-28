// The changed-file tree as flat rows, and the rows that the page draws (#469).
// A repository can have tens of thousands of changed files. A page node for
// each one blocks the page for seconds, so the page draws only the rows near
// the visible part of the explorer (spec: virtualization).
import type { TreeFolder } from "./tree";

interface RowBase {
  /** The depth in the tree, from 1, for `aria-level`. */
  level: number;
  /** The position among the rows of the same folder, from 1, for `aria-posinset`. */
  posinset: number;
  /** The count of the rows of the same folder, for `aria-setsize`. */
  setsize: number;
  name: string;
}

export interface FolderRow extends RowBase {
  kind: "folder";
  /** The full path, the key of the open state. */
  path: string;
  /** The count of files under the folder, at any depth. */
  count: number;
  open: boolean;
}

interface FileRow<T> extends RowBase {
  kind: "file";
  item: T;
  /** The folder that the row shows after the name. Empty in a tree. */
  folder: string;
}

export type Row<T> = FolderRow | FileRow<T>;

/**
 * The rows of the tree in the order the page shows them: in each folder the
 * folders come first, then the files. The rows under a closed folder are left
 * out.
 */
export function treeRows<T>(root: TreeFolder<T>, closed: ReadonlySet<string>): Row<T>[] {
  const rows: Row<T>[] = [];
  const add = (folder: TreeFolder<T>, level: number): void => {
    const setsize = folder.folders.length + folder.files.length;
    let posinset = 0;
    for (const sub of folder.folders) {
      const open = !closed.has(sub.path);
      posinset += 1;
      rows.push({
        kind: "folder",
        level,
        posinset,
        setsize,
        name: sub.name,
        path: sub.path,
        count: sub.count,
        open,
      });
      if (open) add(sub, level + 1);
    }
    for (const file of folder.files) {
      posinset += 1;
      rows.push({
        kind: "file",
        level,
        posinset,
        setsize,
        name: file.name,
        item: file.item,
        folder: "",
      });
    }
  };
  add(root, 1);
  return rows;
}

/** One row for each item, in the order of the list, with the folder after the name. */
export function flatRows<T>(items: readonly T[], pathOf: (item: T) => string): Row<T>[] {
  return items.map((item, i) => {
    const path = pathOf(item);
    const cut = path.lastIndexOf("/");
    return {
      kind: "file",
      level: 1,
      posinset: i + 1,
      setsize: items.length,
      name: path.slice(cut + 1),
      folder: path.slice(0, Math.max(cut, 0)),
      item,
    };
  });
}

/** The rows that a pane with no known size draws: a first screen. */
const FIRST_ROWS = 60;

/**
 * The rows to draw, `start` up to but not with `end`: the rows in view and
 * `overscan` more on each side. `listTop` is the top of the list in the
 * scrolled content of the pane, and `scrollTop` the scroll of the pane.
 */
export function rowWindow(p: {
  scrollTop: number;
  viewport: number;
  listTop: number;
  rowHeight: number;
  total: number;
  overscan: number;
}): { start: number; end: number } {
  if (p.rowHeight <= 0 || p.viewport <= 0) return { start: 0, end: Math.min(p.total, FIRST_ROWS) };
  const top = p.scrollTop - p.listTop;
  const first = Math.floor(top / p.rowHeight);
  const last = Math.ceil((top + p.viewport) / p.rowHeight);
  const clamp = (n: number) => Math.min(p.total, Math.max(0, n));
  return { start: clamp(first - p.overscan), end: clamp(last + p.overscan) };
}
