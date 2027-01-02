import "./style.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  onChangePosition,
  onGoToLine,
  setCaretAnnouncer,
  setEditorTheme,
  showComparison,
  showUnified,
  type GoToResult,
  type ReviewMarks,
} from "./editor";
import { parsePreference, resolveTheme, type ThemePreference } from "./theme";
import { comparedPath } from "./language";
import { LEGACY_ENCODINGS } from "./encodings";
import {
  hunksKey,
  scrollToRestore,
  stateToRestore,
  viewKey,
  type Cursor,
  type Expanded,
  type ViewMemory,
} from "./viewMemory";
import type { Hunk } from "./hunks";
import { showImages, type Picture } from "./images";
import { copyFindingMarkdown, writeClipboard } from "./findingCopy";
import { renameText, type RenameOutcome } from "./revisionText";
import { setUpOptionList } from "./optionList";
import { projectGroups, projectStatus, type Project } from "./projects";
import { setUpVersionPicker } from "./versionPicker";
import { isFrozen, type Choice, type Sides, type Versions } from "./versions";
import { parseMode, type IntralineMode, type LineMarks } from "./intraline";
import { Confirm } from "./confirm";
import { outdatedText, type Overview } from "./overview";
import type { UpdateView } from "./updates";
import { UpdateRun } from "./updateRun";
import { dataFolderProblem } from "./dataFolder";
import { findingCard, findingGroups, linesText, movedLines, type LineRange } from "./reviewNotes";
import { splitLines } from "./unified";
import type { LineCard } from "./lineCards";
import { liveButtonText, liveText, type Live } from "./liveText";
import { parseReviewed, parseStatus } from "./filters";
import {
  FOLDER_STATUSES,
  countByFolder,
  countsText,
  hasDifference,
  isRunning,
  progressText,
  resultText,
  fileRowName,
  type RowFacts,
  statusMark,
  statusName,
  type FolderInfo,
} from "./folders";
import {
  groupedRows,
  REVIEWED,
  rowsMoved,
  rowWindow,
  treeRows,
  type FileRow,
  type FolderRow,
  type Row,
} from "./fileRows";
import { icon } from "./icon";
import { clampWidth, MAX_WIDTH, MIN_WIDTH, widthForKey } from "./listWidth";
import { buildTree, type TreeFolder } from "./tree";
import { isGlobError, parseGlobs } from "./globs";
import {
  ariaKeys,
  defaultKeys,
  isModifier,
  keysOf,
  ownerOf,
  pressedKeys,
  setShortcuts,
  SHORTCUTS,
  type ShortcutId,
  type ShortcutKeys,
  shortcutOf,
} from "./keys";
import {
  channelText,
  detailsText,
  kindText,
  modeText,
  readAbout,
  shortCommit,
  type AboutView,
} from "./about";
import changelog from "../../../../CHANGELOG.md?raw";
import { drawWhatsNew } from "./whatsNew";
import {
  SECTION_NAMES,
  dataFolderText,
  parseWhole,
  parseSection,
  resetChange,
  type Section,
} from "./settingsDialog";
import {
  BROWSER_KEYS,
  DEFAULT_SETTINGS,
  browserSettings,
  readSettingsView,
  type Settings,
} from "./settings";
import { describeGoTo, parseLine, sideName } from "./goTo";
import { changeText, folderText, noteText, sourceText, titleText } from "./headings";
import { closeForDialog, setUpMenus } from "./menus";
import { focusLeaves } from "./focus";
import { isHarmless } from "./pageErrors";
import { describeRestore, sessionName, storedName, type Restore } from "./sessionText";
import { visibleName } from "./visibleName";
import { parseWrap, wraps, type WrapMode } from "./wrap";

// A page that fails to run leaves a trace on the standard error output of Rust.
function report(message: string): void {
  invoke("report_ui_error", { message }).catch(() => {
    // Nothing more can be done when the report itself fails.
  });
}
window.addEventListener("error", (e) => {
  if (isHarmless(e.message)) return;
  report(`${e.message} at ${e.filename}:${String(e.lineno)}`);
});
document.addEventListener("securitypolicyviolation", (e) => {
  report(`blocked by the content security policy: ${e.violatedDirective} ${e.blockedURI}`);
});
window.addEventListener("unhandledrejection", (e) => {
  report(`rejection: ${String(e.reason)}`);
});

interface Side {
  label: string;
  encoding: string;
  encoding_override: string | null;
  first_error: number | null;
}

interface Comparison {
  base: string;
  head: string;
  hunks: Hunk[];
  sides: Side[];
  /** The whitespace mode of the hunks: exact, trailing, amount or all. */
  whitespace: string;
  /** A CR at the end of a line is ignored by the hunks. */
  ignore_cr: boolean;
  /** A hunk of blank lines only is marked ignored. */
  ignore_blank_lines: boolean;
  /** Why no text is shown, for example for a binary file. */
  notice?: string | null;
  /** The base and the head version of an image. */
  images?: [Picture | null, Picture | null] | null;
  /** The person swapped the sides: the new version is on the left. */
  swapped?: boolean;
  /** The file of the list that is open. Two files or texts have none. */
  path?: string | null;
  /** The lines differ only in their ends. */
  only_line_endings?: boolean;
}

// The frontend never names a file: Rust owns the inputs. Null means that the
// active tab shows no comparison.
function load(): Promise<Comparison | null> {
  return invoke<Comparison | null>("current_comparison");
}

function describe(side: Side | undefined, fallback: string, plain: boolean): string {
  if (!side) return fallback;
  const label = visibleName(side.label);
  if (plain) return label;
  const error =
    side.first_error === null ? "" : ` – invalid bytes from offset ${String(side.first_error)}`;
  return `${label} (${side.encoding})${error}`;
}

const whitespaceSelect = document.getElementById("whitespace-mode") as HTMLSelectElement | null;
const ignoreCr = document.getElementById("ignore-cr") as HTMLInputElement | null;
const ignoreBlank = document.getElementById("ignore-blank") as HTMLInputElement | null;
const left = document.getElementById("left");
const right = document.getElementById("right");
setUpMenus();
const status = document.getElementById("status");
const noticeBox = document.getElementById("notice");
const noticeText = document.getElementById("notice-text");
let view:
  | {
      dispose(): void;
      scrollTop(): number;
      setScrollTop(top: number): void;
      setIntraline(marks: readonly LineMarks[]): void;
      setReview(review: ReviewMarks | undefined): void;
      selectedLines(side: "base" | "head"): LineRange;
      goToLine(side: "left" | "right", line: number): GoToResult;
      stepChange(direction: 1 | -1): void;
      state(): { expanded: Expanded; cursor: Cursor | null };
      topLine(): number | null;
      scrollToLine(line: number): void;
      setCursor(cursor: Cursor): void;
      focus(): void;
    }
  | undefined;
let memory: ViewMemory | undefined;
let pendingScroll: number | undefined;
// A restored session scrolls to a line, not to a pixel: the folding can differ.
let pendingScrollLine = 0;
// The file that a restored repository session had selected, set after the restore.
let restoredSelection: string | null = null;
// The list has the file of a restored session, but another change was running.
let restoredFileWaits = false;
let last: Comparison | undefined;
// The view that the person or the settings want. A narrow window has no room for two
// sides, so it shows one column until the person chooses the view by hand.
let unifiedMode = false;
let viewChosen = false;
let wrapMode: WrapMode = DEFAULT_SETTINGS.wrap;
let wrapIndent = DEFAULT_SETTINGS.wrap_indent;
const narrowWindow = window.matchMedia("(max-width: 62rem)");
// The view that the page has drawn.
let drawnUnified = false;
function isUnified(): boolean {
  return unifiedMode || (!viewChosen && narrowWindow.matches);
}
let collapseMode = true;
// The unchanged lines that stay around a change when the unchanged runs fold (Q82).
let contextLines = 3;
const MAX_CONTEXT_LINES = 50;
const contextInput = document.getElementById("context-lines") as HTMLInputElement | null;
const viewRadios = radiosOf("view-mode");
const allLines = document.getElementById("all-lines") as HTMLInputElement | null;
let comparisonChangePending = false;
let refreshAfterChange = false;
// A live refresh came during a change of the person: read again after it, and keep the selection.
let liveRefreshAfterChange = false;
let readRevision = 0;
// The reads of a comparison that are running (#475). Rust can take long to
// compute a large one, so after a short wait the status says that it compares.
// A fast one does not flash the message.
const COMPARING = "Comparing…";
const COMPARING_DELAY_MS = 300;
let comparing = 0;
let comparingTimer: ReturnType<typeof setTimeout> | undefined;
let statusBeforeComparing = { text: "", quiet: false };
let pasteBusy = false;

// The parts of the window around the comparison. The project is above the file list, each
// version is above its side, and the bar of the file has its name, its changes, the next
// step and the menu.
const projectName = document.getElementById("project-name");
const projectBranch = document.getElementById("project-branch");
const branchName = document.getElementById("branch-name");
const fileBar = document.getElementById("file-bar");
const fileTitle = document.getElementById("file-title");
const fileFolder = document.getElementById("file-folder");
const fileNote = document.getElementById("file-note");
const sidesBox = document.getElementById("sides");
const sideBefore = document.getElementById("side-before");
const sideAfter = document.getElementById("side-after");
const busy = document.getElementById("busy");
const changeCount = document.getElementById("change-count");
const previousChange = document.getElementById("previous-change");
const nextChange = document.getElementById("next-change");
const changesBox = document.getElementById("changes");
const startBox = document.getElementById("start");
const moreOpen = document.getElementById("more-open");
const filesToggle = document.getElementById("files-toggle");
// The landmark of the project, the list and its edge.
const listPane = document.getElementById("list-pane");
// The list of the active tab: undefined until Rust has answered, null when it has none.
let listing: Listing | null | undefined;
const failedBox = document.getElementById("failed");
const failedReason = document.getElementById("failed-reason");
const tryAgain = document.getElementById("try-again");
// The list of a new input is on its way: its first file opens with it.
let firstFileWaits = true;
// What Rust answered when no file is open: a tab with a list, a tab with no input, or
// an input that it could not read. Undefined until it has answered, so a comparison
// that loads shows no start screen.
let nothingOpen: "list" | "no input" | "failed" | undefined;
// A new input is on its way. Until it shows, the window has the one before.
let awaitingInput = true;
// A dialog of the start screen opened an input: what shows next takes the focus.
let focusNext = false;
// No file is open any more: the list shows, unless a file opens by itself.
let listWaits = false;

/** The status line. A `quiet` text is for a screen reader only: the window shows it in
 * another place, as the headings do for the names of the two sides. */
function setStatus(text: string, quiet = false): void {
  if (!status) return;
  status.textContent = text;
  status.dataset["quiet"] = String(quiet);
}

/** The count of the changes, and the buttons that step through them. */
function showChanges(at: number | null, total: number): void {
  if (changeCount) {
    changeCount.hidden = false;
    changeCount.textContent = changeText(at, total, last?.only_line_endings);
  }
  for (const button of [previousChange, nextChange]) if (button) button.hidden = total === 0;
  if (changesBox) changesBox.hidden = false;
}
onChangePosition(showChanges);
previousChange?.addEventListener("click", () => view?.stepChange(-1));
nextChange?.addEventListener("click", () => view?.stepChange(1));

/** Give the focus to what the window shows now. */
function focusContent(): void {
  if (startBox && !startBox.hidden) projectSearch?.focus();
  else if (failedBox && !failedBox.hidden) tryAgain?.focus();
  else if (view) view.focus();
  else noticeBox?.focus();
}

/** Does the window show that no file is open, or that the input failed? */
const settledEmpty = (): boolean => noticeBox?.hidden === false || failedBox?.hidden === false;

/** Show the parts that fit what is open: a comparison, a list or nothing. */
function updateSurroundings(): void {
  const open = last !== undefined;
  const hasInput =
    open || nothingOpen === "list" || nothingOpen === "failed" || (listing ?? null) !== null;
  for (const item of document.querySelectorAll<HTMLElement>("[data-needs]")) {
    item.hidden = !(item.dataset["needs"] === "comparison" ? open : hasInput);
  }
  if (sidesBox) sidesBox.hidden = !open && sides === null;
  if (fileBar) fileBar.hidden = !open;
  if (!view && changesBox) changesBox.hidden = true;
  showSides();
  if (filesToggle) filesToggle.hidden = explorer?.hidden ?? true;
  labelFilesToggle();
  if (failedBox) failedBox.hidden = open || nothingOpen !== "failed";
  if (!open) showEmpty();
  else if (startBox) startBox.hidden = true;
  if (startBox?.hidden) showChosen(undefined);
}

/** No file is open: say so beside a list, or offer the start screen without one. */
function showEmpty(): void {
  if (startBox) {
    const offered = !startBox.hidden;
    startBox.hidden = nothingOpen !== "no input" || Boolean(listing);
    if (!offered && !startBox.hidden) refreshProjects();
  }
  // The file is on its way too, so nothing asks for one.
  const opens = fileOpen !== 0 || firstFile() !== undefined;
  const text =
    // The comparison is still on its way.
    !listing || nothingOpen === undefined || nothingOpen === "failed" || opens
      ? ""
      : folders && isRunning(folders)
        ? COMPARING
        : listing.total === 0
          ? "No changes"
          : "Select a file";
  // The notice goes away with its focus: the file that opens takes it.
  if (opens && noticeBox?.contains?.(document.activeElement)) focusNext = true;
  if (noticeBox) noticeBox.hidden = text === "";
  if (noticeText && noticeText.textContent !== text) noticeText.textContent = text;
  // The start screen stays when the tab has no list and no input is on its way.
  const settled = listing
    ? nothingOpen !== undefined && !opens
    : listing === null && !awaitingInput && !startBox?.hidden;
  if (listWaits && settled && !(folders && isRunning(folders))) {
    listWaits = false;
    setFilesOpen(true);
    if (explorer?.dataset["collapsed"] === "true") setFilesCollapsed(false);
  }
  if (focusNext && settled) {
    focusNext = false;
    focusContent();
  }
}

/** The active tab has no open comparison. */
function showNothing(kind: "list" | "no input" | "failed"): void {
  // A live refresh of a list with no open file leaves the list and a panel as they are.
  if (last || nothingOpen !== kind) {
    // With no file open, the list is the way on.
    listWaits = kind === "list";
    if (!listWaits) setFilesOpen(true);
  }
  nothingOpen = kind;
  awaitingInput = false;
  last = undefined;
  view?.dispose();
  view = undefined;
  memory = undefined;
  pendingScroll = undefined;
  pendingScrollLine = 0;
  refreshTabs();
  setStatus("");
  showImages(null);
  for (const id of ["unified", "app"]) {
    const part = document.getElementById(id);
    if (part) part.hidden = true;
  }
  // The next comparison starts with the settings.
  showLineOptions();
  updateComparisonControls();
  updateSurroundings();
  showReview();
}

/** The input of the tab could not be read. The comparison of another tab must not stay. */
function showFailed(reason: string): void {
  showNothing("failed");
  // The same text again would be read out again.
  if (failedReason && failedReason.textContent !== reason) failedReason.textContent = reason;
  if (focusNext) focusContent();
  focusNext = false;
}
tryAgain?.addEventListener("click", () => {
  focusNext = true;
  // An answer that is the same is read out again: the person asked for it.
  if (failedReason) failedReason.textContent = "";
  // Rust keeps the bytes of two files, so it reads them again first.
  invoke("read_again")
    .then(() => {
      // Another input can have opened meanwhile.
      if (nothingOpen === "failed") inputChanged();
    })
    .catch((e: unknown) => {
      if (nothingOpen === "failed") showFailed(String(e));
    });
});

function showLoaded(c: Comparison | null): void {
  if (c) show(c);
  else showNothing("no input");
}

/** A narrow window shows the file list over the comparison, and only when asked. */
function setFilesOpen(open: boolean): void {
  if (explorer) explorer.dataset["open"] = String(open);
  labelFilesToggle();
}

/** A wide window has the list beside the comparison, until the person closes it. */
function setFilesCollapsed(collapsed: boolean): void {
  if (!explorer) return;
  explorer.dataset["collapsed"] = String(collapsed);
  labelFilesToggle();
  // The open file can have changed meanwhile. In a closed folder, or hidden by a filter, it
  // has no row to go to.
  const row = listRows.find((r) => r.kind === "file" && r.item.path === selectedPath);
  if (!collapsed && selectedPath && row) revealFile(selectedPath);
}

// The line at the edge of the list changes its width. The width is a setting.
const listEdge = document.getElementById("explorer-edge");
let listWidth = DEFAULT_SETTINGS.list_width;
let listWidthTimer: number | undefined;

function setListWidth(width: number): void {
  listWidth = clampWidth(width);
  explorer?.style.setProperty("--list-width", `${String(listWidth)}px`);
  listEdge?.setAttribute("aria-valuenow", String(listWidth));
  if (widthInput) widthInput.value = String(listWidth);
}

function saveListWidth(): void {
  window.clearTimeout(listWidthTimer);
  if (listWidth !== currentSettings.list_width) void saveSetting({ list_width: listWidth });
}

listEdge?.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !explorer) return;
  listEdge.setPointerCapture(e.pointerId);
  // The window can be too narrow for the whole width: go on from the one that shows.
  const from = explorer.getBoundingClientRect().width - e.clientX;
  const move = (at: PointerEvent) => setListWidth(from + at.clientX);
  listEdge.addEventListener("pointermove", move);
  listEdge.addEventListener(
    "lostpointercapture",
    () => {
      listEdge.removeEventListener("pointermove", move);
      saveListWidth();
    },
    { once: true },
  );
});
listEdge?.addEventListener("dblclick", () => {
  setListWidth(DEFAULT_SETTINGS.list_width);
  saveListWidth();
});
listEdge?.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.altKey || e.metaKey) return;
  // The window can be too narrow for the whole width: go on from the one that shows.
  const width = widthForKey(e.key, explorer?.getBoundingClientRect().width || listWidth);
  if (width === undefined) return;
  e.preventDefault();
  setListWidth(width);
  // A key that stays down writes the file once.
  window.clearTimeout(listWidthTimer);
  listWidthTimer = window.setTimeout(saveListWidth, 400);
});

function filesShown(): boolean {
  if (narrowWindow.matches) return explorer?.dataset["open"] === "true";
  return explorer?.dataset["collapsed"] !== "true";
}

function labelFilesToggle(): void {
  filesToggle?.setAttribute("aria-expanded", String(filesShown()));
  // The project stands above the list. Without the list beside the comparison, it stands
  // before the name of the file.
  const beside = filesShown() && !narrowWindow.matches;
  if (listPane) listPane.dataset["list"] = beside ? "open" : "closed";
}

/** The focus is in the list or on its edge, which both go away together. */
function listHasFocus(): boolean {
  const active = document.activeElement;
  return active !== null && (active === listEdge || explorer?.contains?.(active) === true);
}

function toggleFiles(): void {
  const open = !filesShown();
  // The focus must not go away with the list.
  if (!open && listHasFocus()) filesToggle?.focus();
  if (!narrowWindow.matches) setFilesCollapsed(!open);
  else {
    setFilesOpen(open);
    if (open) (findingsShown ? findingsTab : search)?.focus();
  }
}

/** Draw the comparison that is there again. It is no answer about a new input that is
 * still on its way: when that one fails, this one must go. */
function redrawLast(): void {
  if (!last) return;
  const waiting = { awaitingInput, firstFileWaits };
  show(last);
  ({ awaitingInput, firstFileWaits } = waiting);
}

function show(c: Comparison): void {
  if (!left || !right) return;
  // The page shows the options that Rust used, also after a forwarded input.
  showLineOptions(folders ?? c);
  // A repository or two folders with no open file: the reply has no sides.
  if (c.sides.length === 0) {
    showNothing("list");
    return;
  }
  last = c;
  firstFileWaits = false;
  listWaits = false;
  nothingOpen = undefined;
  awaitingInput = false;
  drawnUnified = isUnified();
  const labels = c.sides.map((x) => x.label);
  if (fileTitle) {
    fileTitle.textContent = titleText(labels);
    fileTitle.title = visibleName(comparedPath(labels));
  }
  if (fileFolder) {
    fileFolder.textContent = folderText(labels);
    fileFolder.title = fileFolder.textContent;
  }
  showSides();
  // The title of the active tab follows what it shows.
  refreshTabs();
  // Remember where the user was, so a refresh keeps the place (L-04): the
  // scroll, the runs that were expanded and the cursor line.
  // A scroll that is still waiting for its first layout is the one to keep.
  if (view && memory) {
    memory = { ...memory, scrollTop: pendingScroll ?? view.scrollTop(), ...view.state() };
  }
  pendingScroll = undefined;
  keptFocus = reviewFocus();
  view?.dispose();
  const plain = typeof c.notice === "string";
  setStatus(
    `${describe(c.sides[0], "Before", plain)} ↔ ${describe(c.sides[1], "After", plain)}`,
    true,
  );
  updateComparisonControls();
  const notice = c.notice ?? "";
  if (noticeBox) noticeBox.hidden = notice === "";
  if (noticeText && noticeText.textContent !== notice) noticeText.textContent = notice;
  showImages(c.images ?? null);
  const unified = document.getElementById("unified");
  const app = document.getElementById("app");
  if (notice !== "") {
    if (unified) unified.hidden = true;
    if (app) app.hidden = true;
    view = undefined;
    // A notice has no lines, and the next text is not the restored one.
    pendingScrollLine = 0;
    updateSurroundings();
    showReview();
    if (focusNext) focusContent();
    focusNext = false;
    return;
  }
  const path = comparedPath(labels);
  const key = viewKey(labels, isUnified());
  const hunks = hunksKey(c.hunks);
  const restore = stateToRestore(memory, key, hunks);
  const wrap = wraps(wrapMode, path);
  if (isUnified() && unified && app) {
    app.hidden = true;
    unified.hidden = false;
    view = showUnified(
      unified,
      c.base,
      c.head,
      c.hunks,
      path,
      collapseMode,
      contextLines,
      wrap,
      wrapIndent,
    );
  } else {
    if (unified) unified.hidden = true;
    if (app) app.hidden = false;
    view = showComparison(
      left,
      right,
      c.base,
      c.head,
      c.hunks,
      path,
      collapseMode,
      restore.expanded,
      contextLines,
      wrap,
      wrapIndent,
    );
  }
  if (restore.cursor) view.setCursor(restore.cursor);
  const drawn = view;
  updateSurroundings();
  showReview();
  showIntraline();
  if (focusNext) focusContent();
  focusNext = false;
  // A restored session names its line: it replaces the pixel scroll of the place
  // before. The line stays until it is applied, so a second show() before the
  // first frame does not lose it. A failed read or a new action clears it.
  const line = pendingScrollLine;
  const top = line > 0 ? 0 : scrollToRestore(memory, key);
  // The place of this load, for the next refresh. It is set after the restore
  // above has read the place of the load before.
  memory = { key, scrollTop: 0, hunks, expanded: [], cursor: null };
  if (line > 0) {
    const shown = drawn;
    requestAnimationFrame(() => {
      if (view !== shown) return;
      shown.scrollToLine(line);
      pendingScrollLine = 0;
    });
  }
  if (top > 0) {
    const shown = drawn;
    pendingScroll = top;
    // The editors need their first layout before they can scroll. A newer view
    // makes this one stale.
    requestAnimationFrame(() => {
      if (view !== shown) return;
      shown.setScrollTop(top);
      pendingScroll = undefined;
    });
  }
}

