// Option B (ADR 0004): two read-only Monaco editors that show the canonical
// hunks from Rust. Only the six features of Q58 are imported: find, tab focus,
// go to line, clipboard, context menu and the read-only message. There is no
// editing feature, folding, hover or link feature.
import * as monaco from "monaco-editor/editor/editor.api.js";
import { EditorOptions } from "monaco-editor/editor/common/config/editorOptions.js";
import "monaco-editor/features/codicon/register.js";
import "monaco-editor/editor/contrib/find/browser/findController.js";
import "monaco-editor/editor/contrib/toggleTabFocusMode/browser/toggleTabFocusMode.js";
import "monaco-editor/editor/standalone/browser/quickAccess/standaloneGotoLineQuickAccess.js";
import "monaco-editor/editor/contrib/clipboard/browser/clipboard.js";
import "monaco-editor/editor/contrib/contextmenu/browser/contextmenu.js";
import "monaco-editor/editor/contrib/readOnlyMessage/browser/contribution.js";
import "./grammars";
import { asHex, buildTheme, tokensApplied } from "./monacoTheme";
import { selectionToLines, selectionToRows } from "./selection";
import {
  describeCaret,
  decorations,
  removedAt,
  changeAt,
  hunkStarts,
  nextStart,
  type Hunk,
  type LineDecoration,
} from "./hunks";
import { actionFor } from "./keys";
import { languageOf } from "./language";
import {
  besideMarker,
  collapseSideBySide,
  EXPAND_STEP,
  firstNumberFrom,
  markerHiding,
  rowAtOrAfter,
  rowLines,
  rowOf,
} from "./collapse";
import { rowMarks, type LineMarks } from "./intraline";
import { hoverButton, placeCards, type LineCard } from "./lineCards";
import {
  flipped,
  headLine,
  linesOfRows,
  rowBeside,
  rowForLine,
  rowIsLine,
  type LineRange,
} from "./reviewNotes";
import type { Cursor, Expanded } from "./viewMemory";
import {
  DEFAULT_CONTEXT,
  splitLines,
  changeStarts,
  collapseUnchanged,
  lineLabel,
  unifiedLines,
} from "./unified";
import { layoutWhenAtRest } from "./slowLayout";
import { levels, widest, type Space } from "./wrap";

/**
 * The result of a go to line. "hidden" means the line is inside a folded run
 * that the view cannot open by itself (the unified view). "outside" means the
 * side has no such line.
 */
export type GoToResult = "ok" | "hidden" | "outside";

let goToLineHandler: ((side: "left" | "right") => void) | undefined;

/**
 * The page asks for the line number. Monaco's own go to line counts rows, which
 * differ from the shown numbers when unchanged runs are folded.
 */
export function onGoToLine(handler: (side: "left" | "right") => void): void {
  goToLineHandler = handler;
}

let changePositionHandler: ((at: number | null, total: number) => void) | undefined;

/**
 * The page asks which change the caret is at: the index of the last change that
 * starts at the line of the caret or above it, or null before the first change.
 */
export function onChangePosition(handler: (at: number | null, total: number) => void): void {
  changePositionHandler = handler;
}

function sayChangePosition(starts: readonly number[], line: number): void {
  changePositionHandler?.(changeAt(starts, line), starts.length);
}

/** What a review adds to a view: its cards, and what a press on "+" at a line does. */
export interface ReviewMarks {
  /** The side with the new version. It is "base" after the person swapped the sides. */
  side: "base" | "head";
  cards: readonly LineCard[];
  addAt(lines: LineRange): void;
}

/** The lines of a selection, when it has the line `at`, or else `at` alone. */
function pressedLines(selected: LineRange, at: number): LineRange {
  return at >= selected.start && at <= selected.end ? selected : { start: at, end: at };
}

/** The first and the last row of the selection. A selection that ends before the first
 * character of a row does not have that row. */
function selectedRows(editor: monaco.editor.IStandaloneCodeEditor): LineRange {
  const s = editor.getSelection();
  if (!s) return { start: 1, end: 1 };
  const end = s.endColumn === 1 && s.endLineNumber > s.startLineNumber ? 1 : 0;
  return { start: s.startLineNumber, end: s.endLineNumber - end };
}

/** A column after the end of each marker row. Monaco cuts it to the length of the row. */
const MARKER_END = 1000;

/** More rows than this, and a new width of wrapped text takes too long for each step of a
 * drag: about 160 ms with 3,000 lines and 860 ms with 20,000. */
const SLOW_ROWS = 1000;

// Monaco takes the indent of wrapped lines away with `accessibilitySupport: "on"`, so that the
// text for a screen reader breaks at the same places. The person decides that in Settings, and
// the other ways to turn it off leave a screen reader without text.
EditorOptions.wrappingIndent.compute = (_env, _options, value) => value;

