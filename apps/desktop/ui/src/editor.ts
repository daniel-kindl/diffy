// Option B (ADR 0004): two read-only Monaco editors that show the canonical
// hunks from Rust. Only the six features of Q58 are imported: find, tab focus,
// go to line, clipboard, context menu and the read-only message. There is no
// editing feature, folding, hover or link feature.
import * as monaco from "monaco-editor/editor/editor.api.js";
import "monaco-editor/editor/contrib/find/browser/findController.js";
import "monaco-editor/editor/contrib/toggleTabFocusMode/browser/toggleTabFocusMode.js";
import "monaco-editor/editor/standalone/browser/quickAccess/standaloneGotoLineQuickAccess.js";
import "monaco-editor/editor/contrib/clipboard/browser/clipboard.js";
import "monaco-editor/editor/contrib/contextmenu/browser/contextmenu.js";
import "monaco-editor/editor/contrib/readOnlyMessage/browser/contribution.js";
import "./grammars";
import { asHex, buildTheme } from "./monacoTheme";
import { decorations, gaps, nextHunkLine, type Hunk, type LineDecoration } from "./hunks";
import { actionFor } from "./keys";
import { languageOf } from "./language";
import { collapseSideBySide } from "./collapse";
import { rowMarks, type LineMarks } from "./intraline";
import { changeStarts, collapseUnchanged, lineLabel, nextStart, unifiedLines } from "./unified";

export const FONT_FAMILY = '"Cascadia Mono", Consolas, monospace';

function create(
  el: HTMLElement,
  text: string,
  label: string,
  path: string,
  minimap = false,
): monaco.editor.IStandaloneCodeEditor {
  const editor = monaco.editor.create(el, {
    value: text,
    language: languageOf(path),
    readOnly: true,
    readOnlyMessage: { value: "This comparison is read-only." },
    fontFamily: FONT_FAMILY,
    automaticLayout: true,
    // The difference minimap (C-05): a stripe in the minimap for each change.
    minimap: { enabled: minimap, renderCharacters: false, showSlider: "always" },
    scrollBeyondLastLine: false,
    renderLineHighlight: "none",
    accessibilitySupport: "on",
    ariaLabel: label,
    // No feature outside Q58 is wanted, also if a user setting turns it on.
    folding: false,
    links: false,
    hover: { enabled: "off" },
    contextmenu: true,
    lineDecorationsWidth: 18,
  });
  // The textarea keeps the readonly attribute for assistive technology (Q85).
  editor.getDomNode()?.querySelector("textarea")?.setAttribute("readonly", "readonly");
  return editor;
}

function minimapMark(
  kind: "added" | "removed" | "modified",
): monaco.editor.IModelDecorationMinimapOptions {
  const id = {
    added: "minimapGutter.addedBackground",
    removed: "minimapGutter.deletedBackground",
    modified: "minimapGutter.modifiedBackground",
  }[kind];
  return { color: { id }, position: monaco.editor.MinimapPosition.Gutter };
}

function markDecorations(
  marks: readonly LineMarks[],
  side: "base" | "head",
  numbers: readonly (number | null)[],
): monaco.editor.IModelDeltaDecoration[] {
  return rowMarks(marks, side, numbers).map((m) => ({
    range: new monaco.Range(m.row, m.start + 1, m.row, m.end + 1),
    options: {
      inlineClassName: side === "base" ? "diffy-intra-removed" : "diffy-intra-added",
    } satisfies monaco.editor.IModelDecorationOptions,
  }));
}

function toMonaco(ds: LineDecoration[]): monaco.editor.IModelDeltaDecoration[] {
  return ds.map((d) => ({
    range: new monaco.Range(d.startLine, 1, d.endLine, 1),
    options: {
      isWholeLine: true,
      className: `diffy-line-${d.kind}`,
      // A mark in the gutter, so no change relies on color alone.
      linesDecorationsClassName: `diffy-mark-${d.kind}`,
      minimap: minimapMark(d.kind),
    } satisfies monaco.editor.IModelDecorationOptions,
  }));
}