// Older versions kept some settings in the browser storage. They move into
// diffy.toml once (A-02). The storage can fail (it is blocked): a read then
// gives null, and nothing moves.
function readPref(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function removePref(key: string): void {
  try {
    window.localStorage.removeItem(key);
  } catch {
    // Nothing to remove.
  }
}

// The settings are in diffy.toml, and Rust writes the file (A-02). A change
// that Rust refuses, or a file that cannot be written, shows in the status bar.
const settingsStatus = document.getElementById("settings-status");
function showSettingsMessage(text: string): void {
  if (!settingsStatus) return;
  settingsStatus.textContent = text;
  settingsStatus.hidden = text === "";
}

// The settings as Rust last saved them. The Settings page shows these.
let currentSettings: Settings = { ...DEFAULT_SETTINGS };

/** Save `change`. A refused change goes to `onError` (a field of the Settings
 * dialog), or to the status bar. It gives true when Rust saved the change. */
function saveSetting(
  change: Partial<Settings>,
  onError: (message: string) => void = showSettingsMessage,
): Promise<boolean> {
  return invoke<unknown>("change_settings", { change })
    .then((answer) => {
      const view = readSettingsView(answer);
      currentSettings = view.settings;
      showSettingsMessage(view.warnings.join(" "));
      return true;
    })
    .catch((e: unknown) => {
      onError(String(e));
      return false;
    });
}

// The marks inside a changed line (C-04). Rust finds them for the open
// comparison. The mode is a setting (A-02).
let intralineMode: IntralineMode = DEFAULT_SETTINGS.intraline;
const intralineSelect = document.getElementById("intraline-mode") as HTMLSelectElement | null;
function showIntralineMode(): void {
  if (intralineSelect) intralineSelect.value = intralineMode;
}
showIntralineMode();
let intralineRequest = 0;

function showIntraline(): void {
  const shown = view;
  if (!shown) return;
  const request = ++intralineRequest;
  const revision = readRevision;
  invoke<LineMarks[] | null>("intraline_marks", { mode: intralineMode })
    .then((marks) => {
      // A newer request, another view, or a comparison that changed meanwhile
      // (a swap, an encoding or a forwarded input) makes this answer stale.
      if (request === intralineRequest && shown === view && revision === readRevision) {
        shown.setIntraline(marks ?? []);
      }
    })
    .catch(() => {
      // The marks are a hint: the comparison stays readable without them.
    });
}

intralineSelect?.addEventListener("change", () => {
  markCustom();
  intralineMode = parseMode(intralineSelect.value);
  void saveSetting({ intraline: intralineMode }, sayInSettings);
  showIntraline();
});

// The wrap of long lines, a setting too. Its keys turn it off and on again as it was.
let wrapChosen: WrapMode = "always";
const wrapSelect = document.getElementById("wrap-mode") as HTMLSelectElement | null;
wrapSelect?.addEventListener("change", () => {
  setWrap(parseWrap(wrapSelect.value));
  void saveSetting({ wrap: wrapMode }, sayInSettings);
});

const wrapIndentBox = document.getElementById("wrap-indent") as HTMLInputElement | null;
wrapIndentBox?.addEventListener("change", () => {
  setWrap(wrapMode, wrapIndentBox.checked);
  void saveSetting({ wrap_indent: wrapIndent }, sayInSettings);
});

/** Show the open file again with the new wrap, at the same line. */
function setWrap(mode: WrapMode, indent = wrapIndent): void {
  if (wrapSelect) wrapSelect.value = mode;
  if (wrapIndentBox) {
    wrapIndentBox.checked = indent;
    wrapIndentBox.disabled = mode === "never";
  }
  if (mode !== "never") wrapChosen = mode;
  if (mode === wrapMode && indent === wrapIndent) return;
  wrapMode = mode;
  wrapIndent = indent;
  redrawView();
}

// The tabs (Q25): one for each comparison or review session. Rust keeps the state
// of each tab and swaps it on a switch; the page only lists the tabs, and reads the
// comparison and the file list again after a switch.
interface TabInfo {
  id: number;
  title: string;
  active: boolean;
}
interface TabsReply {
  tabs: TabInfo[];
}
const tabList = document.getElementById("tablist");
// Each list of the tabs has a number: an older reply never overwrites a newer one,
// so the active mark, and the tab that Close tab closes, are never from an old reply.
let tabsRequest = 0;
let renderedTabs = "";
const tabStrip = document.getElementById("tabs");
const tabNew = document.getElementById("tab-new");
const tabClose = document.getElementById("tab-close");
let activeTab: number | undefined;

function renderTabs(reply: TabsReply): void {
  if (!tabList || !Array.isArray(reply.tabs)) return;
  const before = activeTab;
  activeTab = reply.tabs.find((t) => t.active)?.id;
  // A message about a session belongs to the tab that was active.
  if (before !== undefined && before !== activeTab) saySession("");
  // The same tabs again (each comparison that is shown asks): leave the buttons
  // alone, so the focus of a keyboard user stays where it is.
  const same = JSON.stringify(reply.tabs);
  if (same === renderedTabs) return;
  renderedTabs = same;
  // One comparison needs no strip. Its close button can have the focus.
  const lost = reply.tabs.length < 2 && tabStrip?.contains?.(document.activeElement) === true;
  if (tabStrip) tabStrip.hidden = reply.tabs.length < 2;
  if (lost) moreOpen?.focus();
  const focused = (document.activeElement as HTMLElement | null)?.dataset["tabId"];
  tabList.replaceChildren(
    ...reply.tabs.map((t) => {
      const tab = document.createElement("button");
      tab.type = "button";
      tab.className = t.active ? "tab active" : "tab";
      tab.setAttribute("role", "tab");
      tab.setAttribute("aria-selected", String(t.active));
      tab.tabIndex = t.active ? 0 : -1;
      tab.textContent = visibleName(t.title);
      tab.title = visibleName(t.title);
      tab.dataset["tabId"] = String(t.id);
      tab.addEventListener("click", () => switchTab(t.id));
      return tab;
    }),
  );
  // A tab that had the focus keeps it after the strip is drawn again.
  if (focused !== undefined) {
    tabList.querySelector<HTMLElement>(`[data-tab-id="${focused}"]`)?.focus();
  }
}

// Arrow keys move the focus between the tabs (the tablist pattern of ARIA).
tabList?.addEventListener("keydown", (e) => {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End")
    return;
  const tabs = Array.from(tabList.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
  const at = tabs.indexOf(document.activeElement as HTMLButtonElement);
  if (at < 0) return;
  const next =
    e.key === "Home"
      ? 0
      : e.key === "End"
        ? tabs.length - 1
        : (at + (e.key === "ArrowRight" ? 1 : -1) + tabs.length) % tabs.length;
  tabs[next]?.focus();
  e.preventDefault();
});

function refreshTabs(): void {
  const request = ++tabsRequest;
  invoke<TabsReply>("list_tabs")
    .then((reply) => {
      if (request === tabsRequest) renderTabs(reply);
    })
    .catch(fail);
}

function tabChanged(reply: TabsReply): void {
  // The answer of a switch is the newest state: a list asked for before is stale now.
  tabsRequest++;
  renderTabs(reply);
  // The search for renames of the tab that went away is over.
  stopRenameSearch();
  inputChanged();
}

function switchTab(id: number): void {
  // The tab that is active already: nothing to read again, and the selection stays.
  if (id === activeTab || !mayReplace()) return;
  changeComparison(() => invoke<TabsReply>("select_tab", { id }), tabChanged);
}
function closeTab(id: number): void {
  changeComparison(
    () => invoke<TabsReply>("close_tab", { id }),
    (reply) => {
      // The text of a finding belongs to the comparison that went away.
      endEdit(true);
      if (findingNotes) findingNotes.value = "";
      tabChanged(reply);
    },
  );
}
function newTab(): void {
  if (!mayReplace()) return;
  changeComparison(
    () => invoke<TabsReply>("new_tab"),
    (reply) => {
      focusNext = true;
      tabChanged(reply);
    },
  );
}
tabNew?.addEventListener("click", () => {
  // The start screen shows already: a second empty tab would add nothing.
  if (startBox && !startBox.hidden) focusContent();
  else newTab();
});
// Closing drops a finding that is not saved, so it takes a second press.
const dropFindingConfirm = new Confirm();
const DROP_FINDING = "The finding is not saved. Close again to drop it.";

/** The question of the first close is over: the next close asks again. */
function keepFinding(): void {
  holdClose();
  dropFindingConfirm.disarm();
  if (reviewStatus?.textContent === DROP_FINDING) say("");
}

/** Nothing would be lost, or the person presses close again. The first press shows the
 * finding, which can be on another file. */
function mayDropFinding(ofWindow = false): boolean {
  // A finding that is on its way to Rust is not lost, and it needs its comparison. A window
  // must close also when Rust does not answer.
  if (savingFinding && !ofWindow) return false;
  if (!composing || !unsavedFinding()) return true;
  // The file of the finding can still be on its way, and then no comparison closes.
  if (comparisonChangePending && !ofWindow) return false;
  // Only a person who still sees the question can answer it.
  if (reviewStatus?.textContent !== DROP_FINDING) dropFindingConfirm.disarm();
  const press = dropFindingConfirm.press(0, performance.now());
  if (press === "confirm") return true;
  if (press === "arm") {
    showForm(goToForm);
    say(DROP_FINDING, true);
  }
  return false;
}

/** Open the file of the form when another one is open, and then do `shown`. */
function showForm(shown: () => void): void {
  if (!composing) return;
  if (writes()) shown();
  else if (!comparisonChangePending) {
    openFile(composing.path, undefined, shown);
    revealFile(composing.path);
  }
}

/** Scroll to the form of the finding, which is below its last line. */
function goToForm(): void {
  if (!composing || !writes()) return;
  view?.goToLine(reviewSide() === "base" ? "left" : "right", composing.lines.end);
}

// Closes the tab that is active; the last tab is emptied, not removed.
for (const button of [tabClose, document.getElementById("comparison-close")]) {
  button?.addEventListener("click", () => {
    if (activeTab !== undefined && mayDropFinding()) closeTab(activeTab);
  });
}

// The close of the window drops it too. Rust asks here while there is such a finding.
let closeHeld = false;
function holdClose(): void {
  const unsaved = unsavedFinding();
  if (unsaved === closeHeld) return;
  closeHeld = unsaved;
  invoke("hold_close", { unsaved }).catch(fail);
}
listen("diffy-close-asked", () => {
  const close = mayDropFinding(true);
  // A page such as Settings would cover the question.
  if (!close)
    for (const d of document.querySelectorAll<HTMLDialogElement>("dialog[open]")) d.close();
  invoke("answer_close", { close }).catch(fail);
}).catch(fail);

// A forwarded input opens in a tab of its own: the strip is listed again.
listen("diffy-tabs-changed", refreshTabs).catch(fail);
refreshTabs();

// The line of the caret, for a screen reader (Q85): a polite live region.
const caretStatus = document.getElementById("caret-status");
setCaretAnnouncer((text) => {
  if (!caretStatus) return;
  // The same text twice is not announced again by every screen reader: clear it
  // first, then write it.
  caretStatus.textContent = "";
  setTimeout(() => {
    caretStatus.textContent = text;
  }, 30);
});

function fail(e: unknown, what = "the comparison"): void {
  pendingScrollLine = 0;
  setStatus(`Diffy could not load ${what}: ${String(e)}`);
}

// The two versions that the open repository compares, or null without a repository. Rust
// resolves a name to a commit and lists the changed files; the page sends what was chosen.
let sides: Sides | null = null;
const revStatus = document.getElementById("rev-status");
const revCancel = document.getElementById("rev-cancel") as HTMLButtonElement | null;
function sayRevisions(text: string): void {
  if (revStatus) revStatus.textContent = text;
}

const pickers = (["before", "after"] as const).map((side) => {
  const menu = document.getElementById(`${side}-version`) as HTMLDetailsElement | null;
  const picker =
    menu &&
    setUpVersionPicker(menu, {
      load: () => invoke<Versions | null>("list_versions"),
      choose: (choice) => chooseVersion(side, choice),
    });
  return { side, menu, picker };
});

function chooseVersion(side: "before" | "after", choice: Choice): void {
  const picker = pickers.find((p) => p.side === side)?.picker;
  const uncommitted = choice.kind === "uncommitted";
  if (!mayReplace(() => picker?.close())) return;
  changeComparison(
    () =>
      uncommitted
        ? invoke<Sides>("compare_worktree")
        : invoke<Sides>("choose_version", { side, choice }),
    (next) => {
      picker?.close();
      stopRenameSearch();
      sayRevisions("");
      inputChanged(next);
      if (isFrozen(next)) startRenameSearch();
    },
    (e) => picker?.refuse(String(e)),
  );
}

/** The project, its two versions, and what the bar of the file says about a side. */
function showSides(): void {
  if (projectName) {
    projectName.textContent = sides ? visibleName(sides.project) : "Diffy";
    projectName.title = projectName.textContent;
  }
  const branch = sides?.branch ?? null;
  if (projectBranch) {
    projectBranch.hidden = branch === null;
    projectBranch.title = visibleName(branch ?? "");
  }
  if (branchName) branchName.textContent = visibleName(branch ?? "");
  for (const { side, menu, picker } of pickers) {
    if (menu) menu.hidden = sides === null;
    if (sides) picker?.show(sides[side]);
    else picker?.close();
  }
  for (const [part, index] of [
    [sideBefore, 0],
    [sideAfter, 1],
  ] as const) {
    if (!part) continue;
    const label = last?.sides[index]?.label;
    // The picker of a repository names the version.
    part.hidden = sides !== null;
    part.textContent = sides ? "" : sourceText(label, last?.sides[1 - index]?.label);
    part.title = visibleName(label ?? "");
  }
  if (!fileNote) return;
  // An image or a binary file shows no text, so its bytes are not wrong.
  const plain = typeof last?.notice === "string";
  fileNote.textContent = noteText(last?.sides ?? [], sides !== null, !plain);
}

// The similarity rename search (Q67) runs in the background after the list shows.
// A newer search, a switch or a cancel makes an older answer stale.
let renameToken = 0;
// The search whose result line a later action took over (a check for new
// commits wrote there): its answer still does its work, but writes no text.
let renameLineTaken = 0;
function sayRename(token: number, text: string): void {
  if (renameLineTaken !== token) sayRevisions(text);
}
function stopRenameSearch(): void {
  renameToken++;
  if (revCancel) revCancel.hidden = true;
  renamedFile = undefined;
  renamedShown = undefined;
  renamedPaths.clear();
}
function startRenameSearch(): void {
  const token = ++renameToken;
  if (revCancel) revCancel.hidden = false;
  sayRevisions("Looking for renamed files...");
  invoke<RenameOutcome>("detect_renames")
    .then((o) => {
      if (token !== renameToken) return;
      if (revCancel) revCancel.hidden = true;
      sayRename(token, renameText(o));
      if (o.renames > 0 && !o.cancelled) {
        // The old path of a rename left the list and the new path changed its
        // kind: the open file may be one of them.
        // An open of the old path fails when Rust has the new list already.
        const open = selectedPath ?? fileOpenPath;
        renamedFile = o.paths.find((paths) => paths.includes(open))?.[1];
        renamedPaths = new Map(o.paths);
        if (composing) composing.renamed = renamedPaths.get(composing.path);
        followRename();
        openRenamedFile();
        refreshListing();
      }
    })
    .catch((e: unknown) => {
      if (token !== renameToken) return;
      if (revCancel) revCancel.hidden = true;
      sayRename(token, `The search for renames failed: ${String(e)}`);
    });
}

// The two folders of the active tab (FD-01), or null when it shows none. Rust
// owns the comparison and its view options.
let folders: (Listing & FolderInfo) | null = null;

interface LineOptions {
  whitespace: string;
  ignore_cr: boolean;
  ignore_blank_lines: boolean;
}

/** Show how the lines are compared: in the folders, in the open comparison, or with the
 * settings when nothing is open. */
function showLineOptions(o: LineOptions = folders ?? last ?? currentSettings): void {
  if (whitespaceSelect) whitespaceSelect.value = o.whitespace;
  if (ignoreCr) ignoreCr.checked = o.ignore_cr;
  if (ignoreBlank) ignoreBlank.checked = o.ignore_blank_lines;
}

const encodingSelectors = document.querySelectorAll<HTMLSelectElement>("select[data-side]");

/** If the encoding of a side is something to know or to change. Nearly each text is UTF-8. A
 * wrong one has invalid bytes, or it looks like a binary file. */
function encodingMatters(side: Side | undefined): boolean {
  // Only a text that Diffy read from bytes has an encoding to choose.
  if (side?.encoding_override == null || last?.images) return false;
  const changed = side.encoding !== "UTF-8" || side.encoding_override !== "";
  return changed || side.first_error !== null || typeof last?.notice === "string";
}
const swap = document.getElementById("swap") as HTMLButtonElement | null;

const startSwap = document.getElementById("start-swap") as HTMLButtonElement | null;
const projectButton = document.getElementById("open-project") as HTMLButtonElement | null;

function updateComparisonControls(): void {
  for (const { button, kind } of startButtons) {
    button.disabled = comparisonChangePending || (kind !== "paste" && choosing);
  }
  if (projectButton) projectButton.disabled = comparisonChangePending || choosing;
  if (startSwap) startSwap.disabled = choosing || chosenSide === undefined;
  if (swap) swap.disabled = comparisonChangePending;
  if (whitespaceSelect) whitespaceSelect.disabled = comparisonChangePending;
  if (ignoreCr) ignoreCr.disabled = comparisonChangePending;
  if (ignoreBlank) ignoreBlank.disabled = comparisonChangePending;
  updateProfileButtons();
  if (saveSessionButton) saveSessionButton.disabled = comparisonChangePending;
  updateSessionButtons();
  updateReviewControls();
  for (const control of document.querySelectorAll<HTMLButtonElement | HTMLInputElement>(
    "#files :is([data-path], [data-review])",
  )) {
    control.disabled = fileRowsOff();
  }
  for (const select of encodingSelectors) {
    const side = last?.sides[select.dataset["side"] === "left" ? 0 : 1];
    const chosen = side?.encoding_override ?? "";
    select.disabled = comparisonChangePending;
    const box = select.parentElement;
    if (box) box.hidden = !encodingMatters(side);
    // The closed control says which encoding Diffy found.
    const automatic = select.options[0];
    if (automatic) automatic.text = chosen === "" && side ? side.encoding : "Automatic";
    select.value = chosen;
  }
}

function startComparing(): void {
  comparing++;
  if (comparing > 1 || !status) return;
  comparingTimer = setTimeout(() => {
    comparingTimer = undefined;
    statusBeforeComparing = {
      text: status.textContent,
      quiet: status.dataset["quiet"] === "true",
    };
    // The bar shows it: a line at the bottom would move the comparison.
    setStatus(COMPARING, true);
    if (busy) busy.hidden = false;
  }, COMPARING_DELAY_MS);
}

/** End a read that `startComparing` began. A result or an error that the read
 * wrote stays. A read that wrote nothing puts back the status from before. */
function endComparing(): void {
  comparing = Math.max(0, comparing - 1);
  if (comparing > 0) return;
  clearTimeout(comparingTimer);
  comparingTimer = undefined;
  if (busy) busy.hidden = true;
  if (status?.textContent === COMPARING) {
    setStatus(statusBeforeComparing.text, statusBeforeComparing.quiet);
  }
}

function refreshComparison(): void {
  if (comparisonChangePending) {
    refreshAfterChange = true;
    updateComparisonControls();
    return;
  }
  const revision = ++readRevision;
  startComparing();
  load()
    .then((c) => {
      if (revision !== readRevision) return;
      showLoaded(c);
      // A tab that is selected again has its file open.
      if (c?.path && selectedPath === undefined) selectFile(c.path);
      openFirstFile();
    })
    .catch((e: unknown) => {
      if (revision !== readRevision) return;
      // The same input again: what the window shows is still its last good read.
      if (awaitingInput || nothingOpen === "failed") showFailed(String(e));
      else fail(e);
    })
    .finally(endComparing);
}

// The renderer and Rust must agree on which comparison a control changes.
// Do not send a second write before the first reply. A forwarded input may
// meanwhile replace Rust's snapshot; in that case read it again after the write.
function changeComparison<T>(
  change: () => Promise<T>,
  accept: (c: T) => void,
  reject: (e: unknown) => void = fail,
  complete: () => void = () => {},
): void {
  if (comparisonChangePending) return;
  beginComparisonChange();
  change()
    .then(accept)
    .catch(reject)
    .finally(() => {
      endComparing();
      endComparisonChange();
      complete();
    });
}

// The token of the newest open of a listed file, or 0 when none runs.
// While a file opens, the person can select another file (#509): the new open
// replaces the old one. Rust stores only the newest open, and the page drops
// the reply of each older one, so only the newest open ends the change.
let fileOpen = 0;
let fileOpenTokens = 0;
let fileOpenPath = "";
// True when an open of the running chain replaced another open. Then an older
// open may have stored its file in Rust before the newer select came.
let fileOpenReplaced = false;

/** The file rows are off during each change of the comparison, except a file
 * open, which a new select replaces. A forwarded input that waits for the end
 * of the open turns them off too, because it replaces the comparison. */
function fileRowsOff(): boolean {
  return comparisonChangePending && (fileOpen === 0 || refreshAfterChange);
}

/** Has the comparison the focus, and not the list or the bar? */
function comparisonHasFocus(): boolean {
  const active = document.activeElement;
  return ["app", "unified", "notice"].some((id) => document.getElementById(id)?.contains?.(active));
}

/** Open a file of the list: of the repository, or of the two folders (FD-02). The
 * file of a restored session has its line, and the page opens it by itself. `opened` runs
 * when the file shows. */
function openFile(path: string, restoredLine?: number, opened?: () => void): void {
  if (fileRowsOff()) return;
  const renamed = renamedPaths.get(path);
  path = renamed ?? path;
  // A second select of the file that opens does not start the same work again.
  if (fileOpen !== 0 && path === fileOpenPath) return;
  // A file that the person chooses now is newer than what the search for renames found.
  renamedFile = undefined;
  if (path !== renamedShown) renamedShown = renamed;
  const token = ++fileOpenTokens;
  fileOpenPath = path;
  fileOpenReplaced = fileOpen !== 0;
  // The form of a finding stays while its own file opens again.
  if (!(path === selectedPath && writes())) selectFile(undefined);
  // The token comes first: a row that goes off, also for a moment, loses the focus.
  const running = fileOpen !== 0;
  fileOpen = token;
  if (running) updateComparisonControls();
  else beginComparisonChange();
  let failed: unknown;
  let hasFailed = false;
  invoke<Comparison | null>(folders ? "open_folder_file" : "open_repository_file", { path })
    .then((c) => {
      if (fileOpen !== token || !c || refreshAfterChange) return;
      pendingScrollLine = restoredLine ?? 0;
      // The editors that had the focus go away: the new ones take it.
      // The list of a narrow window closes, so its focus goes to the file too.
      const covers = narrowWindow.matches && explorer?.contains?.(document.activeElement);
      const focused = comparisonHasFocus() || covers === true;
      setFilesOpen(false);
      show(c);
      clearMessageOfOtherFile(path);
      selectFile(path);
      if (focused && !reviewFocus()) (c.notice ? noticeBox : view)?.focus();
      // The editors get their size first: a line can come to the middle only then.
      if (opened)
        requestAnimationFrame(() => {
          if (path === selectedPath) opened();
        });
    })
    .catch((e: unknown) => {
      failed = e;
      hasFailed = true;
    })
    .finally(() => {
      if (fileOpen !== token) return;
      fileOpen = 0;
      // The open of a restored file came before the page showed the new input.
      const stale = fileOpenReplaced || restoredLine !== undefined;
      const readAgain = hasFailed && stale && !refreshAfterChange;
      endComparing();
      endComparisonChange();
      // Another file can open now instead.
      if (!hasFailed || fileOpen !== 0) return;
      fail(failed);
      if (!last) updateSurroundings();
      if (!readAgain) return;
      // Show what Rust holds now, and the error again over it.
      const revision = ++readRevision;
      load()
        .then((c) => {
          if (revision === readRevision) showLoaded(c);
        })
        .catch(() => undefined)
        .finally(() => {
          if (revision === readRevision) fail(failed);
        });
    });
}

/** Start a change of the comparison: the controls that write go off until
 * `endComparisonChange`. */
function beginComparisonChange(): void {
  comparisonChangePending = true;
  // A line that an earlier restore left must not scroll a comparison it was not for.
  pendingScrollLine = 0;
  readRevision++;
  updateComparisonControls();
  startComparing();
}

/** End a change that set `comparisonChangePending`. A new input or a live
 * refresh that came meanwhile waited for this: read it now. */
function endComparisonChange(): void {
  comparisonChangePending = false;
  if (refreshAfterChange) {
    refreshAfterChange = false;
    selectFile(undefined);
    refreshComparison();
    if (restoredFileWaits) refreshListing();
  } else if (liveRefreshAfterChange) {
    liveRefreshAfterChange = false;
    refreshComparison();
    refreshListing();
  } else if (restoredFileWaits) {
    refreshListing(false);
  }
  restoredFileWaits = false;
  updateComparisonControls();
  openRenamedFile();
  openFirstFile();
}

function showIfPresent(c: Comparison | null): void {
  if (c && !refreshAfterChange) show(c);
}

for (const select of encodingSelectors) {
  for (const { label, name } of LEGACY_ENCODINGS) {
    select.append(new Option(name, label));
  }
  select.addEventListener("change", () => {
    const input = { side: select.dataset["side"], label: select.value };
    changeComparison(() => invoke<Comparison | null>("select_encoding", input), showIfPresent);
  });
}
/** Change how the lines are compared (C-04, Q82). Rust keeps it with the open comparison
 * and returns the comparison again. It changes the view only. It is a setting too, so the
 * next comparison starts with it. */
function changeLines(
  command: string,
  input: Record<string, unknown>,
  setting: Partial<Settings>,
): void {
  markCustom();
  changeComparison(
    () => invoke<Comparison | null>(command, input),
    (c) => {
      void saveSetting(setting, sayInSettings);
      showIfPresent(c);
    },
    (e) => {
      showLineOptions();
      sayInSettings(String(e));
    },
  );
}

whitespaceSelect?.addEventListener("change", () => {
  const mode = whitespaceSelect.value;
  changeLines("select_whitespace", { mode }, { whitespace: mode });
});
ignoreCr?.addEventListener("change", () => {
  const ignore = ignoreCr.checked;
  changeLines("select_ignore_cr", { ignore }, { ignore_cr: ignore });
});
// Ignoring blank lines marks a hunk of blank lines only; the hunk stays for alignment.
ignoreBlank?.addEventListener("change", () => {
  const ignore = ignoreBlank.checked;
  changeLines("select_ignore_blank_lines", { ignore }, { ignore_blank_lines: ignore });
});
swap?.addEventListener("click", () => {
  changeComparison(
    () => invoke<Comparison | null>("swap_sides"),
    (c) => {
      showIfPresent(c);
      // The list says which version is on which side now, also with no open file.
      if (sides) refreshListing(false);
    },
  );
});

refreshComparison();

interface FileEntry {
  path: string;
  status: string;
  generated: boolean;
  reviewed: boolean;
}

interface Listing {
  files: FileEntry[];
  total: number;
  hidden: number;
  generated: number;
  /** Only a repository has reviewed files. */
  reviewed?: string[];
  /** The two versions of a repository. */
  sides?: Sides | null;
}

const explorer = document.getElementById("explorer");
const search = document.getElementById("search") as HTMLInputElement | null;
const generated = document.getElementById("generated") as HTMLInputElement | null;
const list = document.getElementById("files");
const counts = document.getElementById("counts");
// The files that the filter hides, without a search: it shows them.
const hiddenFiles = document.getElementById("hidden-files");

const progressBox = document.getElementById("progress");
const progressLabel = document.getElementById("progress-text");

const folderTools = document.getElementById("folder-tools");
const folderGitignore = document.getElementById("folder-gitignore") as HTMLInputElement | null;
const folderStop = document.getElementById("folder-stop") as HTMLButtonElement | null;
const folderAgain = document.getElementById("folder-again") as HTMLButtonElement | null;
const folderProgress = document.getElementById("folder-progress");
const folderStatus = document.getElementById("folder-status");
const reviewedLabel = document.getElementById("reviewed-filter-label");
// The counts of the listed files under each folder of two folders.
let folderCounts = new Map<string, Map<string, number>>();
let emptyFolders = new Map<string, string>();
// A map, because a file can have the name of a property, such as "constructor".
let folderNotes = new Map<string, string>();

// The options of the status filter that only two folders have.
let folderOptions: HTMLOptionElement[] = [];
// The option that only a repository has, while it is out of the filter.
let conflictOption: HTMLOptionElement | undefined;

/** Only two folders have the filter of their own statuses, and only a repository has merge
 * conflicts. It returns false when the filter was one that is gone: the list was made with
 * it, so the page must ask again. */
function offerFolderStatuses(offer: boolean): boolean {
  if (!statusFilter || offer === folderOptions.length > 0) return true;
  if (offer) {
    const conflict = statusFilter.value === "conflict";
    conflictOption = (Array.from(statusFilter.children) as HTMLOptionElement[]).find(
      ({ value }) => value === "conflict",
    );
    if (conflictOption) statusFilter.removeChild(conflictOption);
    if (conflict) statusFilter.value = "";
    folderOptions = FOLDER_STATUSES.map(([value, name]) => new Option(name, value));
    statusFilter.append(...folderOptions);
    return !conflict;
  }
  const chosen = FOLDER_STATUSES.some(([value]) => value === statusFilter.value);
  for (const option of folderOptions) statusFilter.removeChild(option);
  folderOptions = [];
  if (conflictOption) statusFilter.append(conflictOption);
  if (chosen) statusFilter.value = "";
  return !chosen;
}

/** Show the controls of two folders, or those of a repository. */
function renderFolders(info: (Listing & FolderInfo) | null): void {
  const changed = folders !== null || info !== null;
  folders = info;
  if (changed) showLineOptions();
  if (folderTools) folderTools.hidden = info === null;
  if (reviewedLabel) reviewedLabel.hidden = info !== null;
  listPane?.setAttribute("aria-label", info ? "Compared files" : "Changed files");
  folderCounts = countByFolder(info?.files ?? []);
  folderNotes = new Map(Object.entries(info?.notes ?? {}));
  emptyFolders = new Map((info?.folders ?? []).map((f) => [f.path, f.status]));
  if (!info) return;
  const running = isRunning(info);
  if (folderGitignore) folderGitignore.checked = info.gitignore;
  // The button that has the focus goes away: the other one takes its place.
  const focused = document.activeElement;
  const moves = focused !== null && (focused === folderStop || focused === folderAgain);
  if (folderStop) folderStop.hidden = !running;
  if (folderAgain) folderAgain.hidden = running;
  if (moves) (running ? folderStop : folderAgain)?.focus();
  if (folderProgress) folderProgress.textContent = progressText(info);
  // Only a new text is written, so a screen reader is not told the same again.
  const text = resultText(info);
  if (folderStatus && folderStatus.textContent !== text) folderStatus.textContent = text;
}

function folderCommand(command: string, args?: Record<string, unknown>): void {
  (args ? invoke(command, args) : invoke(command)).catch((e: unknown) => fail(e, "the folders"));
}
folderGitignore?.addEventListener("change", () => {
  folderCommand("set_folder_gitignore", { on: folderGitignore.checked });
});
folderStop?.addEventListener("click", () => folderCommand("stop_folder_comparison"));
// The open file is read again too, when the new list is there.
let openAgain = false;
folderAgain?.addEventListener("click", () => {
  openAgain = selectedPath !== undefined;
  // A list that is on its way is the old one.
  listingRequest++;
  folderCommand("compare_folders_again");
});

function openFileAgain(info: FolderInfo): void {
  if (!openAgain || isRunning(info)) return;
  openAgain = false;
  if (info.state.kind === "done" && selectedPath !== undefined) openFile(selectedPath);
}

/** The file that a new input shows by itself: the first one with a difference that is not
 * reviewed. None when a session has its own file. */
function firstFile(): FileEntry | undefined {
  if (!firstFileWaits || nothingOpen !== "list" || !listing) return undefined;
  if (folders && (folders.state.kind !== "done" || folders.restored)) return undefined;
  return listedFiles().find((f) => !reviewedPaths.has(f.path) && hasDifference(f.status));
}

/** With an empty list it waits for the first change. */
function openFirstFile(): void {
  if (comparisonChangePending) return;
  const first = firstFile();
  if (listing && listing.total > 0 && nothingOpen === "list") {
    // A list of reviewed files has none, and the person chooses.
    if (!folders || !isRunning(folders)) firstFileWaits = false;
  }
  if (!first) return;
  openFile(first.path);
  revealFile(first.path);
}

// The new path of the open file, which the search for renames found.
let renamedFile: string | undefined;
// The list with the new path is on its way, and shows its row.
let renamedShown: string | undefined;
// The new paths by the old ones, while the list on the page still has the old ones.
let renamedPaths = new Map<string, string>();

/** Show the open file again as the renamed file that it is now. */
function openRenamedFile(): void {
  if (renamedFile === undefined || fileRowsOff()) return;
  // This file is on its way already, perhaps from before the search ended.
  if (fileOpen !== 0 && fileOpenPath === renamedFile) return;
  const path = renamedFile;
  const moves = composing !== undefined && writes() && composing.path !== path;
  // A finding that is on its way to Rust keeps its path.
  if (moves && savingFinding) return;
  renamedFile = undefined;
  renamedShown = path;
  // A saved finding stays at the old path, and so does a form without a change.
  if (moves && editing && !unsavedFinding()) {
    if (typeof reviewFocus() === "object") focusNext = true;
    leaveForm();
  }
  // A text that is not saved moves to the new path.
  if (moves && composing) {
    composing = { ...composing, path };
    selectFile(path);
  }
  openFile(path);
}

/** Open the file of a restored session, once the folders are compared. Rust keeps it
 * with the tab until a file is open. */
function openRestoredFile(info: FolderInfo): void {
  if (!info.restored || info.state.kind !== "done") return;
  if (fileOpen !== 0 || selectedPath !== undefined) return;
  if (comparisonChangePending) {
    restoredFileWaits = true;
    return;
  }
  openFile(info.restored.path, info.restored.line);
}

function renderListing(l: Listing): void {
  if (!explorer || !list) return;
  explorer.hidden = false;
  if (counts) {
    counts.textContent = `${String(l.files.length)} of ${String(l.total)} files`;
    // A search says how many files it found. Without one the list says enough.
    counts.dataset["quiet"] = String(l.hidden === 0 || !search?.value);
  }
  if (hiddenFiles) {
    const offered = l.hidden > 0 && !search?.value;
    // The button goes away with the focus.
    if (!offered && document.activeElement === hiddenFiles) list.focus({ preventScroll: true });
    hiddenFiles.hidden = !offered;
    hiddenFiles.textContent = `${String(l.hidden)} hidden ${l.hidden === 1 ? "file" : "files"}`;
  }
  // A filter can hide the file that is selected. Say so, so the person is not
  // left with a selection that is not in the list.
  if (selectedPath !== undefined && selected) {
    const listed = l.files.some((f) => f.path === selectedPath);
    selected.textContent = `Selected: ${visibleName(selectedPath)}${listed ? "" : " (not in the list: a filter hides it)"}`;
  }
  listFiles = l.files;
  reviewedPaths = new Set(l.reviewed);
  if (progressBox) progressBox.hidden = folders !== null || l.total === 0;
  if (progressLabel) {
    progressLabel.textContent = `${String(reviewedPaths.size)} of ${String(l.total)} reviewed`;
  }
  progressBox?.style.setProperty(
    "--progress",
    `${String((100 * reviewedPaths.size) / Math.max(l.total, 1))}%`,
  );
  // The files can have other lines now. The numbers stay until the new ones are there.
  countsWanted = new Set();
  countsRound++;
  // Two folders are a tree. A repository has one heading for each folder.
  listTree = folders ? buildTree(l.files, (f) => f.path, [...emptyFolders.keys()]) : undefined;
  replaceRows();
  updateReviewControls();
}

/** The same row in two lists: a heading, or a file below its heading. */
const rowKey = (r: Row<FileEntry>): string =>
  r.kind === "folder" ? r.path : `${r.group}\0${r.item.path}`;

/** Make the rows again. The rows in view stay where they are, also when rows come or go
 * above them. At the top, the list stays at the top. */
function replaceRows(): void {
  const before = listRows;
  const focused = focusedEntry();
  listRows = makeRows();
  // The findings have the same pane, and the scroll is theirs while they show.
  if (list && explorer && !findingsShown && rowHeight > 0 && explorer.scrollTop > 0) {
    const listTop = list.getBoundingClientRect().top;
    const viewTop = search?.getBoundingClientRect().bottom ?? 0;
    const first = Math.max(0, Math.ceil((viewTop - listTop) / rowHeight));
    const moved = rowsMoved(before.map(rowKey), listRows.map(rowKey), first) * rowHeight;
    // The pane cannot scroll to rows that the list does not hold yet.
    if (moved > 0) list.style.paddingBottom = `${String(listRows.length * rowHeight)}px`;
    explorer.scrollTop += moved;
  }
  drawRows(focused && entryAfterMark(focused, before));
}

// A file that gets its mark at its ring keeps its place while the pointer or the focus is in
// the list: a row must not go away below the pointer. By path, the mark of its place.
// Another comparison and another filter start without them.
const heldPlaces = new Map<string, boolean>();
let pointerInList = false;

function releasePlaces(): void {
  if (heldPlaces.size === 0) return;
  heldPlaces.clear();
  replaceRows();
}
// WebKit sends no leave event to the list when a new draw replaced the row below the pointer,
// so the page looks where the pointer goes.
function pointerMoved(inList: boolean): void {
  const left = pointerInList && !inList;
  pointerInList = inList;
  // A person at the keyboard has the focus in the list, and the pointer rests elsewhere.
  if (left) releasePlaces();
}
document.addEventListener("pointerover", (e) => {
  pointerMoved(explorer?.contains(e.target as Node | null) ?? false);
});
document.addEventListener("pointerleave", () => pointerMoved(false));
list?.addEventListener("focusout", () => {
  // A new draw takes the focused row out of the page and then gives the focus back.
  window.setTimeout(() => {
    if (!pointerInList && focusedEntry() === undefined) releasePlaces();
  }, 0);
});

/** The entry that gets the focus in the new rows. A file that the mark moved to or from the
 * reviewed files leaves its place, and a heading goes away with its last file. The entry
 * below then takes the focus. */
function entryAfterMark(focused: FocusedEntry, before: readonly Row<FileEntry>[]): FocusedEntry {
  const isFocused = (r: Row<FileEntry>) =>
    focused.attribute === "folder"
      ? r.kind === "folder" && r.path === focused.value
      : r.kind === "file" && r.item.path === focused.value;
  if (listTree) return focused;
  const from = before.findIndex(isFocused);
  const old = before[from];
  const now = new Set(listRows.map(rowKey));
  if (!old || now.has(rowKey(old))) return focused;
  const near = [...before.slice(from + 1), ...before.slice(0, from).reverse()];
  const next = near.find((r) => now.has(rowKey(r)));
  if (!next) return focused;
  return next.kind === "folder"
    ? { attribute: "folder", value: next.path }
    : { attribute: focused.attribute === "review" ? "review" : "path", value: next.item.path };
}

// The listed files as a tree, and as the rows that are open (#469). The page
// draws only the rows near the visible part of the explorer: a repository can
// have tens of thousands of changed files.
let listFiles: FileEntry[] = [];
// Each reviewed file, also one that a filter hides.
let reviewedPaths = new Set<string>();
let listTree: TreeFolder<FileEntry> | undefined;
function makeRows(closed: ReadonlySet<string> = closedFolders): Row<FileEntry>[] {
  if (listTree) return treeRows(listTree, closed);
  // A search or the filter of the reviewed files must show what it finds, not a closed heading.
  const apart = !search?.value && parseReviewed(reviewedFilter?.value ?? "") !== true;
  return groupedRows(
    listFiles,
    (f) => f.path,
    (f) => apart && (heldPlaces.get(f.path) ?? reviewedPaths.has(f.path)),
    closed,
  );
}
let listRows: Row<FileEntry>[] = [];
// The height of one row in pixels, measured on a drawn row. 0 until then.
let rowHeight = 0;
// The rows drawn above and below the visible part, so a short scroll shows rows at once.
const OVERSCAN = 20;
// One indent step of a row, as the folders of the tree had before.
const INDENT_PX = 14;

/** The content of a file row: the status and the name. */
function fileText({ item: f, name, folder, showsFolder }: FileRow<FileEntry>): HTMLElement[] {
  // The accessible name (fileRowName) holds the visible text (WCAG 2.5.3). The style
  // draws the status mark for the eye, so the mark is no part of that text.
  // The title has the full path, because the row can cut it.
  const mark = document.createElement("span");
  mark.className = "status-mark";
  mark.dataset["mark"] = statusMark(f.status);
  mark.dataset["status"] = f.status;
  const text = document.createElement("span");
  text.className = "file-name";
  text.textContent = visibleName(name);
  if (!showsFolder) return [mark, text];
  const place = document.createElement("span");
  place.className = "file-folder";
  // The space keeps the two words apart for a screen reader. The row does not draw it.
  place.textContent = ` ${visibleName(folder)}`;
  return [mark, text, place];
}

// The added and removed lines of the files that were drawn, by path. A file with no
// entry has no count, such as an image. Only a repository has them.
const lineCounts = new Map<string, { added: number; removed: number }>();
// The files that Rust was asked for since the last list.
let countsWanted = new Set<string>();
let countsRound = 0;
let countsTimer: number | undefined;
let countsRunning = false;
// The most files of one request (MAX_FILES in line_counts.rs).
const MAX_COUNTED = 200;

/** Ask for the counts of the rows that are drawn, after a scroll has come to rest. One
 * request runs at a time, so a long scroll makes no queue. */
function wantLineCounts(): void {
  if (folders || countsRunning) return;
  window.clearTimeout(countsTimer);
  countsTimer = window.setTimeout(readLineCounts, 60);
}

function readLineCounts(): void {
  if (!drawn || folders || countsRunning) return;
  const paths = listRows
    .slice(drawn.start, drawn.end)
    .flatMap((r) => (r.kind === "file" && !countsWanted.has(r.item.path) ? [r.item.path] : []))
    .slice(0, MAX_COUNTED);
  if (paths.length === 0) return;
  const round = countsRound;
  for (const path of paths) countsWanted.add(path);
  countsRunning = true;
  invoke<{ path: string; added: number; removed: number }[] | null>("line_counts", { paths })
    .catch(() => null)
    .then((counts) => {
      countsRunning = false;
      // An answer about the list before says nothing about this one.
      if (round === countsRound) {
        for (const path of paths) lineCounts.delete(path);
        for (const c of counts ?? []) lineCounts.set(c.path, c);
        updateRowFacts();
      }
      wantLineCounts();
    });
}

/** Write the facts into the rows that are drawn. The rows stay, so the focus does too. */
function updateRowFacts(): void {
  // Only the drawn rows: a list can have tens of thousands.
  const rows = new Map(
    drawn?.rows
      .slice(drawn.start, drawn.end)
      .flatMap((r) => (r.kind === "file" ? [[r.item.path, r] as const] : [])),
  );
  for (const item of Array.from(list?.children ?? [])) {
    const button = item.firstElementChild as HTMLElement | null;
    const row = rows.get(button?.dataset["path"] ?? "");
    const box = button?.lastElementChild;
    if (button && box && row) {
      showFacts(button, box, row.item, row.name, row.folder);
    }
  }
}

/** The number of findings and of changed lines at the end of a row. The style draws them
 * from the attributes, as it does the status mark: the accessible name says them in words. */
function showFacts(
  button: HTMLElement,
  box: Element,
  f: FileEntry,
  name: string,
  folder: string,
): void {
  const facts: RowFacts = folders
    ? {}
    : {
        ...lineCounts.get(f.path),
        findings: shownFindings.filter((x) => x.path === f.path && !x.resolved).length,
      };
  button.setAttribute("aria-label", fileRowName(f, visibleName(`${name} ${folder}`.trim()), facts));
  const parts = [
    ["findings", facts.findings, ""],
    ["added", facts.added, "+"],
    ["removed", facts.removed, "\u2212"],
  ] as const;
  box.replaceChildren(
    ...parts.flatMap(([kind, count, sign]) => {
      if (!count) return [];
      const part = document.createElement("span");
      part.className = `row-${kind}`;
      part.dataset["fact"] = `${sign}${String(count)}`;
      return [part];
    }),
  );
}

function fileButton(row: FileRow<FileEntry>): HTMLButtonElement {
  const { item: f, name, folder } = row;
  const button = document.createElement("button");
  button.type = "button";
  const facts = document.createElement("span");
  facts.className = "row-facts";
  button.append(...fileText(row), facts);
  showFacts(button, facts, f, name, folder);
  button.dataset["path"] = f.path;
  if (f.reviewed) button.classList.add("reviewed");
  const note = folderNotes.get(f.path);
  const path = visibleName(f.path);
  button.title = note === undefined ? path : `${path}\n${note}`;
  if (note !== undefined) button.setAttribute("aria-description", note);
  button.setAttribute("aria-current", String(f.path === selectedPath));
  button.disabled = fileRowsOff();
  button.addEventListener("click", () => openFile(f.path));
  return button;
}

/** The mark of a reviewed file, at the end of its row. */
function reviewedBox({ item: f, name, folder }: FileRow<FileEntry>): HTMLInputElement {
  const box = document.createElement("input");
  box.type = "checkbox";
  box.checked = reviewedPaths.has(f.path);
  box.disabled = fileRowsOff();
  box.dataset["review"] = f.path;
  box.setAttribute("aria-label", `Reviewed: ${visibleName(`${name} ${folder}`.trim())}`);
  box.addEventListener("change", () => {
    const mark = box.checked;
    const held = heldPlaces.has(f.path);
    if (!held) heldPlaces.set(f.path, !mark);
    void markFile(f.path, mark).then((done) => {
      if (done) return;
      box.checked = !mark;
      if (!held) heldPlaces.delete(f.path);
    });
  });
  return box;
}

function folderButton(row: FolderRow): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "folder";
  button.dataset["folder"] = row.path;
  button.setAttribute("aria-expanded", String(row.open));
  const files = `${String(row.count)} ${row.count === 1 ? "file" : "files"}`;
  const text = document.createElement("span");
  if (folders) {
    const empty = emptyFolders.get(row.path);
    const detail =
      empty === undefined
        ? countsText(folderCounts.get(row.path)).replace(/^(?=.)/, ": ")
        : `, ${statusName(empty).toLowerCase()}`;
    text.textContent = `${visibleName(row.name)}/ (${files}${detail})`;
    // The counts can be longer than the row.
    button.title = `${visibleName(row.path)}/ (${files}${detail})`;
    const mark = document.createElement("span");
    mark.setAttribute("aria-hidden", "true");
    mark.textContent = row.open ? "▾ " : "▸ ";
    button.append(mark, text);
  } else {
    button.classList.add("heading");
    // The last folder tells the headings apart, so a narrow row cuts the folders before it.
    const name = visibleName(row.name);
    const cut = Math.max(name.lastIndexOf("/"), 0);
    text.className = "folder-parents";
    text.textContent = name.slice(0, cut);
    const last = document.createElement("span");
    last.className = "folder-name";
    last.textContent = name.slice(cut);
    const count = document.createElement("span");
    count.className = "folder-count";
    // The style draws the number. The name of the button says it in words.
    count.dataset["fact"] = String(row.count);
    button.title = name;
    button.setAttribute("aria-label", `${name}, ${files}`);
    button.append(icon(row.open ? "down" : "right"), text, last, count);
  }
  button.addEventListener("click", () => {
    // Open at first: a reviewer should not have to hunt for the changes. A
    // folder that the person closed stays closed after a refresh.
    if (closedFolders.has(row.path)) closedFolders.delete(row.path);
    else closedFolders.add(row.path);
    listRows = makeRows();
    drawRows({ attribute: "folder", value: row.path });
  });
  return button;
}

function rowItem(row: Row<FileEntry>): HTMLLIElement {
  const li = document.createElement("li");
  // The list is flat: the level, the position and the size of each set tell
  // assistive technology the shape of the tree, also for the rows not drawn.
  li.setAttribute("aria-level", String(row.level));
  li.setAttribute("aria-posinset", String(row.posinset));
  li.setAttribute("aria-setsize", String(row.setsize));
  // The files below a heading start where it does.
  if (folders) li.style.paddingLeft = `${String((row.level - 1) * INDENT_PX)}px`;
  if (row.kind === "folder") li.append(folderButton(row));
  else {
    // The button of the file is always the first one. Two folders have no review.
    li.append(fileButton(row));
    if (!folders) li.append(reviewedBox(row));
  }
  return li;
}

// True while a draw puts the focus back on the entry that had it.
let restoringFocus = false;
// The rows drawn last, to skip a draw that would change nothing.
let drawn: { rows: Row<FileEntry>[]; start: number; end: number } | undefined;

/**
 * Make the list hold the rows from `start` up to `end`. With the same rows as
 * the last draw, the rows that stay are kept and only the ends change, so the
 * focused row stays in the page: assistive technology does not hear it again.
 */
function placeRows(list: HTMLElement, start: number, end: number): void {
  const old = drawn;
  drawn = { rows: listRows, start, end };
  if (!old || old.rows !== listRows || end <= old.start || start >= old.end) {
    list.replaceChildren(...listRows.slice(start, end).map(rowItem));
    return;
  }
  for (let i = old.start; i < start; i++) list.firstElementChild?.remove();
  for (let i = end; i < old.end; i++) list.lastElementChild?.remove();
  if (start < old.start) list.prepend(...listRows.slice(start, old.start).map(rowItem));
  if (end > old.end) list.append(...listRows.slice(old.end, end).map(rowItem));
}

/**
 * Draw the rows near the visible part of the explorer, between two spacers. A
 * refresh or a folder toggle (`follow`) scrolls back to the focused entry when
 * it is not drawn; a scroll by the person does not.
 */
function drawRows(focused = focusedEntry(), follow = true): void {
  if (!list || !explorer) return;
  wantLineCounts();
  const pane = explorer.getBoundingClientRect();
  const listTop = list.getBoundingClientRect().top - pane.top + explorer.scrollTop;
  const range = () =>
    rowWindow({
      scrollTop: explorer.scrollTop,
      viewport: explorer.clientHeight,
      listTop,
      rowHeight,
      total: listRows.length,
      overscan: OVERSCAN,
    });
  let { start, end } = range();
  if (drawn && drawn.rows === listRows && drawn.start === start && drawn.end === end) return;
  placeRows(list, start, end);
  // The CSS gives every row one height. Measure it on a drawn row: the first
  // draw, or a new text size, draws once more with the true height.
  const first = list.firstElementChild;
  const measured = first ? first.getBoundingClientRect().height : 0;
  if (measured > 0 && Math.abs(measured - rowHeight) > 0.5) {
    rowHeight = measured;
    ({ start, end } = range());
    placeRows(list, start, end);
  }
  list.style.paddingTop = `${String(start * rowHeight)}px`;
  list.style.paddingBottom = `${String((listRows.length - end) * rowHeight)}px`;
  if (!focused || restoreFocus(list, focused) || !follow) return;
  // The focused entry is not drawn: scroll to it, then put the focus back.
  const index = listRows.findIndex((r) =>
    focused.attribute === "folder"
      ? r.kind === "folder" && r.path === focused.value
      : r.kind === "file" && r.item.path === focused.value,
  );
  // A filter can take a file out of the list once it is reviewed.
  if (index < 0 && focused.attribute === "review") list.focus({ preventScroll: true });
  if (index < 0 || rowHeight <= 0) return;
  explorer.scrollTop = listTop + index * rowHeight - explorer.clientHeight / 2;
  drawRows(undefined, false);
  restoreFocus(list, focused);
}

/** Bring the row of a file into view. A closed folder above it opens. When a row
 * has the focus, this row takes it. */
function revealFile(path: string): void {
  if (!list || !explorer) return;
  if (findingsShown) {
    revealLater = path;
    return;
  }
  let opened = false;
  if (listTree) {
    for (let at = path.indexOf("/"); at >= 0; at = path.indexOf("/", at + 1)) {
      opened = closedFolders.delete(path.slice(0, at)) || opened;
    }
  } else {
    // The heading above the file is its folder or the reviewed files.
    const row = makeRows(new Set()).find((r) => r.kind === "file" && r.item.path === path);
    opened = row?.kind === "file" && closedFolders.delete(row.group);
  }
  const focused = focusedEntry() ? ({ attribute: "path", value: path } as const) : undefined;
  if (opened) {
    // The pane cannot scroll to rows that the list does not hold yet.
    listRows = makeRows();
    drawRows(undefined, false);
  }
  const index = listRows.findIndex((r) => r.kind === "file" && r.item.path === path);
  const top = index * rowHeight + list.getBoundingClientRect().top;
  if (index < 0) return;
  // The search stays above the rows that scroll.
  const pane = Math.max(
    explorer.getBoundingClientRect().top,
    search?.getBoundingClientRect().bottom || 0,
  );
  const bottom = explorer.getBoundingClientRect().top + explorer.clientHeight;
  const seen = top >= pane && top + rowHeight <= bottom;
  if (!seen) explorer.scrollTop += top - (pane + bottom) / 2;
  drawRows(undefined, false);
  restoreFocus(list, focused);
}

/** The files that the filters show, in the order of the list, also in closed folders. A
 * reviewed file counts at its place in its folder, so a mark does not move the next step. */
function listedFiles(): FileEntry[] {
  const open = new Set<string>();
  const rows = listTree
    ? treeRows(listTree, open)
    : groupedRows(
        listFiles,
        (f) => f.path,
        () => false,
        open,
      );
  return rows.flatMap((r) => (r.kind === "file" ? [r.item] : []));
}

/** Open the next or the previous file with a difference, in the order of the
 * tree. A file that is still opening is the one to go on from. */
function stepFile(step: 1 | -1): void {
  if (!explorer || explorer.hidden || fileRowsOff()) return;
  const files = listedFiles();
  const from = files.findIndex((f) => f.path === (selectedPath ?? fileOpenPath));
  let at = from >= 0 ? from + step : step > 0 ? 0 : files.length - 1;
  for (let f = files[at]; f && !hasDifference(f.status); f = files[at]) at += step;
  const next = files[at];
  if (next) {
    openFile(next.path);
    revealFile(next.path);
  } else {
    setStatus(`The list has no ${step > 0 ? "next" : "previous"} changed file.`);
  }
}

let drawPending = false;
function scheduleDraw(): void {
  if (drawPending) return;
  drawPending = true;
  requestAnimationFrame(() => {
    drawPending = false;
    // A scroll that takes the focused row out of the drawn rows moves the
    // focus to the list, not to the page. The pane does not scroll back.
    const focused = focusedEntry();
    drawRows(focused, false);
    if (focused && !list?.contains(document.activeElement)) list?.focus({ preventScroll: true });
  });
}
explorer?.addEventListener("scroll", scheduleDraw, { passive: true });
window.addEventListener("resize", scheduleDraw);
// The controls above the list change its place when they open or close.
if (explorer && typeof ResizeObserver !== "undefined") {
  const observer = new ResizeObserver(scheduleDraw);
  for (const child of Array.from(explorer.children)) observer.observe(child);
}

// A repository has two views on the left: its files and the findings of its review. They
// share the pane that scrolls, so each keeps its place.
const filesView = document.getElementById("files-view");
const findingsView = document.getElementById("findings-view");
const filesTab = document.getElementById("files-tab");
const findingsTab = document.getElementById("findings-tab");
const explorerTabs = document.getElementById("explorer-tabs");
let findingsShown = false;
let otherScroll = 0;
// The file to bring into view once the files show again.
let revealLater: string | undefined;

function showFindingsTab(findings: boolean): void {
  if (!explorer || findings === findingsShown) return;
  const scroll = explorer.scrollTop;
  findingsShown = findings;
  if (filesView) filesView.hidden = findings;
  if (findingsView) findingsView.hidden = !findings;
  for (const [tab, on] of [
    [filesTab, !findings],
    [findingsTab, findings],
  ] as const) {
    tab?.setAttribute("aria-selected", String(on));
    if (tab) tab.tabIndex = on ? 0 : -1;
  }
  explorer.scrollTop = otherScroll;
  otherScroll = scroll;
  if (findings) return;
  drawRows(undefined, false);
  if (revealLater !== undefined) revealFile(revealLater);
  revealLater = undefined;
}
filesTab?.addEventListener("click", () => showFindingsTab(false));
findingsTab?.addEventListener("click", () => showFindingsTab(true));
// With two tabs, each of these keys goes to one of them (the tablist pattern of ARIA).
explorerTabs?.addEventListener("keydown", (e) => {
  const other = e.key === "ArrowLeft" || e.key === "ArrowRight";
  if (!other && e.key !== "Home" && e.key !== "End") return;
  e.preventDefault();
  showFindingsTab(other ? !findingsShown : e.key === "End");
  (findingsShown ? findingsTab : filesTab)?.focus();
});

// A row that gets the focus by the keyboard comes into view, so the next rows are drawn.
list?.addEventListener("focusin", (e) => {
  if (restoringFocus) return;
  const row = (e.target as HTMLElement | null)?.closest?.("li");
  row?.scrollIntoView?.({ block: "nearest" });
});

// The folders that the person closed, by full path. The reviewed files are closed at first.
const closedFolders = new Set<string>([REVIEWED]);

/** An entry of the list that can have the focus: a file, its mark or a folder. */
interface FocusedEntry {
  attribute: "path" | "review" | "folder";
  value: string;
}

/** The entry that has the focus, if one has. */
function focusedEntry(): FocusedEntry | undefined {
  const data = (document.activeElement as HTMLElement | null | undefined)?.dataset;
  for (const attribute of ["path", "review", "folder"] as const) {
    const value = data?.[attribute];
    if (value !== undefined) return { attribute, value };
  }
  return undefined;
}

/**
 * A refresh builds the list again: put the focus back on the same entry. It
 * returns false when the entry is not drawn.
 */
function restoreFocus(list: HTMLElement, entry: FocusedEntry | undefined): boolean {
  if (!entry) return true;
  const all = list.querySelectorAll?.<HTMLElement>("[data-path],[data-review],[data-folder]") ?? [];
  for (const el of Array.from(all)) {
    if (el.dataset[entry.attribute] === entry.value) {
      // The same entry again, not a move of the person: no scroll to it.
      restoringFocus = true;
      el.focus({ preventScroll: true });
      restoringFocus = false;
      return true;
    }
  }
  return false;
}

const statusFilter = document.getElementById("status-filter") as HTMLSelectElement | null;
const reviewedFilter = document.getElementById("reviewed-filter") as HTMLSelectElement | null;

// The findings that no longer fit their file.
const outdatedLine = document.getElementById("findings-outdated");
let overviewRequest = 0;

function refreshOverview(): void {
  const request = ++overviewRequest;
  invoke<Overview | null>("review_overview")
    // Without a review database there is nothing to count yet.
    .catch(() => null)
    .then((o) => {
      if (request !== overviewRequest) return;
      // Only a new text is written, so a screen reader is not told the same again.
      const text = o ? outdatedText(o) : "";
      if (outdatedLine && outdatedLine.textContent !== text) outdatedLine.textContent = text;
    });
}

// The patterns of the user are a setting (A-02).
const globsInput = document.getElementById("globs") as HTMLTextAreaElement | null;
const globsStatus = document.getElementById("globs-status");
const globsError = document.getElementById("globs-error");

// Only the newest answer is shown: a slow older one must not replace it or
// clear a newer pattern error.
let listingRequest = 0;

// `overview` is false when only the view of the list changed (a search, a filter,
// a pattern): the review counts do not move, and they read each file with a
// reviewed mark or a finding.
function refreshListing(overview = true): void {
  const request = ++listingRequest;
  const input = {
    search: search?.value ?? "",
    show_generated: generated?.checked ?? false,
    generated_globs: parseGlobs(globsInput?.value ?? ""),
    status: parseStatus(statusFilter?.value ?? ""),
    reviewed: parseReviewed(reviewedFilter?.value ?? ""),
  };
  invoke<Listing | null>("repository_files", { input })
    .then(async (l) => {
      if (l || request !== listingRequest) return { l, info: null };
      const info = await invoke<(Listing & FolderInfo) | null>("folder_files", {
        input: { ...input, reviewed: null },
      });
      return { l: info, info };
    })
    .then(({ l, info }) => {
      if (request !== listingRequest) return;
      setGlobsMessage("");
      renderFolders(info);
      if (!offerFolderStatuses(info !== null)) {
        refreshListing(overview);
        return;
      }
      listing = l;
      sides = l?.sides ?? null;
      renamedPaths.clear();
      if (l) renderListing(l);
      // The active tab has no list: the one of another tab must not stay.
      else if (explorer) explorer.hidden = true;
      updateSurroundings();
      if (info) {
        openFileAgain(info);
        openRestoredFile(info);
      }
      if (renamedShown !== undefined) revealFile(renamedShown);
      renamedShown = undefined;
      openFirstFile();
      // The reviewed marks and the changed files moved: count again.
      if (overview) refreshOverview();
    })
    .catch((e: unknown) => {
      if (request !== listingRequest) return;
      const message = String(e);
      // A bad pattern keeps the last list and says which pattern to fix.
      // Another error is shown as any other error.
      if (isGlobError(message)) setGlobsMessage(message);
      else fail(e, "the changed files");
      if (listing === undefined) {
        // The files of the input before must not stay beside this one.
        listing = null;
        listFiles = [];
        listTree = undefined;
        listRows = [];
        renderFolders(null);
        if (list) drawRows();
        if (counts) counts.textContent = "";
        if (hiddenFiles) hiddenFiles.hidden = true;
        updateSurroundings();
      }
      // The versions have no pattern: they are right also without a list.
      invoke<Sides | null>("repository_sides")
        .catch(() => null)
        .then((now) => {
          if (request !== listingRequest) return;
          sides = now;
          updateSurroundings();
        })
        .catch(fail);
    });
}

function setGlobsMessage(message: string): void {
  if (globsStatus) globsStatus.textContent = message;
}

function filterList(): void {
  heldPlaces.clear();
  refreshListing(false);
}
search?.addEventListener("input", filterList);
generated?.addEventListener("change", () => {
  markCustom();
  filterList();
});
statusFilter?.addEventListener("change", filterList);
reviewedFilter?.addEventListener("change", filterList);
hiddenFiles?.addEventListener("click", () => {
  if (statusFilter) statusFilter.value = "";
  if (reviewedFilter) reviewedFilter.value = "";
  if (generated && !generated.checked && (listing?.generated ?? 0) > 0) {
    generated.checked = true;
    markCustom();
  }
  // A file under a closed heading would still be hidden, for example a reviewed one.
  // The tree of two folders has no reviewed files: their heading stays as it is.
  for (const heading of [...closedFolders])
    if (!listTree || heading !== REVIEWED) closedFolders.delete(heading);
  filterList();
});
// The list follows the box while the user types, after a short pause. The
// patterns are saved after the same pause.
let globsTimer: number | undefined;
globsInput?.addEventListener("input", () => {
  globsTypedByHand = true;
  markCustom();
  window.clearTimeout(globsTimer);
  globsTimer = window.setTimeout(() => {
    setFieldError(globsInput, globsError, "");
    void saveSetting({ generated_globs: parseGlobs(globsInput.value) }, (e) =>
      setFieldError(globsInput, globsError, e),
    );
    refreshListing(false);
  }, 400);
});
refreshListing();

// The theme follows the system until the person chooses one in the Settings (A-02).
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

function applyTheme(pref: ThemePreference): void {
  const root = document.documentElement;
  if (pref === "system") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", pref);
  const applied = setEditorTheme(resolveTheme(pref, systemDark.matches) === "dark");
  // The module script can run before the stylesheet is applied. Then the tokens
  // are empty and the editor theme was built from fallbacks: build it again
  // when the page has loaded, so the syntax colors keep their contrast on every
  // line background (issue 403).
  if (!applied && document.readyState !== "complete") {
    window.addEventListener("load", () => applyTheme(preference), { once: true });
  }
}

let preference: ThemePreference = DEFAULT_SETTINGS.theme;
applyTheme(preference);
systemDark.addEventListener("change", () => applyTheme(preference));

// A new input (from a second diffy, or a restored repository) replaces what is
// shown: the selection, the review and the findings start again.
function inputChanged(versions: Sides | null = null): void {
  // The project of the input before is not the one of this input.
  sides = versions;
  fileOpenPath = "";
  firstFileWaits = true;
  renamedFile = undefined;
  renamedShown = undefined;
  renamedPaths.clear();
  openAgain = false;
  // The list of the input before says nothing about this one.
  listing = undefined;
  lineCounts.clear();
  heldPlaces.clear();
  countsRound++;
  nothingOpen = undefined;
  awaitingInput = true;
  // The line of a session is not one of the new input.
  pendingScrollLine = 0;
  revealLater = undefined;
  selectFile(undefined);
  refreshComparison();
  refreshListing();
  reviewContext++;
  reviewKey = null;
  endEdit();
  composing = undefined;
  holdClose();
  renderFindings([]);
  updateExport();
  if (retryFindingsButton) retryFindingsButton.hidden = true;
  if (manualCopy) manualCopy.hidden = true;
  say("");
  refreshFindings();
}

revCancel?.addEventListener("click", () => {
  stopRenameSearch();
  invoke("cancel_renames").catch(fail);
  sayRevisions("The search for renames was stopped.");
});
// A second `diffy` forwards its input to this window. Rust reads it into a
// snapshot first, so the event only says "look again".
listen("diffy-changed", () => inputChanged()).catch(fail);
// The input of a second `diffy` did not open. What the window shows stays.
listen<string>("diffy-refused", ({ payload }) => setStatus(`Not opened: ${payload}`)).catch(fail);
// Two folders were compared further: the counts, or the result.
listen("diffy-folder-changed", () => refreshListing(false)).catch(fail);

// The review: reviewed files and findings. Rust validates each input and saves
// it, so the frontend only sends the text of the form.
interface Finding {
  id: number;
  path: string;
  start_line: number;
  end_line: number;
  severity: string;
  category: string;
  notes: string;
  resolved: boolean;
}

interface ReviewFindings {
  review_key: number;
  findings: Finding[];
}

const review = document.getElementById("review");
// Only a repository has a review. Each finding shows below its line (#652).
let reviewable = false;
function offerReview(offer: boolean): void {
  reviewable = offer;
  if (!offer) {
    endEdit();
    composing = undefined;
    holdClose();
    showFindingsTab(false);
  }
  if (explorerTabs) explorerTabs.hidden = !offer;
  filesView?.setAttribute("role", offer ? "tabpanel" : "group");
  updateReviewControls();
  showReview();
}

let shownFindings: Finding[] = [];
// The finding that the person writes: its file and its lines. It waits while another
// file is open.
// `text` is the file that the lines are from: a refresh can move them.
// Without a certain place, `lost` is true until the person selects lines again.
// `renamed` is the new path of its file, which the search for renames found.
let composing:
  | {
      path: string;
      lines: LineRange;
      text: string;
      lost?: boolean;
      renamed?: string | undefined;
    }
  | undefined;
const writes = (): boolean => composing !== undefined && composing.path === selectedPath;
/** A form that does not show can come back only under the new path of its file. */
function followRename(): void {
  if (!composing || composing.renamed === undefined || writes()) return;
  composing.path = composing.renamed;
  composing.renamed = undefined;
}
const findingForm = document.getElementById("finding-form") as HTMLFormElement | null;
const findingLines = document.getElementById("finding-lines");
const findingNotes = document.getElementById("f-notes") as HTMLTextAreaElement | null;
const findingFields = [
  findingNotes,
  ...["f-severity", "f-category"].map(
    (id) => document.getElementById(id) as HTMLSelectElement | null,
  ),
];
const deleteFindingButton = document.getElementById("f-delete") as HTMLButtonElement | null;
const deleteFindingConfirm = new Confirm();
let deleteFindingTimer: number | undefined;
// The saved finding that the form changes, its review, and what the form had before it.
let editing: { finding: Finding; key: number; before: string[] } | undefined;

const formValues = (): string[] => findingFields.map((field) => field?.value ?? "");
function fillForm(values: readonly string[]): void {
  findingFields.forEach((field, i) => {
    if (field) field.value = values[i] ?? "";
  });
}

/** If the form has something that Rust does not have. */
function unsavedFinding(): boolean {
  if (!composing) return false;
  if (!editing) return Boolean(findingNotes?.value.trim());
  const { notes, severity, category } = editing.finding;
  const saved = [notes, severity, category];
  return formValues().some((value, i) => value !== saved[i]);
}

/** The form is for a new finding again. It gets the text back that waited there. A change
 * of the notes that is not saved waits there too, unless the person drops it. */
function endEdit(drop = false): void {
  if (!editing) return;
  const { before, finding } = editing;
  const notes = findingNotes?.value ?? "";
  if (drop || notes === finding.notes || !notes) fillForm(before);
  else if (before[0]) fillForm([`${before[0]}\n\n${notes}`, ...before.slice(1)]);
  editing = undefined;
  disarmDeleteFinding();
}

/** False when the form has a text that is not saved: the person sees it first. */
function mayLeaveForm(): boolean {
  if (savingFinding) return false;
  if (!unsavedFinding()) return true;
  showForm(() => {
    goToForm();
    findingNotes?.focus({ preventScroll: true });
  });
  say("Save or cancel the finding first.", true);
  return false;
}

/** False when another comparison would drop the change of a saved finding. */
function mayReplace(uncover: () => void = () => {}): boolean {
  if (!editing || (!savingFinding && !unsavedFinding())) return true;
  // What covers the form gives the focus back when it closes, so it goes first.
  uncover();
  return mayLeaveForm();
}

/** Open the form with a saved finding, in the place of its card. */
function editFinding(finding: Finding): void {
  if (comparisonChangePending || reviewKey === null || !mayLeaveForm()) return;
  endEdit();
  editing = { finding, key: reviewKey, before: formValues() };
  fillForm([finding.notes, finding.severity, finding.category]);
  const lines = { start: finding.start_line, end: finding.end_line };
  composing = { path: finding.path, lines, text: reviewText() };
  openForm();
}

function disarmDeleteFinding(): void {
  window.clearTimeout(deleteFindingTimer);
  deleteFindingConfirm.disarm();
  if (deleteFindingButton) deleteFindingButton.textContent = "Delete";
}

// A delete needs a second press.
deleteFindingButton?.addEventListener("click", () => {
  if (!editing || !composing || savingFinding || comparisonChangePending) return;
  const { finding, key } = editing;
  const press = deleteFindingConfirm.press(finding.id, performance.now());
  if (press === "ignore") return;
  disarmDeleteFinding();
  if (press === "arm") {
    deleteFindingConfirm.press(finding.id, performance.now());
    deleteFindingButton.textContent = "Delete?";
    deleteFindingTimer = window.setTimeout(disarmDeleteFinding, 4000);
    say("Press Delete again to delete the finding.");
    return;
  }
  sendFinding("Finding deleted.", () =>
    invoke("delete_review_finding", { reviewKey: key, id: finding.id }),
  );
});
const newFinding = document.getElementById("finding-new") as HTMLButtonElement | null;
const reviewCards = document.getElementById("review-cards");

/** The side with the version that a review is about: the new one, also after a swap. */
const reviewSide = (): "base" | "head" => (last?.swapped ? "base" : "head");
const reviewText = (): string => last?.[reviewSide()] ?? "";

/** The open file changed under the form: its lines follow the selected text. */
function followLines(): void {
  // A saved finding stays at its lines.
  if (!composing || composing.lost || editing || !last || !writes()) return;
  // The file of the form can still be on its way.
  if (!last.sides.some((side) => side.label === composing?.path)) return;
  const text = reviewText();
  if (text === composing.text) return;
  const moved = movedLines(splitLines(composing.text), splitLines(text), composing.lines);
  composing = { ...composing, text, lines: moved ?? composing.lines, lost: !moved };
  if (!moved) say("The selected lines changed. Select them again.", true);
  updateReviewControls();
}

/** Show the findings of the open file at their lines, and the form of a new one. */
function showReview(): void {
  if (!reviewCards || !findingForm) return;
  // A card moves into the new view: the field that had the focus keeps it.
  const focused = keptFocus ?? reviewFocus();
  keptFocus = undefined;
  const cards: LineCard[] = [];
  if (reviewable && last) {
    for (const f of shownFindings) {
      if (f.path !== selectedPath || f.resolved) continue;
      // The form has its place.
      if (editing?.finding.id === f.id && writes()) continue;
      const actions = { edit: () => editFinding(f), resolve: () => resolveFinding(f) };
      cards.push({ line: f.end_line, node: findingCard(f, actions) });
    }
  }
  followLines();
  findingForm.hidden = !writes();
  if (deleteFindingButton) deleteFindingButton.hidden = !editing;
  if (composing && writes()) {
    if (findingLines) {
      findingLines.textContent = composing.lost ? "Lines changed" : linesText(composing.lines);
    }
    cards.push({ line: composing.lines.end, node: findingForm });
  }
  // A binary file or an image has no lines: the cards are below it.
  reviewCards.replaceChildren(...(view ? [] : cards.map((c) => c.node)));
  if (review) review.hidden = view !== undefined || cards.length === 0;
  const marks = { side: reviewSide(), cards, addAt: writeFinding };
  view?.setReview(canReview() ? marks : undefined);
  // Without its card the form waits in the page, with its text.
  if (!writes()) review?.insertBefore(findingForm, reviewCards);
  if (typeof focused === "string") {
    for (const { node } of cards) {
      node
        .querySelector<HTMLElement>(`[data-finding="${focused}"]`)
        ?.focus({ preventScroll: true });
    }
  } else focused?.focus({ preventScroll: true });
}

/** The control of a card that has the focus: a field of the form, or the finding whose
 * button it is, because each finding gets a new card. */
function reviewFocus(): HTMLElement | string | undefined {
  const active = document.activeElement as HTMLElement | null;
  if (!active) return undefined;
  return findingForm?.contains?.(active) ? active : active.dataset?.["finding"];
}
// The same, from before a view and its cards went away.
let keptFocus: HTMLElement | string | undefined;

/** Open the form of a new finding below its lines. A text that is there stays. */
function writeFinding(lines: LineRange): void {
  if (selectedPath === undefined || (editing && !mayLeaveForm())) return;
  endEdit();
  composing = { path: selectedPath, lines, text: reviewText(), renamed: renamedFile };
  openForm();
}

function openForm(): void {
  keepFinding();
  showReview();
  // The card brings itself into view when it gets the focus.
  findingNotes?.focus({ preventScroll: true });
  updateReviewControls();
}

function closeFinding(keepText = false): void {
  if (findingNotes && !keepText && !editing) findingNotes.value = "";
  leaveForm();
  if (view) view.focus();
  else focusContent();
  openRenamedFile();
}

/** Close the form. A change of a saved finding is dropped. */
function leaveForm(): void {
  endEdit(true);
  composing = undefined;
  keepFinding();
  showReview();
  updateReviewControls();
}

function resolveFinding(f: Finding): void {
  if (editing?.finding.id === f.id) {
    if (!mayLeaveForm()) return;
    leaveForm();
  }
  const path = selectedPath;
  invoke("resolve_finding", { id: f.id, resolved: !f.resolved })
    .then(() => {
      // Another file can be open by now.
      if (path === selectedPath) say(f.resolved ? "Finding reopened." : "Finding resolved.");
      // Its card goes away with the button that had the focus.
      if (document.activeElement?.getAttribute?.("data-finding") === String(f.id)) focusContent();
      refreshFindings();
    })
    .catch((e: unknown) => sayFailure(f.path, e));
}

newFinding?.addEventListener("click", () => {
  if (writes() && !composing?.lost && !editing) findingNotes?.focus();
  else writeFinding(view?.selectedLines(reviewSide()) ?? { start: 1, end: 1 });
});
document.getElementById("f-cancel")?.addEventListener("click", () => {
  // The fields of a finding that is on its way out are off until Rust replies.
  if (!editing || !savingFinding) closeFinding();
});
// A person who writes on did not want to drop the finding.
for (const field of findingFields) field?.addEventListener("input", keepFinding);
findingForm?.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented) return;
  e.stopPropagation();
  if (editing && !mayLeaveForm()) return;
  // The key is easy to press by mistake, so the text waits for the next finding.
  closeFinding(true);
});
const selected = document.getElementById("selected");
const markButton = document.getElementById("mark-reviewed") as HTMLButtonElement | null;
const markText = document.getElementById("mark-reviewed-text");
const markIcon = document.getElementById("mark-reviewed-icon");
const addButton = document.getElementById("f-add") as HTMLButtonElement | null;
const findingsList = document.getElementById("findings");
const findingsCount = document.getElementById("findings-count");
const noFindings = document.getElementById("findings-empty");
const resolvedBox = document.getElementById("findings-resolved") as HTMLDetailsElement | null;
const resolvedCount = document.getElementById("resolved-count");
const resolvedList = document.getElementById("resolved");
const copyButton = document.getElementById("copy-findings") as HTMLButtonElement | null;
const exportReviewButton = document.getElementById("export-review") as HTMLButtonElement | null;
const exportHtmlButton = document.getElementById("export-review-html") as HTMLButtonElement | null;
const retryFindingsButton = document.getElementById("retry-findings") as HTMLButtonElement | null;
const manualCopy = document.getElementById("manual-copy") as HTMLDivElement | null;
const manualCopyText = document.getElementById("manual-copy-text") as HTMLTextAreaElement | null;
const reviewStatus = document.getElementById("review-status");
let selectedPath: string | undefined;
let reviewKey: number | null = null;
let reviewContext = 0;
// An export of the review waits for the save dialog.
let exportBusy = false;