const FONT_FAMILY = '"Cascadia Mono", Consolas, monospace';

function create(
  el: HTMLElement,
  text: string,
  label: string,
  path: string,
  wrap: boolean,
  indent: boolean,
): monaco.editor.IStandaloneCodeEditor {
  const slow = wrap && text.split("\n", SLOW_ROWS + 1).length > SLOW_ROWS;
  const editor = monaco.editor.create(el, {
    value: text,
    language: languageOf(path),
    readOnly: true,
    readOnlyMessage: { value: "This comparison is read-only." },
    fontFamily: FONT_FAMILY,
    lineHeight: 22,
    padding: { top: 4, bottom: 8 },
    automaticLayout: !slow,
    minimap: { enabled: false },
    // The scroll bar shows a stripe for each change, and nothing of the caret.
    hideCursorInOverviewRuler: true,
    overviewRulerBorder: false,
    scrollbar: { verticalScrollbarSize: 10, horizontalScrollbarSize: 10 },
    scrollBeyondLastLine: false,
    // A space above the lines of one side only would move the two sides apart.
    find: { addExtraSpaceOnTop: false },
    wordWrap: wrap ? "on" : "off",
    wrappingIndent: indent ? "same" : "none",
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
  if (slow) {
    editor.onDidDispose(
      layoutWhenAtRest(el, (size) => {
        editor.layout(size);
      }),
    );
  }
  // Assistive technology must know that the text is read-only (Q85). Monaco takes the
  // input in a textarea in WebKit, and in an element with the EditContext API in WebView2.
  const node = editor.getDomNode();
  node?.querySelector("textarea")?.setAttribute("readonly", "readonly");
  node?.querySelector(".native-edit-context")?.setAttribute("aria-readonly", "true");
  return editor;
}

/** The stripe of a change beside the scroll bar. */
function rulerMark(kind: "added" | "removed"): monaco.editor.IModelDecorationOverviewRulerOptions {
  const id = {
    added: "editorOverviewRuler.addedForeground",
    removed: "editorOverviewRuler.deletedForeground",
  }[kind];
  return { color: { id }, position: monaco.editor.OverviewRulerLane.Full };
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

function toMonaco(ds: LineDecoration[], ruler: boolean): monaco.editor.IModelDeltaDecoration[] {
  return ds.map((d) => ({
    range: new monaco.Range(d.startLine, 1, d.endLine, 1),
    options: {
      isWholeLine: true,
      className: `diffy-line-${d.kind}`,
      // A mark in the gutter, so no change relies on color alone.
      linesDecorationsClassName: `diffy-mark-${d.kind}`,
      ...(ruler && { overviewRuler: rulerMark(d.kind) }),
    } satisfies monaco.editor.IModelDecorationOptions,
  }));
}

/**
 * Follow the app theme. The syntax colors come from a theme that is built from
 * the line backgrounds of the CSS tokens, so each color has enough contrast on
 * every line (monacoTheme.ts). Call it after the theme attribute is set, so the
 * tokens have their value for the new theme. It gives `false` when the
 * stylesheet is not applied yet (a token reads as empty): the theme is then
 * built from fallbacks, so the caller builds it again after the page loads.
 */
export function setEditorTheme(dark: boolean): boolean {
  const css = getComputedStyle(document.documentElement);
  const applied = tokensApplied(
    [
      "--s-surface",
      "--c-line-added-bg",
      "--c-line-removed-bg",
      "--c-word-added-bg",
      "--c-word-removed-bg",
      "--c-line-collapsed-bg",
    ].map((name) => css.getPropertyValue(name)),
  );
  const plain = asHex(css.getPropertyValue("--s-surface")) ?? (dark ? "#202024" : "#ffffff");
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
        addedWord: read("--c-word-added-bg"),
        removedWord: read("--c-word-removed-bg"),
        collapsed: read("--c-line-collapsed-bg"),
      },
      {
        added: mark("--c-mark-added"),
        removed: mark("--c-mark-removed"),
      },
    ),
  );
  monaco.editor.setTheme(name);
  return applied;
}