/**
 * Follow the app theme. The syntax colors come from a theme that is built from
 * the line backgrounds of the CSS tokens, so each color has enough contrast on
 * every line (monacoTheme.ts). Call it after the theme attribute is set, so the
 * tokens have their value for the new theme.
 */
export function setEditorTheme(dark: boolean): void {
  const css = getComputedStyle(document.documentElement);
  const plain = asHex(css.getPropertyValue("--s-surface")) ?? (dark ? "#111827" : "#ffffff");
  // A token that is not a plain color (forced colors) falls back to the surface.
  const read = (name: string) => asHex(css.getPropertyValue(name)) ?? plain;
  // A stripe in forced colors still needs a color that differs from the surface.
  const mark = (name: string) =>
    asHex(css.getPropertyValue(name)) ?? (dark ? "#ffffff" : "#000000");
  const name = dark ? "diffy-dark" : "diffy-light";
  monaco.editor.defineTheme(
    name,
    buildTheme(
      dark,
      {
        plain,
        added: read("--c-line-added-bg"),
        removed: read("--c-line-removed-bg"),
        modified: read("--c-line-modified-bg"),
        collapsed: read("--c-line-collapsed-bg"),
      },
      {
        added: mark("--c-mark-added"),
        removed: mark("--c-mark-removed"),
        modified: mark("--c-mark-modified"),
      },
    ),
  );
  monaco.editor.setTheme(name);
}

export interface ComparisonView {
  left: monaco.editor.IStandaloneCodeEditor;
  right: monaco.editor.IStandaloneCodeEditor;
  /** The scroll position of the head side. */
  scrollTop(): number;
  setScrollTop(top: number): void;
  /** Mark the changed words or characters inside the changed lines. */
  setIntraline(marks: readonly LineMarks[]): void;
  dispose(): void;
}

/**
 * Show a comparison: raw text of each side and the canonical hunks. Long
 * unchanged runs collapse to a marker row (Q82). A click on a marker, or Enter
 * on its row, expands that run.
 */
export function showComparison(
  leftEl: HTMLElement,
  rightEl: HTMLElement,
  base: string,
  head: string,
  hunks: readonly Hunk[],
  path = "",
  collapse = true,
): ComparisonView {
  const expanded = new Set<number>();
  let marks: readonly LineMarks[] = [];
  let current = build();
  function build(): ComparisonView {
    const c = collapse ? collapseSideBySide(base, head, hunks, undefined, expanded) : undefined;
    const view = buildEditors(
      leftEl,
      rightEl,
      c?.base ?? base,
      c?.head ?? head,
      c?.hunks ?? hunks,
      path,
      c,
      (run, line, side) => {
        // Rebuild after the event handler returns, then put the cursor on the
        // first row of the expanded run and keep the focus and the scroll.
        requestAnimationFrame(() => {
          const top = current.scrollTop();
          expanded.add(run);
          current.dispose();
          current = build();
          current.setScrollTop(top);
          const editor = side === "left" ? current.left : current.right;
          editor.setPosition({ lineNumber: line, column: 1 });
          editor.focus();
        });
      },
    );
    view.setIntraline(marks);
    return view;
  }
  return {
    get left() {
      return current.left;
    },
    get right() {
      return current.right;
    },
    scrollTop: () => current.scrollTop(),
    setScrollTop: (top: number) => current.setScrollTop(top),
    setIntraline: (m: readonly LineMarks[]) => {
      marks = m;
      current.setIntraline(m);
    },
    dispose: () => current.dispose(),
  };
}

