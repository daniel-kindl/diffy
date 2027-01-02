"""Run axe-core on the page in WebKit and print the accessibility violations.

It uses the stub backend of stub.py, so it checks the page
(its markup, its styles and its Monaco editors) and not the Rust commands. The
page is checked in the light and in the dark theme. axe-core is the version in
package.json (a dev dependency).

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11 or XWayland).
It serves the built page itself, on a free port.

    npm ci
    npm run build
    GDK_BACKEND=x11 /usr/bin/python3 tools/axe_check.py            every state
    GDK_BACKEND=x11 /usr/bin/python3 tools/axe_check.py review     the states with this text

It prints each violation with its impact and its elements, and exits with 1
when a violation of any impact is found, otherwise 0. A rule that axe cannot
decide (an "incomplete" result, for example a contrast over a background
image) is listed but does not fail the run.
"""
import functools, gc, http.server, threading
import gi, sys, json, os
# axe reads the styles and not the pixels. Without a graphics card, as in the CI, the
# accelerated compositing only costs time.
os.environ["WEBKIT_DISABLE_COMPOSITING_MODE"] = "1"
gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gtk, WebKit2, GLib
from stub import make_stub

HERE = os.path.dirname(os.path.abspath(__file__))
DIST = os.path.join(HERE, "..", "dist")
ONLY = sys.argv[1] if len(sys.argv) > 1 else ""


class Page(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


if not os.path.exists(os.path.join(DIST, "index.html")):
    sys.exit("There is no built page. Run: npm run build")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Page, directory=DIST))
threading.Thread(target=server.serve_forever, daemon=True).start()
URL = f"http://127.0.0.1:{server.server_port}/"
AXE = open(os.path.join(HERE, "..", "node_modules", "axe-core", "axe.min.js")).read()
THEMES = ["light", "dark"]
# Two folders in the active tab (FD-01): the search asks for the list again.
FOLDERS = """window.__folders = '{}';
document.getElementById('search').dispatchEvent(new Event('input'));
await new Promise((r) => setTimeout(r, 500));
await until(() => !document.getElementById('folder-tools').hidden, 'the folders do not show');"""
OPEN_FILE = FOLDERS.format("done") + """
document.querySelector('#files button[data-path="{}"]').click();
await new Promise((r) => setTimeout(r, 500));
await until(() => document.getElementById('notice').hidden === {}, 'the file does not show');
await until(() => document.querySelector('#files button[aria-current="true"]'), 'no row is marked');"""
# A window that gets shorter (#609): the editors follow. The height of the page stands in for the window.
SHORTER = """const bottom = (s) => document.querySelector(s).getBoundingClientRect().bottom;
document.documentElement.style.height = '480px';
for (const s of ['#left .monaco-editor', '#right .monaco-editor'])
  await until(() => bottom(s) <= document.querySelector('.statusbar').getBoundingClientRect().top + 1, s + ' covers the status bar');"""
