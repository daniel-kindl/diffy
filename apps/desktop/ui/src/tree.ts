// The changed files as a folder tree (R-02). It is built from the paths that
// Rust listed, so it never names a file that the listing did not. The input
// must be in path order, and the tree keeps that order.
interface TreeFile<T> {
  /** The last part of the path. */
  name: string;
  item: T;
}

export interface TreeFolder<T> {
  /** The folder path from its parent, for example "src" or "src/a/b". */
  name: string;
  /** The full path from the root, to tell a folder from another with the same name. */
  path: string;
  /** The count of files under this folder, at any depth. */
  count: number;
  folders: TreeFolder<T>[];
  files: TreeFile<T>[];
}

interface Raw<T> {
  folders: Map<string, Raw<T>>;
  files: TreeFile<T>[];
}

function emptyRaw<T>(): Raw<T> {
  return { folders: new Map(), files: [] };
}

/**
 * Rust lists a path with / between its parts, also on Windows. A backslash is
 * then a character of a name on Linux and macOS, so only / splits.
 */
function parts(path: string): string[] {
  return path.split("/").filter((p) => p !== "");
}

function finish<T>(name: string, raw: Raw<T>, parent: string): TreeFolder<T> {
  const here = parent === "" ? name : `${parent}/${name}`;
  // The order is the order of the input. Rust lists the files by path, so the
  // folders and the files of a folder come out in path order.
  let folders = [...raw.folders].map(([n, r]) => finish(n, r, here));
  const files = raw.files;
  let count = files.length;
  for (const f of folders) count += f.count;
  // A folder that holds one folder and no file shows as one path.
  let merged = name;
  let path = here;
  let current = { folders, files, count };
  while (current.files.length === 0 && current.folders.length === 1 && merged !== "") {
    const only = current.folders[0] as TreeFolder<T>;
    merged = `${merged}/${only.name}`;
    path = only.path;
    current = { folders: only.folders, files: only.files, count: only.count };
  }
  folders = current.folders;
  return { name: merged, path, count, folders, files: current.files };
}

/**
 * The tree of a list of files. The root has an empty name and is never merged.
 * `empty` has the paths of the folders with no file: they come after the folders
 * that have files.
 */
export function buildTree<T>(
  items: readonly T[],
  pathOf: (item: T) => string,
  empty: readonly string[] = [],
): TreeFolder<T> {
  const root = emptyRaw<T>();
  const enter = (p: readonly string[]): Raw<T> => {
    let node = root;
    for (const folder of p) {
      let next = node.folders.get(folder);
      if (!next) {
        next = emptyRaw<T>();
        node.folders.set(folder, next);
      }
      node = next;
    }
    return node;
  };
  for (const item of items) {
    const p = parts(pathOf(item));
    const name = p.pop();
    if (name !== undefined) enter(p).files.push({ name, item });
  }
  for (const path of empty) enter(parts(path));
  return finish("", root, "");
}
