import "./style.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  onGoToLine,
  setCaretAnnouncer,
  setEditorTheme,
  showComparison,
  showUnified,
  type GoToResult,
} from "./editor";
import { nextPreference, parsePreference, resolveTheme, type ThemePreference } from "./theme";
import { LEGACY_ENCODINGS } from "./encodings";
import {
  hunksKey,
  scrollToRestore,
  stateToRestore,
  viewKey,
  type Cursor,
  type ViewMemory,
} from "./viewMemory";
import type { Hunk } from "./hunks";
import { copyFindingMarkdown } from "./findingCopy";
import { selectedIdsForRefresh } from "./findingSelection";
import { renameText, type RenameOutcome } from "./revisionText";
import { parseMode, type IntralineMode, type LineMarks } from "./intraline";
import { Confirm } from "./confirm";
import {
  cancelMessage,
  describeAccount,
  expiryText,
  formatUserCode,
  GITHUB_DEVICE_URL,
  signInMessage,
  verificationUrlIsGithub,
  type CancelOutcome,
  type GithubAccount,
  type SignInStart,
} from "./github";
import {
  addProblem,
  addressProblem,
  describeCarried,
  describeCarryOffer,
  describeNewCommits,
  describeOpened,
  describePullRequest,
  describeServer,
  githubServerLabel,
  GITHUB_SERVER,
  hasNewCommits,
  hasNextPage,
  isGithub,
  listProblem,
  projectPlaceholder,
  listSummary,
  oldVersionNote,
  plainHttpNote,
  type PullRequestInfo,
  PULL_REQUEST_PAGE,
  type CarryOffer,
  type NewCommits,
  type PullRequestRevisions,
  type ServerInstance,
} from "./servers";
import {
  canRetry as canRetryPublish,
  carriedNote,
  onedevCheckedAtFirst,
  describeArmed as describeReviewArmed,
  describeReviewResult,
  describeReviewState,
  reviewButtonLabel,
  reviewInput as buildReviewInput,
  reviewStatusAfter,
  type ReviewAction,
  type ReviewResult,
  describeChoice as describePublishChoice,
  describeFinding as describePublishFinding,
  describeResult as describePublishResult,
  describeSkipped as describePublishSkipped,
  describeTarget as describePublishTarget,
  publishInput as buildPublishInput,
  summarize as summarizePublish,
  type Preview as PublishPreview,
  type PublishResult,
  describeGithubAction,
  describeGithubResult,
  describePlacement,
  eventChoices,
  githubCheckedAtFirst,
  githubPublishInput,
  needsTwoPresses,
  ownNote,
  publishButtonLabel,
  summarizeGithub,
  offersCheck,
  reconcileInput,
  describeReconcile,
  describeReconcileResult,
  type ReconcileResult,
  type GithubEvent,
  type GithubPreview,
  type GithubPublishResult,
} from "./publish";
import { overviewText, type Overview } from "./overview";
import { readFeatures, shownRemoteEntries } from "./features";
import { INSTALLING, installFailedText, readCheck, updateView, type UpdateView } from "./updates";
import { describeReviewFinding } from "./findingText";
import { liveButtonText, liveText, type Live } from "./liveText";
import { parseReviewed, parseStatus } from "./filters";
import { rowWindow, treeRows, type FolderRow, type Row } from "./fileRows";
import { buildTree, type TreeFolder } from "./tree";
import { errorText, isGlobError, parseGlobs, storedGlobs } from "./globs";
import { describeGoTo, parseLine, sideName } from "./goTo";
import { setUpMenus } from "./menus";
import { describeRestore, sessionName, type Restore } from "./sessionText";
import {
  actionLabel as discussionActionLabel,
  byPath,
  cappedText,
  describeWriteResult,
  describeWriteTarget,
  disabledReason,
  labels as discussionLabels,
  linesToMark,
  placementText,
  replyProblem,
  visibleBody,
  writesOffered,
  ONEDEV_READ_ONLY,
  type Discussion,
  type DiscussionAction,
  type DiscussionsReply,
  type LineMark,
  type WriteResult,
} from "./discussions";

// A page that fails to run leaves a trace on the standard error output of Rust.
function report(message: string): void {
  invoke("report_ui_error", { message }).catch(() => {
    // Nothing more can be done when the report itself fails.
  });
}
window.addEventListener("error", (e) => {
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
}

// The frontend never names a file: Rust owns the inputs. With no input, a
// small example shows the renderer.
const sample = { base: "one\ntwo\nthree\n", head: "one\nTWO\nthree\nfour\n" };

async function load(): Promise<Comparison> {
  const current = await invoke<Comparison | null>("current_comparison");
  return current ?? invoke<Comparison>("compare_text", { input: sample });
}

function describe(side: Side | undefined, fallback: string): string {
  if (!side) return fallback;
  const error =
    side.first_error === null ? "" : ` – invalid bytes from offset ${String(side.first_error)}`;
  return `${side.label} (${side.encoding})${error}`;
}

const whitespaceSelect = document.getElementById("whitespace-mode") as HTMLSelectElement | null;
const ignoreCr = document.getElementById("ignore-cr") as HTMLInputElement | null;
const ignoreBlank = document.getElementById("ignore-blank") as HTMLInputElement | null;
const left = document.getElementById("left");
const right = document.getElementById("right");
setUpMenus();
const status = document.getElementById("status");
let view:
  | {
      dispose(): void;
      scrollTop(): number;
      setScrollTop(top: number): void;
      setIntraline(marks: readonly LineMarks[]): void;
      setDiscussionMarks(marks: readonly LineMark[]): void;
      goToLine(side: "left" | "right", line: number): GoToResult;
      state(): { expanded: number[]; cursor: Cursor | null };
      topLine(): number | null;
      scrollToLine(line: number): void;
      setCursor(cursor: Cursor): void;
    }
  | undefined;
// The state of the GitHub discussions (G-03). It is declared before any code
// that can show a comparison, since show() marks the discussion lines.
const discussionsSection = document.getElementById("discussions");
const discussionsList = document.getElementById("discussions-list");
const discussionsStatus = document.getElementById("discussions-status");
const discussionsRefresh = document.getElementById(
  "discussions-refresh",
) as HTMLButtonElement | null;
// A newer read, or a change of the pull request, makes an older answer stale.
let discussionsSeq = 0;
let discussionsShown: DiscussionsReply | undefined;
let discussionWriting = false;
const discussionConfirm = new Confirm();
const ACTION_INDEX: Record<DiscussionAction, number> = { reply: 0, resolve: 1, reopen: 2 };
let memory: ViewMemory | undefined;
let pendingScroll: number | undefined;
// A restored session scrolls to a line, not to a pixel: the folding can differ.
let pendingScrollLine = 0;
// The file that a restored repository session had selected, set after the restore.
let restoredSelection: string | null = null;
let last: Comparison | undefined;
let unifiedMode = false;
let collapseMode = true;
// The unchanged lines that stay around a change when the unchanged runs fold (Q82).
let contextLines = 3;
const MAX_CONTEXT_LINES = 50;
const contextInput = document.getElementById("context-lines") as HTMLInputElement | null;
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
let statusBeforeComparing = "";
let pasteBusy = false;
let openFilesBusy = false;

function show(c: Comparison): void {
  if (!left || !right) return;
  last = c;
  // The title of the active tab follows what it shows.
  refreshTabs();
  // The page shows the mode that Rust used, also after a forwarded input.
  if (whitespaceSelect) whitespaceSelect.value = c.whitespace;
  if (ignoreCr) ignoreCr.checked = c.ignore_cr;
  if (ignoreBlank) ignoreBlank.checked = c.ignore_blank_lines;
  // Remember where the user was, so a refresh keeps the place (L-04): the
  // scroll, the runs that were expanded and the cursor line.
  // A scroll that is still waiting for its first layout is the one to keep.
  if (view && memory) {
    memory = { ...memory, scrollTop: pendingScroll ?? view.scrollTop(), ...view.state() };
  }
  pendingScroll = undefined;
  view?.dispose();
  if (status) {
    status.textContent = `${describe(c.sides[0], "Base")} ↔ ${describe(c.sides[1], "Head")}`;
  }
  updateComparisonControls();
  const unified = document.getElementById("unified");
  const app = document.getElementById("app");
  const path = c.sides[1]?.label ?? "";
  const key = viewKey(
    c.sides.map((x) => x.label),
    unifiedMode,
  );
  const hunks = hunksKey(c.hunks);
  const restore = stateToRestore(memory, key, hunks);
  if (unifiedMode && unified && app) {
    app.hidden = true;
    unified.hidden = false;
    view = showUnified(unified, c.base, c.head, c.hunks, path, collapseMode, contextLines);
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
    );
  }
  showIntraline();
  applyDiscussionMarks();
  if (restore.cursor) view.setCursor(restore.cursor);
  // A restored session names its line: it replaces the pixel scroll of the place
  // before. The line stays until it is applied, so a second show() before the
  // first frame does not lose it. A failed read or a new action clears it.
  const line = pendingScrollLine;
  const top = line > 0 ? 0 : scrollToRestore(memory, key);
  // The place of this load, for the next refresh. It is set after the restore
  // above has read the place of the load before.
  memory = { key, scrollTop: 0, hunks, expanded: [], cursor: null };
  if (line > 0) {
    const shown = view;
    requestAnimationFrame(() => {
      if (view !== shown) return;
      shown.scrollToLine(line);
      pendingScrollLine = 0;
    });
  }
  if (top > 0) {
    const shown = view;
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

// The marks inside a changed line (C-04). Rust finds them for the open
// comparison. The mode is kept in the browser storage when it works.
const INTRALINE_KEY = "diffy.intraline";
const intralineSelect = document.getElementById("intraline-mode") as HTMLSelectElement | null;
let intralineMode: IntralineMode = "word";
try {
  intralineMode = parseMode(window.localStorage.getItem(INTRALINE_KEY));
} catch {
  // The default stays.
}
if (intralineSelect) intralineSelect.value = intralineMode;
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
  try {
    window.localStorage.setItem(INTRALINE_KEY, intralineMode);
  } catch {
    // The choice then lasts for this run only.
  }
  showIntraline();
});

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
const tabNew = document.getElementById("tab-new");
const tabClose = document.getElementById("tab-close");
let activeTab: number | undefined;