CLICK = "document.getElementById('{}').click(); await new Promise((r) => setTimeout(r, 500));"
PANEL = CLICK + "await until(() => !document.getElementById('{}').hidden, 'the panel does not show');"
PAGE = CLICK + "await until(() => !(!document.getElementById('{}').open), 'the page does not show');"
NEWS = PAGE.format("news-open", "news")
# The parts of Settings, each in its place. The comparison has one column with its switch.
PART = """document.getElementById('settings-open').click();
document.getElementById('settings-tab-{0}').click();
await until(() => document.getElementById('settings-{0}').checkVisibility(), 'the part does not show');
const page = document.getElementById('settings');
if (page.scrollWidth > page.clientWidth) throw new Error('the page is wider than the window');"""
REFUSED_PATTERN = PART.format("files") + """
const globs = document.getElementById('globs');
globs.value = '[';
globs.dispatchEvent(new Event('input'));
await until(() => document.getElementById('globs-error').textContent, 'the field has no error');"""
# The keys of Add finding wait for other ones, and another action has the ones that come.
TAKEN_KEYS = PART.format("shortcuts") + """
const keys = document.getElementById('shortcut-add_finding');
keys.focus();
keys.click();
const refusal = () => document.getElementById('shortcut-add_finding-error').textContent;
keys.dispatchEvent(new KeyboardEvent('keydown', { key: 'r', altKey: true, bubbles: true, cancelable: true }));
if (refusal() !== 'Mark as reviewed has these keys.') throw new Error('no conflict: ' + refusal());"""
ONE_COLUMN = """document.querySelector('input[name="view-mode"][value="unified"]').click();
await new Promise((r) => setTimeout(r, 500));"""
# The list of the start screen has the projects that Diffy found.
FOUND = """
await until(() => document.querySelectorAll('#project-list .option').length > 5, 'no projects');"""
NO_MATCH = """
const search = document.getElementById('project-search');
search.value = 'nothing';
search.dispatchEvent(new Event('input'));
await until(() => document.getElementById('project-status').textContent === 'No match', 'no text says it');
const gap = document.getElementById('project-status').getBoundingClientRect().top - document.querySelector('.projects-head').getBoundingClientRect().bottom;
if (gap > 20) throw new Error(`the text is ${gap} px below the search`);"""
# A new input that Rust cannot read: the comparison before must go away.
FAILS = """window.__fails = 'src/main.rs: Permission denied';
document.getElementById('tab-new').click();
await new Promise((r) => setTimeout(r, 500));
document.querySelector('#tablist button').click();
await new Promise((r) => setTimeout(r, 500));
await until(() => !document.getElementById('failed').hidden, 'no error shows');"""
# The review of a file: its finding shows below its line.
# The open file is reviewed, and the reviewed files are folded away at first.
REVIEWED = """document.querySelector('#files button[data-folder="//reviewed"]').click();
await until(() => document.querySelector('#files button[data-path="src/main.rs"]'), 'the reviewed files do not open');
"""
REVIEW = REVIEWED + """document.querySelector('#files button[data-path="src/main.rs"]').click();
await new Promise((r) => setTimeout(r, 500));
await until(() => document.querySelector('.line-card .finding-card'), 'no finding at its line');"""
# The findings take the place of the files, and the file is still there after it.
FINDINGS = REVIEW + PANEL.format("findings-tab", "findings-view") + """
document.getElementById('export-menu').open = true;
const pane = document.getElementById('explorer');
const edges = (id) => document.getElementById(id).getBoundingClientRect();
for (const size of ['220px', '']) {
  pane.style.inlineSize = size;
  if (pane.scrollWidth > pane.clientWidth) throw new Error(`the findings are wider than their place ${size}`);
  if (edges('export-review-html').bottom > edges('explorer').bottom) throw new Error('the menu is cut');
  if (edges('export-review-html').left < edges('explorer').left) throw new Error('the menu is cut at its side');
}
document.getElementById('copy-findings').hidden = true;
const open = document.querySelector('#export-menu summary').getBoundingClientRect();
const menu = document.querySelector('#export-menu .menu-panel').getBoundingClientRect();
if (open.left > menu.left || open.right < menu.right - 1) throw new Error('the menu is not at its button');
document.getElementById('copy-findings').hidden = false;
if (document.getElementById('files').checkVisibility()) throw new Error('the files still show');"""
EDIT = REVIEW + """document.querySelector('.line-card button[data-finding$=" edit"]').click();
await until(() => !document.getElementById('f-delete').hidden && document.getElementById('f-notes').value, 'the finding does not open');
document.getElementById('f-delete').click();
await until(() => document.getElementById('f-delete').textContent === 'Delete?', 'the delete does not ask');"""
# A finding is about the line of the caret, also below folded lines: the first change.
WRITE = REVIEW + CLICK.format("next-change") + PANEL.format("finding-new", "finding-form") + """
await until(() => document.getElementById('finding-lines').textContent === 'Line 20', 'the finding is about other lines');"""
# The first card is partly above the view. A press on its button must not move the card, or
# the release misses the button. The focus from the keyboard brings the card into view.
PRESS = SHORTER + REVIEW + """
const card = document.querySelector('.line-card');
const resolve = card.querySelector('button');
const top = () => card.getBoundingClientRect().top;
const rest = top();
card.dispatchEvent(new WheelEvent('wheel', { deltaY: 40, bubbles: true, cancelable: true }));
await until(() => top() < rest - 30, 'the card does not scroll');
const cut = top();
resolve.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
resolve.focus();
await new Promise((r) => setTimeout(r, 200));
if (Math.abs(top() - cut) > 1) throw new Error('the card moves under the pointer');
resolve.blur();
resolve.focus();
await until(() => top() > cut + 5, 'the card with the focus is not in view');"""
# A repository with no open file: a live refresh reads the comparison again.
NO_FILE = """window.__noFile = true;
document.getElementById('tab-new').click();
await new Promise((r) => setTimeout(r, 500));
document.querySelector('#tablist button').click();
await new Promise((r) => setTimeout(r, 500));
await until(() => document.getElementById('notice-text').textContent === 'Select a file', 'no text asks for a file');"""
# The list closes, and the comparison takes its place. The focus in the list goes to the
# button. The list comes back with its rows, at the open file.
LIST_CLOSED = REVIEWED + """const list = document.getElementById('explorer');
const button = document.getElementById('files-toggle');
const start = () => document.querySelector('.stage').getBoundingClientRect().left;
const key = () => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true }));
const before = start();
document.getElementById('search').focus();
key();
if (list.checkVisibility() || start() >= before - 100) throw new Error('the list does not close');
if (document.activeElement !== button) throw new Error('the focus is lost');
key();
await until(() => document.querySelector('#files button[data-path="src/main.rs"]')?.checkVisibility(), 'the list does not come back');
if (Math.abs(start() - before) > 1) throw new Error('the list has another width');
key();"""
# The edge of the list changes its width with a drag and with the keyboard, and the
# progress of the review is the line below its tab.
WIDER = REVIEWED + """const edge = document.getElementById('explorer-edge');
const width = () => document.getElementById('explorer').getBoundingClientRect().width;
const from = width();
edge.setPointerCapture = () => {};
const point = (type, x) => edge.dispatchEvent(new PointerEvent(type, { clientX: x, button: 0, bubbles: true }));
point('pointerdown', from);
point('pointermove', from + 100);
if (Math.abs(width() - from - 100) > 1) throw new Error('the drag does not change the width');
point('lostpointercapture', from + 100);
point('pointermove', from + 200);
if (Math.abs(width() - from - 100) > 1) throw new Error('the width changes after the drag');
edge.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true, cancelable: true }));
if (Math.abs(width() - 220) > 1) throw new Error('Home does not give the smallest width');
const tabs = document.getElementById('explorer-tabs');
if (tabs.scrollWidth > tabs.clientWidth) throw new Error('the tabs are wider than the list');
const line = getComputedStyle(document.getElementById('progress'), '::before');
if (!line.backgroundSize.startsWith('20%') || parseFloat(line.width) < 40) throw new Error('the line does not show 1 of 5');"""
# A folder that the person closed stays closed when the list comes back.
CLOSED_FOLDER = OPEN_FILE.format("src/main.rs", "true") + """
const folder = () => document.querySelector('#files button[data-folder="src"]');
folder().click();
await until(() => folder().getAttribute('aria-expanded') === 'false', 'the folder does not close');
for (let i = 0; i < 2; i++) document.getElementById('files-toggle').click();
await new Promise((r) => setTimeout(r, 300));
if (folder().getAttribute('aria-expanded') !== 'false') throw new Error('the folder opens again');"""
# The list of versions of a side.
PICK = """document.querySelector('#{0}-version summary').click();
await until(() => document.querySelector('#{0}-versions [aria-selected="true"]'), 'no version shows');
{{
  const panel = document.querySelector('#{0}-version .menu-panel').getBoundingClientRect();
  if (panel.left < 0 || panel.right > innerWidth || panel.bottom > innerHeight)
    throw new Error('the list of versions is cut off');
}}"""
# A pattern that is not valid keeps the list. The versions follow the comparison.
BAD_PATTERN = """const globs = document.getElementById('globs');
globs.value = '[';
globs.dispatchEvent(new Event('input'));
await until(() => document.getElementById('globs-status').textContent, 'the pattern is not refused');
const named = (side, name) => () => document.getElementById(side + '-version-text').textContent.includes(name)
  && !document.getElementById(side + '-version').hidden;
const calls = (cmd) => window.__calls.filter(([name]) => name === cmd).length;
await until(named('before', 'Last commit'), 'Before is not the last commit');
document.getElementById('swap').click();
await until(named('before', 'Working copy'), 'the swap does not show at Before');
await until(named('after', 'Last commit'), 'the swap does not show at After');
const lists = calls('repository_files');
""" + PICK.format("before") + """
document.querySelector('#before-versions [role=option]').click();
await until(() => calls('compare_worktree') === 1 && calls('repository_files') > lists, 'no version is chosen');
await new Promise((r) => setTimeout(r, 300));
await until(named('before', 'Last commit'), 'the versions are gone');"""
# A file with two things to know: an encoding that is not UTF-8, and wrong bytes.
ENCODING = """const { invoke } = window.__TAURI_INTERNALS__;
window.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
  const c = structuredClone(await invoke(cmd, args));
  if (cmd !== 'open_repository_file') return c;
  c.sides[0] = { ...c.sides[0], encoding: 'windows-1252', encoding_override: 'windows-1252' };
  c.sides[1].first_error = 7;
  return c;
};
if (document.getElementById('enc-left').offsetWidth) throw new Error('the usual encoding shows');
if (!document.getElementById('files').offsetWidth) document.getElementById('files-toggle').click();
document.querySelector('#files [data-path="README.md"]').click();
await until(() => document.getElementById('enc-left').offsetWidth, 'the encoding does not show');
await until(() => document.getElementById('file-note').textContent.includes('invalid bytes'), 'the note does not show');
const button = document.getElementById('mark-reviewed').getBoundingClientRect();
if (button.right > innerWidth) throw new Error('the button is cut off');"""
# A long list of versions above a visible status row: its last row can be reached.
LONG_PICK = """const { invoke } = window.__TAURI_INTERNALS__;
const named = (kind) => Array.from({ length: 30 }, (_, i) => ({ name: 'b' + i, reference: 'refs/' + kind + '/b' + i, time: 0 }));
window.__TAURI_INTERNALS__.invoke = (cmd, args) => cmd === 'list_versions'
  ? Promise.resolve({ worktrees: [], branches: named('heads'), commits: [], tags: named('tags') }) : invoke(cmd, args);
document.getElementById('session-status').textContent = 'Saved: a';
if (document.querySelector('.statusbar').getBoundingClientRect().height === 0) throw new Error('no status row shows');
""" + PICK.format("before") + """
const field = document.querySelector('#before-version input');
field.value = 'b';
field.dispatchEvent(new Event('input'));
const list = document.getElementById('before-versions');
if (list.scrollHeight <= list.clientHeight) throw new Error('the list is not long enough for this check');
list.scrollTop = list.scrollHeight;
const end = (part) => part.getBoundingClientRect().bottom;
if (end([...list.querySelectorAll('[role=option]')].at(-1)) > innerHeight)
  throw new Error('the last version is cut off');"""