function buildEditors(
  leftEl: HTMLElement,
  rightEl: HTMLElement,
  base: string,
  head: string,
  hunks: readonly Hunk[],
  path: string,
  collapsed: ReturnType<typeof collapseSideBySide> | undefined,
  expand: (run: number, line: number, side: "left" | "right") => void,
): ComparisonView {
  const left = create(leftEl, base, "Base", path, true);
  const right = create(rightEl, head, "Head", path, true);
  if (collapsed) {
    const label = (numbers: (number | null)[]) => (n: number) => numbers[n - 1]?.toString() ?? "";
    left.updateOptions({ lineNumbers: label(collapsed.baseNumbers) });
    right.updateOptions({ lineNumbers: label(collapsed.headNumbers) });
  }
  const markerRuns = new Map((collapsed?.markers ?? []).map((m) => [m.line, m.run]));
  const markerDecorations = (collapsed?.markers ?? []).map((m) => ({
    range: new monaco.Range(m.line, 1, m.line, 1),
    options: { isWholeLine: true, className: "diffy-line-collapsed" },
  }));
  const ml = left.createDecorationsCollection(markerDecorations);
  const mr = right.createDecorationsCollection(markerDecorations);
  const expandAt = (line: number | undefined, side: "left" | "right") => {
    const run = line === undefined ? undefined : markerRuns.get(line);
    if (run !== undefined && line !== undefined) expand(run, line, side);
  };
  for (const [editor, side] of [
    [left, "left"],
    [right, "right"],
  ] as const) {
    editor.onMouseDown((e) => {
      // Only a left click on the text or the number of the marker row.
      const t = e.target.type;
      const onRow =
        t === monaco.editor.MouseTargetType.CONTENT_TEXT ||
        t === monaco.editor.MouseTargetType.GUTTER_LINE_NUMBERS ||
        // The empty part of the row, but not the space below the last row.
        (t === monaco.editor.MouseTargetType.CONTENT_EMPTY && !e.target.detail.isAfterLines);
      if (e.event.leftButton && onRow) expandAt(e.target.position?.lineNumber, side);
    });
    editor.onKeyDown((e) => {
      const plain = !(e.ctrlKey || e.shiftKey || e.altKey || e.metaKey);
      if (plain && e.keyCode === monaco.KeyCode.Enter) {
        expandAt(editor.getPosition()?.lineNumber, side);
      }
    });
  }
  const d = decorations(hunks);
  const l = left.createDecorationsCollection(toMonaco(d.left));
  const r = right.createDecorationsCollection(toMonaco(d.right));
  // Blank space on the shorter side of each hunk, so unchanged lines are at the
  // same height on both sides (C-05).
  for (const g of gaps(hunks)) {
    (g.side === "base" ? left : right).changeViewZones((accessor) => {
      const node = document.createElement("div");
      node.className = "diffy-gap";
      accessor.addZone({ afterLineNumber: g.afterLine, heightInLines: g.lines, domNode: node });
    });
  }
  // The two editors scroll together. The flag stops one from calling the other back.
  let syncing = false;
  const follow = (
    from: monaco.editor.IStandaloneCodeEditor,
    to: monaco.editor.IStandaloneCodeEditor,
  ) =>
    from.onDidScrollChange((e) => {
      if (!e.scrollTopChanged || syncing) return;
      syncing = true;
      to.setScrollTop(e.scrollTop);
      syncing = false;
    });
  const syncLeft = follow(left, right);
  const syncRight = follow(right, left);
  let active = right;
  left.onDidFocusEditorText(() => (active = left));
  right.onDidFocusEditorText(() => (active = right));
  const onKey = (e: KeyboardEvent) => {
    const action = actionFor(e);
    if (!action) return;
    e.preventDefault();
    switch (action) {
      case "nextChange":
      case "previousChange": {
        const from = right.getPosition()?.lineNumber ?? 1;
        const line = nextHunkLine(hunks, from, action === "nextChange" ? 1 : -1);
        if (line !== undefined) {
          right.revealLineInCenter(line);
          right.setPosition({ lineNumber: line, column: 1 });
          right.focus();
        }
        break;
      }
      case "find":
        void active.getAction("actions.find")?.run();
        break;
      case "goToLine":
        // Monaco counts rows, not the shown numbers, so it is off while rows are folded.
        if (!collapsed || collapsed.markers.length === 0) {
          void active.getAction("editor.action.gotoLine")?.run();
        }
        break;
      case "switchSide":
        (active === left ? right : left).focus();
        break;
    }
  };
  document.addEventListener("keydown", onKey);
  // Rows map to original lines, also when a run is folded.
  const identity = (text: string) =>
    Array.from({ length: text.split("\n").length }, (_, i) => i + 1);
  const baseNumbers = collapsed?.baseNumbers ?? identity(base);
  const headNumbers = collapsed?.headNumbers ?? identity(head);
  const intraLeft = left.createDecorationsCollection();
  const intraRight = right.createDecorationsCollection();
  return {
    left,
    right,
    scrollTop: () => right.getScrollTop(),
    setScrollTop: (top: number) => {
      left.setScrollTop(top);
      right.setScrollTop(top);
    },
    setIntraline(marks: readonly LineMarks[]) {
      intraLeft.set(markDecorations(marks, "base", baseNumbers));
      intraRight.set(markDecorations(marks, "head", headNumbers));
    },
    dispose() {
      intraLeft.clear();
      intraRight.clear();
      document.removeEventListener("keydown", onKey);
      syncLeft.dispose();
      syncRight.dispose();
      l.clear();
      r.clear();
      ml.clear();
      mr.clear();
      left.dispose();
      right.dispose();
    },
  };
}