function renderTabs(reply: TabsReply): void {
  if (!tabList || !Array.isArray(reply.tabs)) return;
  activeTab = reply.tabs.find((t) => t.active)?.id;
  // The same tabs again (each comparison that is shown asks): leave the buttons
  // alone, so the focus of a keyboard user stays where it is.
  const same = JSON.stringify(reply.tabs);
  if (same === renderedTabs) return;
  renderedTabs = same;
  const focused = (document.activeElement as HTMLElement | null)?.dataset["tabId"];
  tabList.replaceChildren(
    ...reply.tabs.map((t) => {
      const tab = document.createElement("button");
      tab.type = "button";
      tab.className = t.active ? "tab active" : "tab";
      tab.setAttribute("role", "tab");
      tab.setAttribute("aria-selected", String(t.active));
      tab.tabIndex = t.active ? 0 : -1;
      tab.textContent = t.title;
      tab.title = t.title;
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
  if (id === activeTab) return;
  changeComparison(() => invoke<TabsReply>("select_tab", { id }), tabChanged);
}
function closeTab(id: number): void {
  changeComparison(() => invoke<TabsReply>("close_tab", { id }), tabChanged);
}
function newTab(): void {
  changeComparison(() => invoke<TabsReply>("new_tab"), tabChanged);
}
tabNew?.addEventListener("click", newTab);
// Closes the tab that is active; the last tab is emptied, not removed.
tabClose?.addEventListener("click", () => {
  if (activeTab !== undefined) closeTab(activeTab);
});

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
  if (status) status.textContent = `Diffy could not load ${what}: ${String(e)}`;
}

// Compare two revisions of the repository (R-01). Rust resolves the names to
// commits and lists the changed files; the page only sends the two names.
const revForm = document.getElementById("revisions-form") as HTMLFormElement | null;
const revBase = document.getElementById("rev-base") as HTMLInputElement | null;
const revHead = document.getElementById("rev-head") as HTMLInputElement | null;
const revCompare = document.getElementById("rev-compare") as HTMLButtonElement | null;
const revWorktree = document.getElementById("rev-worktree") as HTMLButtonElement | null;
const revStatus = document.getElementById("rev-status");
const revCancel = document.getElementById("rev-cancel") as HTMLButtonElement | null;
function sayRevisions(text: string): void {
  if (revStatus) revStatus.textContent = text;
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
}
function startRenameSearch(summary: string): void {
  const token = ++renameToken;
  if (revCancel) revCancel.hidden = false;
  sayRevisions(`${summary} Looking for renamed files...`);
  invoke<RenameOutcome>("detect_renames")
    .then((o) => {
      if (token !== renameToken) return;
      if (revCancel) revCancel.hidden = true;
      sayRename(token, `${summary} ${renameText(o)}`.trim());
      if (o.renames > 0 && !o.cancelled) {
        refreshListing();
        // The old path of a rename left the list and the new path changed its
        // kind: the open file may be one of them, so it is chosen again.
        if (selectedPath !== undefined) {
          selectFile(undefined);
          sayRename(token, `${summary} ${renameText(o)} The list changed: choose the file again.`);
        }
      }
    })
    .catch((e: unknown) => {
      if (token !== renameToken) return;
      if (revCancel) revCancel.hidden = true;
      sayRename(token, `${summary} The search for renames failed: ${String(e)}`);
    });
}

const encodingSelectors = document.querySelectorAll<HTMLSelectElement>("select[data-side]");
const swap = document.getElementById("swap") as HTMLButtonElement | null;

function updateComparisonControls(): void {
  if (openFiles) openFiles.disabled = comparisonChangePending || openFilesBusy;
  if (pasteOpen) pasteOpen.disabled = comparisonChangePending;
  if (swap) swap.disabled = comparisonChangePending;
  if (whitespaceSelect) whitespaceSelect.disabled = comparisonChangePending;
  if (ignoreCr) ignoreCr.disabled = comparisonChangePending;
  if (ignoreBlank) ignoreBlank.disabled = comparisonChangePending;
  if (revCompare) revCompare.disabled = comparisonChangePending;
  if (revWorktree) revWorktree.disabled = comparisonChangePending;
  updateProfileButtons();
  if (saveSessionButton) saveSessionButton.disabled = comparisonChangePending;
  updateDeleteButton();
  if (restoreSessionButton && sessionSelect) {
    restoreSessionButton.disabled = comparisonChangePending || !hasSessions();
  }
  updateReviewControls();
  for (const button of document.querySelectorAll<HTMLButtonElement>("#files button[data-path]")) {
    button.disabled = fileRowsOff();
  }
  for (const select of encodingSelectors) {
    const side = last?.sides[select.dataset["side"] === "left" ? 0 : 1];
    select.disabled = comparisonChangePending || side?.encoding_override == null;
    select.value = side?.encoding_override ?? "";
  }
}

function startComparing(): void {
  comparing++;
  if (comparing > 1 || !status) return;
  comparingTimer = setTimeout(() => {
    comparingTimer = undefined;
    statusBeforeComparing = status.textContent;
    status.textContent = COMPARING;
  }, COMPARING_DELAY_MS);
}

/** End a read that `startComparing` began. A result or an error that the read
 * wrote stays. A read that wrote nothing puts back the status from before. */
function endComparing(): void {
  comparing = Math.max(0, comparing - 1);
  if (comparing > 0) return;
  clearTimeout(comparingTimer);
  comparingTimer = undefined;
  if (status?.textContent === COMPARING) status.textContent = statusBeforeComparing;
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
      if (revision === readRevision) show(c);
    })
    .catch((e: unknown) => {
      if (revision === readRevision) fail(e);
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

// The token of the newest open of a repository file, or 0 when none runs.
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

function openRepositoryFile(path: string): void {
  if (fileRowsOff()) return;
  // A second select of the file that opens does not start the same work again.
  if (fileOpen !== 0 && path === fileOpenPath) return;
  const token = ++fileOpenTokens;
  fileOpenPath = path;
  fileOpenReplaced = fileOpen !== 0;
  selectFile(undefined);
  if (fileOpen === 0) beginComparisonChange();
  fileOpen = token;
  updateComparisonControls();
  let failed: unknown;
  let hasFailed = false;
  invoke<Comparison | null>("open_repository_file", { path })
    .then((c) => {
      if (fileOpen !== token || !c || refreshAfterChange) return;
      show(c);
      selectFile(path);
    })
    .catch((e: unknown) => {
      failed = e;
      hasFailed = true;
    })
    .finally(() => {
      if (fileOpen !== token) return;
      fileOpen = 0;
      const readAgain = hasFailed && fileOpenReplaced && !refreshAfterChange;
      endComparing();
      endComparisonChange();
      if (!hasFailed) return;
      fail(failed);
      if (!readAgain) return;
      // Show what Rust holds now, and the error again over it.
      const revision = ++readRevision;
      load()
        .then((c) => {
          if (revision === readRevision) show(c);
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
  // Any change of the comparison ends the pull request view: its own success
  // handler sets it again. Rust refuses a publish for a comparison that is not
  // the pull request's, and the button is hidden so no one asks it.
  setOpenedPr(undefined);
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
  } else if (liveRefreshAfterChange) {
    liveRefreshAfterChange = false;
    refreshComparison();
    refreshListing();
  }
  updateComparisonControls();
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
// The whitespace mode changes the view hunks only (C-04, Q82). Rust keeps it
// with the open comparison and returns the comparison again.
whitespaceSelect?.addEventListener("change", () => {
  markCustom();
  // The select shows the mode that Rust has: go back to it if the change fails
  // or no comparison is open.
  const back = () => {
    if (last) whitespaceSelect.value = last.whitespace;
  };
  changeComparison(
    () => invoke<Comparison | null>("select_whitespace", { mode: whitespaceSelect.value }),
    (c) => {
      if (c === null) back();
      showIfPresent(c);
    },
    (e) => {
      back();
      fail(e);
    },
  );
});
// Ignoring a CR at the line end is a view choice like the whitespace mode.
ignoreCr?.addEventListener("change", () => {
  markCustom();
  const back = () => {
    if (last) ignoreCr.checked = last.ignore_cr;
  };
  changeComparison(
    () => invoke<Comparison | null>("select_ignore_cr", { ignore: ignoreCr.checked }),
    (c) => {
      if (c === null) back();
      showIfPresent(c);
    },
    (e) => {
      back();
      fail(e);
    },
  );
});
// Ignoring blank lines marks a hunk of blank lines only; the hunk stays for alignment.
ignoreBlank?.addEventListener("change", () => {
  markCustom();
  const back = () => {
    if (last) ignoreBlank.checked = last.ignore_blank_lines;
  };
  changeComparison(
    () => invoke<Comparison | null>("select_ignore_blank_lines", { ignore: ignoreBlank.checked }),
    (c) => {
      if (c === null) back();
      showIfPresent(c);
    },
    (e) => {
      back();
      fail(e);
    },
  );
});
swap?.addEventListener("click", () => {
  changeComparison(() => invoke<Comparison | null>("swap_sides"), showIfPresent);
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
}

const explorer = document.getElementById("explorer");
const search = document.getElementById("search") as HTMLInputElement | null;
const generated = document.getElementById("generated") as HTMLInputElement | null;
const list = document.getElementById("files");
const counts = document.getElementById("counts");

function renderListing(l: Listing): void {
  if (!explorer || !list) return;
  explorer.hidden = false;
  if (counts) {
    counts.textContent = `${String(l.files.length)} shown, ${String(l.hidden)} hidden, ${String(l.total)} changed, ${String(l.generated)} generated`;
  }
  // A filter can hide the file that is selected. Say so, so the person is not
  // left with a selection that is not in the list.
  if (selectedPath !== undefined && selected) {
    const listed = l.files.some((f) => f.path === selectedPath);
    selected.textContent = `Selected: ${selectedPath}${listed ? "" : " (not in the list: a filter hides it)"}`;
  }
  listTree = buildTree(l.files, (f) => f.path);
  const focused = focusedEntry();
  listRows = treeRows(listTree, closedFolders);
  drawRows(focused);
}

// The listed files as a tree, and as the rows that are open (#469). The page
// draws only the rows near the visible part of the explorer: a repository can
// have tens of thousands of changed files.
let listTree: TreeFolder<FileEntry> | undefined;
let listRows: Row<FileEntry>[] = [];
// The height of one row in pixels, measured on a drawn row. 0 until then.
let rowHeight = 0;
// The rows drawn above and below the visible part, so a short scroll shows rows at once.
const OVERSCAN = 20;
// One indent step of a row, as the folders of the tree had before.
const INDENT_PX = 14;

function fileButton(f: FileEntry, name: string): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  // The accessible name comes from the content, so it always holds the visible
  // text (WCAG 2.5.3): the status letter is for the eye and is hidden from
  // assistive technology, which hears the status word, the name and "reviewed".
  // The title has the full path, because the name has no folder in the tree.
  const status = `${f.status.charAt(0).toUpperCase()}${f.status.slice(1)}`;
  const letter = document.createElement("span");
  letter.setAttribute("aria-hidden", "true");
  letter.textContent = `${f.status[0]?.toUpperCase() ?? "?"}  `;
  const word = document.createElement("span");
  word.className = "sr-only";
  word.textContent = `${status}, `;
  const text = document.createElement("span");
  text.textContent = name;
  button.append(letter, word, text);
  if (f.reviewed) {
    const done = document.createElement("span");
    done.className = "sr-only";
    done.textContent = ", reviewed";
    button.append(done);
  }
  button.dataset["path"] = f.path;
  if (f.reviewed) button.classList.add("reviewed");
  button.title = f.path;
  button.disabled = fileRowsOff();
  button.addEventListener("click", () => openRepositoryFile(f.path));
  return button;
}

function folderButton(row: FolderRow): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "folder";
  button.dataset["folder"] = row.path;
  button.setAttribute("aria-expanded", String(row.open));
  const mark = document.createElement("span");
  mark.setAttribute("aria-hidden", "true");
  mark.textContent = row.open ? "▾ " : "▸ ";
  const text = document.createElement("span");
  text.textContent = `${row.name}/ (${String(row.count)} ${row.count === 1 ? "file" : "files"})`;
  button.append(mark, text);
  button.addEventListener("click", () => {
    // Open at first: a reviewer should not have to hunt for the changes. A
    // folder that the person closed stays closed after a refresh.
    if (closedFolders.has(row.path)) closedFolders.delete(row.path);
    else closedFolders.add(row.path);
    if (!listTree) return;
    listRows = treeRows(listTree, closedFolders);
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
  li.style.paddingLeft = `${String((row.level - 1) * INDENT_PX)}px`;
  li.append(row.kind === "folder" ? folderButton(row) : fileButton(row.item, row.name));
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
  if (index < 0 || rowHeight <= 0) return;
  explorer.scrollTop = listTop + index * rowHeight - explorer.clientHeight / 2;
  drawRows(undefined, false);
  restoreFocus(list, focused);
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

// A row that gets the focus by the keyboard comes into view, so the next rows are drawn.
list?.addEventListener("focusin", (e) => {
  if (restoringFocus) return;
  const row = (e.target as HTMLElement | null)?.closest?.("li");
  row?.scrollIntoView?.({ block: "nearest" });
});

// The folders that the person closed, by full path.
const closedFolders = new Set<string>();

/** The path of the file button or the folder that has the focus, if one has. */
function focusedEntry(): { attribute: "path" | "folder"; value: string } | undefined {
  const active = document.activeElement as HTMLElement | null | undefined;
  const path = active?.dataset?.["path"];
  if (path !== undefined) return { attribute: "path", value: path };
  const folder = active?.dataset?.["folder"];
  return folder === undefined ? undefined : { attribute: "folder", value: folder };
}

/**
 * A refresh builds the list again: put the focus back on the same entry. It
 * returns false when the entry is not drawn.
 */
function restoreFocus(
  list: HTMLElement,
  entry: { attribute: "path" | "folder"; value: string } | undefined,
): boolean {
  if (!entry) return true;
  const all = list.querySelectorAll?.<HTMLElement>("[data-path],[data-folder]") ?? [];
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

// The overview of the review: the progress and the findings that still count.
const overviewBox = document.getElementById("overview");
const overviewProgress = document.getElementById("overview-progress") as HTMLProgressElement | null;
const overviewLine = document.getElementById("overview-text");
let overviewRequest = 0;

function refreshOverview(): void {
  const request = ++overviewRequest;
  invoke<Overview | null>("review_overview")
    .then((o) => {
      if (request !== overviewRequest) return;
      if (overviewBox) overviewBox.hidden = o === null;
      if (!o) return;
      if (overviewProgress) overviewProgress.value = o.progress_percent;
      // Only a new text is written, so a screen reader is not told the same again.
      const text = overviewText(o);
      if (overviewLine && overviewLine.textContent !== text) overviewLine.textContent = text;
    })
    .catch(() => {
      // Without a review database the overview is left out: nothing to count yet.
      if (request === overviewRequest && overviewBox) overviewBox.hidden = true;
    });
}

// The patterns of the user are kept in the browser storage when it works.
const GLOBS_KEY = "diffy.generatedGlobs";
const globsInput = document.getElementById("globs") as HTMLTextAreaElement | null;
const globsStatus = document.getElementById("globs-status");
try {
  if (globsInput) globsInput.value = storedGlobs(window.localStorage.getItem(GLOBS_KEY));
} catch {
  // The patterns then last for this run only.
}

// Only the newest answer is shown: a slow older one must not replace it or
// clear a newer pattern error.
let listingRequest = 0;

// `overview` is false when only the view of the list changed (a search, a filter,
// a pattern): the review counts do not move, and they read each file with a
// reviewed mark or a finding.
function refreshListing(overview = true): void {
  const request = ++listingRequest;
  invoke<Listing | null>("repository_files", {
    input: {
      search: search?.value ?? "",
      show_generated: generated?.checked ?? false,
      generated_globs: parseGlobs(globsInput?.value ?? ""),
      status: parseStatus(statusFilter?.value ?? ""),
      reviewed: parseReviewed(reviewedFilter?.value ?? ""),
    },
  })
    .then((l) => {
      if (request !== listingRequest) return;
      setGlobsMessage("");
      if (l) renderListing(l);
      // The reviewed marks and the changed files moved: count again.
      if (overview) refreshOverview();
    })
    .catch((e: unknown) => {
      if (request !== listingRequest) return;
      const message = errorText(e);
      // A bad pattern keeps the last list and says which pattern to fix.
      // Another error is shown as any other error.
      if (isGlobError(message)) setGlobsMessage(message);
      else fail(e, "the changed files");
    });
}

function setGlobsMessage(message: string): void {
  if (globsStatus) globsStatus.textContent = message;
  if (globsInput) globsInput.setAttribute("aria-invalid", message === "" ? "false" : "true");
}

search?.addEventListener("input", () => refreshListing(false));
generated?.addEventListener("change", () => {
  markCustom();
  refreshListing(false);
});
statusFilter?.addEventListener("change", () => refreshListing(false));
reviewedFilter?.addEventListener("change", () => refreshListing(false));
// The list follows the box while the user types, after a short pause. The
// text is kept at once, so a crash does not lose it.
let globsTimer: number | undefined;
globsInput?.addEventListener("input", () => {
  globsTypedByHand = true;
  markCustom();
  try {
    window.localStorage.setItem(GLOBS_KEY, globsInput.value);
  } catch {
    // The patterns then last for this run only.
  }
  window.clearTimeout(globsTimer);
  globsTimer = window.setTimeout(() => refreshListing(false), 400);
});
refreshListing();

// The theme follows the system until the user cycles the control. The choice
// is kept in the browser storage when it works, and the app runs without it.
const THEME_KEY = "diffy.theme";
const themeButton = document.getElementById("theme");
const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

function storedPreference(): ThemePreference {
  try {
    return parsePreference(window.localStorage.getItem(THEME_KEY));
  } catch {
    return "system";
  }
}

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
  if (themeButton) themeButton.textContent = `Theme: ${pref}`;
}

let preference = storedPreference();
applyTheme(preference);
systemDark.addEventListener("change", () => applyTheme(preference));
themeButton?.addEventListener("click", () => {
  preference = nextPreference(preference);
  try {
    window.localStorage.setItem(THEME_KEY, preference);
  } catch {
    // The choice then lasts for this run only.
  }
  applyTheme(preference);
});

// A new input (from a second diffy, or a restored repository) replaces what is
// shown: the selection, the review and the findings start again.
function inputChanged(): void {
  selectFile(undefined);
  refreshComparison();
  refreshListing();
  reviewContext++;
  reviewKey = null;
  renderFindings([]);
  updateSelectedCopy();
  if (retryFindingsButton) retryFindingsButton.hidden = true;
  if (manualCopy) manualCopy.hidden = true;
  say("");
  refreshFindings();
}

revForm?.addEventListener("submit", (event) => {
  event.preventDefault();
  const base = revBase?.value ?? "";
  const head = revHead?.value ?? "";
  changeComparison(
    () => invoke<null>("compare_revisions", { base, head }),
    () => {
      const summary = `Showing the changes from ${base.trim()} to ${head.trim()}.`;
      inputChanged();
      startRenameSearch(summary);
    },
    (e) => sayRevisions(`The revisions were not compared: ${String(e)}`),
  );
});
revCancel?.addEventListener("click", () => {
  stopRenameSearch();
  invoke("cancel_renames").catch(fail);
  sayRevisions("The search for renames was stopped.");
});
revWorktree?.addEventListener("click", () => {
  changeComparison(
    () => invoke<null>("compare_worktree"),
    () => {
      stopRenameSearch();
      sayRevisions("Showing the worktree.");
      inputChanged();
    },
    (e) => sayRevisions(`The worktree was not opened: ${String(e)}`),
  );
});

// A second `diffy` forwards its input to this window. Rust reads it into a
// snapshot first, so the event only says "look again".
listen("diffy-changed", inputChanged).catch(fail);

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
  /** Carried from the review of earlier commits (O-05). */
  carried: boolean;
  /** A carried finding that stayed on the earlier commits: its lines changed or its file is gone. */
  outdated: boolean;
}

interface ReviewFindings {
  review_key: number;
  findings: Finding[];
}

interface FindingSelection {
  review_key: number;
  ids: number[] | null;
}

const review = document.getElementById("review");
const selected = document.getElementById("selected");
const markButton = document.getElementById("mark-reviewed") as HTMLButtonElement | null;
const addButton = document.getElementById("f-add") as HTMLButtonElement | null;
const findingsList = document.getElementById("findings");
const copySelectedButton = document.getElementById(
  "copy-selected-findings",
) as HTMLButtonElement | null;
const copyAllButton = document.getElementById("copy-findings") as HTMLButtonElement | null;
const retryFindingsButton = document.getElementById("retry-findings") as HTMLButtonElement | null;
const manualCopy = document.getElementById("manual-copy") as HTMLDivElement | null;
const manualCopyText = document.getElementById("manual-copy-text") as HTMLTextAreaElement | null;
const reviewStatus = document.getElementById("review-status");
let selectedPath: string | undefined;
let reviewKey: number | null = null;
let reviewContext = 0;

function say(message: string): void {
  if (reviewStatus) reviewStatus.textContent = message;
}

function selectFile(path: string | undefined): void {
  selectedPath = path;
  if (selected) selected.textContent = path === undefined ? "Select a file." : `Selected: ${path}`;
  updateReviewControls();
  applyDiscussionMarks();
}

function updateReviewControls(): void {
  const disabled = selectedPath === undefined || comparisonChangePending;
  if (markButton) markButton.disabled = disabled;
  if (addButton) addButton.disabled = disabled;
}

function selectedFindingIds(): number[] {
  const checked = findingsList?.querySelectorAll<HTMLInputElement>(
    'input[type="checkbox"]:checked',
  );
  return Array.from(checked ?? [], (input) => Number(input.value));
}

function updateSelectedCopy(): void {
  if (copySelectedButton) {
    copySelectedButton.disabled = reviewKey === null || selectedFindingIds().length === 0;
  }
  if (copyAllButton) copyAllButton.disabled = reviewKey === null;
}

function renderFindings(findings: Finding[], preserveSelection = false): void {
  if (!findingsList) return;
  const selectedIds = new Set(
    preserveSelection
      ? selectedIdsForRefresh(
          findings.map((finding) => finding.id),
          selectedFindingIds(),
        )
      : [],
  );
  findingsList.replaceChildren(
    ...findings.map((f) => {
      const li = document.createElement("li");
      const label = document.createElement("label");
      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.value = String(f.id);
      checkbox.checked = selectedIds.has(f.id);
      checkbox.addEventListener("change", updateSelectedCopy);
      label.append(checkbox, ` ${describeReviewFinding(f)} `);
      li.append(label);
      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.textContent = f.resolved ? "Reopen" : "Resolve";
      toggle.addEventListener("click", () => {
        invoke("resolve_finding", { id: f.id, resolved: !f.resolved })
          .then(refreshFindings)
          .catch((e: unknown) => say(String(e)));
      });
      li.append(toggle);
      return li;
    }),
  );
  updateSelectedCopy();
}

let findingsRequest = 0;

/** The start of the message that a failed load of the findings shows. */
const LOAD_ERROR = "Could not load review findings:";

function refreshFindings(): void {
  // A finding was added or resolved: the counts move.
  refreshOverview();
  const request = ++findingsRequest;
  const previousReviewKey = reviewKey;
  invoke<ReviewFindings | null>("review_findings")
    .then((result) => {
      if (request !== findingsRequest) return;
      if (result === null) {
        reviewKey = null;
        if (review) review.hidden = true;
        renderFindings([]);
        if (retryFindingsButton) retryFindingsButton.hidden = true;
        say("");
        return;
      }
      const { review_key, findings } = result;
      reviewKey = review_key;
      if (review) review.hidden = false;
      renderFindings(findings, previousReviewKey === review_key);
      if (retryFindingsButton) retryFindingsButton.hidden = true;
      if (manualCopy) manualCopy.hidden = true;
      if (manualCopyText) manualCopyText.value = "";
      // Clear only the message of an earlier failed load. A message about an action
      // ("Finding added.") stays: the reload that follows it must not wipe it.
      if (reviewStatus?.textContent?.startsWith(LOAD_ERROR)) say("");
    })
    .catch((e: unknown) => {
      if (request !== findingsRequest) return;
      if (review) review.hidden = false;
      say(`${LOAD_ERROR} ${String(e)}. Retry to try again.`);
      if (retryFindingsButton) retryFindingsButton.hidden = false;
    });
}

retryFindingsButton?.addEventListener("click", () => {
  if (retryFindingsButton) retryFindingsButton.hidden = true;
  refreshFindings();
});

markButton?.addEventListener("click", () => {
  if (!selectedPath || comparisonChangePending) return;
  invoke("mark_file_reviewed", { path: selectedPath })
    .then(() => {
      say("Marked as reviewed.");
      refreshListing();
    })
    .catch((e: unknown) => say(String(e)));
});

document.getElementById("finding-form")?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!selectedPath || comparisonChangePending) return;
  const value = (id: string): string =>
    (document.getElementById(id) as HTMLInputElement | HTMLTextAreaElement).value;
  invoke("add_review_finding", {
    input: {
      path: selectedPath,
      start_line: Number(value("f-start")),
      end_line: Number(value("f-end")),
      severity: value("f-severity"),
      category: value("f-category"),
      notes: value("f-notes"),
    },
  })
    .then(() => {
      (document.getElementById("f-notes") as HTMLTextAreaElement).value = "";
      say("Finding added.");
      refreshFindings();
    })
    .catch((e: unknown) => say(String(e)));
});

function copyFindings(ids: number[] | null): void {
  if (reviewKey === null) return;
  const context = reviewContext;
  const key = reviewKey;
  const isCurrent = () => context === reviewContext && key === reviewKey;
  const selection: FindingSelection = { review_key: key, ids };
  copyFindingMarkdown(
    () => invoke<string>("findings_markdown", { selection }),
    (text) => navigator.clipboard.writeText(text),
    ids === null ? "No unresolved findings." : "No selected findings.",
    isCurrent,
  )
    .then((result) => {
      if (result === undefined || !isCurrent()) return;
      if (result.kind === "manual") {
        if (manualCopy) manualCopy.hidden = false;
        if (manualCopyText) manualCopyText.value = result.markdown;
        say("Clipboard access failed. Copy the Markdown shown below manually.");
      } else {
        if (manualCopy) manualCopy.hidden = true;
        if (manualCopyText) manualCopyText.value = "";
        say(result.message);
      }
    })
    .catch((e: unknown) => {
      if (isCurrent()) say(String(e));
    });
}

copySelectedButton?.addEventListener("click", () => {
  const ids = selectedFindingIds();
  if (reviewKey !== null && ids.length > 0) copyFindings(ids);
});

copyAllButton?.addEventListener("click", () => {
  copyFindings(null);
});

refreshFindings();

function setViewMode(unified: boolean, redraw = true): void {
  unifiedMode = unified;
  const button = document.getElementById("view-mode");
  if (button) button.textContent = `View: ${unifiedMode ? "unified" : "side by side"}`;
  if (redraw && last) show(last);
}

document.getElementById("view-mode")?.addEventListener("click", () => {
  setViewMode(!unifiedMode);
});

// Saved sessions (C-08): Rust reads the paths of the open files and the files
// again on restore. The page sends a name and a view, and an id.
interface SavedEntry {
  id: number;
  name: string;
}

const saveSessionButton = document.getElementById("save-session") as HTMLButtonElement | null;
const sessionSelect = document.getElementById("sessions") as HTMLSelectElement | null;
const restoreSessionButton = document.getElementById("restore-session") as HTMLButtonElement | null;
const deleteSessionButton = document.getElementById("delete-session") as HTMLButtonElement | null;
const renameSessionButton = document.getElementById("rename-session") as HTMLButtonElement | null;
const renameDialog = document.getElementById("rename") as HTMLDialogElement | null;
const renameForm = document.getElementById("rename-form") as HTMLFormElement | null;
const renameName = document.getElementById("rename-name") as HTMLInputElement | null;
const renameStatus = document.getElementById("rename-status");
const renameCancel = document.getElementById("rename-cancel");
const renameSave = document.getElementById("rename-save") as HTMLButtonElement | null;
const sessionStatus = document.getElementById("session-status");

function saySession(message: string): void {
  if (sessionStatus) sessionStatus.textContent = message;
}

// With no saved session the list says so, in words. Its value is not a number, so
// no action can take it for a session.
const NO_SESSION = "none";
function noSessionOption(): HTMLOptionElement {
  const option = new Option("No saved sessions", NO_SESSION, true, true);
  option.disabled = true;
  return option;
}
function hasSessions(): boolean {
  const first = sessionSelect?.options[0];
  return first !== undefined && first.value !== NO_SESSION;
}

function refreshSessions(select?: number): Promise<void> {
  const placeholder = noSessionOption();
  return invoke<SavedEntry[]>("list_sessions")
    .then((entries) => {
      if (!sessionSelect || !restoreSessionButton) return;
      sessionSelect.replaceChildren(
        ...(entries.length === 0
          ? [placeholder]
          : entries.map((e) => {
              const option = new Option(e.name, String(e.id));
              // The stored name, exact: option.text collapses white space.
              option.dataset["name"] = e.name;
              return option;
            })),
      );
      if (select !== undefined) sessionSelect.value = String(select);
      sessionSelect.disabled = entries.length === 0;
      restoreSessionButton.disabled = entries.length === 0;
      if (renameSessionButton) renameSessionButton.disabled = entries.length === 0;
      disarmDelete();
    })
    .catch((e: unknown) => {
      // No data folder: the controls stay off and the reason is shown once.
      saySession(String(e));
    });
}

// Rename: a small dialog, because the window may not show a browser prompt. Rust
// checks the name (1 to 100 characters) and says what is wrong.
// The id is taken when the dialog opens: a refresh of the list while it is open
// must not move the rename to another session.
let renameId: number | null = null;
let renaming = false;

renameSessionButton?.addEventListener("click", () => {
  const option = sessionSelect?.selectedOptions[0];
  if (!renameDialog || renameDialog.open || !option) return;
  renameId = Number(option.value);
  if (renameName) renameName.value = option.dataset["name"] ?? option.text;
  if (renameStatus) renameStatus.textContent = "";
  renameDialog.showModal();
  renameName?.select();
});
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
  invoke("rename_session", { id, name: renameName.value })
    .then(() => {
      const name = renameName.value.trim();
      renameDialog?.close();
      saySession(`Renamed: ${name}`);
      return refreshSessions(id);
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

function updateDeleteButton(): void {
  if (!deleteSessionButton || !sessionSelect) return;
  deleteSessionButton.disabled = deleting || comparisonChangePending || !hasSessions();
  deleteSessionButton.textContent =
    deleteConfirm.armedId === undefined ? "Delete session" : "Click again to delete";
}

function disarmDelete(announce = false): void {
  window.clearTimeout(deleteTimer);
  deleteTimer = undefined;
  const wasArmed = deleteConfirm.armedId !== undefined;
  deleteConfirm.disarm();
  updateDeleteButton();
  if (announce && wasArmed) saySession("Delete cancelled.");
}

sessionSelect?.addEventListener("change", () => {
  disarmDelete(true);
});
deleteSessionButton?.addEventListener("click", () => {
  const id = Number(sessionSelect?.value);
  if (!Number.isInteger(id) || deleting) return;
  const press = deleteConfirm.press(id, performance.now());
  if (press === "ignore") return;
  const name = sessionSelect?.selectedOptions[0]?.text ?? "";
  if (press === "arm") {
    window.clearTimeout(deleteTimer);
    deleteTimer = window.setTimeout(() => {
      disarmDelete(true);
    }, 4000);
    updateDeleteButton();
    saySession(`Press Delete session again to delete: ${name}`);
    return;
  }
  disarmDelete();
  deleting = true;
  updateDeleteButton();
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
      updateDeleteButton();
      // A disabled button loses the focus: put it on the list instead.
      if (deleteSessionButton?.disabled) sessionSelect?.focus();
    });
});

saveSessionButton?.addEventListener("click", () => {
  const [base, head] = last?.sides ?? [];
  if (comparisonChangePending) return;
  if (!base || !head) {
    saySession("The session was not saved: no comparison is open.");
    return;
  }
  const name = sessionName(base.label, head.label, new Date());
  invoke<number>("save_session", {
    input: {
      name,
      view: unifiedMode ? "unified" : "side",
      intraline: intralineMode,
      collapse: collapseMode,
      context_lines: contextLines,
      show_generated: generated?.checked ?? false,
      generated_globs: parseGlobs(globsInput?.value ?? ""),
      scroll_line: view?.topLine() ?? 0,
    },
  })
    .then((id) => {
      saySession(`Saved: ${name}`);
      refreshSessions(id);
    })
    .catch((e: unknown) => saySession(`The session was not saved: ${String(e)}`));
});

restoreSessionButton?.addEventListener("click", () => {
  const id = Number(sessionSelect?.value);
  if (!Number.isInteger(id)) return;
  changeComparison(
    () => invoke<Restore>("restore_session", { id }),
    (r) => {
      saySession(describeRestore(r));
      if (!r.restored) return;
      selectFile(undefined);
      // The refresh below draws the restored files in the restored view.
      setViewMode(r.view === "unified", false);
      // The profile of the session: the intraline mode and the context collapse.
      intralineMode = parseMode(r.intraline);
      if (intralineSelect) intralineSelect.value = intralineMode;
      setCollapseMode(r.collapse, false);
      setContextLines(r.context_lines, false);
      setGeneratedSettings(r.show_generated, r.generated_globs);
      pendingScrollLine = r.scroll_line;
      if (r.repository) {
        // A restored repository replaces the review. The selected file is set
        // after the change is complete, because a refresh that waited for the
        // change clears the selection.
        restoredSelection = r.selected_file;
        inputChanged();
        // Two restored revisions look for renamed files again, as a new comparison
        // does. The status of the revision form is not about this restore.
        if (r.revisions) startRenameSearch("Showing the revisions of the session.");
        else sayRevisions("");
      } else {
        refreshComparison();
      }
    },
    (e) => saySession(`The session was not restored: ${String(e)}`),
    () => {
      if (restoredSelection !== null) selectFile(restoredSelection);
      restoredSelection = null;
    },
  );
});

refreshSessions();

function setContextLines(n: number, redraw = true): void {
  contextLines = Math.min(MAX_CONTEXT_LINES, Math.max(0, Math.round(Number.isFinite(n) ? n : 3)));
  if (contextInput) contextInput.value = String(contextLines);
  if (redraw && last) show(last);
}

contextInput?.addEventListener("change", () => {
  markCustom();
  // An empty field is not 0 lines: it is the default.
  setContextLines(contextInput.value.trim() === "" ? 3 : Number(contextInput.value));
});

// The generated-file visibility and the user's patterns belong to a profile too
// (Q82, Q81): they are set on the controls of the explorer, and the list is read again.
//
// A profile or a session with no patterns does not discard patterns that the person
// typed and did not save: the text stays. Patterns that a profile set are replaced.
let globsTypedByHand = false;
function setGeneratedSettings(show: boolean, globs: readonly string[]): void {
  if (generated) generated.checked = show;
  const keep = globs.length === 0 && globsTypedByHand;
  if (globsInput && !keep) {
    globsTypedByHand = false;
    globsInput.value = globs.join("\n");
    try {
      window.localStorage.setItem(GLOBS_KEY, globsInput.value);
    } catch {
      // The patterns stay on the page for this run.
    }
  }
  refreshListing(false);
}

function setCollapseMode(collapse: boolean, redraw = true): void {
  collapseMode = collapse;
  const button = document.getElementById("collapse-mode");
  if (button) button.textContent = `Context: ${collapseMode ? "collapsed" : "all lines"}`;
  if (redraw && last) show(last);
}

document.getElementById("collapse-mode")?.addEventListener("click", () => {
  markCustom();
  setCollapseMode(!collapseMode);
});

// Open two files from a file dialog (C-02b, Q87). Rust opens the dialog and
// reads the files; the page sends no path and has no dialog permission. The
// pair opens like a second `diffy <left> <right>`: in a tab of its own.
const openFiles = document.getElementById("open-files") as HTMLButtonElement | null;
// Not `changeComparison`: that ends the pull request view and drops a running
// read before Rust answers, and a cancel must change nothing. Rust tells the
// page about a new pair with `diffy-changed` and `diffy-tabs-changed`, as for a
// second diffy, so the reply only ends what belonged to the tab that went away.
openFiles?.addEventListener("click", () => {
  if (openFilesBusy || comparisonChangePending) return;
  openFilesBusy = true;
  updateComparisonControls();
  invoke<"opened" | "cancelled">("open_files")
    .then((result) => {
      if (result !== "opened") return;
      // A new tab is active: as for a tab switch, the pull request view and
      // the search for renames of the tab that went away are over.
      setOpenedPr(undefined);
      stopRenameSearch();
    })
    .catch((e: unknown) => fail(e, "the files"))
    .finally(() => {
      openFilesBusy = false;
      updateComparisonControls();
      openFiles.focus();
    });
});

// Compare two pasted texts (C-02). Rust keeps them as the current comparison, so
// the swap works as for files. The texts are plain strings: no file is named.
const pasteDialog = document.getElementById("paste") as HTMLDialogElement | null;
const pasteOpen = document.getElementById("paste-open") as HTMLButtonElement | null;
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

pasteOpen?.addEventListener("click", () => {
  if (comparisonChangePending || pasteBusy || pasteDialog?.open) return;
  if (pasteStatus) pasteStatus.textContent = "";
  pasteDialog?.showModal();
  pasteBase?.focus();
});
pasteCancel?.addEventListener("click", () => {
  if (!pasteBusy) pasteDialog?.close();
});
pasteDialog?.addEventListener("cancel", (event) => {
  if (pasteBusy) event.preventDefault();
});
pasteDialog?.addEventListener("close", () => {
  if (pasteBase) pasteBase.value = "";
  if (pasteHead) pasteHead.value = "";
  pasteOpen?.focus();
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
      showIfPresent(c);
      pasteDialog.close();
    },
    (e) => {
      if (pasteStatus) pasteStatus.textContent = String(e);
    },
    () => {
      setPasteBusy(false);
      if (pasteDialog.open) pasteCompare?.focus();
      else pasteOpen?.focus();
    },
  );
});

// The servers that the person added (O-01, Q86). The token goes to Rust and
// never comes back: the field is cleared as soon as the form is sent, and the
// list shows only what the server said (as text, never as markup).
const serversDialog = document.getElementById("servers") as HTMLDialogElement | null;
const serversOpen = document.getElementById("servers-open") as HTMLButtonElement | null;
const serversList = document.getElementById("servers-list");
const serversEmpty = document.getElementById("servers-empty");
const serversUrl = document.getElementById("servers-url") as HTMLInputElement | null;
const serversToken = document.getElementById("servers-token") as HTMLInputElement | null;
const serversHttp = document.getElementById("servers-http") as HTMLInputElement | null;
const serversStatus = document.getElementById("servers-status");
const serversAdd = document.getElementById("servers-add") as HTMLButtonElement | null;
const serversClose = document.getElementById("servers-close") as HTMLButtonElement | null;
const serverRemoveConfirm = new Confirm();
let serversBusy = false;
let serversShown: ServerInstance[] = [];
// Each list request has a number, so an older reply cannot replace a newer one.
let serversListSeq = 0;

function setServersBusy(busy: boolean): void {
  serversBusy = busy;
  // Close and Escape stay on while busy: a credential store that waits for an
  // unlock prompt must not lock the app. The token is already cleared.
  if (serversAdd) serversAdd.disabled = busy;
  if (serversUrl) serversUrl.readOnly = busy;
  if (serversToken) serversToken.readOnly = busy;
}

/** Draw the list. `focusIndex` gives the focus to the Remove button of that
 * server again: the list is built anew, and the focus would be lost. */
function drawServers(focusIndex?: number): void {
  if (!serversList) return;
  serversList.replaceChildren();
  serversEmpty?.toggleAttribute("hidden", serversShown.length > 0);
  serversShown.forEach((server, index) => {
    const item = document.createElement("li");
    const name = document.createElement("strong");
    name.textContent = server.url;
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = serverRemoveConfirm.armedId === index ? "Click again to remove" : "Remove";
    remove.setAttribute("aria-label", `${remove.textContent} ${server.url}`);
    remove.addEventListener("click", () => removeServer(index));
    item.append(name, " ", remove);
    const about = document.createElement("span");
    about.className = "server-note";
    about.textContent = describeServer(server);
    item.append(about);
    for (const note of [plainHttpNote(server), oldVersionNote(server)]) {
      if (!note) continue;
      const warn = document.createElement("span");
      warn.className = "server-note";
      warn.textContent = note;
      item.append(warn);
    }
    serversList.append(item);
  });
  if (focusIndex !== undefined) {
    serversList.querySelectorAll("button")[focusIndex]?.focus();
  }
}

/** Read the list again. After a removal the focus goes to the first Remove
 * button, or to the address field when no server is left. */
function refreshServers(focusFirst = false): Promise<void> {
  const seq = ++serversListSeq;
  return invoke<ServerInstance[]>("list_instances")
    .then((list) => {
      if (seq !== serversListSeq) return;
      serversShown = list;
      serverRemoveConfirm.disarm();
      drawServers(focusFirst && list.length > 0 ? 0 : undefined);
      if (focusFirst && list.length === 0) serversUrl?.focus();
    })
    .catch((e) => {
      if (serversStatus) serversStatus.textContent = String(e);
    });
}

function removeServer(index: number): void {
  const server = serversShown[index];
  if (!server || serversBusy) return;
  const press = serverRemoveConfirm.press(index, performance.now());
  if (press !== "confirm") {
    drawServers(index);
    if (press === "arm" && serversStatus) {
      serversStatus.textContent = `Click Remove again to remove ${server.url} and its token.`;
    }
    return;
  }
  setServersBusy(true);
  invoke("remove_instance", { url: server.url })
    .then(() => {
      if (serversStatus) serversStatus.textContent = `Removed ${server.url}.`;
      return refreshServers(true);
    })
    .catch((e) => {
      if (serversStatus) serversStatus.textContent = String(e);
    })
    .finally(() => setServersBusy(false));
}

serversOpen?.addEventListener("click", () => {
  if (serversDialog?.open) return;
  if (serversStatus) {
    serversStatus.textContent = serversBusy ? "Still working on the last request…" : "";
  }
  serversDialog?.showModal();
  serversUrl?.focus();
  void refreshServers();
  void refreshGithub();
});
serversClose?.addEventListener("click", () => serversDialog?.close());
serversDialog?.addEventListener("close", () => {
  if (serversToken) serversToken.value = "";
  if (serversHttp) serversHttp.checked = false;
  serverRemoveConfirm.disarm();
  githubRemoveConfirm.disarm();
  // A sign-in must not go on where the person cannot see it. The close event
  // comes one task late, so a dialog that is open again is left alone.
  if (githubWaiting && !serversDialog?.open) cancelGithubSignIn(false);
  serversOpen?.focus();
});
document.getElementById("servers-form")?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!serversDialog?.open || serversBusy) return;
  const url = serversUrl?.value ?? "";
  const token = serversToken?.value ?? "";
  const problem = addProblem(url, token);
  if (problem) {
    if (serversStatus) serversStatus.textContent = problem;
    return;
  }
  // The token leaves the page now: a retry needs it typed again.
  if (serversToken) serversToken.value = "";
  setServersBusy(true);
  if (serversStatus) serversStatus.textContent = "Checking the server…";
  invoke<ServerInstance>("add_onedev_instance", {
    input: { url, token, accept_plain_http: serversHttp?.checked ?? false },
  })
    .then((added) => {
      if (serversStatus) serversStatus.textContent = `Added ${added.url}.`;
      if (serversUrl) serversUrl.value = "";
      if (serversHttp) serversHttp.checked = false;
      return refreshServers();
    })
    .catch((e) => {
      if (serversStatus) serversStatus.textContent = String(e);
    })
    .finally(() => {
      setServersBusy(false);
      serversToken?.focus();
    });
});