# An update on the About page. The check waits, and the install goes on in the stub.
SPINS = """
for (const id of ['update-spinner', 'about-update-spinner']) {
  const spinner = document.getElementById(id);
  const [spin] = spinner.hidden ? [] : spinner.getAnimations();
  const at = (time) => { spin.currentTime = time; return getComputedStyle(spinner).rotate; };
  if (spin?.playState !== 'running' || at(100) === at(300)) throw new Error('the spinner does not spin: ' + id);
}"""
CHECKING = PAGE.format("about-open", "about") + """window.__delay = { check_for_update: 60000 };
document.getElementById('about-update-check').click();
for (const id of ['update-spinner', 'about-update-spinner'])
  await until(() => !document.getElementById(id).hidden, 'no spinner shows: ' + id);""" + SPINS
# An install from one of its two buttons: the focus moves on, and both places show the download.
INSTALL = """const install = document.getElementById('{0}');
install.hidden = false;
install.focus();
if (document.activeElement !== install) throw new Error('the install button takes no focus');
install.click();
if (!{1}) throw new Error('the install button takes the focus with it');
const bars = ['update-progress', 'about-update-progress'].map((id) => document.getElementById(id));
for (const bar of bars) if (bar.hidden || !bar.matches(':indeterminate')) throw new Error('no download shows: ' + bar.id);
"""
PERCENT = """window.__update({ phase: 'downloading', percent: 42 });
for (const id of ['update-percent', 'about-update-percent'])
  await until(() => document.getElementById(id).textContent === '42 %', 'no percent shows: ' + id);"""