// The file that was open at the last message. None is set while a file opens: such a message
// belongs to the file that opens next, so that nobody misses it.
let messagePath: string | undefined;

/** Say the result of an action. The page shows most of them at their place, so the message
 * is for a screen reader only, unless `shown`. */
function say(message: string, shown = false): void {
  messagePath = selectedPath;
  if (!reviewStatus) return;
  reviewStatus.textContent = message;
  reviewStatus.dataset["quiet"] = String(!shown);
}

/** A message is about the file or the review as it was: it does not stay for the
 * next file. A failed load of the findings stays, beside its Retry. */
function clearMessageOfOtherFile(path: string): void {
  if (path === messagePath) return;
  const message = reviewStatus?.textContent ?? "";
  if (messagePath === undefined && message !== "") {
    messagePath = path;
    return;
  }
  if (!message.startsWith(LOAD_ERROR)) say("");
  if (manualCopy) manualCopy.hidden = true;
}

/** An action on a file failed. Another file can be open by now: then the message names its
 * own file, because an error must not get lost. */
function sayFailure(path: string, error: unknown): void {
  say(path === selectedPath ? String(error) : `${visibleName(path)}: ${String(error)}`, true);
}

function selectFile(path: string | undefined): void {
  selectedPath = path;
  followRename();
  if (selected)
    selected.textContent = path === undefined ? "Select a file." : `Selected: ${visibleName(path)}`;
  for (const row of Array.from(list?.querySelectorAll?.<HTMLElement>("[data-path]") ?? [])) {
    row.setAttribute("aria-current", String(row.dataset["path"] === path));
  }
  updateReviewControls();
  showReview();
}