// The GitHub accounts and the sign-in with the device flow (G-01). Rust keeps
// the token and the device code. The page shows the user code and the address
// as text. The address is not a link: a link would open in this window, and
// the window has no permission to open the browser.
const githubList = document.getElementById("github-list");
const githubEmpty = document.getElementById("github-empty");
const githubSignIn = document.getElementById("github-sign-in") as HTMLButtonElement | null;
const githubCode = document.getElementById("github-code");
const githubUrl = document.getElementById("github-url");
const githubExpiry = document.getElementById("github-expiry");
const githubUserCode = document.getElementById("github-user-code");
const githubCopy = document.getElementById("github-copy") as HTMLButtonElement | null;
const githubCancel = document.getElementById("github-cancel") as HTMLButtonElement | null;
const githubStatus = document.getElementById("github-status");
const githubRemoveConfirm = new Confirm();
let githubShown: GithubAccount[] = [];
let githubListSeq = 0;
// Each sign-in has a number. A cancel adds one, so a late answer of an
// earlier sign-in changes nothing.
let githubSignInSeq = 0;
// A sign-in started and did not end yet.
let githubWaiting = false;
// A cancel was sent and its answer has not come yet. Sign in to GitHub stays
// off, so a new sign-in cannot start while Rust still waits for a save.
let githubCancelling = false;
let githubBusy = false;