export interface UnifiedView {
  editor: monaco.editor.IStandaloneCodeEditor;
  scrollTop(): number;
  setScrollTop(top: number): void;
  setIntraline(marks: readonly LineMarks[]): void;
  dispose(): void;
}

/** The unified view: one read-only editor with the removed lines before the added lines. */
export function showUnified(
  el: HTMLElement,
  base: string,
  head: string,
  hunks: readonly Hunk[],
  path = "",
  collapse = true,
): UnifiedView {
  const all = unifiedLines(base, head, hunks);
  // Unchanged runs collapse to a marker line by default (Q82). A change is never hidden.
  const lines = collapse ? collapseUnchanged(all) : all;
  const editor = create(el, lines.map((l) => l.text).join("\n"), "Unified comparison", path, true);
  editor.updateOptions({
    // The number column shows the base and the head number of each line.
    lineNumbers: (n: number) => lineLabel(lines[n - 1]),
    lineNumbersMinChars: 9,
  });
  const decorations = lines.flatMap((l, i) =>
    l.kind === "context"
      ? []
      : [
          {
            range: new monaco.Range(i + 1, 1, i + 1, 1),
            options:
              l.kind === "collapsed"
                ? ({
                    isWholeLine: true,
                    className: "diffy-line-collapsed",
                  } satisfies monaco.editor.IModelDecorationOptions)
                : ({
                    isWholeLine: true,
                    className: `diffy-line-${l.kind}`,
                    linesDecorationsClassName: `diffy-mark-${l.kind}`,
                    minimap: minimapMark(l.kind),
                  } satisfies monaco.editor.IModelDecorationOptions),
          },
        ],
  );
  const collection = editor.createDecorationsCollection(decorations);
  const starts = changeStarts(lines);
  const onKey = (e: KeyboardEvent) => {
    const action = actionFor(e);
    if (!action) return;
    e.preventDefault();
    switch (action) {
      case "nextChange":
      case "previousChange": {
        const line = nextStart(
          starts,
          editor.getPosition()?.lineNumber ?? 1,
          action === "nextChange" ? 1 : -1,
        );
        if (line !== undefined) {
          editor.revealLineInCenter(line);
          editor.setPosition({ lineNumber: line, column: 1 });
          editor.focus();
        }
        break;
      }
      case "find":
        void editor.getAction("actions.find")?.run();
        break;
      case "goToLine":
        void editor.getAction("editor.action.gotoLine")?.run();
        break;
      case "switchSide":
        break;
    }
  };
  document.addEventListener("keydown", onKey);
  const intra = editor.createDecorationsCollection();
  return {
    editor,
    scrollTop: () => editor.getScrollTop(),
    setScrollTop: (top: number) => editor.setScrollTop(top),
    setIntraline(marks: readonly LineMarks[]) {
      // A removed row has a base number, an added row a head number.
      intra.set([
        ...markDecorations(
          marks,
          "base",
          lines.map((l) => l.base),
        ),
        ...markDecorations(
          marks,
          "head",
          lines.map((l) => l.head),
        ),
      ]);
    },
    dispose() {
      intra.clear();
      document.removeEventListener("keydown", onKey);
      collection.clear();
      editor.dispose();
    },
  };
}