EMPTY_STATUS = """if (document.querySelector('.statusbar').getBoundingClientRect().height > 0)
  throw new Error('the empty status row takes space');
"""
DOWNLOADING = EMPTY_STATUS + PAGE.format("about-open", "about") + INSTALL.format(
    "about-update-install", "(document.activeElement.id === 'about-update-check')") + PERCENT
STATUS_DOWNLOADING = INSTALL.format("update-install", "document.activeElement.closest('.stage')") + PERCENT
INSTALLING = DOWNLOADING + """
window.__update({ phase: 'installing' });
for (const id of ['update', 'about-update']) {
  await until(() => document.getElementById(id + '-status').textContent.startsWith('Verifying'), 'no install shows: ' + id);
  for (const part of ['-progress', '-percent'])
    if (!document.getElementById(id + part).hidden) throw new Error('the download still shows: ' + id + part);
}""" + SPINS
# The rules for reduced motion, used here without the setting of the system.
STILL = PAGE.format("about-open", "about") + INSTALL.format(
    "about-update-install", "(document.activeElement.id === 'about-update-check')") + """const rules = [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules])
  .filter((rule) => rule instanceof CSSMediaRule && rule.conditionText.includes('prefers-reduced-motion: reduce'))
  .flatMap((rule) => [...rule.cssRules].map((inner) => inner.cssText));
document.head.append(Object.assign(document.createElement('style'), { textContent: rules.join('\\n') }));
for (const bar of bars) if (getComputedStyle(bar).appearance !== 'none') throw new Error('the bar moves: ' + bar.id);
for (const spinner of document.querySelectorAll('.spinner')) {
  spinner.hidden = false;
  if (getComputedStyle(spinner).animationName !== 'none') throw new Error('the spinner moves: ' + spinner.id);
}"""
CENTERED = PAGE.format("about-open", "about") + """const middle = (box) => box.left + box.width / 2;
const links = [...document.querySelectorAll('.about-links button')].map((link) => link.getBoundingClientRect());
const column = middle(document.querySelector('.about-links').parentElement.getBoundingClientRect());
for (const top of new Set(links.map((box) => box.top))) {
  const row = links.filter((box) => box.top === top);
  const left = Math.min(...row.map((box) => box.left));
  const right = Math.max(...row.map((box) => box.right));
  if (Math.abs((left + right) / 2 - column) > 1) throw new Error('the links are not in the center');
}
// Show is at the end of each row, level with the values.
const end = (node) => { const range = document.createRange(); range.selectNodeContents(node); return range.getBoundingClientRect().right; };
await until(() => document.getElementById('about-data-mode').textContent !== '', 'no data mode shows');
for (const show of document.querySelectorAll('.about-show'))
  if (Math.abs(end(show) - end(document.getElementById('about-data-mode'))) > 1.5) throw new Error('Show is not at the end of its row');"""