function sayGithub(text: string): void {
  if (githubStatus) githubStatus.textContent = text;
}

function hideGithubCode(): void {
  if (githubCode) githubCode.hidden = true;
  if (githubUserCode) githubUserCode.textContent = "";
  if (githubUrl) githubUrl.textContent = "";
  if (githubExpiry) githubExpiry.textContent = "";
  if (githubSignIn) githubSignIn.disabled = false;
  githubWaiting = false;
}

function accountButton(text: string, label: string, onClick: () => void): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = text;
  b.setAttribute("aria-label", label);
  b.addEventListener("click", onClick);
  return b;
}

/** Draw the accounts. `focusRemove` gives the focus to the Remove button of
 * that account again: the list is built anew, and the focus would be lost. */
function drawGithub(focusRemove?: number): void {
  if (!githubList) return;
  githubList.replaceChildren();
  githubEmpty?.toggleAttribute("hidden", githubShown.length > 0);
  githubShown.forEach((account, index) => {
    const item = document.createElement("li");
    const name = document.createElement("strong");
    name.textContent = account.login;
    item.append(name);
    if (!account.selected) {
      item.append(
        " ",
        accountButton("Select", `Select ${account.login}`, () => selectGithub(index)),
      );
    }
    const removeText = githubRemoveConfirm.armedId === index ? "Click again to remove" : "Remove";
    const remove = accountButton(removeText, `${removeText} ${account.login}`, () =>
      removeGithub(index),
    );
    remove.dataset.remove = String(index);
    item.append(" ", remove);
    const about = document.createElement("span");
    about.className = "server-note";
    about.textContent = describeAccount(account);
    item.append(about);
    githubList.append(item);
  });
  if (focusRemove !== undefined) {
    githubList.querySelector<HTMLButtonElement>(`button[data-remove="${focusRemove}"]`)?.focus();
  }
}