/** Two folders have no review. */
function canReview(): boolean {
  return reviewable && selectedPath !== undefined && folders === null;
}

function updateReviewControls(): void {
  const disabled = !canReview() || comparisonChangePending;
  for (const button of [addButton, newFinding]) if (button) button.disabled = disabled;
  if (addButton && composing?.lost) addButton.disabled = true;
  if (newFinding) newFinding.hidden = !reviewable;
  if (!markButton) return;
  const marks = canReview() && !reviewedPaths.has(selectedPath ?? "");
  const next = nextToReview() !== undefined;
  const label = marks ? "Mark reviewed" : next ? "Next file" : "Reviewed";
  if (markText) markText.textContent = label;
  markIcon?.setAttribute("href", !marks && next ? "#i-next" : "#i-check");
  markButton.setAttribute("aria-label", label);
  markButton.title = marks
    ? next
      ? "Mark reviewed and open the next file"
      : label
    : next
      ? `${label} (${keysOf("next_to_review")})`
      : label;
  markButton.hidden = !reviewable || folders !== null;
  markButton.disabled = comparisonChangePending || (!marks && !next);
  // One filled button at a time, for the next step: Save finding, while the form is open.
  markButton.classList.toggle("primary", !writes());
}

function updateExport(): void {
  for (const button of [exportReviewButton, exportHtmlButton])
    if (button) button.disabled = reviewKey === null || exportBusy;
}