# The states that are checked: the page as it opens, the page with no file, each menu
# and panel open, and each dialog open (a modal dialog hides the rest of the page).
STATES = [
    ("page", ""),
    ("shorter window", SHORTER),
    ("menu open", "document.getElementById('more-menu').open = true;"),
    ("filter open", "document.getElementById('filters').open = true;"),
    ("settings, files", PART.format("files")),
    ("settings, app", PART.format("app")),
    ("settings, shortcuts", PART.format("shortcuts")),
    ("settings, keys that are taken", TAKEN_KEYS),
    ("settings, pattern that is not valid", REFUSED_PATTERN),
    ("narrow, settings, files", PART.format("files")),
    ("narrow, settings, shortcuts", PART.format("shortcuts")),
    ("review open", REVIEW),
    ("review, finding to write", WRITE),
    ("review, finding to edit", EDIT),
    ("narrow, review, finding to edit", EDIT),
    ("one column, finding to write", ONE_COLUMN + WRITE),
    ("review, press on a card", PRESS),
    ("review, findings open", FINDINGS),
    ("narrow, review, findings open", CLICK.format("files-toggle") + FINDINGS),
    ("narrow, review", WRITE),
    ("one column", ONE_COLUMN),
    ("start screen and two tabs", PANEL.format("tab-new", "start") + FOUND),
    ("narrow, start screen", PANEL.format("tab-new", "start") + FOUND),
    ("start screen, search with no match", PANEL.format("tab-new", "start") + FOUND + NO_MATCH),
    ("no file open", NO_FILE),
    ("narrow", "await until(() => !document.getElementById('unified').hidden, 'not one column');"),
    ("narrow, files open", CLICK.format("files-toggle")),
    ("file list closed", LIST_CLOSED),
    ("file list, smallest width", WIDER),
    ("smallest, settings", PART.format("comparison")),
    ("narrow, no file open", NO_FILE),
    ("versions of Before", PICK.format("before")),
    ("versions of After, no file open", NO_FILE + PICK.format("after")),
    ("narrow, versions of After", PICK.format("after")),
    ("long list of versions", LONG_PICK),
    ("another encoding", ENCODING),
    ("narrow, another encoding", ENCODING),
    ("versions, pattern that is not valid", BAD_PATTERN),
    ("medium, versions of After", PICK.format("after")),
    ("smallest, versions of Before", PICK.format("before")),
    ("smallest, versions of After", PICK.format("after")),
    ("two folders", FOLDERS.format("done")),
    ("two folders, file open", OPEN_FILE.format("src/main.rs", "true")),
    ("two folders, list closed and opened", CLOSED_FOLDER),
    ("two folders, notice", OPEN_FILE.format("src/locked.rs", "false")),
    ("two folders, image", OPEN_FILE.format("logo.png", "false")),
    ("two folders, comparing", FOLDERS.format("comparing")),
    ("go to line dialog", "document.getElementById('goto').showModal();"),
    ("rename dialog", "document.getElementById('rename').showModal();"),
    ("profile dialog", "document.getElementById('profile-dialog').showModal();"),
    ("start screen, one side chosen", PANEL.format("tab-new", "start") + CLICK.format("before-file")
        + "await until(() => !(!document.getElementById('before-chosen').textContent), 'no name shows');"),
    ("input that fails", FAILS),
    ("paste page", PANEL.format("tab-new", "start") + PAGE.format("after-paste", "paste")),
    ("settings page", PAGE.format("settings-open", "settings")),
    ("about page", CENTERED),
    ("about page, checking", CHECKING),
    ("about page, downloading", DOWNLOADING),
    ("about page, downloading, reduced motion", STILL),
    ("about page, installing", INSTALLING),
    ("what's new page", NEWS),
    ("what's new page, an earlier version", NEWS + "document.querySelector('#news .earlier details').open = true;"),
    ("status bar, downloading", STATUS_DOWNLOADING),
    ("sessions page", PAGE.format("sessions-open", "sessions-page")
        + "document.querySelector('#sessions button:last-child').click(); await new Promise((r) => setTimeout(r, 300));"),
    ("narrow, settings page", PAGE.format("settings-open", "settings")),
    ("narrow, about page", CENTERED),
    ("narrow, what's new page", NEWS + "for (const d of document.querySelectorAll('#news details')) d.open = true;"),
    ("narrow, sessions page", PAGE.format("sessions-open", "sessions-page")),
]
all_results = {}
exit_code = [1]  # 1 until the report says otherwise, so a run that stalls fails