function refreshGithub(): Promise<void> {
  const seq = ++githubListSeq;
  return invoke<GithubAccount[]>("list_github_accounts")
    .then((list) => {
      if (seq !== githubListSeq) return;
      githubShown = list;
      githubRemoveConfirm.disarm();
      drawGithub();
    })
    .catch((e) => sayGithub(String(e)));
}

/** Select an account, then ask GitHub whether its token still works. */
function selectGithub(index: number): void {
  const account = githubShown[index];
  if (!account || githubBusy) return;
  githubBusy = true;
  const userId = account.user_id;
  githubListSeq++;
  invoke<GithubAccount[]>("select_github_account", { input: { user_id: userId } })
    .then((list) => {
      githubShown = list;
      githubRemoveConfirm.disarm();
      drawGithub(list.findIndex((a) => a.user_id === userId));
      sayGithub(`Selected ${account.login}. Checking the account on GitHub…`);
      return invoke<GithubAccount>("check_github_account", { input: { user_id: userId } }).then(
        (checked) => {
          githubShown = githubShown.map((a) => (a.user_id === userId ? checked : a));
          drawGithub(githubShown.findIndex((a) => a.user_id === userId));
          sayGithub(
            checked.signed_in
              ? `Selected ${checked.login}.`
              : `${checked.login} is signed out: sign in again.`,
          );
        },
        (e) => sayGithub(`Selected ${account.login}. The check did not work: ${String(e)}`),
      );
    })
    .catch((e) => sayGithub(String(e)))
    .finally(() => {
      githubBusy = false;
    });
}

function removeGithub(index: number): void {
  const account = githubShown[index];
  if (!account || githubBusy) return;
  const press = githubRemoveConfirm.press(index, performance.now());
  if (press !== "confirm") {
    drawGithub(index);
    if (press === "arm") {
      sayGithub(`Click Remove again to remove ${account.login} and its token.`);
    }
    return;
  }
  githubBusy = true;
  githubListSeq++;
  invoke<GithubAccount[]>("remove_github_account", { input: { user_id: account.user_id } })
    .then((list) => {
      githubShown = list;
      githubRemoveConfirm.disarm();
      drawGithub(list.length > 0 ? 0 : undefined);
      if (list.length === 0) githubSignIn?.focus();
      sayGithub(`Removed ${account.login} and its token.`);
    })
    .catch((e) => sayGithub(String(e)))
    .finally(() => {
      githubBusy = false;
    });
}

// The number of the sign-in that the page shows, from the start answer.
// `null` while the start still runs.
let githubSignInId: number | null = null;
// The start of a sign-in was sent and has not answered yet.
let githubStarting = false;

function endGithubCancel(): void {
  githubCancelling = false;
  githubSignIn?.removeAttribute("aria-disabled");
}

function cancelGithubSignIn(focus: boolean): void {
  const id = githubSignInId;
  githubSignInSeq++;
  hideGithubCode();
  githubSignInId = null;
  // The button keeps the focus but does nothing until the cancel is done.
  githubCancelling = true;
  githubSignIn?.setAttribute("aria-disabled", "true");
  if (focus) githubSignIn?.focus();
  if (id === null && !githubStarting) {
    // Nothing runs: there is nothing to stop and nothing to say.
    endGithubCancel();
    return;
  }
  if (id === null) {
    // The start still runs, so no code exists and nothing can be stored. The
    // start answer cancels that sign-in by its number (see the click handler).
    sayGithub(cancelMessage("stopped"));
    return;
  }
  sayGithub("Cancelling the sign-in…");
  // Rust waits while a token is being saved, then says what happened to
  // this sign-in only.
  invoke<CancelOutcome>("cancel_github_sign_in", { input: { sign_in: id } })
    .then((answer) => {
      sayGithub(cancelMessage(answer.outcome, answer.error));
      if (answer.outcome === "signed_in") return refreshGithub();
    })
    .catch((e) => sayGithub(`The cancel did not work: ${String(e)}`))
    .finally(endGithubCancel);
}

githubSignIn?.addEventListener("click", () => {
  if (githubWaiting || githubCancelling) return;
  const seq = ++githubSignInSeq;
  const current = () => seq === githubSignInSeq;
  // The start answered for this click: from then on its cancel ends the wait.
  let answered = false;
  githubWaiting = true;
  githubStarting = true;
  githubSignInId = null;
  githubSignIn.disabled = true;
  sayGithub("Asking GitHub for a code…");
  invoke<SignInStart>("start_github_sign_in")
    .then((start) => {
      answered = true;
      githubStarting = false;
      if (!current()) {
        // Cancelled while the start ran: stop this sign-in by its number. Its
        // answer says nothing new, so the line stays as the cancel set it.
        return invoke("cancel_github_sign_in", { input: { sign_in: start.sign_in } })
          .catch(() => undefined)
          .finally(endGithubCancel);
      }
      githubSignInId = start.sign_in;
      if (githubUserCode) githubUserCode.textContent = formatUserCode(start.user_code);
      if (githubUrl) {
        githubUrl.textContent = verificationUrlIsGithub(start.verification_uri)
          ? start.verification_uri
          : GITHUB_DEVICE_URL;
      }
      if (githubExpiry) githubExpiry.textContent = expiryText(start.expires_in);
      if (githubCode) githubCode.hidden = false;
      githubUserCode?.focus();
      sayGithub("Waiting for you to authorize Diffy on GitHub…");
      return invoke<GithubAccount>("finish_github_sign_in", {
        input: { sign_in: start.sign_in },
      }).then((account) => {
        if (!current()) return;
        hideGithubCode();
        githubSignInId = null;
        sayGithub(`Signed in as ${account.login}. The account is selected.`);
        githubSignIn.focus();
        return refreshGithub();
      });
    })
    .catch((e) => {
      if (!answered) githubStarting = false;
      if (!current()) {
        // A start that failed after a cancel has nothing to stop. After a
        // start answer, the cancel itself ends the wait, and its answer
        // gives a finish error that is not a cancel (outcome `failed`).
        if (!answered) endGithubCancel();
        return;
      }
      hideGithubCode();
      githubSignInId = null;
      sayGithub(signInMessage(e, false));
      githubSignIn.focus();
    });
});
githubCancel?.addEventListener("click", () => cancelGithubSignIn(true));
githubCopy?.addEventListener("click", () => {
  const code = githubUserCode?.textContent ?? "";
  const write = navigator.clipboard
    ? navigator.clipboard.writeText(code)
    : Promise.reject(new Error("no clipboard"));
  write.then(
    () => sayGithub("Copied the code. Waiting for you to authorize Diffy on GitHub…"),
    () => sayGithub("The code could not be copied: select it and copy it."),
  );
});

// The pull requests of a GitHub repository (G-02) or of a project on a OneDev
// server that was added (O-02). Rust asks the server with the token of the
// credential store: the page has no token here. What the server says (the
// titles) is shown as text only.
const prsDialog = document.getElementById("prs") as HTMLDialogElement | null;
const prsOpen = document.getElementById("prs-open") as HTMLButtonElement | null;
const prsServer = document.getElementById("prs-server") as HTMLSelectElement | null;
const prsProject = document.getElementById("prs-project") as HTMLInputElement | null;
const prsOpenOnly = document.getElementById("prs-open-only") as HTMLInputElement | null;
const prsStatus = document.getElementById("prs-status");
const prsList = document.getElementById("prs-list");
const prsListButton = document.getElementById("prs-list-button") as HTMLButtonElement | null;
const prsPrev = document.getElementById("prs-prev") as HTMLButtonElement | null;
const prsNext = document.getElementById("prs-next") as HTMLButtonElement | null;
const prsClose = document.getElementById("prs-close") as HTMLButtonElement | null;
// Each request has a number, so an older reply cannot replace a newer one.
let prsSeq = 0;
// The server and the project of the list that is shown: an Open button uses
// these, not what the form holds now.
// The next and previous page use them too, with the offset of the page shown.
let prsListed: { url: string; project: string; openOnly: boolean; offset: number } | undefined;

function showRevisionsSection(): void {
  const section = document.getElementById("revisions");
  if (section instanceof HTMLDetailsElement) section.open = true;
}

/** Open a pull request of the list: ask Rust for its two commits in the open
 * repository, then compare them as the revisions form does. */
function openPullRequest(number: number, from?: { url: string; project: string }): void {
  const listed = from ?? prsListed;
  if (!listed) return;
  if (comparisonChangePending) {
    setPrsStatus("Another change is in progress. Try again in a moment.");
    return;
  }
  setPrsStatus(`Opening pull request #${number}…`);
  const input = { url: listed.url, project: listed.project, number };
  changeComparison(
    () =>
      invoke<PullRequestRevisions>("pull_request_revisions", { input })
        .then((r) =>
          invoke<null>("compare_revisions", { base: r.base, head: r.head }).then(() => r),
        )
        // Rust records the pair that is open now, and offers the findings of the
        // last review (Q94). A failed offer does not stop the Open.
        .then((r) =>
          invoke<CarryOffer | null>("pull_request_carry_offer", { input }).then(
            (offer) => ({ r, offer: carryOfferText(offer) }),
            (e: unknown) => ({ r, offer: carryOfferFailed(e) }),
          ),
        ),
    ({ r, offer }) => {
      prsDialog?.close();
      setOpenedPr(input, { base: r.base, head: r.head });
      if (prCarry) prCarry.hidden = !offer.shown;
      // The line that says what is shown is in the revisions section: open it
      // first, so the line is seen and announced, and let the two fields hold
      // the commits that are shown.
      showRevisionsSection();
      if (revBase) revBase.value = r.base;
      if (revHead) revHead.value = r.head;
      inputChanged();
      startRenameSearch(`${describeOpened(number, r)}${offer.text}`);
      loadDiscussions();
    },
    (e) => {
      const text = `Pull request #${number} was not opened: ${String(e)}`;
      if (prsDialog?.open) {
        setPrsStatus(text);
      } else {
        // The person closed the dialog while this ran: say it where it is seen.
        showRevisionsSection();
        sayRevisions(text);
      }
    },
  );
}

// A pasted address: Rust reads it against the servers that were added (it sends
// nothing and reads no token), then the pull request opens as a row of the list does.
const prsUrlForm = document.getElementById("prs-url-form") as HTMLFormElement | null;
const prsAddress = document.getElementById("prs-address") as HTMLInputElement | null;
// Its own counter: a list request that is on its way must keep its own reply and
// its buttons (the list uses prsSeq), and a newer address or a Close makes an
// older answer here stale.
let prsUrlSeq = 0;
prsUrlForm?.addEventListener("submit", (event) => {
  event.preventDefault();
  const text = prsAddress?.value ?? "";
  const problem = addressProblem(text);
  if (problem) {
    setPrsStatus(problem);
    return;
  }
  prsUrlSeq += 1;
  const seq = prsUrlSeq;
  setPrsStatus("Reading the address…");
  invoke<{ url: string; project: string; number: number }>("parse_pull_request_url", {
    input: { address: text },
  })
    .then((p) => {
      if (seq !== prsUrlSeq || !prsDialog?.open) return;
      openPullRequest(p.number, { url: p.url, project: p.project });
    })
    .catch((e) => {
      if (seq !== prsUrlSeq) return;
      setPrsStatus(String(e));
    });
});

function setPrsStatus(text: string): void {
  if (prsStatus) prsStatus.textContent = text;
}

/** Read the saved servers and the GitHub accounts again, so "(signed out)"
 * follows what Rust knows. A failed read of the accounts still shows GitHub:
 * the list then says what is wrong. */
function refreshPrsServers(): void {
  Promise.all([
    invoke<ServerInstance[]>("list_instances"),
    invoke<GithubAccount[]>("list_github_accounts").catch((): GithubAccount[] => []),
  ])
    .then(([list, accounts]) => fillPrsServers(list, accounts))
    .catch((e) => setPrsStatus(String(e)));
}

/** GitHub comes first, then the OneDev servers that were added. */
function fillPrsServers(list: ServerInstance[], accounts: GithubAccount[]): void {
  if (!prsServer) return;
  const before = prsServer.value;
  prsServer.replaceChildren();
  const github = document.createElement("option");
  github.value = GITHUB_SERVER;
  github.textContent = githubServerLabel(accounts);
  prsServer.append(github);
  for (const server of list) {
    const option = document.createElement("option");
    option.value = server.url;
    option.textContent = server.signed_in ? server.url : `${server.url} (signed out)`;
    prsServer.append(option);
  }
  if (before === GITHUB_SERVER || list.some((s) => s.url === before)) prsServer.value = before;
  if (prsListButton) prsListButton.disabled = false;
  updateProjectPlaceholder();
}

function updateProjectPlaceholder(): void {
  if (prsProject && prsServer) prsProject.placeholder = projectPlaceholder(prsServer.value);
}
prsServer?.addEventListener("change", updateProjectPlaceholder);

prsOpen?.addEventListener("click", () => {
  if (prsDialog?.open) return;
  setPrsStatus("");
  prsList?.replaceChildren();
  // A request that was on its way when the dialog was closed must not leave
  // the button off: fillPrsServers sets it again by the number of servers.
  if (prsListButton) prsListButton.disabled = false;
  for (const b of [prsPrev, prsNext]) if (b) b.disabled = true;
  prsListed = undefined;
  if (prsAddress) prsAddress.value = "";
  prsDialog?.showModal();
  prsProject?.focus();
  refreshPrsServers();
});
prsClose?.addEventListener("click", () => prsDialog?.close());
prsDialog?.addEventListener("close", () => {
  prsSeq += 1; // a reply that comes later is dropped
  prsUrlSeq += 1;
  if (prsListButton) prsListButton.disabled = false;
  prsOpen?.focus();
});
/** Ask for one page. `focusAfter` is the button that was used: a disabled
 * button loses the focus, so it gets it back when the reply is in. */