// The buttons of the open and of the resolved findings, to keep the focus when the lists are
// made new.
let findingButtons: HTMLButtonElement[][] = [];

function renderFindings(findings: Finding[]): void {
  shownFindings = findings;
  // The finding of the form can be resolved or gone by now. A change that is not saved stays.
  const edited = editing && findings.find(({ id }) => id === editing?.finding.id);
  if (editing && edited?.resolved !== false && !savingFinding && !unsavedFinding()) leaveForm();
  updateRowFacts();
  showReview();
  updateExport();
  const actions = { open: showFinding, toggle: resolveFinding };
  const open = findingGroups(
    findings.filter((f) => !f.resolved),
    actions,
  );
  const resolved = findingGroups(
    findings.filter((f) => f.resolved),
    actions,
  );
  const count = open.buttons.length / 2;
  if (copyButton) copyButton.hidden = count === 0;
  if (findingsCount) {
    findingsCount.textContent = String(count);
    findingsCount.hidden = count === 0;
  }
  // Before they are loaded, nobody knows.
  if (noFindings) noFindings.hidden = findings.length > 0 || reviewKey === null;
  if (resolvedBox) resolvedBox.hidden = resolved.buttons.length === 0;
  if (resolvedCount) resolvedCount.textContent = `${String(resolved.buttons.length / 2)} resolved`;
  const focused = document.activeElement as HTMLButtonElement | null;
  const places = findingButtons.map((buttons) => (focused ? buttons.indexOf(focused) : -1));
  findingsList?.replaceChildren(...open.groups);
  resolvedList?.replaceChildren(...resolved.groups);
  findingButtons = [open.buttons, resolved.buttons];
  places.forEach((place, group) => {
    if (place < 0) return;
    const buttons = findingButtons[group] ?? [];
    // The same button again, or the one that took its place in the group.
    const same = buttons.find((b) => b.dataset["row"] === focused?.dataset["row"]);
    (same ?? buttons[Math.min(place, buttons.length - 1)] ?? findingsTab)?.focus();
  });
}

/** Go to the lines of a finding, in the open file or in its own one. */
function showFinding(f: Finding): void {
  // In a narrow window the list lies over the comparison.
  if (f.path !== selectedPath) {
    openFile(f.path, undefined, () => goToFinding(f));
    return;
  }
  setFilesOpen(false);
  goToFinding(f);
}

function goToFinding(f: Finding): void {
  const result = view?.goToLine(reviewSide() === "base" ? "left" : "right", f.start_line);
  // An image has no lines, and a file can be shorter than when the finding was made.
  if (result === "outside") say("The file does not have these lines any more.", true);
  if (result !== "ok") focusContent();
}

let findingsRequest = 0;

/** The start of the message that a failed load of the findings shows. */
const LOAD_ERROR = "Could not load review findings:";

/** Two files or two texts took the place of a repository: its review goes away. */
function endReview(): void {
  findingsRequest++;
  reviewContext++;
  reviewKey = null;
  renderFindings([]);
  offerReview(false);
  if (retryFindingsButton) retryFindingsButton.hidden = true;
  say("");
}

/** Read the findings again. */
function refreshFindings(): void {
  // A finding was added or resolved: the counts move.
  refreshOverview();
  const request = ++findingsRequest;
  invoke<ReviewFindings | null>("review_findings")
    .then((result) => {
      if (request !== findingsRequest) return;
      if (result === null) {
        endReview();
        return;
      }
      const { review_key, findings } = result;
      reviewKey = review_key;
      offerReview(true);
      renderFindings(findings);
      if (retryFindingsButton) retryFindingsButton.hidden = true;
      if (manualCopy) manualCopy.hidden = true;
      if (manualCopyText) manualCopyText.value = "";
      // Clear only the message of an earlier failed load. A message about an action
      // ("Finding added.") stays: the reload that follows it must not wipe it.
      if (reviewStatus?.textContent?.startsWith(LOAD_ERROR)) say("");
    })
    .catch((e: unknown) => {
      if (request !== findingsRequest) return;
      offerReview(true);
      if (retryFindingsButton) retryFindingsButton.hidden = false;
      say(`${LOAD_ERROR} ${String(e)}`, true);
    });
}