def check(theme, state, setup, done):
    win = Gtk.OffscreenWindow()
    win.set_default_size({"narrow": 700, "medium": 1024, "smallest": 480}.get(state.split(",")[0], 1280), 720)
    ucm = WebKit2.UserContentManager()
    ucm.add_script(WebKit2.UserScript(make_stub(theme), WebKit2.UserContentInjectedFrames.ALL_FRAMES, WebKit2.UserScriptInjectionTime.START, None, None))
    view = WebKit2.WebView.new_with_user_content_manager(ucm)
    win.add(view)
    win.show_all()

    def run_axe():
        # axe runs in the page and keeps its result in a global, read next.
        # A state's setup runs inside the async function, so it can await (a list
        # that has to arrive before axe looks at the page).
        code = AXE + """
;(async () => { try {
  // Wait for a condition, for 10 seconds at most: a busy runner is slow.
  const until = async (met, message) => {
    for (const end = Date.now() + 10000; !met(); ) {
      if (Date.now() > end) throw new Error(message);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  // The page is ready when it has its theme, its file list and the colors of the code.
  await until(() => document.documentElement.hasAttribute('data-theme')
    && document.querySelector('#files button[data-path]')
    && document.querySelector('.monaco-editor .view-line span:not(.mtk1)[class^="mtk"]'),
    'the page is not ready');
  await new Promise((r) => setTimeout(r, 500));
  // The page takes the theme from the settings (A-02): check that it shows
  // the theme of this run, so a run never checks the other theme by mistake.
  const shown = document.documentElement.getAttribute('data-theme');
  if (shown !== '""" + theme + """') throw new Error('the page shows the theme ' + shown + ', not """ + theme + """');
""" + setup + """
  // A button changes its color with the theme in a transition. On a busy runner it can still
  // run, and axe would measure a color between the two themes.
  for (const change of document.getAnimations()) if (change instanceof CSSTransition) change.finish();
  // Each page scrolls in its own part. A higher document gives the window a second scrollbar.
  const { scrollHeight, clientHeight } = document.documentElement;
  if (scrollHeight > clientHeight) throw new Error(`the window scrolls: ${scrollHeight} > ${clientHeight} px`);
  const r = await axe.run(document, { resultTypes: ['violations', 'incomplete'] });
  const slim = (list) => list.map(v => ({ id: v.id, impact: v.impact, help: v.help,
    nodes: v.nodes.slice(0, 5).map(n => ({ target: n.target.join(' '), summary: (n.failureSummary || '').split('\\n').slice(0, 3).join(' | ') })) }));
  window.__axe = JSON.stringify({ violations: slim(r.violations), incomplete: slim(r.incomplete) });
} catch (e) { window.__axe = JSON.stringify({ error: String(e) }); } })();
"""
        view.run_javascript(code, None, None)
        GLib.timeout_add(50, lambda: poll(0))
        return False

    def poll(tries):
        # Read the result as soon as axe has set it, for about 30 seconds.
        def got(v, res):
            try:
                value = v.run_javascript_finish(res).get_js_value().to_string()
            except Exception as e:  # the page failed to load, or the script failed
                value = json.dumps({"error": f"could not read the result: {e}"})
            if value in ("undefined", "null", "") and tries < 600:
                GLib.timeout_add(50, lambda: poll(tries + 1))
                return
            all_results[f"{theme}, {state}"] = (
                json.loads(value) if value not in ("undefined", "null", "") else {"error": "axe did not finish"}
            )
            win.destroy()
            done()
        view.run_javascript("window.__axe", None, got)
        return False

    def loaded(_, event):
        if event == WebKit2.LoadEvent.FINISHED:
            run_axe()

    view.connect("load-changed", loaded)
    view.load_uri(URL)