interface ComparisonView {
  left: monaco.editor.IStandaloneCodeEditor;
  right: monaco.editor.IStandaloneCodeEditor;
  /** The scroll position of the head side. */
  scrollTop(): number;
  setScrollTop(top: number): void;
  /** Mark the changed words or characters inside the changed lines. */
  setIntraline(marks: readonly LineMarks[]): void;
  /** Show the review at its lines, or take it away. */
  setReview(review: ReviewMarks | undefined): void;
  /** The selected lines, as lines of the file on `side`. */
  selectedLines(side: "base" | "head"): LineRange;
  /** Go to a line by its shown number. A folded run that hides it is opened. */
  goToLine(side: "left" | "right", line: number): GoToResult;
  /** Go to the next or the previous change, as F3 does. */
  stepChange(direction: 1 | -1): void;
  /** What a refresh must keep: the expanded runs and the cursor line. */
  state(): { expanded: Expanded; cursor: Cursor | null };
  /** The first visible line of the head side, or null when no line shows. */
  topLine(): number | null;
  /** Scroll so that a head line, or the next one that shows, is at the top. */
  scrollToLine(line: number): void;
  /** Put the cursor on a line without moving the focus or the scroll. */
  setCursor(cursor: Cursor): void;
  focus(): void;
  dispose(): void;
}

/**
 * The action of a key that the page handles, or undefined. The event is taken:
 * the capture phase and stopPropagation keep Monaco from also acting on it (it
 * binds F3 to find next and Alt+Up and Alt+Down to its own commands).
 */
function takeKey(e: KeyboardEvent): ReturnType<typeof actionFor> {
  const action = actionFor(e);
  if (!action) return undefined;
  // Monaco finds on its own when an editor has the focus (and keeps the focus in
  // the find widget); the page finds only for a focus outside the editors.
  if (action === "find" && (e.target as Element | null)?.closest?.(".monaco-editor"))
    return undefined;
  // A modal dialog owns the keys while it is open, and Monaco's find widget keeps
  // F3 for its own next match.
  if (!pageOwnsKey(e)) return undefined;
  e.preventDefault();
  e.stopPropagation();
  return action;
}

/** Does the page handle this key, or does a modal dialog or Monaco's find widget own it? */
function pageOwnsKey(e: KeyboardEvent): boolean {
  if (document.querySelector("dialog[open]")) return false;
  return !(e.target as Element | null)?.closest?.(".find-widget");
}

// The caret line for a screen reader (Q85): the page sets a function that writes it
// into a polite live region. The editors call it when the caret moves, so it is
// debounced, and only for an editor that has the focus (a restored cursor after a
// refresh is not announced).
let caretAnnouncer: ((text: string) => void) | undefined;
let caretTimer: ReturnType<typeof setTimeout> | undefined;

export function setCaretAnnouncer(announce: ((text: string) => void) | undefined): void {
  caretAnnouncer = announce;
}

function announceCaret(text: string): void {
  clearTimeout(caretTimer);
  caretTimer = setTimeout(() => caretAnnouncer?.(text), 150);
}

/**
 * Show a comparison: raw text of each side and the canonical hunks. Long
 * unchanged runs collapse to a marker row (Q82). A click on a marker, or Enter
 * on its row, shows more lines of that run.
 */