function requestPrs(
  url: string,
  project: string,
  openOnly: boolean,
  offset: number,
  focusAfter: HTMLButtonElement | null,
): void {
  const seq = ++prsSeq;
  prsListed = { url, project, openOnly, offset };
  for (const b of [prsListButton, prsPrev, prsNext]) if (b) b.disabled = true;
  setPrsStatus("Asking the server…");
  prsList?.replaceChildren();
  invoke<PullRequestInfo[]>("list_pull_requests", {
    input: { url, project, open_only: openOnly, offset },
  })
    .then((list) => {
      if (seq !== prsSeq) return;
      for (const p of list) {
        const item = document.createElement("li");
        const text = document.createElement("span");
        text.textContent = describePullRequest(p);
        const open = document.createElement("button");
        open.type = "button";
        open.textContent = "Open";
        open.setAttribute("aria-label", `Open pull request #${p.number}`);
        open.addEventListener("click", () => openPullRequest(p.number));
        item.append(text, " ", open);
        prsList?.append(item);
      }
      setPrsStatus(listSummary(list.length, offset));
      if (prsNext) prsNext.disabled = !hasNextPage(list.length);
    })
    .catch((e) => {
      if (seq === prsSeq) setPrsStatus(String(e));
    })
    .finally(() => {
      if (seq !== prsSeq) return;
      if (prsListButton) prsListButton.disabled = false;
      if (prsPrev) prsPrev.disabled = offset === 0;
      // A disabled button loses the focus, so the button that was used gets it
      // back (or the List button when that one is off now). The focus is moved
      // only when it is lost: a person who pressed Enter in the project field,
      // or went to another control while the reply was on its way, keeps it.
      const active = document.activeElement;
      const lost =
        !active ||
        active === document.body ||
        (active instanceof HTMLButtonElement && active.disabled);
      if (lost) {
        const target = focusAfter && !focusAfter.disabled ? focusAfter : prsListButton;
        target?.focus();
      }
      // A 401 signs the server out and a good answer signs it in again.
      refreshPrsServers();
    });
}