retryFindingsButton?.addEventListener("click", () => {
  if (retryFindingsButton) retryFindingsButton.hidden = true;
  refreshFindings();
});

// The files whose mark is on its way to Rust.
const marking = new Set<string>();
/** Mark a file as reviewed or not. It gives false when the mark did not change. */
async function markFile(path: string, mark: boolean): Promise<boolean> {
  if (marking.has(path)) return false;
  marking.add(path);
  try {
    await invoke(mark ? "mark_file_reviewed" : "unmark_file_reviewed", { path });
    if (mark) reviewedPaths.add(path);
    else reviewedPaths.delete(path);
    updateReviewControls();
    // The button goes off with the last file.
    if (markButton?.disabled && document.activeElement === markButton) focusContent();
    // Another file can be open by now.
    if (path === selectedPath) say(mark ? "Marked as reviewed." : "Marked as not reviewed.");
    refreshListing();
    return true;
  } catch (e) {
    sayFailure(path, e);
    return false;
  } finally {
    marking.delete(path);
  }
}

// The one button of a review: it marks the open file and goes on to the next one.
markButton?.addEventListener("click", (e) => {
  // The second click of a double click would mark the next file too.
  if (comparisonChangePending || e.detail > 1) return;
  const path = selectedPath;
  if (path === undefined || reviewedPaths.has(path)) {
    openNext();
    return;
  }
  void markFile(path, true).then((done) => {
    if (done && path === selectedPath) openNext();
  });
});

/** The next listed file to review after the open one, and from the start of the list after
 * the last one. */
function nextToReview(): FileEntry | undefined {
  if (reviewKey === null || folders !== null) return undefined;
  const files = listedFiles();
  const from = files.findIndex((f) => f.path === (selectedPath ?? fileOpenPath));
  // The list can be older than the last mark.
  return [...files.slice(from + 1), ...files.slice(0, Math.max(from, 0))].find(
    (f) => !reviewedPaths.has(f.path),
  );
}

function openNext(): void {
  const next = nextToReview();
  if (!next || fileRowsOff()) return;
  // The button goes off while the file opens, and the next step is to read the file.
  focusNext = true;
  openFile(next.path);
  revealFile(next.path);
}

function stepReview(step: "mark" | "add" | "next"): boolean {
  // Two folders and two files have no review.
  if (reviewKey === null) return false;
  if (step === "add") newFinding?.click();
  else if (comparisonChangePending) return true;
  else if (step === "next") {
    if (nextToReview()) openNext();
    else say("The list has no other file to review.", true);
  } else if (selectedPath !== undefined) {
    void markFile(selectedPath, !reviewedPaths.has(selectedPath));
  }
  return true;
}

// A double click on Save finding must not add two.
let savingFinding = false;

/** Save or delete the finding of the form, and close it. */
function sendFinding(done: string, send: () => Promise<unknown>, edited?: Finding): void {
  savingFinding = true;
  // A finding that goes away takes no text any more.
  const deletes = editing !== undefined && !edited;
  for (const field of findingFields) if (field) field.disabled = deletes;
  const sent = composing;
  const changed = editing?.finding.id;
  const context = reviewContext;
  const path = sent?.path ?? "";
  send()
    .then(() => {
      // The cards have the old text until the findings are read again.
      if (context === reviewContext && changed !== undefined) {
        renderFindings(shownFindings.flatMap((f) => (f.id !== changed ? [f] : (edited ?? []))));
      }
      // Another file or another finding can be open by now: its text stays.
      if (composing === sent) {
        // What the person wrote after the save stays too.
        if (editing && edited) editing = { ...editing, finding: edited };
        if (edited && unsavedFinding()) keepFinding();
        else closeFinding();
      }
      if (path === selectedPath) say(done);
      refreshFindings();
    })
    .catch((e: unknown) => sayFailure(path, e))
    .finally(() => {
      savingFinding = false;
      for (const field of findingFields) if (field) field.disabled = false;
      openRenamedFile();
    });
}

findingForm?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!selectedPath || !composing || composing.lost || !writes()) return;
  if (comparisonChangePending || savingFinding) return;
  const [notes = "", severity = "", category = ""] = formValues();
  const text = { severity, category, notes };
  if (editing) {
    const { finding, key } = editing;
    sendFinding(
      "Finding saved.",
      () => invoke("edit_review_finding", { input: { review_key: key, id: finding.id, ...text } }),
      { ...finding, ...text },
    );
    return;
  }
  const { path, lines } = composing;
  const input = { path, start_line: lines.start, end_line: lines.end, ...text };
  sendFinding("Finding added.", () => invoke("add_review_finding", { input }));
});

function copyFindings(): void {
  if (reviewKey === null) return;
  const context = reviewContext;
  const key = reviewKey;
  const isCurrent = () => context === reviewContext && key === reviewKey;
  copyFindingMarkdown(
    () => invoke<string>("findings_markdown", { selection: { review_key: key, ids: null } }),
    writeClipboard,
    "No unresolved findings.",
    isCurrent,
  )
    .then((result) => {
      if (result === undefined || !isCurrent()) return;
      if (result.kind === "manual") {
        if (manualCopy) manualCopy.hidden = false;
        if (manualCopyText) manualCopyText.value = result.markdown;
        say("Clipboard access failed. Copy the text in Findings.", true);
        showFindingsTab(true);
        setFilesOpen(true);
        setFilesCollapsed(false);
        manualCopyText?.focus();
        manualCopyText?.select();
      } else {
        if (manualCopy) manualCopy.hidden = true;
        if (manualCopyText) manualCopyText.value = "";
        say(result.message, true);
      }
    })
    .catch((e: unknown) => {
      if (isCurrent()) say(String(e), true);
    });
}

copyButton?.addEventListener("click", copyFindings);

// Export the review as one Markdown file (E-01) or one HTML page (E-02). Rust
// makes the report and opens the save dialog: the page sends no path (Q87). A
// cancel changes nothing.
function exportReview(format: "markdown" | "html"): void {
  if (reviewKey === null || exportBusy) return;
  const context = reviewContext;
  const key = reviewKey;
  const isCurrent = () => context === reviewContext && key === reviewKey;
  exportBusy = true;
  updateExport();
  invoke<"saved" | "cancelled">("export_review", { reviewKey: key, format })
    .then((result) => {
      if (isCurrent() && result === "saved") say("The review is exported.", true);
    })
    .catch((e: unknown) => {
      if (isCurrent()) say(String(e), true);
    })
    .finally(() => {
      exportBusy = false;
      updateExport();
    });
}

exportReviewButton?.addEventListener("click", () => exportReview("markdown"));
exportHtmlButton?.addEventListener("click", () => exportReview("html"));

refreshFindings();

/** `chosen` is false for the view of the settings: a narrow window may then still
 * show one column. */
function setViewMode(unified: boolean, redraw = true, chosen = true): void {
  unifiedMode = unified;
  viewChosen = chosen;
  labelViewMode();
  if (redraw) redrawView();
}

/** Draw the comparison again in the other view: the place, the cursor and the focus stay. */
function redrawView(): void {
  if (!last) return;
  const focused = comparisonHasFocus();
  const cursor = view?.state().cursor;
  if (!last.notice && pendingScrollLine === 0) pendingScrollLine = view?.topLine() ?? 0;
  redrawLast();
  if (cursor) view?.setCursor(cursor);
  if (focused) view?.focus();
}

/** Settings say which view shows, also the one column of a narrow window. */
function labelViewMode(): void {
  const shown = isUnified() ? "unified" : "side_by_side";
  for (const radio of viewRadios) radio.checked = radio.value === shown;
  // The versions stand above their sides, also while no text is open.
  if (sidesBox) sidesBox.dataset["columns"] = isUnified() ? "one" : "two";
}

for (const radio of viewRadios) {
  radio.addEventListener("change", () => {
    const view = radio.value === "unified" ? "unified" : "side_by_side";
    setViewMode(view === "unified");
    void saveSetting({ view }, sayInSettings);
  });
}
narrowWindow.addEventListener("change", () => {
  labelViewMode();
  labelFilesToggle();
  // The list can go away with the focus: each width has its own state. A narrow window has
  // no edge to drag.
  if (filesShown() ? narrowWindow.matches && document.activeElement === listEdge : listHasFocus())
    filesToggle?.focus();
  if (last && drawnUnified !== isUnified()) redrawView();
});
filesToggle?.addEventListener("click", toggleFiles);
explorer?.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented || !narrowWindow.matches || !last) return;
  // The first Escape closes the open filter or the open export.
  if (e.target instanceof Element && e.target.closest("details.menu[open]")) return;
  setFilesOpen(false);
  filesToggle?.focus();
});

// The list must not cover a control that gets the focus (WCAG 2.4.11).
explorer?.addEventListener("focusout", (e) => {
  // The button closes the list by itself. The list does not cover it.
  if (e.relatedTarget === filesToggle) return;
  if (last && narrowWindow.matches && focusLeaves(explorer, e)) setFilesOpen(false);
});

// Saved sessions (C-08): Rust reads the paths of the open files and the files
// again on restore. The page sends a name and a view, and an id.
interface SavedEntry {
  id: number;
  name: string;
}

const saveSessionButton = document.getElementById("save-session") as HTMLButtonElement | null;
const sessionsDialog = document.getElementById("sessions-page") as HTMLDialogElement | null;
const sessionsOpen = document.getElementById("sessions-open");
const sessionList = document.getElementById("sessions");
const sessionsEmpty = document.getElementById("sessions-empty");
const sessionsMessage = document.getElementById("sessions-message");
const renameDialog = document.getElementById("rename") as HTMLDialogElement | null;
const renameForm = document.getElementById("rename-form") as HTMLFormElement | null;
const renameName = document.getElementById("rename-name") as HTMLInputElement | null;
const renameStatus = document.getElementById("rename-status");
const renameCancel = document.getElementById("rename-cancel");
const renameSave = document.getElementById("rename-save") as HTMLButtonElement | null;
const sessionStatus = document.getElementById("session-status");

/** The page of the sessions covers the messages of the window, so both say it. */
function saySession(message: string): void {
  if (sessionStatus) sessionStatus.textContent = message;
  if (sessionsMessage) sessionsMessage.textContent = message;
}

const SESSION_ACTIONS = { open: "Open", rename: "Rename", delete: "Delete" } as const;
type SessionAction = keyof typeof SESSION_ACTIONS;
interface SessionButton {
  entry: SavedEntry;
  action: SessionAction;
  button: HTMLButtonElement;
}
let sessionButtons: SessionButton[] = [];

function sessionRow(entry: SavedEntry): HTMLLIElement {
  const row = document.createElement("li");
  row.className = "row";
  const name = document.createElement("span");
  name.className = "row-name";
  name.textContent = visibleName(entry.name);
  row.append(name);
  for (const action of ["open", "rename", "delete"] as const) {
    const button = document.createElement("button");
    button.type = "button";
    if (action !== "open") button.className = "quiet";
    button.addEventListener("click", () => {
      if (action === "open") openSession(entry);
      else if (action === "rename") startRename(entry);
      else pressDelete(entry);
    });
    sessionButtons.push({ entry, action, button });
    row.append(button);
  }
  return row;
}

function focusSession(id: number, action: SessionAction): void {
  sessionButtons.find((b) => b.entry.id === id && b.action === action)?.button.focus();
}

function refreshSessions(): Promise<void> {
  return invoke<SavedEntry[]>("list_sessions")
    .then((entries) => {
      if (!sessionList) return;
      // The rows are new: the button that had the focus gets it back.
      const focused = sessionButtons.find((b) => b.button === document.activeElement);
      sessionButtons = [];
      sessionList.replaceChildren(...entries.map(sessionRow));
      sessionList.hidden = entries.length === 0;
      if (sessionsEmpty) sessionsEmpty.hidden = entries.length > 0;
      disarmDelete();
      if (focused) focusSession(focused.entry.id, focused.action);
    })
    .catch((e: unknown) => {
      // No data folder: there is no list, and the reason is shown once.
      saySession(String(e));
    });
}

sessionsOpen?.addEventListener("click", () => {
  if (!sessionsDialog || sessionsDialog.open) return;
  saySession("");
  void refreshSessions();
  sessionsDialog.showModal();
});
sessionsDialog?.addEventListener("close", () => disarmDelete(true));

// Rename: a small dialog, because the window may not show a browser prompt. Rust
// checks the name (1 to 100 characters) and says what is wrong.
// The id is taken when the dialog opens: a refresh of the list while it is open
// must not move the rename to another session.
let renameId: number | null = null;
let renaming = false;

function startRename(entry: SavedEntry): void {
  if (!renameDialog || renameDialog.open) return;
  disarmDelete(true);
  renameId = entry.id;
  // The stored name, exact: the row shows hidden characters as codes.
  if (renameName) renameName.value = entry.name;
  if (renameStatus) renameStatus.textContent = "";
  renameDialog.showModal();
  renameName?.select();
}
renameCancel?.addEventListener("click", () => renameDialog?.close());
renameDialog?.addEventListener("close", () => {
  renameId = null;
});
renameForm?.addEventListener("submit", (event) => {
  // Keep the dialog open until the name is accepted, so a message can show.
  event.preventDefault();
  const id = renameId;
  if (id === null || !Number.isInteger(id) || !renameName || renaming) return;
  renaming = true;
  if (renameSave) renameSave.disabled = true;
  // The field can change before the answer comes.
  const name = renameName.value;
  invoke("rename_session", { id, name })
    .then(() => {
      renameDialog?.close();
      saySession(`Renamed: ${visibleName(storedName(name))}`);
      return refreshSessions();
    })
    .catch((e: unknown) => {
      const message = String(e);
      if (message.includes("no such saved session")) {
        // Another window removed it: the list is stale, so show the true list.
        renameDialog?.close();
        saySession(`The session was not renamed: ${message}`);
        return refreshSessions();
      }
      if (renameStatus) renameStatus.textContent = message;
      renameName.focus();
    })
    .finally(() => {
      renaming = false;
      if (renameSave) renameSave.disabled = false;
    });
});

// A delete needs a second click on the same session, after a short pause
// (confirm.ts). A dialog is not used, because the window may not show one. The
// message line says what the button is waiting for, because a screen reader
// does not announce a new name on the focused button.
const deleteConfirm = new Confirm();
let deleteTimer: number | undefined;
let deleting = false;

function updateSessionButtons(): void {
  for (const { entry, action, button } of sessionButtons) {
    const armed = action === "delete" && deleteConfirm.armedId === entry.id;
    const text = armed ? "Press again to delete" : SESSION_ACTIONS[action];
    button.textContent = text;
    button.setAttribute("aria-label", `${text} ${visibleName(entry.name)}`);
    button.dataset["armed"] = String(armed);
    button.disabled =
      (action !== "rename" && comparisonChangePending) || (action === "delete" && deleting);
  }
}

function disarmDelete(announce = false): void {
  window.clearTimeout(deleteTimer);
  deleteTimer = undefined;
  const wasArmed = deleteConfirm.armedId !== undefined;
  deleteConfirm.disarm();
  updateSessionButtons();
  if (announce && wasArmed) saySession("Delete cancelled.");
}

function pressDelete({ id, name: stored }: SavedEntry): void {
  if (deleting) return;
  const press = deleteConfirm.press(id, performance.now());
  if (press === "ignore") return;
  const name = visibleName(stored);
  if (press === "arm") {
    window.clearTimeout(deleteTimer);
    deleteTimer = window.setTimeout(() => {
      disarmDelete(true);
    }, 4000);
    updateSessionButtons();
    saySession(`Press Delete again to delete: ${name}`);
    return;
  }
  const at = sessionButtons.findIndex((b) => b.entry.id === id);
  disarmDelete();
  deleting = true;
  updateSessionButtons();
  invoke("delete_session", { id })
    .then(() => {
      saySession(`Deleted: ${name}`);
      return refreshSessions();
    })
    .catch((e: unknown) => {
      saySession(`The session was not deleted: ${String(e)}`);
      return refreshSessions();
    })
    .finally(() => {
      deleting = false;
      updateSessionButtons();
      if (!sessionsDialog?.open) return;
      // The row is gone, or its button was off for a moment. The row that took its
      // place, or else the last one, gets the focus.
      const next = sessionButtons[at] ?? sessionButtons.filter((b) => b.action === "open").at(-1);
      (next?.button ?? document.getElementById("sessions-close"))?.focus();
    });
}

saveSessionButton?.addEventListener("click", () => {
  const [base, head] = last?.sides ?? [];
  if (comparisonChangePending) return;
  if (!listing && (!base || !head)) {
    saySession("The session was not saved: no comparison is open.");
    return;
  }
  const [from, to] = folders ? [folders.base, folders.head] : [base?.label, head?.label];
  // A repository can have no open file: its session has the name of the tab.
  const tab = tabList?.querySelector?.<HTMLElement>(".active")?.textContent ?? "";
  const file = folders ? null : last?.path;
  const name = sessionName(from ?? (tab || "Repository"), to ?? "", new Date(), file);
  invoke<number>("save_session", {
    input: {
      name,
      // The choice, not the one column of a narrow window.
      view: unifiedMode ? "unified" : "side",
      intraline: intralineMode,
      collapse: collapseMode,
      context_lines: contextLines,
      show_generated: generated?.checked ?? false,
      generated_globs: parseGlobs(globsInput?.value ?? ""),
      scroll_line: view?.topLine() ?? 0,
      search: folders ? (search?.value ?? "") : "",
      status: folders ? parseStatus(statusFilter?.value ?? "") : null,
    },
  })
    .then(() => {
      saySession(`Saved: ${visibleName(storedName(name))}`);
      return refreshSessions();
    })
    .catch((e: unknown) => saySession(`The session was not saved: ${String(e)}`));
});

function openSession({ id }: SavedEntry): void {
  disarmDelete();
  if (!mayReplace(() => sessionsDialog?.close())) return;
  changeComparison(
    () => invoke<Restore>("restore_session", { id }),
    (r) => {
      saySession(describeRestore(r));
      if (!r.restored) return;
      sessionsDialog?.close();
      focusNext = true;
      selectFile(undefined);
      // The refresh below draws the restored files in the restored view.
      setViewMode(r.view === "unified", false, false);
      // The profile of the session: the intraline mode and the context collapse.
      intralineMode = parseMode(r.intraline);
      showIntralineMode();
      setCollapseMode(r.collapse, false);
      setContextLines(r.context_lines, false);
      setGeneratedSettings(r.show_generated, r.generated_globs);
      if (r.repository) {
        // A restored repository replaces the review. The selected file is set
        // after the change is complete, because a refresh that waited for the
        // change clears the selection.
        restoredSelection = r.selected_file;
        inputChanged();
        pendingScrollLine = r.scroll_line;
        // Two restored revisions look for renamed files again, as a new comparison
        // does. An earlier status is not about this restore.
        if (r.revisions) startRenameSearch();
        else sayRevisions("");
      } else if (r.folders) {
        // The filters are part of the session, so the list is made with them.
        offerFolderStatuses(true);
        if (search) search.value = r.search;
        if (statusFilter) statusFilter.value = parseStatus(r.status ?? "") ?? "";
        stopRenameSearch();
        inputChanged();
      } else {
        stopRenameSearch();
        pendingScrollLine = r.scroll_line;
        awaitingInput = true;
        sides = null;
        refreshComparison();
        // The files replace two folders or a repository, as pasted text does.
        endReview();
        refreshListing(false);
      }
    },
    (e) => saySession(`The session was not restored: ${String(e)}`),
    () => {
      if (restoredSelection !== null) selectFile(restoredSelection);
      restoredSelection = null;
      // The button was off during the change, so it lost the focus.
      if (sessionsDialog?.open) focusSession(id, "open");
    },
  );
}

refreshSessions();

function setContextLines(n: number, redraw = true): void {
  contextLines = Math.min(MAX_CONTEXT_LINES, Math.max(0, Math.round(Number.isFinite(n) ? n : 3)));
  if (contextInput) contextInput.value = String(contextLines);
  if (redraw) redrawLast();
}

const contextError = document.getElementById("context-lines-error");
contextInput?.addEventListener("change", () => {
  const parsed = parseWhole(contextInput.value, 0, MAX_CONTEXT_LINES);
  setFieldError(contextInput, contextError, "error" in parsed ? parsed.error : "");
  if ("error" in parsed) return;
  markCustom();
  setContextLines(parsed.value);
  void saveSetting({ context_lines: parsed.value }, (e) =>
    setFieldError(contextInput, contextError, e),
  );
});

// The generated-file visibility and the user's patterns belong to a profile too
// (Q82, Q81): they are set on the controls of the explorer, and the list is read again.
//
// A profile or a session with no patterns does not discard patterns that the person
// typed and did not save: the text stays. Patterns that a profile set are replaced.
let globsTypedByHand = false;
function setGeneratedSettings(show: boolean, globs: readonly string[]): void {
  if (generated) generated.checked = show;
  // A pattern that the person typed just before is not saved after this:
  // the box now shows the patterns of the profile or the session.
  window.clearTimeout(globsTimer);
  const keep = globs.length === 0 && globsTypedByHand;
  if (globsInput && !keep) {
    globsTypedByHand = false;
    // The patterns of a profile or a session belong to it: they are not saved
    // as a setting, as for the intraline mode.
    globsInput.value = globs.join("\n");
  }
  refreshListing(false);
}