export function showComparison(
  leftEl: HTMLElement,
  rightEl: HTMLElement,
  base: string,
  head: string,
  hunks: readonly Hunk[],
  path = "",
  collapse = true,
  initialExpanded: Expanded = [],
  context = DEFAULT_CONTEXT,
  wrap = false,
  indent = true,
): ComparisonView {
  const expanded = new Map(initialExpanded);
  let marks: readonly LineMarks[] = [];
  let review: ReviewMarks | undefined;
  let lastCollapsed: ReturnType<typeof collapseSideBySide> | undefined;
  let current = build();
  /** Show more lines of a run. The line beside the marker, at the change, keeps its place on
   * the screen, and the row of the first new line beside it is the answer. */
  function rebuild(run: number, lines: number): number | undefined {
    const top = current.scrollTop();
    const marker = lastCollapsed?.markers.find((m) => m.run === run)?.rows.head;
    const kept = lastCollapsed && besideMarker(lastCollapsed, run);
    const editor = () => (kept?.side === "base" ? current.left : current.right);
    const offset = kept ? editor().getTopForLineNumber(kept.row) - top : 0;
    expanded.set(run, (expanded.get(run) ?? 0) + lines);
    current.dispose();
    current = build();
    current.setReview(review);
    const numbers = {
      base: lastCollapsed?.baseNumbers ?? [],
      head: lastCollapsed?.headNumbers ?? [],
    };
    const now = kept && rowOf(numbers[kept.side], kept.line);
    current.setScrollTop(now === undefined ? top : editor().getTopForLineNumber(now) - offset);
    if (!kept || now === undefined) return marker;
    const row = now - kept.step;
    if (kept.side === "head") return row;
    const line = numbers.base[row - 1];
    return line == null ? marker : rowOf(numbers.head, headLine(line, hunks));
  }
  function build(): ComparisonView {
    const c = collapse ? collapseSideBySide(base, head, hunks, context, expanded) : undefined;
    lastCollapsed = c;
    const view = buildEditors(
      leftEl,
      rightEl,
      c?.base ?? base,
      c?.head ?? head,
      c?.hunks ?? hunks,
      path,
      c,
      (run, side) => {
        // Rebuild after the event handler returns, then put the cursor on the new
        // line beside the change and keep the focus.
        requestAnimationFrame(() => {
          const row = rebuild(run, EXPAND_STEP);
          const editor = side === "left" ? current.left : current.right;
          // An unchanged line has the same distance to its change on both sides.
          const line = lastCollapsed?.headNumbers[(row ?? 1) - 1];
          const at =
            side === "left" && line != null
              ? rowOf(lastCollapsed?.baseNumbers ?? [], headLine(line, flipped(hunks)))
              : row;
          editor.setPosition({ lineNumber: at ?? 1, column: 1 });
          editor.focus();
        });
      },
      // The change kind of a line comes from the hunks of the files, not from the
      // collapsed rows.
      hunks,
      { base: splitLines(base).length, head: splitLines(head).length },
      wrap,
      indent,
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
    setReview: (r: ReviewMarks | undefined) => {
      review = r;
      current.setReview(r);
    },
    selectedLines: (side: "base" | "head") => current.selectedLines(side),
    goToLine(side: "left" | "right", line: number): GoToResult {
      const first = current.goToLine(side, line);
      if (first !== "hidden") return first;
      // Open the folded run that hides the line, then go to it.
      const marker = lastCollapsed
        ? markerHiding(lastCollapsed.markers, side === "left" ? "base" : "head", line)
        : undefined;
      if (!marker) return "outside";
      rebuild(marker.run, Infinity);
      return current.goToLine(side, line);
    },
    stepChange: (direction: 1 | -1) => {
      current.stepChange(direction);
    },
    state: () => ({ expanded: [...expanded], cursor: current.state().cursor }),
    topLine: () => current.topLine(),
    scrollToLine: (line: number) => {
      current.scrollToLine(line);
    },
    setCursor: (cursor: Cursor) => {
      current.setCursor(cursor);
    },
    focus: () => current.focus(),
    dispose: () => current.dispose(),
  };
}

/** The rows that wrap, with their height above one line. */
function wrappedRows(editor: monaco.editor.IStandaloneCodeEditor, lineHeight: number) {
  const extra = new Map<number, number>();
  const model = editor.getModel();
  const { wrappingColumn } = editor.getOption(monaco.editor.EditorOption.wrappingInfo);
  if (!model || wrappingColumn <= 0) return extra;
  const { tabSize } = model.getOptions();
  model.getLinesContent().forEach((text, i) => {
    // To ask Monaco for each row of a long file takes long, and most rows are short.
    if (widest(text, tabSize) <= wrappingColumn) return;
    const row = i + 1;
    const height = editor.getBottomForLineNumber(row) - editor.getTopForLineNumber(row);
    if (height > lineHeight) extra.set(row, height - lineHeight);
  });
  return extra;
}

/** Put the blank space in the two editors, and again when a new width wraps other rows. */
function keepLevel(
  left: monaco.editor.IStandaloneCodeEditor,
  right: monaco.editor.IStandaloneCodeEditor,
  hunks: readonly Hunk[],
  wrap: boolean,
): { besideWrap(side: "base" | "head", row: number): number; dispose(): void } {
  const none = new Map<number, number>();
  const ids: Record<"base" | "head", string[]> = { base: [], head: [] };
  let shown: string | undefined;
  let spaces: readonly Space[] = [];
  const besideWrap = (side: "base" | "head", row: number) =>
    spaces.find((s) => s.kind === "row" && s.side === side && s.afterLine === row)?.height ?? 0;
  const level = () => {
    const lineHeight = left.getOption(monaco.editor.EditorOption.lineHeight);
    const extra = wrap
      ? { base: wrappedRows(left, lineHeight), head: wrappedRows(right, lineHeight) }
      : { base: none, head: none };
    spaces = levels(hunks, extra, lineHeight);
    const next = JSON.stringify(spaces);
    if (next === shown) return;
    shown = next;
    for (const [side, editor] of [
      ["base", left],
      ["head", right],
    ] as const) {
      editor.changeViewZones((accessor) => {
        for (const id of ids[side]) accessor.removeZone(id);
        ids[side] = spaces
          .filter((space) => space.side === side)
          .map((space) => {
            const node = document.createElement("div");
            node.className = "diffy-gap";
            return accessor.addZone({
              afterLineNumber: space.afterLine,
              // The card of a finding after the same row is below the wrapped lines of
              // the row, and above the space of a change.
              ordinal: space.kind === "row" ? 0 : 10_000,
              heightInPx: space.height,
              domNode: node,
            });
          });
      });
    }
  };
  level();
  if (!wrap) return { besideWrap, dispose: () => undefined };
  // The new width is known here, and the new rows only after the event.
  let frame = 0;
  const later = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(level);
  };
  later();
  const events = [left, right].flatMap((editor) => [
    editor.onDidLayoutChange(later),
    editor.onDidChangeConfiguration(later),
  ]);
  return {
    besideWrap,
    dispose() {
      cancelAnimationFrame(frame);
      for (const event of events) event.dispose();
    },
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
  expand: (run: number, side: "left" | "right") => void,
  changes: readonly Hunk[],
  // The lines of the two files. The texts here have one row for a fold.
  totals: { base: number; head: number },
  wrap: boolean,
  indent: boolean,
): ComparisonView {
  const left = create(leftEl, base, "Before", path, wrap, indent);
  const right = create(rightEl, head, "After", path, wrap, indent);
  if (collapsed) {
    const label = (numbers: (number | null)[]) => (n: number) => numbers[n - 1]?.toString() ?? "";
    left.updateOptions({ lineNumbers: label(collapsed.baseNumbers) });
    right.updateOptions({ lineNumbers: label(collapsed.headNumbers) });
  }
  const markers = collapsed?.markers ?? [];
  const runs = {
    left: new Map(markers.map((m) => [m.rows.base, m.run])),
    right: new Map(markers.map((m) => [m.rows.head, m.run])),
  };
  const folded = (rows: Iterable<number>) =>
    Array.from(rows, (row) => ({
      range: new monaco.Range(row, 1, row, MARKER_END),
      options: {
        isWholeLine: true,
        className: "diffy-line-collapsed",
        inlineClassName: "diffy-folded-text",
      },
    }));
  const ml = left.createDecorationsCollection(folded(runs.left.keys()));
  const mr = right.createDecorationsCollection(folded(runs.right.keys()));
  const expandAt = (line: number | undefined, side: "left" | "right") => {
    const run = line === undefined ? undefined : runs[side].get(line);
    if (run !== undefined) expand(run, side);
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
  const l = left.createDecorationsCollection(toMonaco(d.left, false));
  const r = right.createDecorationsCollection([
    ...toMonaco(d.right, true),
    ...removedAt(hunks, right.getModel()?.getLineCount() ?? 1).map((line) => ({
      range: new monaco.Range(line, 1, line, 1),
      options: { overviewRuler: rulerMark("removed") },
    })),
  ]);
  // Blank space on the shorter side of each hunk and beside a wrapped row, so unchanged
  // lines are at the same height on both sides (C-05).
  const leveling = keepLevel(left, right, hunks, wrap);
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
  const starts = hunkStarts(hunks);
  // The rows of the right editor. A change at the end of the file can start below it.
  const lineCount = right.getModel()?.getLineCount() ?? 1;
  const rows = starts.map((s) => Math.min(s, lineCount));
  const changeLine = () => right.getPosition()?.lineNumber ?? 1;
  right.onDidChangeCursorPosition((e) => sayChangePosition(rows, e.position.lineNumber));
  const stepChange = (direction: 1 | -1) => {
    const line = nextStart(rows, changeLine(), direction);
    if (line === undefined) return;
    right.revealLineInCenter(line);
    right.setPosition({ lineNumber: line, column: 1 });
    right.focus();
  };
  const onKey = (e: KeyboardEvent) => {
    const action = takeKey(e);
    if (!action) return;
    switch (action) {
      case "nextChange":
        stepChange(1);
        break;
      case "previousChange":
        stepChange(-1);
        break;
      case "find":
        void active.getAction("actions.find")?.run();
        break;
      case "goToLine":
        goToLineHandler?.(active === left ? "left" : "right");
        break;
      case "switchSide":
        (active === left ? right : left).focus();
        break;
    }
  };
  document.addEventListener("keydown", onKey, true);
  // Rows map to original lines, also when a run is folded.
  const identity = (text: string) =>
    Array.from({ length: text.split("\n").length }, (_, i) => i + 1);
  const baseNumbers = collapsed?.baseNumbers ?? identity(base);
  const headNumbers = collapsed?.headNumbers ?? identity(head);
  const announce = (side: "base" | "head", row: number) => {
    const line = (side === "base" ? baseNumbers : headNumbers)[row - 1];
    announceCaret(line == null ? "Folded unchanged lines" : describeCaret(side, line, changes));
  };
  left.onDidChangeCursorPosition((e) => {
    if (left.hasTextFocus()) announce("base", e.position.lineNumber);
  });
  right.onDidChangeCursorPosition((e) => {
    if (right.hasTextFocus()) announce("head", e.position.lineNumber);
  });
  // An editor that takes the focus says where its caret is, also after a jump
  // that set the position before the focus came (the next change key).
  left.onDidFocusEditorText(() => announce("base", left.getPosition()?.lineNumber ?? 1));
  right.onDidFocusEditorText(() => announce("head", right.getPosition()?.lineNumber ?? 1));
  const intraLeft = left.createDecorationsCollection();
  const intraRight = right.createDecorationsCollection();
  sayChangePosition(rows, changeLine());
  let clearReview = () => {};
  // What the rows of the two editors stand for in the file of one side.
  const reviewed = (side: "base" | "head") => {
    const beside = side === "base" ? "head" : "base";
    const lines = { base: baseNumbers, head: headNumbers };
    const rowsOf = (of: "base" | "head") => rowLines(lines[of], markers, of);
    return {
      editor: side === "base" ? left : right,
      beside: side === "base" ? right : left,
      numbers: lines[side],
      total: totals[side],
      rows: rowsOf(side).map((own) => ({ own })),
      besideRows: () => rowsOf(beside).map((other) => ({ other })),
      toOwn: side === "base" ? flipped(changes) : changes,
      toBeside: side === "base" ? flipped(hunks) : hunks,
    };
  };
  const selectedLines = (side: "base" | "head"): LineRange => {
    const { editor, rows, besideRows, total, toOwn } = reviewed(side);
    return linesOfRows(active === editor ? rows : besideRows(), selectedRows(active), total, toOwn);
  };
  return {
    left,
    right,
    selectedLines,
    setReview(review: ReviewMarks | undefined) {
      clearReview();
      clearReview = () => {};
      if (!review) return;
      const { editor, beside, numbers, rows, total, toBeside } = reviewed(review.side);
      const lineAt = (row: number): number | undefined => {
        if (total === 0) return 1;
        const line = numbers[row - 1];
        return line != null && line <= total ? line : undefined;
      };
      const add = hoverButton(editor, lineAt, (line) => {
        const none = { start: 0, end: 0 };
        review.addAt(pressedLines(active === editor ? selectedLines(review.side) : none, line));
      });
      const clearCards = placeCards(
        editor,
        beside,
        review.cards.map(({ line, node }) => {
          const row = rowForLine(rows, line);
          node.dataset["atLine"] = String(rowIsLine(rows, row, line));
          return { row, beside: rowBeside(row, toBeside), node };
        }),
        (row) => leveling.besideWrap(review.side, row),
      );
      clearReview = () => {
        add.dispose();
        clearCards();
      };
    },
    stepChange,
    scrollTop: () => right.getScrollTop(),
    setScrollTop: (top: number) => {
      left.setScrollTop(top);
      right.setScrollTop(top);
    },
    setIntraline(marks: readonly LineMarks[]) {
      intraLeft.set(markDecorations(marks, "base", baseNumbers));
      intraRight.set(markDecorations(marks, "head", headNumbers));
    },
    state() {
      // The cursor of the editor that has the focus, as a line of its side. A
      // marker row has no line, so it gives no cursor.
      const side = active === left ? "left" : "right";
      const row = active.getPosition()?.lineNumber;
      const numbers = side === "left" ? baseNumbers : headNumbers;
      const line = row === undefined ? null : numbers[row - 1];
      if (line == null) return { expanded: [], cursor: null };
      const cursor: Cursor = { side, line };
      const s = active.getSelection();
      const selection = s
        ? selectionToLines(
            { row: s.selectionStartLineNumber, column: s.selectionStartColumn },
            { row: s.positionLineNumber, column: s.positionColumn },
            (r) => numbers[r - 1],
          )
        : undefined;
      if (selection) cursor.selection = selection;
      return { expanded: [], cursor };
    },
    topLine() {
      const row = right.getVisibleRanges()[0]?.startLineNumber;
      return row === undefined ? null : firstNumberFrom(headNumbers, row);
    },
    scrollToLine(line: number) {
      const row = rowAtOrAfter(headNumbers, line);
      // The left editor follows by the scroll sync.
      if (row !== null) right.setScrollTop(right.getTopForLineNumber(row));
    },
    setCursor(cursor: Cursor) {
      const numbers = cursor.side === "left" ? baseNumbers : headNumbers;
      const row = rowOf(numbers, cursor.line);
      if (row !== undefined) {
        const editor = cursor.side === "left" ? left : right;
        const rows = cursor.selection
          ? selectionToRows(cursor.selection, (l) => rowOf(numbers, l))
          : undefined;
        if (rows) {
          editor.setSelection({
            selectionStartLineNumber: rows.anchor.row,
            selectionStartColumn: rows.anchor.column,
            positionLineNumber: rows.cursor.row,
            positionColumn: rows.cursor.column,
          });
        } else {
          editor.setPosition({ lineNumber: row, column: 1 });
        }
        // The next state() must read this editor, also if the person never clicks.
        active = editor;
      }
    },
    goToLine(side: "left" | "right", line: number): GoToResult {
      const editor = side === "left" ? left : right;
      const row = rowOf(side === "left" ? baseNumbers : headNumbers, line);
      if (row === undefined) {
        const hidden = markerHiding(
          collapsed?.markers ?? [],
          side === "left" ? "base" : "head",
          line,
        );
        return hidden ? "hidden" : "outside";
      }
      editor.revealLineInCenter(row);
      editor.setPosition({ lineNumber: row, column: 1 });
      editor.focus();
      return "ok";
    },
    focus: () => active.focus(),
    dispose() {
      clearReview();
      intraLeft.clear();
      intraRight.clear();
      document.removeEventListener("keydown", onKey, true);
      // A pending announcement belongs to the view that goes away.
      clearTimeout(caretTimer);
      leveling.dispose();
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

interface UnifiedView {
  editor: monaco.editor.IStandaloneCodeEditor;
  scrollTop(): number;
  setScrollTop(top: number): void;
  setIntraline(marks: readonly LineMarks[]): void;
  setReview(review: ReviewMarks | undefined): void;
  /** The selected lines, as lines of the file on `side`. */
  selectedLines(side: "base" | "head"): LineRange;
  stepChange(direction: 1 | -1): void;
  /** Go to a head line number. Only the head side has numbers in this view. */
  goToLine(side: "left" | "right", line: number): GoToResult;
  state(): { expanded: Expanded; cursor: Cursor | null };
  topLine(): number | null;
  scrollToLine(line: number): void;
  setCursor(cursor: Cursor): void;
  focus(): void;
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
  context = DEFAULT_CONTEXT,
  wrap = false,
  indent = true,
): UnifiedView {
  const all = unifiedLines(base, head, hunks);
  // Unchanged runs collapse to a marker line by default (Q82). A change is never hidden.
  const lines = collapse ? collapseUnchanged(all, context) : all;
  const editor = create(
    el,
    lines.map((l) => l.text).join("\n"),
    "Unified comparison",
    path,
    wrap,
    indent,
  );
  editor.updateOptions({
    // The number column shows the base and the head number of each line.
    lineNumbers: (n: number) => lineLabel(lines[n - 1]),
    lineNumbersMinChars: lines.reduce((width, l) => Math.max(width, 1 + lineLabel(l).length), 9),
  });
  const decorations = lines.flatMap((l, i) =>
    l.kind === "context"
      ? []
      : [
          {
            range: new monaco.Range(i + 1, 1, i + 1, l.kind === "collapsed" ? MARKER_END : 1),
            options:
              l.kind === "collapsed"
                ? ({
                    isWholeLine: true,
                    className: "diffy-line-collapsed",
                    inlineClassName: "diffy-folded-text",
                  } satisfies monaco.editor.IModelDecorationOptions)
                : ({
                    isWholeLine: true,
                    className: `diffy-line-${l.kind}`,
                    linesDecorationsClassName: `diffy-mark-${l.kind}`,
                    overviewRuler: rulerMark(l.kind),
                  } satisfies monaco.editor.IModelDecorationOptions),
          },
        ],
  );
  const collection = editor.createDecorationsCollection(decorations);
  const starts = changeStarts(lines);
  const changeLine = () => editor.getPosition()?.lineNumber ?? 1;
  editor.onDidChangeCursorPosition((e) => sayChangePosition(starts, e.position.lineNumber));
  sayChangePosition(starts, changeLine());
  const stepChange = (direction: 1 | -1) => {
    const line = nextStart(starts, changeLine(), direction);
    if (line === undefined) return;
    editor.revealLineInCenter(line);
    editor.setPosition({ lineNumber: line, column: 1 });
    editor.focus();
  };
  const onKey = (e: KeyboardEvent) => {
    const action = takeKey(e);
    if (!action) return;
    switch (action) {
      case "nextChange":
        stepChange(1);
        break;
      case "previousChange":
        stepChange(-1);
        break;
      case "find":
        void editor.getAction("actions.find")?.run();
        break;
      case "goToLine":
        goToLineHandler?.("right");
        break;
      case "switchSide":
        break;
    }
  };
  document.addEventListener("keydown", onKey, true);
  const announceRow = (row: number) => {
    const l = lines[row - 1];
    if (!l) return;
    // A removed row is a line of the base, an added row one of the head.
    announceCaret(
      l.kind === "removed" && l.base != null
        ? `Before, line ${String(l.base)}, removed`
        : l.kind === "added" && l.head != null
          ? `After, line ${String(l.head)}, added`
          : l.head != null
            ? `After, line ${String(l.head)}, unchanged`
            : "Folded unchanged lines",
    );
  };
  editor.onDidChangeCursorPosition((e) => {
    if (editor.hasTextFocus()) announceRow(e.position.lineNumber);
  });
  editor.onDidFocusEditorText(() => announceRow(editor.getPosition()?.lineNumber ?? 1));
  const intra = editor.createDecorationsCollection();
  let clearReview = () => {};
  const reviewed = (side: "base" | "head") => {
    const one = (n: number | null) => (n === null ? undefined : { start: n, end: n });
    return {
      rows: lines.map((l) => ({
        own: l.folded?.[side] ?? one(l[side]),
        other: one(l[side === "base" ? "head" : "base"]),
      })),
      total: splitLines(side === "base" ? base : head).length,
      toOwn: side === "base" ? flipped(hunks) : hunks,
    };
  };
  const linesAt = (side: "base" | "head", selected: LineRange): LineRange => {
    const { rows, total, toOwn } = reviewed(side);
    return linesOfRows(rows, selected, total, toOwn);
  };
  const selectedLines = (side: "base" | "head"): LineRange => linesAt(side, selectedRows(editor));
  return {
    editor,
    selectedLines,
    setReview(review: ReviewMarks | undefined) {
      clearReview();
      clearReview = () => {};
      if (!review) return;
      const { rows } = reviewed(review.side);
      const lineAt = (row: number) =>
        lines[row - 1]?.kind === "collapsed" || row > lines.length
          ? undefined
          : linesAt(review.side, { start: row, end: row }).end;
      const add = hoverButton(editor, lineAt, (line) =>
        review.addAt(pressedLines(selectedLines(review.side), line)),
      );
      const clearCards = placeCards(
        editor,
        undefined,
        review.cards.map(({ line, node }) => {
          const row = rowForLine(rows, line);
          node.dataset["atLine"] = String(rowIsLine(rows, row, line));
          return { row, beside: row, node };
        }),
      );
      clearReview = () => {
        add.dispose();
        clearCards();
      };
    },
    stepChange,
    focus: () => editor.focus(),
    scrollTop: () => editor.getScrollTop(),
    setScrollTop: (top: number) => editor.setScrollTop(top),
    state() {
      const row = editor.getPosition()?.lineNumber;
      const at = row === undefined ? undefined : lines[row - 1];
      // A removed row has only a base line: it is a line of the left side.
      const cursor: Cursor | null =
        at?.head != null
          ? { side: "right", line: at.head }
          : at?.base != null
            ? { side: "left", line: at.base }
            : null;
      const s = editor.getSelection();
      if (cursor && s) {
        // The selection is kept by the lines of the side of the cursor.
        const numberOf = (r: number) => {
          const l = lines[r - 1];
          return cursor.side === "right" ? l?.head : l?.base;
        };
        const selection = selectionToLines(
          { row: s.selectionStartLineNumber, column: s.selectionStartColumn },
          { row: s.positionLineNumber, column: s.positionColumn },
          numberOf,
        );
        if (selection) cursor.selection = selection;
      }
      return { expanded: [], cursor };
    },
    topLine() {
      const row = editor.getVisibleRanges()[0]?.startLineNumber;
      return row === undefined
        ? null
        : firstNumberFrom(
            lines.map((l) => l.head),
            row,
          );
    },
    scrollToLine(line: number) {
      const row = rowAtOrAfter(
        lines.map((l) => l.head),
        line,
      );
      if (row !== null) editor.setScrollTop(editor.getTopForLineNumber(row));
    },
    setCursor(cursor: Cursor) {
      const row =
        lines.findIndex((l) => (cursor.side === "right" ? l.head : l.base) === cursor.line) + 1;
      if (row <= 0) return;
      const rowOfLine = (line: number) => {
        const i = lines.findIndex((l) => (cursor.side === "right" ? l.head : l.base) === line);
        return i < 0 ? undefined : i + 1;
      };
      const rows = cursor.selection ? selectionToRows(cursor.selection, rowOfLine) : undefined;
      if (rows) {
        editor.setSelection({
          selectionStartLineNumber: rows.anchor.row,
          selectionStartColumn: rows.anchor.column,
          positionLineNumber: rows.cursor.row,
          positionColumn: rows.cursor.column,
        });
      } else {
        editor.setPosition({ lineNumber: row, column: 1 });
      }
    },
    goToLine(_side: "left" | "right", line: number): GoToResult {
      const row = lines.findIndex((l) => l.head === line) + 1;
      if (row === 0) return all.some((l) => l.head === line) ? "hidden" : "outside";
      editor.revealLineInCenter(row);
      editor.setPosition({ lineNumber: row, column: 1 });
      editor.focus();
      return "ok";
    },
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
      clearReview();
      intra.clear();
      document.removeEventListener("keydown", onKey, true);
      // A pending announcement belongs to the view that goes away.
      clearTimeout(caretTimer);
      collection.clear();
      editor.dispose();
    },
  };
}