document.getElementById("prs-form")?.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!prsDialog?.open) return;
  const url = prsServer?.value ?? "";
  const project = prsProject?.value ?? "";
  const problem = listProblem(url, project);
  if (problem) {
    setPrsStatus(problem);
    return;
  }
  requestPrs(url, project.trim(), prsOpenOnly?.checked ?? false, 0, prsListButton);
});
// The next and the previous page keep the server, the project and the open
// flag of the list that is shown, not what the form holds now.
prsNext?.addEventListener("click", () => {
  const l = prsListed;
  if (l) requestPrs(l.url, l.project, l.openOnly, l.offset + PULL_REQUEST_PAGE, prsNext);
});
prsPrev?.addEventListener("click", () => {
  const l = prsListed;
  if (l)
    requestPrs(l.url, l.project, l.openOnly, Math.max(0, l.offset - PULL_REQUEST_PAGE), prsPrev);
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
  const name = unifiedMode ? "head" : sideName(side);
  if (gotoTitle) gotoTitle.textContent = `Go to line (${name} side)`;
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
  const message = describeGoTo(result, line, unifiedMode ? "right" : gotoSide);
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
const liveToggle = document.getElementById("live-toggle") as HTMLButtonElement | null;
const liveStatus = document.getElementById("live-status");
let liveState: Live | null = null;

function renderLive(l: Live | null): void {
  liveState = l;
  if (liveToggle) {
    liveToggle.hidden = l === null;
    if (l) liveToggle.textContent = liveButtonText(l);
  }
  if (liveStatus) {
    liveStatus.hidden = l === null;
    liveStatus.textContent = l ? liveText(l) : "";
  }
}

liveToggle?.addEventListener("click", () => {
  if (!liveState) return;
  const paused = !liveState.paused;
  invoke<Live | null>("set_live_paused", { paused })
    .then(renderLive)
    .catch((e: unknown) => {
      if (liveStatus) liveStatus.textContent = `The live refresh could not change: ${String(e)}`;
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

// The profile that the view has: "" is the default settings. A change of one
// control by hand makes the view custom: the select then says so, and the
// profile can be applied again.
let currentProfile = "";
const CUSTOM = "__custom";

function updateProfileButtons(): void {
  if (profileDeleteButton && profileSelect) {
    const isSaved = profileSelect.value !== "" && profileSelect.value !== CUSTOM;
    profileDeleteButton.disabled = !isSaved || comparisonChangePending;
    profileDeleteButton.textContent =
      profileDeleteConfirm.armedId === undefined ? "Delete profile" : "Click again to delete";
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
  if (!profileSelect || profileSelect.value === CUSTOM) return;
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
        new Option("Default settings", ""),
        ...profiles.map((p) => new Option(p.name, p.name)),
      );
      currentProfile = profiles.some((p) => p.name === select) ? select : "";
      profileSelect.value = currentProfile;
      disarmProfileDelete();
    })
    .catch(() => {
      // Without a data folder only the default settings stay in the list.
      disarmProfileDelete();
    });
}

profileSelect?.addEventListener("change", () => {
  disarmProfileDelete();
  // The custom entry is not a profile: there is nothing to apply.
  if (profileSelect.value === CUSTOM) return;
  const name = profileSelect.value === "" ? null : profileSelect.value;
  changeComparison(
    () => invoke<Applied>("apply_profile", { name }),
    (a) => {
      // The intraline mode of a profile is a setting of that profile: it is not
      // written to the browser storage, as for a restored session.
      intralineMode = parseMode(a.intraline);
      if (intralineSelect) intralineSelect.value = intralineMode;
      setCollapseMode(a.collapse, false);
      setContextLines(a.context_lines, false);
      setGeneratedSettings(a.show_generated, a.generated_globs);
      currentProfile = name ?? "";
      if (a.comparison) showIfPresent(a.comparison);
      else if (last) show(last);
      saySession(name === null ? "Default settings applied." : `Profile applied: ${name}`);
    },
    (e) => {
      // Show again the profile that the view still has.
      saySession(`The profile was not applied: ${String(e)}`);
      void refreshProfiles(currentProfile);
    },
  );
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
      saySession(replacing ? `Profile replaced: ${name}` : `Profile saved: ${name}`);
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
    saySession(`Press Delete profile again to delete: ${name}`);
    return;
  }
  disarmProfileDelete();
  invoke("delete_profile", { name })
    .then(() => {
      saySession(`Profile deleted: ${name}`);
      return refreshProfiles();
    })
    .catch((e: unknown) => {
      saySession(`The profile was not deleted: ${String(e)}`);
      return refreshProfiles();
    });
});

void refreshProfiles();

// v0.1 is local only (Q96): the Servers and Pull requests buttons start hidden,
// and show only when Rust has the remote review. A failed call keeps them hidden.
invoke<unknown>("list_app_features")
  .catch(() => undefined)
  .then((answer) => {
    for (const id of shownRemoteEntries(readFeatures(answer))) {
      document.getElementById(id)?.removeAttribute("hidden");
    }
  });

// ---- Updates (spec section 17) ----
// Rust selects the channel, checks the signature and installs (Q50). The page
// checks once at start and says something only when there is an update. The
// user starts the install with the button.
const updateStatus = document.getElementById("update-status");
const updateCheck = document.getElementById("update-check") as HTMLButtonElement | null;
const updateInstall = document.getElementById("update-install") as HTMLButtonElement | null;
let updateNotInstalled: string | undefined;

function showUpdate(view: UpdateView): void {
  if (updateStatus) updateStatus.textContent = view.text;
  if (updateInstall) updateInstall.hidden = !view.canInstall;
}

function checkForUpdate(manual: boolean): Promise<void> {
  if (updateCheck) updateCheck.disabled = true;
  if (manual && updateStatus) updateStatus.textContent = "Checking for updates.";
  return invoke<unknown>("check_for_update")
    .catch((e: unknown) => ({ state: "failed", message: String(e) }))
    .then((answer) => {
      showUpdate(updateView(readCheck(answer), manual, updateNotInstalled));
      if (manual) updateNotInstalled = undefined;
    })
    .finally(() => {
      if (updateCheck) updateCheck.disabled = false;
    });
}

updateCheck?.addEventListener("click", () => {
  void checkForUpdate(true);
});

updateInstall?.addEventListener("click", () => {
  if (updateInstall) updateInstall.disabled = true;
  if (updateCheck) updateCheck.disabled = true;
  if (updateStatus) updateStatus.textContent = INSTALLING;
  invoke("install_update")
    .catch((e: unknown) => {
      showUpdate({ text: installFailedText(String(e)), canInstall: false });
    })
    .finally(() => {
      if (updateInstall) updateInstall.disabled = false;
      if (updateCheck) updateCheck.disabled = false;
    });
});

invoke<unknown>("update_not_installed")
  .catch(() => null)
  .then((target) => {
    if (typeof target === "string") updateNotInstalled = target;
    return checkForUpdate(false);
  });

// ---- Publish findings to the pull request that is open (O-04) ----
// A pull request that is open as a comparison: the Publish findings button is
// shown only then. Rust checks it again and refuses anything else.
let openedPr: { url: string; project: string; number: number } | undefined;
const publishOpen = document.getElementById("publish-open") as HTMLButtonElement | null;
const publishDialog = document.getElementById("publish") as HTMLDialogElement | null;
const publishTarget = document.getElementById("publish-target");
const publishList = document.getElementById("publish-list");
const publishSkipped = document.getElementById("publish-skipped");
const publishChoice = document.getElementById("publish-choice");
const publishStatus = document.getElementById("publish-status");
const publishSend = document.getElementById("publish-send") as HTMLButtonElement | null;
// Check GitHub (G-05): shown after a lost answer. It reads and never posts.
const publishCheck = document.getElementById("publish-check") as HTMLButtonElement | null;
const publishClose = document.getElementById("publish-close") as HTMLButtonElement | null;
const publishResults = document.getElementById("publish-results");
const publishForm = document.getElementById("publish-form") as HTMLFormElement | null;
// A reply is shown only if no newer request or close came after it.
let publishSeq = 0;
let publishShown: PublishPreview | undefined;
let publishRunning = false;

// The two commits that the open comparison shows, kept to compare with what the
// server says later. Not sent to Rust.
let openedShown: { base: string; head: string } | undefined;
const prCheck = document.getElementById("pr-check") as HTMLButtonElement | null;
// Shown when a check found other commits: it opens them as a new review (O-05).
const prOpenNew = document.getElementById("pr-open-new") as HTMLButtonElement | null;
// Shown when Rust offers the findings of the last review of the pull request (Q94).
const prCarry = document.getElementById("pr-carry") as HTMLButtonElement | null;
// A newer check or a change of the comparison makes an older answer stale.
let prCheckSeq = 0;

/** The text that an offer adds to the line, with a space before it, and
 * whether Carry findings is shown. */
function carryOfferText(offer: CarryOffer | null): { text: string; shown: boolean } {
  return offer === null
    ? { text: "", shown: false }
    : { text: ` ${describeCarryOffer(offer)}`, shown: true };
}

function carryOfferFailed(e: unknown): { text: string; shown: boolean } {
  return {
    text: ` The findings of an earlier review were not checked: ${String(e)}`,
    shown: false,
  };
}

function setOpenedPr(pr: typeof openedPr, shown?: { base: string; head: string }): void {
  openedPr = pr;
  openedShown = pr === undefined ? undefined : shown;
  prCheckSeq += 1;
  if (prCheck) {
    prCheck.hidden = pr === undefined;
    prCheck.disabled = false;
  }
  // A check must find new commits again for the comparison that is shown now.
  if (prOpenNew) prOpenNew.hidden = true;
  if (prCarry) prCarry.hidden = true;
  if (publishOpen) publishOpen.hidden = pr === undefined;
  // A change of the pull request, or of its comparison, clears the discussions.
  resetDiscussions(pr !== undefined);
}

/** A reply that is too late is not shown. If the comparison changed meanwhile,
 * the line that said "Checking…" would stay for ever: take it away. */
function dropStaleCheck(checking: string): void {
  if (openedPr === undefined && revStatus?.textContent === checking) sayRevisions("");
}

prCheck?.addEventListener("click", () => {
  const pr = openedPr;
  const shown = openedShown;
  if (!pr || !shown || prCheck.disabled) return;
  prCheckSeq += 1;
  const seq = prCheckSeq;
  prCheck.disabled = true;
  // The answer of this check decides again whether new commits or a carry are offered.
  if (prOpenNew) prOpenNew.hidden = true;
  if (prCarry) prCarry.hidden = true;
  showRevisionsSection();
  const checking = `Checking pull request #${pr.number} for new commits…`;
  // The rename search of the Open may still run: the line is the check's now.
  renameLineTaken = renameToken;
  sayRevisions(checking);
  invoke<{ base: string; head: string }>("pull_request_revisions", { input: pr })
    .then((now) => {
      if (seq !== prCheckSeq) return dropStaleCheck(checking);
      const line = describeNewCommits(pr.number, shown, now);
      sayRevisions(line);
      const fresh = hasNewCommits(shown, now);
      if (prOpenNew) prOpenNew.hidden = !fresh;
      if (fresh) return;
      // No new commits: Rust offers the findings of the last review, if any.
      return invoke<CarryOffer | null>("pull_request_carry_offer", { input: pr }).then(
        (o) => offerAfterCheck(seq, line, carryOfferText(o)),
        (e: unknown) => offerAfterCheck(seq, line, carryOfferFailed(e)),
      );
    })
    .catch((e) => {
      if (seq !== prCheckSeq) return dropStaleCheck(checking);
      sayRevisions(`The pull request was not checked: ${String(e)}`);
    })
    .finally(() => {
      if (seq === prCheckSeq) prCheck.disabled = false;
    });
});

function offerAfterCheck(seq: number, line: string, offer: { text: string; shown: boolean }): void {
  if (seq !== prCheckSeq) return;
  sayRevisions(`${line}${offer.text}`);
  if (prCarry) prCarry.hidden = !offer.shown;
}

// Carry the findings of the last review into the open review (Q94). The
// comparison does not change, but no other change can start while it runs:
// Rust refuses a carry into a comparison that changed. A failure keeps the
// review and the offer.
prCarry?.addEventListener("click", () => {
  const pr = openedPr;
  if (!pr || comparisonChangePending || prCarry.disabled) return;
  showRevisionsSection();
  renameLineTaken = renameToken;
  // The answer of a check that runs now is stale.
  prCheckSeq += 1;
  prCarry.disabled = true;
  if (prCheck) prCheck.disabled = true;
  comparisonChangePending = true;
  updateComparisonControls();
  sayRevisions(`Carrying the findings into pull request #${pr.number}…`);
  invoke<NewCommits>("carry_last_review", { input: pr })
    .then((r) => {
      prCarry.hidden = true;
      sayRevisions(describeCarried(pr.number, r));
      refreshFindings();
    })
    .catch((e: unknown) => sayRevisions(`The findings were not carried: ${String(e)}`))
    .finally(() => {
      endComparisonChange();
      prCarry.disabled = false;
      if (prCheck) prCheck.disabled = false;
    });
});

// Rust reads the pull request again and takes the commits that are shown from
// the open comparison: the page names no commit. A failure leaves the comparison
// as it was, so the pull request view comes back.
prOpenNew?.addEventListener("click", () => {
  const pr = openedPr;
  const shown = openedShown;
  if (!pr || !shown || comparisonChangePending) return;
  showRevisionsSection();
  renameLineTaken = renameToken;
  sayRevisions(`Opening the new commits of pull request #${pr.number}…`);
  changeComparison(
    () => invoke<NewCommits>("open_new_commits", { input: pr }),
    (r) => {
      setOpenedPr(pr, { base: r.base, head: r.head });
      if (revBase) revBase.value = r.base;
      if (revHead) revHead.value = r.head;
      inputChanged();
      startRenameSearch(describeCarried(pr.number, r));
      loadDiscussions();
    },
    (e) => {
      setOpenedPr(pr, shown);
      sayRevisions(`The new commits were not opened: ${String(e)}`);
    },
  );
});

function setPublishStatus(text: string): void {
  if (publishStatus) publishStatus.textContent = text;
}

function checkedPublishIds(): Set<number> {
  const ids = new Set<number>();
  publishList?.querySelectorAll<HTMLInputElement>("input[type=checkbox]").forEach((box) => {
    if (box.checked) ids.add(Number(box.value));
  });
  return ids;
}

function updatePublishChoice(): void {
  const gh = reviewShown;
  const total = gh ? gh.findings.length : (publishShown?.findings.length ?? 0);
  const chosen = checkedPublishIds().size;
  if (publishChoice) publishChoice.textContent = describePublishChoice(chosen, total);
  if (gh) {
    // Publish stays disabled until an event is picked (G-04).
    if (publishTarget) publishTarget.textContent = describeGithubAction(gh, githubEvent, chosen);
    if (publishSend) {
      publishSend.disabled = publishRunning || chosen === 0 || githubEvent === null;
      if (!publishRunning && !githubResultShown) {
        publishSend.textContent = publishButtonLabel(
          githubEvent,
          githubConfirm.armedId !== undefined,
        );
      }
    }
    return;
  }
  if (publishSend) publishSend.disabled = publishRunning || chosen === 0;
}

// ---- A GitHub review in the same dialog (G-04) ----
// The event is chosen with radio buttons; none is chosen at first. Comment
// sends with one press. Approve and Request changes need a second press
// (confirm.ts), so one gesture cannot send them.
const publishReviewSection = document.getElementById("publish-review");
const publishEvent = document.getElementById("publish-event") as HTMLFieldSetElement | null;
const publishEvents = document.getElementById("publish-events");
const publishEventNote = document.getElementById("publish-event-note");
const githubConfirm = new Confirm();
let reviewShown: GithubPreview | undefined;
let githubEvent: GithubEvent | null = null;
// After a result, the button says "Publish again" until the choice changes.
let githubResultShown = false;
const GITHUB_ARM_MS = 8000;
let githubArmTimer: ReturnType<typeof setTimeout> | undefined;

function disarmGithub(): void {
  githubConfirm.disarm();
  if (githubArmTimer !== undefined) clearTimeout(githubArmTimer);
  githubArmTimer = undefined;
}

function resetGithub(): void {
  disarmGithub();
  if (publishCheck) {
    publishCheck.hidden = true;
    publishCheck.disabled = false;
  }
  reviewShown = undefined;
  githubEvent = null;
  githubResultShown = false;
  publishEvents?.replaceChildren();
  if (publishEventNote) publishEventNote.textContent = "";
  if (publishEvent) publishEvent.hidden = true;
}

function githubChoiceChanged(): void {
  disarmGithub();
  githubResultShown = false;
  updatePublishChoice();
}

function renderGithubPreview(p: GithubPreview): void {
  reviewShown = p;
  if (publishReviewSection) publishReviewSection.hidden = true;
  if (publishEvent) publishEvent.hidden = false;
  publishEvents?.replaceChildren(
    ...eventChoices(p).map((c) => {
      const label = document.createElement("label");
      const radio = document.createElement("input");
      radio.type = "radio";
      radio.name = "publish-event";
      radio.value = c.event;
      radio.addEventListener("change", () => {
        if (radio.checked) githubEvent = c.event;
        githubChoiceChanged();
      });
      label.append(radio, ` ${c.label}`);
      return label;
    }),
  );
  if (publishEventNote) publishEventNote.textContent = ownNote(p) ?? "";
  if (publishSkipped) publishSkipped.textContent = describePublishSkipped(p) ?? "";
  publishList?.replaceChildren(
    ...p.findings.map((f) => {
      const item = document.createElement("li");
      const label = document.createElement("label");
      const box = document.createElement("input");
      box.type = "checkbox";
      box.value = String(f.id);
      box.checked = githubCheckedAtFirst(f);
      box.addEventListener("change", githubChoiceChanged);
      label.append(box, ` ${describePlacement(f)}`);
      const note = carriedNote(f, "GitHub");
      if (note) label.append(`. ${note}`);
      item.append(label);
      return item;
    }),
  );
  updatePublishChoice();
}

// A held key repeats, and each repeat clicks the button again: a held Enter
// would arm and then confirm. A second keydown with no keyup between is a
// repeat, not a press (as for Approve of OneDev).
let publishKeyDown = false;
let publishKeyHeld = false;
publishSend?.addEventListener("keydown", (e) => {
  if (e.key !== "Enter" && e.key !== " ") return;
  if (publishKeyDown || e.repeat) {
    publishKeyHeld = true;
    e.preventDefault();
  }
  publishKeyDown = true;
});
for (const ev of ["keyup", "blur"] as const) {
  publishSend?.addEventListener(ev, () => {
    publishKeyDown = false;
    publishKeyHeld = false;
  });
}

function sendGithubReview(p: GithubPreview): void {
  const event = githubEvent;
  if (event === null || publishRunning || publishKeyHeld) return;
  const input = githubPublishInput(p, event, checkedPublishIds());
  if (input.findings.length === 0) return;
  if (needsTwoPresses(event)) {
    const press = githubConfirm.press(1, performance.now());
    if (press === "ignore") return;
    if (press === "arm") {
      githubResultShown = false;
      setPublishStatus(`${publishButtonLabel(event, true)}. Nothing is sent until then.`);
      updatePublishChoice();
      if (githubArmTimer !== undefined) clearTimeout(githubArmTimer);
      githubArmTimer = setTimeout(() => {
        githubArmTimer = undefined;
        if (githubConfirm.armedId === undefined || publishRunning) return;
        githubConfirm.disarm();
        setPublishStatus("The first press timed out. Nothing was sent.");
        updatePublishChoice();
      }, GITHUB_ARM_MS);
      return;
    }
  }
  disarmGithub();
  const seq = publishSeq;
  publishRunning = true;
  updatePublishChoice();
  setPublishStatus("Publishing…");
  invoke<GithubPublishResult>("publish_github_review", { input })
    .then((r) => {
      if (seq !== publishSeq) return;
      publishRunning = false;
      publishResults?.replaceChildren(
        ...r.results.map((x) => {
          const item = document.createElement("li");
          item.textContent = describeGithubResult(x);
          return item;
        }),
      );
      setPublishStatus(summarizeGithub(r));
      if (publishCheck) publishCheck.hidden = !offersCheck(r);
      githubResultShown = true;
      const again =
        r.signed_out || r.results.some((x) => x.status !== "published" && x.status !== "already");
      if (publishSend) publishSend.textContent = again ? "Publish again" : "Publish";
      updatePublishChoice();
    })
    .catch((e) => {
      if (seq !== publishSeq) return;
      publishRunning = false;
      setPublishStatus(
        `Nothing was confirmed: ${String(e)}. Publish again and Diffy checks first.`,
      );
      if (publishCheck) publishCheck.hidden = false;
      githubResultShown = true;
      if (publishSend) publishSend.textContent = "Publish again";
      updatePublishChoice();
    });
}

// Check GitHub reads the markers of the checked findings and says what is on
// GitHub. Rust uses a transport that cannot write, so it never posts.
publishCheck?.addEventListener("click", () => {
  const p = reviewShown;
  if (!p || publishRunning || publishCheck.disabled) return;
  const input = reconcileInput(p, checkedPublishIds());
  if (input.findings.length === 0) {
    setPublishStatus("Choose at least one finding to check.");
    return;
  }
  const seq = publishSeq;
  publishCheck.disabled = true;
  setPublishStatus("Checking GitHub…");
  invoke<ReconcileResult>("reconcile_github_review", { input })
    .then((r) => {
      if (seq !== publishSeq) return;
      publishResults?.replaceChildren(
        ...r.results.map((x) => {
          const item = document.createElement("li");
          item.textContent = describeReconcileResult(x);
          return item;
        }),
      );
      setPublishStatus(describeReconcile(r));
    })
    .catch((e) => {
      if (seq !== publishSeq) return;
      setPublishStatus(`GitHub was not checked: ${String(e)}. Nothing was sent.`);
    })
    .finally(() => {
      if (seq === publishSeq) publishCheck.disabled = false;
    });
});

// Approve and Request changes: the first press arms, the second one sends
// (confirm.ts). They are shown only to a reviewer of the pull request (Q71).
const reviewConfirm = new Confirm();
const reviewState = document.getElementById("publish-review-state");
const prReviewStatus = document.getElementById("publish-review-status");
const reviewButtons: Record<ReviewAction, HTMLButtonElement | null> = {
  approve: document.getElementById("publish-approve") as HTMLButtonElement | null,
  request_changes: document.getElementById("publish-request") as HTMLButtonElement | null,
};
const REVIEW_ID: Record<ReviewAction, number> = { approve: 1, request_changes: 2 };
let reviewRunning = false;
// The status of the user: what the dialog shows, and what a failed action keeps.
let reviewCurrent = "none";

function setReviewStatus(text: string): void {
  if (prReviewStatus) prReviewStatus.textContent = text;
}

function paintReviewButtons(): void {
  for (const action of ["approve", "request_changes"] as const) {
    const b = reviewButtons[action];
    if (!b) continue;
    b.textContent = reviewButtonLabel(action, reviewConfirm.armedId === REVIEW_ID[action]);
    b.disabled = reviewRunning;
  }
}

function resetReview(): void {
  expireReviewArm();
  reviewConfirm.disarm();
  reviewRunning = false;
  reviewCurrent = "none";
  if (reviewState) reviewState.textContent = "";
  setReviewStatus("");
  for (const b of Object.values(reviewButtons)) if (b) b.hidden = true;
  paintReviewButtons();
}

function showReview(p: PublishPreview): void {
  reviewConfirm.disarm();
  reviewCurrent = p.review.status;
  if (reviewState) reviewState.textContent = describeReviewState(p.review);
  for (const b of Object.values(reviewButtons)) if (b) b.hidden = !p.review.can_review;
  paintReviewButtons();
}

// A held key repeats. For Enter each repeat clicks the button again, so a held
// Enter would arm and then confirm in one gesture. A second keydown with no keyup
// in between is a repeat, whether or not the engine sets `repeat`: it is never a
// press. A new press after the key is released is a new gesture.
let reviewKeyDown = false;
let reviewKeyHeld = false;
for (const b of Object.values(reviewButtons)) {
  b?.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" && e.key !== " ") return;
    if (reviewKeyDown || e.repeat) {
      reviewKeyHeld = true;
      e.preventDefault();
    }
    reviewKeyDown = true;
  });
  const released = () => {
    reviewKeyDown = false;
    reviewKeyHeld = false;
  };
  b?.addEventListener("keyup", released);
  b?.addEventListener("blur", released);
}

// An armed button does not stay armed: a press long after the first one is a
// first press again.
const REVIEW_ARM_MS = 8000;
let reviewArmTimer: ReturnType<typeof setTimeout> | undefined;
function expireReviewArm(): void {
  if (reviewArmTimer !== undefined) clearTimeout(reviewArmTimer);
  reviewArmTimer = undefined;
}

// A disabled button loses the focus. When the action ends, the focus goes back
// to the button that was pressed, so a keyboard user keeps their place.
function keepFocus(action: ReviewAction): void {
  const b = reviewButtons[action];
  if (
    b &&
    !b.hidden &&
    (document.activeElement === document.body || document.activeElement === null)
  ) {
    b.focus();
  }
}

function pressReview(action: ReviewAction): void {
  const shown = publishShown;
  if (!shown || reviewRunning || !shown.review.can_review || reviewKeyHeld) return;
  const press = reviewConfirm.press(REVIEW_ID[action], performance.now());
  paintReviewButtons();
  if (press === "ignore") return;
  if (press === "arm") {
    setReviewStatus(describeReviewArmed(action));
    expireReviewArm();
    reviewArmTimer = setTimeout(() => {
      reviewArmTimer = undefined;
      if (reviewConfirm.armedId === undefined || reviewRunning) return;
      reviewConfirm.disarm();
      setReviewStatus("The first press timed out. Nothing was sent.");
      paintReviewButtons();
    }, REVIEW_ARM_MS);
    return;
  }
  expireReviewArm();
  const seq = publishSeq;
  reviewRunning = true;
  paintReviewButtons();
  setReviewStatus("Sending…");
  invoke<ReviewResult>("review_onedev_pull_request", { input: buildReviewInput(shown, action) })
    .then((r) => {
      if (seq !== publishSeq) return;
      reviewRunning = false;
      reviewCurrent = reviewStatusAfter(action, r, reviewCurrent);
      if (reviewState) {
        reviewState.textContent = describeReviewState({
          can_review: true,
          status: reviewCurrent,
          reason: null,
        });
      }
      setReviewStatus(describeReviewResult(action, r));
      paintReviewButtons();
      keepFocus(action);
    })
    .catch((e) => {
      if (seq !== publishSeq) return;
      reviewRunning = false;
      setReviewStatus(
        `Not done: ${String(e)}. Check the pull request on the server before you try again.`,
      );
      paintReviewButtons();
      keepFocus(action);
    });
}
reviewButtons.approve?.addEventListener("click", () => pressReview("approve"));
reviewButtons.request_changes?.addEventListener("click", () => pressReview("request_changes"));

function renderPublishPreview(p: PublishPreview): void {
  publishShown = p;
  showReview(p);
  if (publishTarget) publishTarget.textContent = describePublishTarget(p);
  if (publishSkipped) publishSkipped.textContent = describePublishSkipped(p) ?? "";
  publishList?.replaceChildren(
    ...p.findings.map((f) => {
      const item = document.createElement("li");
      const label = document.createElement("label");
      const box = document.createElement("input");
      box.type = "checkbox";
      box.value = String(f.id);
      box.checked = onedevCheckedAtFirst(f);
      box.addEventListener("change", updatePublishChoice);
      label.append(box, ` ${describePublishFinding(f)}`);
      const note = carriedNote(f);
      if (note) label.append(`. ${note}`);
      item.append(label);
      return item;
    }),
  );
  updatePublishChoice();
}

publishOpen?.addEventListener("click", () => {
  const pr = openedPr;
  if (!pr || publishDialog?.open) return;
  publishSeq += 1;
  const seq = publishSeq;
  publishShown = undefined;
  publishRunning = false;
  resetReview();
  resetGithub();
  if (publishReviewSection) publishReviewSection.hidden = isGithub(pr.url);
  publishList?.replaceChildren();
  publishResults?.replaceChildren();
  if (publishTarget) publishTarget.textContent = "";
  if (publishSkipped) publishSkipped.textContent = "";
  if (publishChoice) publishChoice.textContent = "";
  if (publishSend) publishSend.disabled = true;
  setPublishStatus("Reading the findings. Nothing is sent yet…");
  publishDialog?.showModal();
  if (isGithub(pr.url)) {
    invoke<GithubPreview>("preview_github_review", { input: pr })
      .then((p) => {
        if (seq !== publishSeq) return;
        renderGithubPreview(p);
        setPublishStatus("Choose an event. Nothing is sent until you press Publish.");
      })
      .catch((e) => {
        if (seq !== publishSeq) return;
        setPublishStatus(`The findings were not read: ${String(e)}`);
      });
    return;
  }
  invoke<PublishPreview>("preview_onedev_publication", { input: pr })
    .then((p) => {
      if (seq !== publishSeq) return;
      renderPublishPreview(p);
      setPublishStatus("Nothing is sent until you press Publish.");
    })
    .catch((e) => {
      if (seq !== publishSeq) return;
      setPublishStatus(`The findings were not read: ${String(e)}`);
    });
});

// Enter on a checkbox submits a form. Publishing is only the press of the
// Publish button, which is not a submit button, so a submit does nothing.
publishForm?.addEventListener("submit", (event) => event.preventDefault());
publishSend?.addEventListener("click", () => {
  if (reviewShown) return sendGithubReview(reviewShown);
  const shown = publishShown;
  if (!shown || publishRunning) return;
  const input = buildPublishInput(shown, checkedPublishIds());
  if (input.findings.length === 0) return;
  const seq = publishSeq;
  publishRunning = true;
  updatePublishChoice();
  setPublishStatus("Publishing…");
  invoke<PublishResult>("publish_to_onedev", { input })
    .then((r) => {
      if (seq !== publishSeq) return;
      publishRunning = false;
      publishResults?.replaceChildren(
        ...r.results.map((x) => {
          const item = document.createElement("li");
          item.textContent = describePublishResult(x);
          return item;
        }),
      );
      setPublishStatus(summarizePublish(r));
      if (publishSend) publishSend.textContent = canRetryPublish(r) ? "Publish again" : "Publish";
      updatePublishChoice();
    })
    .catch((e) => {
      if (seq !== publishSeq) return;
      publishRunning = false;
      setPublishStatus(`Nothing was confirmed: ${String(e)}. Publishing again is safe.`);
      if (publishSend) publishSend.textContent = "Publish again";
      updatePublishChoice();
    });
});
publishClose?.addEventListener("click", () => publishDialog?.close());
publishDialog?.addEventListener("close", () => {
  publishSeq += 1; // a reply that comes later is dropped
  resetReview();
  resetGithub();
  if (publishSend) publishSend.textContent = "Publish";
  publishOpen?.focus();
});

// The discussions of the open pull request: GitHub (G-03) and OneDev (O-03).
// Rust reads them and places them on the open comparison. The page shows each
// comment as text. Only a GitHub discussion has writes. A write needs two
// presses, names its exact target, and sends only the ID of the thread: Rust
// takes the other IDs from its last read.

function sayDiscussions(text: string): void {
  if (discussionsStatus) discussionsStatus.textContent = text;
}

function applyDiscussionMarks(): void {
  view?.setDiscussionMarks(linesToMark(discussionsShown?.discussions ?? [], selectedPath));
}

function resetDiscussions(shown: boolean): void {
  discussionsSeq += 1;
  discussionsShown = undefined;
  discussionConfirm.disarm();
  discussionsList?.replaceChildren();
  sayDiscussions("");
  if (discussionsSection) discussionsSection.hidden = !shown;
  applyDiscussionMarks();
}

/** Read the discussions again. `note` (the result of a write) stays first in
 * the status line, so the answer of the read does not hide it. */
function loadDiscussions(note = ""): void {
  const pr = openedPr;
  if (!pr) return;
  discussionsSeq += 1;
  const seq = discussionsSeq;
  discussionConfirm.disarm();
  sayDiscussions(`${note ? `${note} ` : ""}Reading the discussions of pull request #${pr.number}…`);
  invoke<DiscussionsReply>("pull_request_discussions", { input: pr })
    .then((reply) => {
      if (seq !== discussionsSeq) return;
      discussionsShown = reply;
      renderDiscussions();
      const n = reply.discussions.length;
      const capped = cappedText(reply);
      const before = note ? `${note} ` : "";
      const readOnly = writesOffered(reply) ? "" : ` ${ONEDEV_READ_ONLY}`;
      sayDiscussions(
        `${before}${n} ${n === 1 ? "discussion" : "discussions"} on ${reply.target}, read as ${reply.account}.${capped}${readOnly}`,
      );
    })
    .catch((e: unknown) => {
      if (seq !== discussionsSeq) return;
      const before = note ? `${note} ` : "";
      sayDiscussions(`${before}The discussions were not read: ${String(e)}`);
    });
}

discussionsRefresh?.addEventListener("click", () => {
  if (!discussionWriting) loadDiscussions();
});

function discussionButton(text: string, onClick: () => void): HTMLButtonElement {
  const b = document.createElement("button");
  b.type = "button";
  b.textContent = text;
  b.addEventListener("click", onClick);
  return b;
}

/** Go to the lines of a discussion: open its file first when another is shown. */
function goToDiscussion(d: Discussion): void {
  if (d.start_line === null || d.side === null || discussionWriting) return;
  const line = d.start_line;
  const side = d.side === "base" ? "left" : "right";
  if (unifiedMode && side === "left") {
    sayDiscussions(
      "This discussion is on the base side: use the side by side view to go to a base line.",
    );
    return;
  }
  const go = (): void => {
    const result = view?.goToLine(side, line) ?? "outside";
    const message = describeGoTo(result, line, side);
    if (message !== undefined) sayDiscussions(message);
  };
  if (selectedPath === d.path) {
    go();
    return;
  }
  if (comparisonChangePending) {
    sayDiscussions("Another change is in progress. Try again in a moment.");
    return;
  }
  // Opening a file of the same two commits keeps the pull request: the
  // change of the comparison ends its view, so it is set again here.
  const keep = { pr: openedPr, shown: openedShown, reply: discussionsShown };
  const restore = (): void => {
    if (!keep.pr) return;
    setOpenedPr(keep.pr, keep.shown);
    discussionsShown = keep.reply;
    renderDiscussions();
  };
  selectFile(undefined);
  changeComparison(
    () => invoke<Comparison | null>("open_repository_file", { path: d.path }),
    (c) => {
      restore();
      if (!c || refreshAfterChange) return;
      show(c);
      selectFile(d.path);
      go();
    },
    (e) => {
      restore();
      fail(e);
    },
  );
}

function renderDiscussions(): void {
  const reply = discussionsShown;
  if (!discussionsList || !reply) return;
  discussionConfirm.disarm();
  const groups = byPath(reply.discussions);
  if (groups.length === 0) {
    const p = document.createElement("p");
    p.textContent = "This pull request has no review discussion.";
    discussionsList.replaceChildren(p);
    applyDiscussionMarks();
    return;
  }
  let index = 0;
  discussionsList.replaceChildren(
    ...groups.map(([path, list]) => {
      const group = document.createElement("section");
      group.className = "discussion-file";
      const h = document.createElement("h3");
      h.textContent = path;
      const ul = document.createElement("ul");
      ul.append(...list.map((d) => discussionItem(reply, d, index++)));
      group.append(h, ul);
      return group;
    }),
  );
  applyDiscussionMarks();
}

function discussionItem(reply: DiscussionsReply, d: Discussion, index: number): HTMLLIElement {
  const li = document.createElement("li");
  li.className = "discussion";
  li.dataset["id"] = d.id;
  const place = document.createElement("p");
  place.className = "discussion-place";
  place.textContent = [placementText(d), ...discussionLabels(d)].join(". ");
  li.append(place);
  for (const c of d.comments) {
    const p = document.createElement("p");
    p.className = "discussion-comment";
    const who = document.createElement("strong");
    who.textContent = c.author;
    const body = document.createElement("span");
    body.className = "discussion-body";
    // Text, never markup: a comment of GitHub can hold any HTML.
    body.textContent = visibleBody(c.body);
    p.append(who, ": ", body);
    li.append(p);
  }
  const actions = document.createElement("div");
  actions.className = "discussion-actions";
  if (d.placement === "lines") {
    const go = discussionButton("Go to lines", () => goToDiscussion(d));
    go.dataset["goto"] = "";
    go.disabled = discussionWriting;
    actions.append(go);
  }
  if (!writesOffered(reply)) {
    // OneDev: no write. The reason is in the status line.
    if (actions.childElementCount) li.append(actions);
    return li;
  }
  const reasonId = `discussion-reason-${index}`;
  const reasons: string[] = [];
  const replyReason = disabledReason("reply", reply.account, d);
  const label = document.createElement("label");
  label.textContent = `Reply to ${d.comments[0]?.author ?? "this discussion"}`;
  const text = document.createElement("textarea");
  text.rows = 2;
  text.className = "discussion-reply";
  text.disabled = replyReason !== undefined;
  label.append(text);
  const replyButton = discussionButton(discussionActionLabel("reply", false), () =>
    pressDiscussion(reply, d, index, "reply", replyButton, text),
  );
  replyButton.dataset["action"] = "reply";
  actions.append(label, replyButton);
  if (replyReason) reasons.push(replyReason);
  const toggle: DiscussionAction = d.resolved ? "reopen" : "resolve";
  const toggleButton = discussionButton(discussionActionLabel(toggle, false), () =>
    pressDiscussion(reply, d, index, toggle, toggleButton, text),
  );
  toggleButton.dataset["action"] = toggle;
  actions.append(toggleButton);
  const toggleReason = disabledReason(toggle, reply.account, d);
  if (toggleReason && toggleReason !== replyReason) reasons.push(toggleReason);
  for (const [button, why] of [
    [replyButton, replyReason],
    [toggleButton, toggleReason],
  ] as const) {
    if (why) {
      // Kept in the tab order, so a keyboard user finds the reason.
      button.setAttribute("aria-disabled", "true");
      button.setAttribute("aria-describedby", reasonId);
    }
  }
  li.append(actions);
  if (reasons.length) {
    const why = document.createElement("p");
    why.id = reasonId;
    why.className = "discussion-reason";
    why.textContent = reasons.join(" ");
    li.append(why);
  }
  return li;
}

function pressDiscussion(
  reply: DiscussionsReply,
  d: Discussion,
  index: number,
  action: DiscussionAction,
  button: HTMLButtonElement,
  text: HTMLTextAreaElement,
): void {
  const pr = openedPr;
  if (!pr || discussionWriting || reply !== discussionsShown) return;
  const why = disabledReason(action, reply.account, d);
  if (why) {
    sayDiscussions(why);
    return;
  }
  const typed = text.value;
  if (action === "reply") {
    const problem = replyProblem(typed);
    if (problem) {
      discussionConfirm.disarm();
      sayDiscussions(problem);
      text.focus();
      return;
    }
  }
  // Any other armed button shows its plain label again.
  for (const b of discussionsList?.querySelectorAll<HTMLButtonElement>("button[data-action]") ??
    []) {
    b.textContent = discussionActionLabel(b.dataset["action"] as DiscussionAction, false);
  }
  const target = describeWriteTarget(action, reply.account, reply.target, d);
  const press = discussionConfirm.press(index * 3 + ACTION_INDEX[action], Date.now());
  if (press === "ignore") return;
  if (press === "arm") {
    button.textContent = discussionActionLabel(action, true);
    sayDiscussions(`${target}: press again to send it to GitHub.`);
    return;
  }
  setDiscussionWriting(true);
  sayDiscussions(`${target}: sending…`);
  const seq = discussionsSeq;
  const call =
    action === "reply"
      ? invoke<WriteResult>("reply_to_discussion", {
          input: { pull_request: pr, id: d.id, text: typed },
        })
      : invoke<WriteResult>("set_discussion_resolved", {
          input: { pull_request: pr, id: d.id, resolved: action === "resolve" },
        });
  // The outcome of a write is always said: a write may have changed GitHub,
  // so a newer read or another pull request must not hide it.
  call
    .then((r) => {
      if (action === "reply" && text.value === typed) text.value = "";
      const said = describeWriteResult(r);
      sayDiscussions(said);
      if (seq === discussionsSeq && openedPr === pr) loadDiscussions(said);
    })
    .catch((e: unknown) => {
      button.textContent = discussionActionLabel(action, false);
      sayDiscussions(String(e));
    })
    .finally(() => setDiscussionWriting(false));
}

/** While a write runs, Refresh and Go to lines are off: a read or a file
 * change would replace the list that the write belongs to. */
function setDiscussionWriting(writing: boolean): void {
  discussionWriting = writing;
  if (discussionsRefresh) discussionsRefresh.disabled = writing;
  for (const b of discussionsList?.querySelectorAll<HTMLButtonElement>("button[data-goto]") ?? []) {
    b.disabled = writing;
  }
}