function setCollapseMode(collapse: boolean, redraw = true): void {
  collapseMode = collapse;
  if (allLines) allLines.checked = !collapseMode;
  // The number of context lines means nothing when every line shows.
  if (contextInput) contextInput.disabled = !collapseMode;
  if (redraw) redrawLast();
}

allLines?.addEventListener("change", () => {
  markCustom();
  setCollapseMode(!allLines.checked);
  void saveSetting({ all_lines: allLines.checked }, sayInSettings);
});

// The start screen: the two halves of the comparison, each with its own choice (C-02b,
// FD-01, #651). Rust opens the dialog of the system and keeps the side that waits for
// the other one: the page gets its name, never its path (Q87).
type StartSide = "before" | "after";
type StartKind = "file" | "folder" | "paste";
interface StartButton {
  button: HTMLButtonElement;
  side: StartSide;
  kind: StartKind;
}
const startButtons: StartButton[] = [];
for (const side of ["before", "after"] as const) {
  for (const kind of ["file", "folder", "paste"] as const) {
    const button = document.getElementById(`${side}-${kind}`) as HTMLButtonElement | null;
    if (button) startButtons.push({ button, side, kind });
  }
}
let choosing = false;
// The side that waits, as the page shows it.
let chosenSide: StartSide | undefined;
let chosenName = "";

function showChosen(side: StartSide | undefined, name = ""): void {
  chosenSide = side;
  chosenName = name;
  for (const half of ["before", "after"] as const) {
    const text = document.getElementById(`${half}-chosen`);
    if (text) text.textContent = half === side ? visibleName(name) : "";
    const box = document.getElementById(`${half}-half`);
    if (box) box.dataset["chosen"] = String(half === side);
    const clear = document.getElementById(`${half}-clear`);
    if (clear) clear.hidden = half !== side;
  }
  if (startSwap) startSwap.disabled = choosing || side === undefined;
}

type Chosen = { state: "opened" | "cancelled" } | { state: "waiting"; name: string };

// Not `changeComparison`: that ends the pull request view and drops a running
// read before Rust answers, and a cancel must change nothing. Rust tells the
// page about a new pair with `diffy-changed` and `diffy-tabs-changed`, as for a
// second diffy, so the reply only ends what belonged to the tab that went away.
function choose(
  opener: HTMLElement,
  request: () => Promise<Chosen>,
  what: string,
  // The side waits for the other one: the button to go to.
  waits?: (name: string) => HTMLButtonElement | undefined,
): void {
  if (choosing || comparisonChangePending) return;
  choosing = true;
  let next: HTMLElement | undefined = opener;
  updateComparisonControls();
  request()
    .then((result) => {
      if (result.state === "opened") {
        // A new tab is active: as for a tab switch, the search for renames of
        // the tab that went away is over.
        stopRenameSearch();
        next = undefined;
      } else if (result.state === "waiting") {
        // Another input can have opened meanwhile. Then the choice is over.
        if (startBox?.hidden) return;
        next = waits?.(result.name);
      }
    })
    .catch((e: unknown) => fail(e, what))
    .finally(() => {
      choosing = false;
      updateComparisonControls();
      if (next) next.focus();
      // The input can be there already, or it comes with the next event.
      else if (startBox?.hidden && !awaitingInput && (last || settledEmpty())) focusContent();
      else focusNext = true;
    });
}

function takeSide(
  { button, side, kind }: StartButton,
  request: (keep: boolean) => Promise<Chosen>,
  what: string,
): void {
  // The side that the page does not show is not part of a new pair.
  const keep = chosenSide !== undefined;
  choose(
    button,
    () => request(keep),
    what,
    (name) => {
      showChosen(side, name);
      return startButtons.find((b) => b.kind === kind && b.side !== side)?.button;
    },
  );
}

function chooseSide(start: StartButton): void {
  const folder = start.kind === "folder";
  takeSide(
    start,
    (keep) => invoke<Chosen>("choose_side", { side: start.side, folder, keep }),
    folder ? "the folders" : "the files",
  );
}

startSwap?.addEventListener("click", () => {
  const side = chosenSide;
  if (side === undefined || choosing) return;
  const name = chosenName;
  invoke("swap_waiting")
    .then(() => showChosen(side === "before" ? "after" : "before", name))
    .catch(fail);
});
for (const side of ["before", "after"] as const) {
  document.getElementById(`${side}-clear`)?.addEventListener("click", () => {
    invoke("clear_waiting")
      .then(() => {
        showChosen(undefined);
        startButtons.find((b) => b.side === side)?.button.focus();
      })
      .catch(fail);
  });
}

// A file or a folder that is dragged over a half. Rust keeps what was dropped, and the page
// says only on which side (Q87).
type Drag = { state: "over" | "drop"; x: number; y: number } | { state: "leave" };
listen<Drag>("diffy-drag", ({ payload: drag }) => {
  const over =
    drag.state === "leave" ? null : document.elementFromPoint(drag.x, drag.y)?.closest(".half");
  for (const side of ["before", "after"] as const) {
    const half = document.getElementById(`${side}-half`);
    if (!half) continue;
    const here = half === over;
    half.dataset["over"] = String(here && drag.state === "over");
    const start = startButtons.find((b) => b.side === side);
    if (!here || drag.state !== "drop" || !start) continue;
    takeSide(start, (keep) => invoke<Chosen>("drop_side", { side, keep }), "what you dropped");
  }
}).catch(fail);

// The list of the projects: the recent ones at once, and the ones that Diffy finds after
// them. Rust keeps the paths and opens one by its id (Q87). Without the list the start
// screen has all its other ways.
const projectSearch = document.getElementById("project-search") as HTMLInputElement | null;
const projectList = document.getElementById("project-list");
const projectStatusText = document.getElementById("project-status");
let recentProjects: Project[] = [];
let foundProjects: Project[] = [];
// Only the answer for the newest look counts.
let looking = 0;
let lookDone = true;
const projectOptions =
  projectSearch && projectList
    ? setUpOptionList<Project>(
        projectSearch,
        projectList,
        (node, project) => {
          node.dataset["linked"] = String(project.linked);
          const cell = (kind: string, text: string): HTMLElement => {
            const part = document.createElement("span");
            part.className = `project-${kind}`;
            part.textContent = visibleName(text);
            part.title = part.textContent;
            return part;
          };
          node.append(icon("folder"), cell("name", project.name), cell("place", project.place));
          if (project.branch) node.append(icon("branch"), cell("branch", project.branch));
        },
        ({ id }) =>
          choose(projectSearch, () => invoke<Chosen>("open_listed_project", { id }), "the project"),
      )
    : undefined;

/** `keep` leaves the active row where the person moved it. */
function drawProjects(keep: boolean): void {
  const typed = projectSearch?.value ?? "";
  const groups = projectGroups(recentProjects, foundProjects, typed);
  const before = keep ? projectOptions?.active()?.id : undefined;
  const at = groups.flatMap(({ rows }) => rows).findIndex(({ id }) => id === before);
  projectOptions?.show(groups, Math.max(0, at));
  if (projectStatusText) projectStatusText.textContent = projectStatus(groups, typed, !lookDone);
}

function refreshProjects(): void {
  const mine = ++looking;
  lookDone = false;
  if (projectSearch) projectSearch.value = "";
  drawProjects(false);
  const ask = (command: string, take: (projects: Project[]) => void): void => {
    invoke<Project[] | null>(command)
      .catch(() => null)
      .then((projects) => {
        if (mine !== looking) return;
        take(projects ?? []);
        drawProjects(true);
      });
  };
  ask("recent_projects", (projects) => {
    recentProjects = projects;
  });
  ask("find_projects", (projects) => {
    foundProjects = projects;
    lookDone = true;
  });
}
projectSearch?.addEventListener("input", () => drawProjects(false));
projectButton?.addEventListener("click", () =>
  choose(projectButton, () => invoke<Chosen>("open_project"), "the project"),
);
for (const start of startButtons) {
  start.button.addEventListener("click", () => {
    if (start.kind === "paste") openPaste(start);
    else chooseSide(start);
  });
}

// Compare two pasted texts (C-02). Rust keeps them as the current comparison, so
// the swap works as for files. The texts are plain strings: no file is named.
const pasteDialog = document.getElementById("paste") as HTMLDialogElement | null;
let pasteOpener: HTMLButtonElement | undefined;
const pasteBase = document.getElementById("paste-base") as HTMLTextAreaElement | null;
const pasteHead = document.getElementById("paste-head") as HTMLTextAreaElement | null;
const pasteCompare = document.getElementById("paste-compare") as HTMLButtonElement | null;
const pasteCancel = document.getElementById("paste-cancel") as HTMLButtonElement | null;
const pasteStatus = document.getElementById("paste-status");

function setPasteBusy(busy: boolean): void {
  pasteBusy = busy;
  if (pasteCompare) pasteCompare.disabled = busy;
  if (pasteCancel) pasteCancel.disabled = busy;
  if (pasteBase) pasteBase.readOnly = busy;
  if (pasteHead) pasteHead.readOnly = busy;
}

function openPaste({ button, side }: StartButton): void {
  if (comparisonChangePending || pasteBusy || pasteDialog?.open) return;
  pasteOpener = button;
  if (pasteStatus) pasteStatus.textContent = "";
  pasteDialog?.showModal();
  (side === "before" ? pasteBase : pasteHead)?.focus();
}
pasteCancel?.addEventListener("click", () => {
  if (!pasteBusy) pasteDialog?.close();
});
pasteDialog?.addEventListener("cancel", (event) => {
  if (pasteBusy) event.preventDefault();
});
pasteDialog?.addEventListener("close", () => {
  if (pasteBase) pasteBase.value = "";
  if (pasteHead) pasteHead.value = "";
  // Without a comparison the focus goes back to the button that opened the dialog.
  if (startBox && !startBox.hidden) pasteOpener?.focus();
  else focusContent();
});
document.getElementById("paste-form")?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!pasteDialog?.open || pasteBusy || comparisonChangePending) return;
  setPasteBusy(true);
  if (pasteStatus) pasteStatus.textContent = "Comparing text…";
  changeComparison(
    () =>
      invoke<Comparison>("open_text", {
        input: { base: pasteBase?.value ?? "", head: pasteHead?.value ?? "" },
      }),
    (c) => {
      selectFile(undefined);
      sides = null;
      showIfPresent(c);
      stopRenameSearch();
      // The texts replace two folders: their list goes away, also when it is
      // still on its way, and the options are those of the texts again.
      endReview();
      refreshListing(false);
      pasteDialog.close();
    },
    (e) => {
      if (pasteStatus) pasteStatus.textContent = String(e);
    },
    () => {
      setPasteBusy(false);
      if (pasteDialog.open) pasteCompare?.focus();
      else focusContent();
    },
  );
});

// Go to a line by the number that the view shows (C-06). Monaco's own control
// counts rows, which differ from the shown numbers when unchanged runs are folded.
const gotoDialog = document.getElementById("goto") as HTMLDialogElement | null;
const gotoForm = document.getElementById("goto-form") as HTMLFormElement | null;
const gotoInput = document.getElementById("goto-line") as HTMLInputElement | null;
const gotoStatus = document.getElementById("goto-status");
const gotoTitle = document.getElementById("goto-title");
const gotoCancel = document.getElementById("goto-cancel");
let gotoSide: "left" | "right" = "right";

onGoToLine((side) => {
  if (!gotoDialog || gotoDialog.open || !view) return;
  gotoSide = side;
  // The unified view has only head numbers to go by.
  const name = isUnified() ? "After" : sideName(side);
  if (gotoTitle) gotoTitle.textContent = `Go to line in ${name}`;
  if (gotoStatus) gotoStatus.textContent = "";
  if (gotoInput) gotoInput.value = "";
  gotoDialog.showModal();
  gotoInput?.focus();
});

gotoCancel?.addEventListener("click", () => gotoDialog?.close());
gotoForm?.addEventListener("submit", (event) => {
  // Keep the dialog open until the line is found, so a message can show.
  event.preventDefault();
  const line = parseLine(gotoInput?.value ?? "");
  if (line === undefined) {
    if (gotoStatus) gotoStatus.textContent = "Enter a whole number of 1 or more.";
    gotoInput?.focus();
    return;
  }
  const result = view?.goToLine(gotoSide, line) ?? "outside";
  const message = describeGoTo(result, line, isUnified() ? "right" : gotoSide);
  if (message === undefined) {
    gotoDialog?.close();
    // The dialog gives the focus back to the page; the editor takes it again.
    view?.goToLine(gotoSide, line);
  } else {
    if (gotoStatus) gotoStatus.textContent = message;
    gotoInput?.focus();
  }
});

// Live review of a repository (L-05). Rust watches the files and refreshes. The
// button pauses and resumes. The status says live, paused, stale or error.
const liveLabel = document.getElementById("live-text");
const liveIcon = document.getElementById("live-icon");
const liveToggle = document.getElementById("live-toggle") as HTMLButtonElement | null;
const liveStatus = document.getElementById("live-status");
let liveState: Live | null = null;

function renderLive(l: Live | null): void {
  liveState = l;
  if (liveToggle) {
    liveToggle.hidden = l === null;
    if (l && liveLabel) liveLabel.textContent = liveButtonText(l);
    if (l) liveIcon?.setAttribute("href", l.paused ? "#i-play" : "#i-pause");
  }
  if (liveStatus) {
    liveStatus.hidden = l === null;
    liveStatus.textContent = l ? liveText(l) : "";
    // The usual state needs no words on the screen.
    liveStatus.dataset["quiet"] = String(l?.status === "live");
  }
}

liveToggle?.addEventListener("click", () => {
  if (!liveState) return;
  const paused = !liveState.paused;
  invoke<Live | null>("set_live_paused", { paused })
    .then(renderLive)
    .catch((e: unknown) => {
      if (!liveStatus) return;
      liveStatus.textContent = `The live refresh could not change: ${String(e)}`;
      liveStatus.dataset["quiet"] = "false";
    });
});
const liveListeners = [
  listen<Live>("diffy-live-status", (e) => {
    renderLive(e.payload);
  }),
  // A refresh changed what is shown: read the comparison and the list again. The
  // selection and the review stay, unlike a new input from a second diffy. While
  // a change of the person is in flight, it waits for the reply.
  listen("diffy-live-refreshed", () => {
    if (comparisonChangePending) {
      liveRefreshAfterChange = true;
      return;
    }
    refreshComparison();
    refreshListing();
  }),
];
// The first status is read after the listeners are set, so an event cannot fall
// between the two and the older reply cannot overwrite a newer event.
Promise.all(liveListeners)
  .then(() => invoke<Live | null>("live_status"))
  .then(renderLive)
  .catch((e: unknown) => {
    renderLive(null);
    fail(e);
  });

// Named view profiles (C-04): the whitespace mode, the CR option, the intraline
// mode and the context collapse under a name. Rust keeps the first two with the
// open comparison and stores the profiles. A profile changes only the view.
interface ProfileInfo {
  name: string;
}
interface Applied {
  comparison: Comparison | null;
  intraline: string;
  collapse: boolean;
  context_lines: number;
  show_generated: boolean;
  generated_globs: string[];
}

const profileSelect = document.getElementById("profile-select") as HTMLSelectElement | null;
const profileSaveButton = document.getElementById("profile-save") as HTMLButtonElement | null;
const profileDeleteButton = document.getElementById("profile-delete") as HTMLButtonElement | null;
const profileDialog = document.getElementById("profile-dialog") as HTMLDialogElement | null;
const profileForm = document.getElementById("profile-form") as HTMLFormElement | null;
const profileName = document.getElementById("profile-name") as HTMLInputElement | null;
const profileStatus = document.getElementById("profile-status");
const profileConfirmButton = document.getElementById("profile-confirm") as HTMLButtonElement | null;
const profileCancel = document.getElementById("profile-cancel");
const profileDeleteConfirm = new Confirm();
let profileDeleteTimer: number | undefined;
let profileSaving = false;

// The profile that the view has: "" is none, the settings of the person. A change of one
// control by hand makes the view of a profile custom: the select then says so, and the
// profile can be applied again.
let currentProfile = "";
const CUSTOM = "__custom";

function updateProfileButtons(): void {
  if (profileDeleteButton && profileSelect) {
    const isSaved = profileSelect.value !== "" && profileSelect.value !== CUSTOM;
    profileDeleteButton.disabled = !isSaved || comparisonChangePending;
    profileDeleteButton.textContent =
      profileDeleteConfirm.armedId === undefined ? "Delete" : "Delete?";
  }
  if (profileSelect) profileSelect.disabled = comparisonChangePending;
  // The settings that are saved come from the controls: not while one is changing.
  if (profileSaveButton) profileSaveButton.disabled = comparisonChangePending;
}

function disarmProfileDelete(): void {
  window.clearTimeout(profileDeleteTimer);
  profileDeleteConfirm.disarm();
  updateProfileButtons();
}

/** The view was changed by hand: it is no longer the profile that the select shows. */
function markCustom(): void {
  if (!profileSelect || profileSelect.value === "" || profileSelect.value === CUSTOM) return;
  if (!Array.from(profileSelect.options).some((o) => o.value === CUSTOM)) {
    profileSelect.add(new Option("Custom settings", CUSTOM), 1);
  }
  profileSelect.value = CUSTOM;
  disarmProfileDelete();
}

/** Read the saved profiles again. `select` is the name to show as the current one. */
function refreshProfiles(select = ""): Promise<void> {
  return invoke<ProfileInfo[]>("list_profiles")
    .then((profiles) => {
      if (!profileSelect) return;
      profileSelect.replaceChildren(
        new Option("None", ""),
        ...profiles.map((p) => new Option(p.name, p.name)),
      );
      currentProfile = profiles.some((p) => p.name === select) ? select : "";
      profileSelect.value = currentProfile;
      disarmProfileDelete();
    })
    .catch(() => {
      // Without a data folder there is no profile.
      disarmProfileDelete();
    });
}

/** Give the open page the view of a profile, or the settings of the person for `null`. */
function applyProfile(name: string | null): void {
  changeComparison(
    () => invoke<Applied>("apply_profile", { name }),
    (a) => {
      // The values of a profile belong to it: they are not saved in diffy.toml, as for a
      // restored session.
      intralineMode = parseMode(a.intraline);
      showIntralineMode();
      setCollapseMode(a.collapse, false);
      setContextLines(a.context_lines, false);
      setGeneratedSettings(a.show_generated, a.generated_globs);
      currentProfile = name ?? "";
      if (profileSelect) profileSelect.value = currentProfile;
      if (a.comparison) showIfPresent(a.comparison);
      else {
        showLineOptions();
        redrawLast();
      }
    },
    (e) => {
      // Show again the profile that the view still has.
      sayInSettings(`The profile was not applied: ${String(e)}`);
      void refreshProfiles(currentProfile);
    },
  );
}

profileSelect?.addEventListener("change", () => {
  disarmProfileDelete();
  sayInSettings("");
  // The custom entry is not a profile: there is nothing to apply.
  if (profileSelect.value === CUSTOM) return;
  applyProfile(profileSelect.value === "" ? null : profileSelect.value);
});

profileSaveButton?.addEventListener("click", () => {
  if (!profileDialog || profileDialog.open) return;
  if (profileName) profileName.value = "";
  if (profileStatus) profileStatus.textContent = "";
  profileDialog.showModal();
  profileName?.focus();
});
profileCancel?.addEventListener("click", () => profileDialog?.close());
profileForm?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!profileName || profileSaving) return;
  profileSaving = true;
  if (profileConfirmButton) profileConfirmButton.disabled = true;
  const name = profileName.value.trim();
  const replacing = Array.from(profileSelect?.options ?? []).some((o) => o.value === name);
  invoke("save_profile", {
    input: {
      name: profileName.value,
      whitespace: whitespaceSelect?.value ?? "exact",
      ignore_cr: ignoreCr?.checked ?? false,
      ignore_blank_lines: ignoreBlank?.checked ?? false,
      intraline: intralineMode,
      collapse: collapseMode,
      context_lines: contextLines,
      show_generated: generated?.checked ?? false,
      generated_globs: parseGlobs(globsInput?.value ?? ""),
    },
  })
    .then(() => {
      profileDialog?.close();
      sayInSettings(replacing ? `Profile replaced: ${name}` : `Profile saved: ${name}`);
      return refreshProfiles(name);
    })
    .catch((e: unknown) => {
      if (profileStatus) profileStatus.textContent = String(e);
      profileName.focus();
    })
    .finally(() => {
      profileSaving = false;
      if (profileConfirmButton) profileConfirmButton.disabled = false;
    });
});

// A delete needs a second click on the same profile, as for a session.
profileDeleteButton?.addEventListener("click", () => {
  if (!profileSelect || profileSelect.value === "") return;
  const index = profileSelect.selectedIndex;
  const press = profileDeleteConfirm.press(index, performance.now());
  if (press === "ignore") return;
  const name = profileSelect.value;
  if (press === "arm") {
    window.clearTimeout(profileDeleteTimer);
    profileDeleteTimer = window.setTimeout(disarmProfileDelete, 4000);
    updateProfileButtons();
    sayInSettings(`Press Delete again to delete the profile: ${name}`);
    return;
  }
  disarmProfileDelete();
  invoke("delete_profile", { name })
    .then(() => {
      sayInSettings(`Profile deleted: ${name}`);
      return refreshProfiles();
    })
    .catch((e: unknown) => {
      sayInSettings(`The profile was not deleted: ${String(e)}`);
      return refreshProfiles();
    });
});

void refreshProfiles();

// ---- Updates (spec section 17) ----
// Rust selects the channel, checks the signature and installs (Q50). The page
// checks once at start and says something only when there is an update. The
// user starts the install with the button.
const updateStatus = document.getElementById("update-status");
const updateInstall = document.getElementById("update-install") as HTMLButtonElement | null;
// A check is often faster than the eye: it shows at least this long.
const CHECK_SHOWS_MS = 600;