CASES = [(theme, name, setup) for theme in THEMES for name, setup in STATES if ONLY in name]
if not CASES:
    sys.exit(f"No state has the text {ONLY!r}. The states:\n" + "\n".join(name for name, _ in STATES))
waiting = list(CASES)


# Only this thread may destroy a WebKit view. The server has threads too, and a garbage
# collection in one of them would abort the run, so it happens here, between the states.
gc.disable()


def run_next():
    gc.collect()
    if waiting:
        check(*waiting.pop(0), run_next)
    elif len(all_results) == len(CASES):
        report()


def run_all():
    # A few pages at a time: one after the other, the run takes some minutes. More than six
    # are not faster on the four cores of the CI, and each page then gets ready later.
    for _ in range(6):
        run_next()


def report():
    failed = False
    for theme, r in ((f"{t}, {name}", all_results[f"{t}, {name}"]) for t, name, _ in CASES):
        print(f"== {theme}")
        if "error" in r:
            print("ERROR", r["error"]); failed = True
            continue
        for v in r["violations"]:
            failed = True
            print(f"VIOLATION [{v['impact']}] {v['id']}: {v['help']}")
            for n in v["nodes"]:
                print(f"    {n['target']}  ({n['summary']})")
        for v in r["incomplete"]:
            print(f"incomplete {v['id']}: {v['help']} ({len(v['nodes'])} element(s))")
        if not r["violations"]:
            print("no violations")
    exit_code[0] = 1 if failed else 0
    Gtk.main_quit()


GLib.timeout_add(500, lambda: (run_all(), False)[1])
GLib.timeout_add(300000, lambda: (print("FAIL timed out"), Gtk.main_quit()))
Gtk.main()
sys.exit(exit_code[0])
