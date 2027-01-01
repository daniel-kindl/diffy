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

export interface FileRow<T> extends RowBase {
  kind: "file";
  item: T;
  /** The folder of the file, for the name of the row. Empty in a tree. */
  folder: string;
  /** The row shows the folder after the name: no heading above it says it. */
  showsFolder: boolean;
  /** The path of the heading above the row. Empty in a tree and for a file of the root. */
  group: string;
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
        showsFolder: false,
        group: "",
      });
    }
  };
  add(root, 1);
  return rows;
}

/** The path of the heading of the reviewed files. No folder can have it. */
export const REVIEWED = "//reviewed";

/**
 * The files of the root, then a heading for each folder that has a file, with its files
 * below it. A folder comes before the folders in it. The items that are `reviewed` are
 * under one heading at the end. The rows under a closed heading are left out.
 */
export function groupedRows<T>(
  items: readonly T[],
  pathOf: (item: T) => string,
  reviewed: (item: T) => boolean,
  closed: ReadonlySet<string>,
): Row<T>[] {
  interface File {
    item: T;
    name: string;
    folder: string;
  }
  const folders = new Map<string, File[]>();
  const done: File[] = [];
  for (const item of items) {
    const path = pathOf(item);
    const cut = path.lastIndexOf("/");
    const file = { item, name: path.slice(cut + 1), folder: path.slice(0, Math.max(cut, 0)) };
    const files = reviewed(item) ? done : folders.get(file.folder);
    if (files) files.push(file);
    else folders.set(file.folder, [file]);
  }
  const root = folders.get("") ?? [];
  folders.delete("");
  // A slash sorts before every other character, so "a/b" comes before "a-b".
  const key = (path: string) => path.replaceAll("/", "\0");
  const groups = [...folders]
    .map(([path, files]) => ({ path, name: path, files, order: key(path) }))
    .sort((a, b) => (a.order < b.order ? -1 : 1));
  if (done.length > 0) groups.push({ path: REVIEWED, name: "Reviewed", files: done, order: "" });

  const setsize = root.length + groups.length;
  const row = (file: File, i: number, level: number, size: number, group: string): FileRow<T> => ({
    kind: "file",
    level,
    posinset: i + 1,
    setsize: size,
    ...file,
    showsFolder: group === REVIEWED && file.folder !== "",
    group,
  });
  const rows: Row<T>[] = root.map((file, i) => row(file, i, 1, setsize, ""));
  groups.forEach(({ path, name, files }, i) => {
    const open = !closed.has(path);
    const posinset = root.length + i + 1;
    rows.push({
      kind: "folder",
      level: 1,
      posinset,
      setsize,
      name,
      path,
      count: files.length,
      open,
    });
    if (open) files.forEach((file, j) => rows.push(row(file, j, 2, files.length, path)));
  });
  return rows;
}

/**
 * How many rows the list moved at the row `first` of the old list. When that row is gone,
 * the next one that is still there counts, then the one before it. 0 when none is.
 */
export function rowsMoved(
  before: readonly string[],
  now: readonly string[],
  first: number,
): number {
  const places = new Map(now.map((key, i) => [key, i]));
  const moved = (key: string, i: number) => {
    const at = places.get(key);
    return at === undefined ? undefined : at - i;
  };
  for (let i = first; i < before.length; i++) {
    const found = moved(before[i] ?? "", i);
    // The rows that went away between the two do not count: this row takes their place.
    if (found !== undefined) return found + (i - first);
  }
  for (let i = Math.min(first, before.length) - 1; i >= 0; i--) {
    const found = moved(before[i] ?? "", i);
    if (found !== undefined) return found;
  }
  return 0;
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