/** The status bar and the About page (A-04) show the same. */
function showUpdate(view: UpdateView): void {
  const { busy } = view;
  const check = document.getElementById("about-update-check") as HTMLButtonElement | null;
  // The focus stays on a button that is not disabled.
  check?.setAttribute("aria-disabled", String(busy !== undefined));
  for (const place of ["", "about-"]) {
    const part = (name: string) => document.getElementById(`${place}update-${name}`);
    const text = part("status");
    // Only a new text is written, so a screen reader is not told the same again.
    if (text && text.textContent !== view.text) text.textContent = view.text;
    const install = part("install");
    if (install) {
      const focused = !view.canInstall && install === document.activeElement;
      install.hidden = !view.canInstall;
      // A hidden button loses the focus.
      if (focused && place === "") focusContent();
      else if (focused) check?.focus();
    }
    const spinner = part("spinner");
    if (spinner) spinner.hidden = busy?.kind !== "wait";
    const bar = part("progress") as HTMLProgressElement | null;
    const percent = busy?.kind === "download" ? busy.percent : null;
    if (bar) {
      bar.hidden = busy?.kind !== "download";
      // Without a value, the bar says that the size is not known.
      if (percent === null) bar.removeAttribute("value");
      else bar.value = percent;
    }
    const number = part("percent");
    if (number) {
      number.hidden = percent === null;
      number.textContent = percent === null ? "" : `${String(percent)} %`;
    }
  }
}

const updateRun = new UpdateRun({
  show: showUpdate,
  check: (manual) => invoke<unknown>("check_for_update", { manual }),
  install: (attempt) => invoke("install_update", { attempt }),
  shown: () => new Promise((done) => setTimeout(done, CHECK_SHOWS_MS)),
});
updateInstall?.addEventListener("click", () => void updateRun.install());
listen("diffy-update-progress", ({ payload }) => updateRun.progress(payload)).catch(fail);

// The data folder of this run (A-01). Without one, Diffy saves no sessions, reviews or profiles, and
// the status bar says why.
const dataStatus = document.getElementById("data-status");
invoke<unknown>("data_folder")
  .then(
    (answer) => dataFolderProblem(answer, undefined),
    (e: unknown) => dataFolderProblem(undefined, e),
  )
  .then((text) => {
    if (!dataStatus) return;
    dataStatus.textContent = text;
    dataStatus.hidden = text === "";
  });

// The settings of diffy.toml (A-02). The values that an older version kept in
// the browser storage move into the file first, once: the storage forgets them
// only when Rust kept them. Then the controls take the settings.
async function loadSettings(): Promise<void> {
  const old = browserSettings(readPref);
  if (old) {
    const kept = await invoke<unknown>("import_browser_settings", { old }).catch(() => false);
    if (kept === true) for (const key of Object.values(BROWSER_KEYS)) removePref(key);
  }
  const view = readSettingsView(await invoke<unknown>("get_settings").catch(() => null));
  currentSettings = view.settings;
  applySettings(view.settings, !globsTypedByHand);
  showSettingsMessage(view.warnings.join(" "));
}
void loadSettings();

/** Show `s` in the page: the theme, the changes in a line, the view, the
 * context and, when `globs` is true, the patterns of the explorer. */
function applySettings(s: Settings, globs: boolean): void {
  preference = s.theme;
  applyTheme(preference);
  intralineMode = s.intraline;
  showIntralineMode();
  showIntraline();
  if (globsInput && globs) {
    window.clearTimeout(globsTimer);
    globsTypedByHand = false;
    globsInput.value = s.generated_globs.join("\n");
    refreshListing(false);
  }
  setListWidth(s.list_width);
  setWrap(s.wrap, s.wrap_indent);
  setViewMode(s.view === "unified", true, false);
  setCollapseMode(!s.all_lines, false);
  setContextLines(s.context_lines);
  showLineOptions();
  showShortcuts();
}

// The Settings page (A-03): every option of Diffy is in one of its parts. Each field shows
// what the open page has, applies its change at once and saves it.
const settingsDialog = document.getElementById("settings") as HTMLDialogElement | null;
const settingsStatus2 = document.getElementById("settings-dialog-status");
const settingsTabs = Array.from(
  document.querySelectorAll<HTMLButtonElement>("#settings-tabs [data-section]"),
);
const widthInput = document.getElementById("list-width") as HTMLInputElement | null;
const widthError = document.getElementById("list-width-error");
const settingsUpdates = document.getElementById("settings-updates") as HTMLInputElement | null;
const settingsDataShow = document.getElementById("settings-data-show");
const settingsLog = document.getElementById("settings-log") as HTMLSelectElement | null;
const settingsResetConfirm = new Confirm();
let settingsResetTimer: number | undefined;
const settingsReset = document.getElementById("settings-reset");
let settingsPart: Section = "comparison";

function radiosOf(name: string): HTMLInputElement[] {
  return Array.from(document.querySelectorAll<HTMLInputElement>(`input[name="${name}"]`));
}

function setFieldError(field: HTMLElement | null, error: HTMLElement | null, text: string): void {
  if (error) error.textContent = text;
  field?.setAttribute("aria-invalid", text === "" ? "false" : "true");
}

/** Show the saved settings in the fields that are only on this page. */
function fillSettings(): void {
  const s = currentSettings;
  for (const radio of radiosOf("settings-theme")) radio.checked = radio.value === s.theme;
  if (settingsUpdates) settingsUpdates.checked = s.check_updates;
  if (settingsLog) settingsLog.value = s.log_level;
}

/** Forget a value that was refused: the field shows the one that the page has. */
function forgetFieldErrors(): void {
  if (globsError?.textContent && globsInput) {
    globsInput.value = currentSettings.generated_globs.join("\n");
    refreshListing(false);
  }
  setFieldError(globsInput, globsError, "");
  for (const [field, error, value] of [
    [contextInput, contextError, contextLines],
    [widthInput, widthError, listWidth],
  ] as const) {
    if (error?.textContent && field) field.value = String(value);
    setFieldError(field, error, "");
  }
}

function showSettingsPart(part: Section): void {
  settingsPart = part;
  for (const tab of settingsTabs) {
    const shown = tab.dataset["section"] === part;
    tab.setAttribute("aria-selected", String(shown));
    tab.tabIndex = shown ? 0 : -1;
    const panel = document.getElementById(`settings-${tab.dataset["section"] ?? ""}`);
    if (panel) panel.hidden = !shown;
  }
  disarmSettingsReset();
}

for (const tab of settingsTabs) {
  tab.addEventListener("click", () => {
    const part = parseSection(tab.dataset["section"]);
    if (part) showSettingsPart(part);
    sayInSettings("");
  });
}
// The keys of a tablist (the tabs pattern of ARIA). In a narrow window the tabs are a row.
document.getElementById("settings-tabs")?.addEventListener("keydown", (e) => {
  const at = settingsTabs.findIndex((tab) => tab.dataset["section"] === settingsPart);
  const count = settingsTabs.length;
  const next = new Map([
    ["ArrowDown", (at + 1) % count],
    ["ArrowRight", (at + 1) % count],
    ["ArrowUp", (at - 1 + count) % count],
    ["ArrowLeft", (at - 1 + count) % count],
    ["Home", 0],
    ["End", count - 1],
  ]).get(e.key);
  if (next === undefined) return;
  e.preventDefault();
  settingsTabs[next]?.click();
  settingsTabs[next]?.focus();
});

function disarmSettingsReset(): void {
  window.clearTimeout(settingsResetTimer);
  settingsResetConfirm.disarm();
  showResetLabels();
}

function showResetLabels(armed = false): void {
  if (!settingsReset) return;
  const name = SECTION_NAMES[settingsPart].toLowerCase();
  settingsReset.textContent = armed ? "Press again to reset" : "Reset";
  settingsReset.setAttribute("aria-label", `${armed ? "Press again to reset" : "Reset"} ${name}`);
  settingsReset.dataset["armed"] = String(armed);
}

function sayInSettings(text: string): void {
  if (settingsStatus2) settingsStatus2.textContent = text;
}

function openSettings(): void {
  if (!settingsDialog || settingsDialog.open) return;
  closeForDialog(document.getElementById("more-menu") as HTMLDetailsElement | null);
  fillSettings();
  forgetFieldErrors();
  showSettingsPart(settingsPart);
  sayInSettings("");
  invoke<unknown>("data_folder")
    .then(
      (answer) => dataFolderText(answer, undefined),
      (e: unknown) => dataFolderText(undefined, e),
    )
    .then(({ path, error }) => {
      setText("settings-data-path", path);
      setText("settings-data-error", error);
      if (settingsDataShow) settingsDataShow.hidden = path === "";
    });
  settingsDialog.showModal();
  settingsTabs.find((tab) => tab.dataset["section"] === settingsPart)?.focus();
}

document.getElementById("settings-open")?.addEventListener("click", openSettings);

/** Press a button with its keys. It gives false when the button is not there now. */
function press(id: string): boolean {
  const button = document.getElementById(id) as HTMLButtonElement | null;
  // A part of the page that is hidden hides its buttons too, such as the two sides.
  if (!button || button.hidden || button.disabled || button.closest?.("[hidden]")) return false;
  button.click();
  return true;
}

// What the keys of each action do. It gives false when the page has no use for them now. An
// open comparison handles the steps between its changes (editor.ts).
const shortcutActions: Partial<Record<ShortcutId, () => boolean>> = {
  next_file: () => (stepFile(1), true),
  previous_file: () => (stepFile(-1), true),
  mark_reviewed: () => stepReview("mark"),
  next_to_review: () => stepReview("next"),
  add_finding: () => stepReview("add"),
  // The button is in the tab of the findings, which can be hidden.
  copy_findings: () => {
    if (!copyButton || copyButton.hidden) return false;
    copyFindings();
    return true;
  },
  swap_sides: () => press("swap"),
  one_column: () => {
    setViewMode(!isUnified());
    void saveSetting({ view: isUnified() ? "unified" : "side_by_side" });
    return true;
  },
  wrap_lines: () => {
    setWrap(wrapMode === "never" ? wrapChosen : "never");
    void saveSetting({ wrap: wrapMode });
    return true;
  },
  file_list: () => press("files-toggle"),
  new_comparison: () => press("tab-new"),
  // An empty tab has only the button beside the tabs.
  close_comparison: () => press("comparison-close") || press("tab-close"),
  settings: () => (openSettings(), true),
};

// In the capture phase, before the keys of Monaco.
document.addEventListener(
  "keydown",
  (e) => {
    if (waitingShortcut !== undefined) return;
    const id = shortcutOf(e);
    const run = id && shortcutActions[id];
    // Settings open over another page too.
    if (!run || (id !== "settings" && document.querySelector("dialog[open]"))) return;
    const steps = id === "next_file" || id === "previous_file";
    // A key that is held down acts once, except for the steps.
    if (!(e.repeat && !steps) && !run()) return;
    e.preventDefault();
    e.stopPropagation();
  },
  true,
);

// The keys in Settings: a click on them waits for other ones.
let waitingShortcut: ShortcutId | undefined;
const shortcutRows = SHORTCUTS.map(({ id, name }) => {
  const row = document.createElement("div");
  row.className = "row";
  const label = document.createElement("span");
  label.className = "row-name";
  label.textContent = name;
  label.id = `shortcut-${id}-name`;
  const button = document.createElement("button");
  button.id = `shortcut-${id}`;
  button.setAttribute("aria-labelledby", `${label.id} ${button.id}`);
  button.type = "button";
  button.className = "shortcut";
  const error = document.createElement("p");
  error.className = "row-error";
  error.id = `shortcut-${id}-error`;
  error.setAttribute("role", "alert");
  button.setAttribute("aria-describedby", error.id);
  button.addEventListener("click", () => {
    // The wait ends when the focus goes away, so the button must have it.
    button.focus();
    waitForKeys(waitingShortcut === id ? undefined : id);
  });
  button.addEventListener("blur", () => {
    if (waitingShortcut === id) waitForKeys(undefined);
  });
  button.addEventListener("keydown", (e) => {
    if (waitingShortcut !== id || isModifier(e.key)) return;
    // Tab goes on to the next control, and the wait ends with the focus.
    if (e.key === "Tab") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.repeat) return;
    if (e.key === "Escape") {
      waitForKeys(undefined);
      return;
    }
    const keys = pressedKeys(e);
    const owner = keys && ownerOf(keys, id);
    if (!keys || owner) {
      error.textContent = owner ? `${owner} has these keys.` : "These keys cannot be used.";
      return;
    }
    waitForKeys(undefined);
    chooseKeys(id, keys);
  });
  row.append(label, button, error);
  return { id, row, button, error };
});
document.getElementById("shortcut-rows")?.append(...shortcutRows.map(({ row }) => row));

function waitForKeys(id: ShortcutId | undefined): void {
  const before = waitingShortcut;
  waitingShortcut = id;
  for (const row of shortcutRows) {
    // The other rows stay as they are: a new cap below the pointer would lose its click.
    if (row.id !== before && row.id !== id) continue;
    row.error.textContent = "";
    drawShortcutRow(row);
  }
}

function chooseKeys(id: ShortcutId, keys: string): void {
  const all = Object.entries({ ...currentSettings.keys, [id]: keys });
  const other = all.filter(([action, text]) => text !== defaultKeys(action as ShortcutId));
  void saveSetting({ keys: Object.fromEntries(other) as ShortcutKeys }, sayInSettings).then(
    showShortcuts,
  );
}

function drawShortcutRow({ id, button }: (typeof shortcutRows)[number]): void {
  const waits = waitingShortcut === id;
  const keys = keysOf(id);
  button.dataset["waiting"] = String(waits);
  // The spaces are for a screen reader, which reads the caps as one text.
  const caps = keys.split("+").flatMap((key) => {
    const cap = document.createElement("kbd");
    cap.textContent = key;
    return [cap, " "];
  });
  button.replaceChildren(...(waits ? ["Press keys"] : caps));
}

/** Show the keys of each action in the page: in Settings, the menu and the tooltips. */
function showShortcuts(): void {
  setShortcuts(currentSettings.keys);
  for (const button of document.querySelectorAll<HTMLElement>("[data-shortcut]")) {
    const keys = keysOf(button.dataset["shortcut"] as ShortcutId);
    button.setAttribute("aria-keyshortcuts", ariaKeys(keys));
    const shown = button.querySelector(".menu-keys");
    if (shown) shown.textContent = keys;
    else button.title = `${button.getAttribute("aria-label") ?? ""} (${keys})`;
  }
  shortcutRows.forEach(drawShortcutRow);
  updateReviewControls();
}

settingsDialog?.addEventListener("close", disarmSettingsReset);
settingsDataShow?.addEventListener("click", () => {
  sayInSettings("");
  invoke("open_place", { place: "folder" }).catch((e: unknown) => sayInSettings(String(e)));
});

for (const radio of radiosOf("settings-theme")) {
  radio.addEventListener("change", () => {
    preference = parsePreference(radio.value);
    applyTheme(preference);
    void saveSetting({ theme: preference }, sayInSettings);
  });
}
// The way to another width of the file list without a drag (WCAG 2.5.7).
widthInput?.addEventListener("change", () => {
  const parsed = parseWhole(widthInput.value, MIN_WIDTH, MAX_WIDTH);
  const error = "error" in parsed ? parsed.error : "";
  setFieldError(widthInput, widthError, error);
  if ("error" in parsed) return;
  setListWidth(parsed.value);
  void saveSetting({ list_width: parsed.value }, (e) => setFieldError(widthInput, widthError, e));
});
settingsUpdates?.addEventListener("change", () => {
  void saveSetting({ check_updates: settingsUpdates.checked }, sayInSettings);
});
settingsLog?.addEventListener("change", () => {
  void saveSetting({ log_level: settingsLog.value }, sayInSettings);
});

/** Show the defaults of `section` in the page. A reset changes only the settings of its own
 * part: a reset of App keeps the view of the open comparison. The open comparison gets the
 * defaults of Comparison, also when it has a profile. */
function applyReset(section: Section): void {
  if (section === "app") {
    preference = currentSettings.theme;
    applyTheme(preference);
    fillSettings();
    return;
  }
  if (section === "shortcuts") {
    showShortcuts();
    return;
  }
  forgetFieldErrors();
  if (section === "files") {
    markCustom();
    setListWidth(currentSettings.list_width);
    globsTypedByHand = false;
    setGeneratedSettings(generated?.checked ?? false, currentSettings.generated_globs);
    return;
  }
  setWrap(currentSettings.wrap, currentSettings.wrap_indent);
  // A narrow window goes back to one column.
  setViewMode(currentSettings.view === "unified", true, false);
  applyProfile(null);
}

// Reset the part that shows: the first press arms it, a second press resets it, as for a
// delete. The arm ends after 4 seconds.
settingsReset?.addEventListener("click", () => {
  const section = settingsPart;
  const name = SECTION_NAMES[section];
  if (comparisonChangePending) {
    sayInSettings("A file opens. Try again in a moment.");
    return;
  }
  const press = settingsResetConfirm.press(0, performance.now());
  if (press === "ignore") return;
  if (press === "arm") {
    window.clearTimeout(settingsResetTimer);
    showResetLabels(true);
    settingsResetTimer = window.setTimeout(disarmSettingsReset, 4000);
    sayInSettings(`Press again to give the ${name} settings their defaults.`);
    return;
  }
  disarmSettingsReset();
  void saveSetting(resetChange(section), sayInSettings).then((saved) => {
    if (!saved) return;
    applyReset(section);
    sayInSettings(`The ${name} settings have their defaults.`);
  });
});

invoke<unknown>("update_not_installed")
  .catch(() => null)
  .then((target) => {
    if (typeof target === "string") updateRun.notInstalled = target;
    return updateRun.checkAtStart();
  });

// The About page (A-04): the build, the update channel and the data paths.
// The page names a place or a link; Rust holds the path or the URL.
const aboutDialog = document.getElementById("about") as HTMLDialogElement | null;
let aboutView: AboutView | undefined;

function setText(id: string, value: string): void {
  const node = document.getElementById(id);
  if (node) node.textContent = value;
}

function sayInAbout(value: string): void {
  setText("about-status", value);
}

function fillAbout(view: AboutView): void {
  setText("about-version", view.version);
  setText("about-kind", kindText(view.kind));
  setText("about-commit", shortCommit(view.commit));
  setText("about-date", view.date);
  setText("about-os", `${view.os} ${view.arch}`);
  setText("about-channel", channelText(view));
  const check = document.getElementById("about-update-check") as HTMLButtonElement | null;
  if (check) check.disabled = view.channel === undefined;
  const paths = document.getElementById("about-paths");
  if (paths) paths.hidden = view.paths === undefined;
  setText("about-data-error", view.paths ? "" : (view.pathsError ?? ""));
  setText("about-data-mode", view.paths ? modeText(view.paths.mode) : "");
  if (view.paths) {
    setText("about-path-folder", view.paths.folder);
    setText("about-path-database", view.paths.database);
    setText("about-path-settings", view.paths.settings);
    setText("about-path-log", view.paths.log);
  }
}

function openAbout(): void {
  if (!aboutDialog || aboutDialog.open) return;
  closeForDialog(document.getElementById("more-menu") as HTMLDetailsElement | null);
  sayInAbout("");
  setText("about-update-status", updateStatus?.textContent ?? "");
  invoke<unknown>("about")
    .then(readAbout, () => undefined)
    .then((view) => {
      aboutView = view;
      if (view) fillAbout(view);
      else sayInAbout("Diffy could not read the details of this build.");
    });
  aboutDialog.showModal();
}

document.getElementById("about-open")?.addEventListener("click", openAbout);

// The page What's new.
const newsDialog = document.getElementById("news") as HTMLDialogElement | null;
const newsVersions = document.getElementById("news-versions");

async function openNews(): Promise<void> {
  const view = await invoke<unknown>("about").then(readAbout, () => undefined);
  if (!newsDialog || !newsVersions || document.querySelector("dialog[open]")) return;
  closeForDialog(document.getElementById("more-menu") as HTMLDetailsElement | null);
  drawWhatsNew(newsVersions, changelog, view?.kind === "release");
  newsDialog.showModal();
}

document.getElementById("news-open")?.addEventListener("click", () => void openNews());
// The first start after an update says what it brought.
invoke<unknown>("update_installed").then(
  (installed) => {
    if (installed !== true) return;
    // No control opened the page, so the focus goes to what is behind it.
    newsDialog?.addEventListener("close", focusContent, { once: true });
    void openNews();
  },
  () => undefined,
);
document.getElementById("about-update-check")?.addEventListener("click", () => {
  void updateRun.check();
});
document.getElementById("about-update-install")?.addEventListener("click", () => {
  updateInstall?.click();
});
for (const button of document.querySelectorAll<HTMLButtonElement>(".about-show")) {
  button.addEventListener("click", () => {
    sayInAbout("");
    invoke("open_place", { place: button.dataset.place }).catch((e: unknown) =>
      sayInAbout(String(e)),
    );
  });
}
for (const button of document.querySelectorAll<HTMLButtonElement>(".about-link")) {
  button.addEventListener("click", () => {
    sayInAbout("");
    invoke("open_link", { link: button.dataset.link }).catch((e: unknown) => sayInAbout(String(e)));
  });
}
document.getElementById("about-copy")?.addEventListener("click", () => {
  if (!aboutView) {
    sayInAbout("The details are not loaded yet.");
    return;
  }
  navigator.clipboard.writeText(detailsText(aboutView)).then(
    () => sayInAbout("Copied the details to the clipboard. They hold no file content."),
    (e: unknown) => sayInAbout(`The details were not copied: ${String(e)}`),
  );
});
