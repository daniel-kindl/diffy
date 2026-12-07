"""Check the main page flows with the stub backend (a developer tool).

The page is loaded in WebKit with the stub backend (tools/stub.py). A script in
the page clicks and types like a person would (DOM clicks, input and change
events: the controls here are plain buttons, inputs and selects, not Monaco) and
checks what the page shows after each step: the context lines and the profile settings, the tabs, a live refresh (selected file, ticked finding, scroll), the file list with its folders, search,
filters and the generated files box, opening a file, Pause live, the view and context toggles, the ignore
blank lines box, the go to line dialog, marking a file reviewed, adding a finding,
saving and renaming a session, saving and applying a profile, the Open files button, the paste dialog,
the GitHub sign-in and accounts, the GitHub discussions, and the revision form. The stub records what the page asked for (window.__calls). It exits with 1 when a
step fails. The keyboard and the editor selection have their own tools
(keys_check.py, memory_check.py).

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11, XWayland or Xvfb).

    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    GDK_BACKEND=x11 python3 tools/flows_check.py http://127.0.0.1:8765/
"""
import json
import os
import sys

import gi
gi.require_version('Gdk', '3.0'); gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import GLib, Gtk, WebKit2

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stub import make_stub

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"

# The scenario runs in the page. Each step does something and then tests the page.
SCENARIO = r"""
(async () => {
  const results = [];
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const $ = (id) => document.getElementById(id);
  const files = () => [...document.querySelectorAll('#files button[data-path]')].map((b) => b.textContent.replace(/\s+/g, ' ').trim());
  const type = async (el, value) => { el.value = value; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); await sleep(500); };
  const step = async (name, fn) => {
    try { const r = await fn(); results.push({ name, ok: r === true, detail: r === true ? '' : String(r) }); }
    catch (e) { results.push({ name, ok: false, detail: 'threw ' + e }); }
  };
  // Poll until cond() is true or the time is up; true when it became true.
  // Close the Publish dialog and wait for its close event: the page resets
  // the dialog in that event, after close() returns.
  const closePublish = () => new Promise((resolve) => {
    if (!$('publish').open) { resolve(true); return; }
    const t = setTimeout(() => resolve(false), 5000);
    $('publish').addEventListener('close', () => { clearTimeout(t); setTimeout(() => resolve(true), 0); }, { once: true });
    $('publish-close').click();
  });
  const waitFor = async (cond, ms = 5000) => { const end = Date.now() + ms; while (Date.now() < end) { if (cond()) return true; await sleep(50); } return cond(); };
  const replied = (cmd) => (window.__replied || []).filter((c) => c === cmd).length;
  const called = (cmd) => (window.__calls || []).filter((c) => c[0] === cmd).map((c) => c[1]);
  const lastCall = (cmd) => called(cmd).slice(-1)[0];
  const lines = (side) => document.querySelectorAll('#' + side + ' .view-line').length;
  const changed = () => document.querySelectorAll('#right .diffy-line-modified, #right .diffy-line-added').length;

  await sleep(1500);
  await step('the list shows the five changed files', async () => files().length === 5 || files().join('|'));
  await step('the search keeps only the files that match', async () => { await type($('search'), 'lib'); return (files().length === 1 && files()[0].includes('lib.rs')) || files().join('|'); });
  await step('an empty search shows all files again', async () => { await type($('search'), ''); return files().length === 5 || files().join('|'); });
  await step('the status filter keeps the added files', async () => { await type($('status-filter'), 'added'); return files().length === 2 || files().join('|'); });
  await step('the status filter goes back to all', async () => { await type($('status-filter'), ''); return files().length === 5 || files().join('|'); });
  await step('the reviewed filter keeps the reviewed file', async () => { await type($('reviewed-filter'), 'yes'); return (files().length === 1 && files()[0].includes('main.rs')) || files().join('|'); });
  await step('the reviewed filter goes back to all', async () => { await type($('reviewed-filter'), ''); return files().length === 5 || files().join('|'); });
  await step('the files are grouped in folders and a folder can be closed and opened', async () => {
    const folders = () => [...document.querySelectorAll('#files button[data-folder]')];
    if (folders().length < 2) return 'folders: ' + folders().length;
    const all = files().length;
    const path = folders()[0].dataset.folder;
    const folder = () => folders().find((b) => b.dataset.folder === path);
    const inside = Number((folder().textContent.match(/\((\d+) files?\)/) || [])[1]);
    folder().click(); await sleep(400);
    const closed = files().length;
    const closedState = folder().getAttribute('aria-expanded');
    folder().click(); await sleep(400);
    const openState = folder().getAttribute('aria-expanded');
    return (all === 5 && inside >= 1 && closed === all - inside && closedState === 'false' && openState === 'true' && files().length === all)
      || 'all ' + all + ', inside ' + inside + ', closed ' + closed + ' (' + closedState + '), open again ' + files().length + ' (' + openState + ')';
  });
  await step('Show generated files asks Rust for the generated files and back', async () => {
    $('generated').click(); await sleep(600);
    const on = lastCall('repository_files').input.show_generated;
    $('generated').click(); await sleep(600);
    const off = lastCall('repository_files').input.show_generated;
    return (on === true && off === false) || 'on: ' + on + ', off: ' + off;
  });
  await step('a click on a file opens it', async () => {
    [...document.querySelectorAll('#files button')].find((b) => b.textContent.includes('lib.rs')).click();
    await sleep(1500);
    return ($('selected').textContent.includes('src/lib.rs') && $('status').textContent.includes('src/lib.rs')) || $('selected').textContent + ' / ' + $('status').textContent;
  });
  await step('Pause live pauses and Resume live resumes', async () => {
    const t = $('live-toggle');
    if (t.hidden || t.textContent !== 'Pause live') return 'start: ' + t.hidden + ' ' + t.textContent;
    t.click(); await sleep(800);
    if (t.textContent !== 'Resume live' || !$('live-status').textContent.startsWith('Paused')) return 'paused: ' + t.textContent + ' / ' + $('live-status').textContent;
    t.click(); await sleep(800);
    return (t.textContent === 'Pause live' && $('live-status').textContent === 'Live') || 'resumed: ' + t.textContent + ' / ' + $('live-status').textContent;
  });
  await step('the unified view shows and hides the side by side view', async () => {
    $('view-mode').click(); await sleep(1500);
    const unified = !$('unified').hidden && $('app').hidden && $('view-mode').textContent.includes('unified');
    $('view-mode').click(); await sleep(1500);
    return (unified && $('unified').hidden && !$('app').hidden) || 'unified: ' + unified + ', back: ' + $('view-mode').textContent;
  });
  await step('Context shows all lines and then folds them again', async () => {
    const folded = lines('right');
    $('collapse-mode').click(); await sleep(1500);
    const all = lines('right');
    const label = $('collapse-mode').textContent;
    $('collapse-mode').click(); await sleep(1500);
    return (all > folded && label.includes('all lines') && lines('right') === folded) || 'folded ' + folded + ', all ' + all + ', ' + label;
  });
  await step('the theme button changes the theme', async () => {
    const before = $('theme').textContent;
    $('theme').click(); await sleep(500);
    const after = $('theme').textContent;
    $('theme').click(); $('theme').click(); await sleep(300);
    return (before !== after) || before;
  });
  await step('Ignore blank lines un-marks an ignored hunk (stub marks the first)', async () => {
    const before = changed();
    $('ignore-blank').click(); await sleep(1500);
    const marked = changed();
    $('ignore-blank').click(); await sleep(1500);
    return (before === 2 && marked === 1 && changed() === 2) || 'before ' + before + ', ignored ' + marked + ', after ' + changed();
  });
  await step('Ctrl+G opens the go to line dialog, goes to the line and closes it', async () => {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'g', ctrlKey: true, bubbles: true, cancelable: true }));
    await sleep(500);
    if (!$('goto').open) return 'the dialog did not open';
    await type($('goto-line'), '34');
    $('goto-go').click(); await sleep(800);
    const active = document.querySelector('#right .line-numbers.active-line-number');
    return (!$('goto').open && active && active.textContent.trim() === '34') || 'open: ' + $('goto').open + ', line: ' + (active && active.textContent);
  });
  await step('Mark as reviewed sends the path of the selected file', async () => {
    [...document.querySelectorAll('#files button')].find((b) => b.textContent.includes('lib.rs')).click();
    await sleep(1500);
    $('mark-reviewed').click(); await sleep(600);
    const c = lastCall('mark_file_reviewed');
    return (c && c.path === 'src/lib.rs' && $('review-status').textContent.includes('Marked as reviewed')) || JSON.stringify(c) + ' / ' + $('review-status').textContent;
  });
  await step('Add finding sends what the form holds', async () => {
    await type($('f-start'), '3'); await type($('f-end'), '4'); await type($('f-notes'), 'check this');
    $('finding-form').requestSubmit(); await sleep(800);
    const c = lastCall('add_review_finding');
    const i = c && c.input;
    return (i && i.path === 'src/lib.rs' && i.start_line === 3 && i.end_line === 4 && i.notes === 'check this' && $('review-status').textContent.includes('Finding added')) || JSON.stringify(c) + ' / ' + $('review-status').textContent;
  });
  await step('Save session sends the view settings', async () => {
    $('save-session').click(); await sleep(800);
    const c = lastCall('save_session');
    return (c && c.input.view === 'side' && c.input.collapse === true && $('session-status').textContent.includes('Saved:')) || JSON.stringify(c) + ' / ' + $('session-status').textContent;
  });
  await step('Rename session sends the id and the new name', async () => {
    $('rename-session').click(); await sleep(400);
    if (!$('rename').open) return 'the dialog did not open';
    await type($('rename-name'), 'a new name');
    $('rename-save').click(); await sleep(800);
    const c = lastCall('rename_session');
    return (c && c.name === 'a new name' && Number.isInteger(c.id) && !$('rename').open && $('session-status').textContent.includes('Renamed: a new name')) || JSON.stringify(c) + ' / ' + $('session-status').textContent;
  });
  await step('Save as profile sends the name and the view settings', async () => {
    $('profile-save').click(); await sleep(400);
    if (!$('profile-dialog').open) return 'the dialog did not open';
    await type($('profile-name'), 'my profile');
    $('profile-confirm').click(); await sleep(800);
    const c = lastCall('save_profile');
    return (c && c.input.name === 'my profile' && c.input.whitespace === 'exact' && !$('profile-dialog').open) || JSON.stringify(c) + ' / open: ' + $('profile-dialog').open;
  });
  await step('Choosing a profile applies it', async () => {
    await type($('profile-select'), 'strict');
    await sleep(500);
    const c = lastCall('apply_profile');
    return (c && c.name === 'strict' && $('whitespace-mode').value === 'all') || JSON.stringify(c) + ' / ' + $('whitespace-mode').value;
  });
  await step('a live refresh keeps the selected file and a ticked finding, and reads the comparison again', async () => {
    [...document.querySelectorAll('#files button')].find((b) => b.textContent.includes('lib.rs')).click();
    await sleep(1500);
    const box = document.querySelector('#findings input[type="checkbox"]');
    if (!box) return 'no finding in the list';
    box.checked = true; box.dispatchEvent(new Event('change', { bubbles: true }));
    const before = $('status').textContent;
    window.__fireEvent('diffy-live-refreshed'); await sleep(2500);
    const again = document.querySelector('#findings input[type="checkbox"]');
    return ($('selected').textContent.includes('src/lib.rs') && again && again.checked && $('status').textContent !== before && $('status').textContent.includes('REFRESHED')) || 'selected: ' + $('selected').textContent + ', ticked: ' + (again && again.checked) + ', status: ' + $('status').textContent;
  });
  await step('a live refresh keeps the scroll position', async () => {
    // All lines, so the editor is long enough to scroll.
    if ($('collapse-mode').textContent.includes('collapsed')) { $('collapse-mode').click(); await sleep(1500); }
    const firstLine = () => { const n = document.querySelector('#right .margin-view-overlays .line-numbers'); return n ? n.textContent.trim() : null; };
    const editor = document.querySelector('#right .monaco-editor');
    editor.dispatchEvent(new WheelEvent('wheel', { deltaY: 800, bubbles: true, cancelable: true })); await sleep(800);
    const scrolled = firstLine();
    if (!scrolled || scrolled === '1') return 'the editor did not scroll: ' + scrolled;
    window.__fireEvent('diffy-live-refreshed'); await sleep(2500);
    const after = firstLine();
    $('collapse-mode').click(); await sleep(800);
    return (after === scrolled && Number(scrolled) > 1) || 'before ' + scrolled + ', after ' + after;
  });
  await step('the tabs: a new tab is added and active, a tab can be selected and closed', async () => {
    const tabs = () => [...document.querySelectorAll('#tablist [role="tab"]')];
    if (tabs().length !== 1 || tabs()[0].getAttribute('aria-selected') !== 'true') return 'start: ' + tabs().length;
    $('tab-new').click(); await sleep(1500);
    const two = tabs();
    if (two.length !== 2 || two[1].getAttribute('aria-selected') !== 'true' || two[0].getAttribute('aria-selected') !== 'false') return 'after new: ' + two.map((t) => t.textContent + t.getAttribute('aria-selected')).join(',');
    two[0].click(); await sleep(1500);
    const first = tabs();
    if (first[0].getAttribute('aria-selected') !== 'true' || lastCall('select_tab').id !== 1) return 'after select: ' + first.map((t) => t.getAttribute('aria-selected')).join(',');
    // The tab that is active again does nothing (no new select_tab call).
    const selects = called('select_tab').length;
    tabs()[0].click(); await sleep(600);
    if (called('select_tab').length !== selects) return 'a click on the active tab asked Rust';
    // The focus of a tab stays after the page asks for the tabs again.
    tabs()[0].focus();
    window.__fireEvent('diffy-live-refreshed'); await sleep(2500);
    if (document.activeElement !== tabs()[0]) return 'the focus left the tab: ' + (document.activeElement && document.activeElement.tagName);
    // The second tab is not active: select it, then close the active tab.
    tabs()[1].click(); await sleep(1500);
    $('tab-close').click(); await sleep(1500);
    return (tabs().length === 1 && lastCall('close_tab').id === 2 && tabs()[0].getAttribute('aria-selected') === 'true') || 'after close: ' + tabs().length;
  });
  await step('the context lines are set, folded runs follow, and a value is kept in range', async () => {
    // The context is all lines or collapsed: set the collapsed mode first.
    if ($('collapse-mode').textContent.includes('all lines')) { $('collapse-mode').click(); await sleep(1500); }
    // The default context first, so the count below is measured from a known state.
    await type($('context-lines'), '3'); await sleep(1200);
    const before = lines('right');
    await type($('context-lines'), '0'); await sleep(1200);
    const zero = lines('right');
    await type($('context-lines'), '9'); await sleep(1200);
    const nine = lines('right');
    await type($('context-lines'), '500'); await sleep(800);
    const clamped = $('context-lines').value;
    await type($('context-lines'), '3'); await sleep(800);
    return (zero < before && nine > before && clamped === '50' && lines('right') === before) || 'default ' + before + ', zero ' + zero + ', nine ' + nine + ', clamped ' + clamped + ', back ' + lines('right');
  });
  await step('a profile sets the context, the generated files and the patterns, and the default profile puts them back', async () => {
    await type($('profile-select'), 'strict'); await sleep(1200);
    const applied = $('context-lines').value === '5' && $('generated').checked && $('globs').value === 'vendor/**' && lastCall('repository_files').input.show_generated === true && lastCall('repository_files').input.generated_globs[0] === 'vendor/**';
    if (!applied) return 'strict: ' + $('context-lines').value + ', ' + $('generated').checked + ', ' + $('globs').value;
    await type($('profile-select'), ''); await sleep(1200);
    return ($('context-lines').value === '3' && !$('generated').checked && $('globs').value === '') || 'default: ' + $('context-lines').value + ', ' + $('generated').checked + ', "' + $('globs').value + '"';
  });
  await step('Save as profile sends the context, the generated files and the patterns', async () => {
    await type($('context-lines'), '6');
    $('generated').click(); await sleep(400);
    await type($('globs'), 'gen/**\n*.lock');
    $('profile-save').click(); await sleep(400);
    await type($('profile-name'), 'with settings');
    $('profile-confirm').click(); await sleep(800);
    const c = lastCall('save_profile');
    const i = c && c.input;
    return (i && i.context_lines === 6 && i.show_generated === true && i.generated_globs.join('|') === 'gen/**|*.lock') || JSON.stringify(c);
  });
  await step('Open files asks Rust with no path; a cancel and a failure change nothing else', async () => {
    const asked = () => called('open_files');
    const n = asked().length;
    window.__cancelFiles = true;
    $('open-files').click(); await sleep(600);
    const afterCancel = $('status').textContent;
    window.__cancelFiles = false;
    $('open-files').click(); await sleep(1200);
    const opened = asked().length === n + 2 && asked().every((a) => a == null || Object.keys(a).length === 0);
    window.__fail = ['open_files'];
    $('open-files').click(); await sleep(600);
    window.__fail = [];
    const failed = $('status').textContent.startsWith('Diffy could not load the files:');
    return (opened && failed && !$('open-files').disabled && !afterCancel.startsWith('Diffy could not'))
      || JSON.stringify({ calls: asked(), afterCancel, status: $('status').textContent });
  });
  await step('the paste dialog compares two texts', async () => {
    $('paste-open').click(); await sleep(400);
    if (!$('paste').open) return 'the dialog did not open';
    await type($('paste-base'), 'a\nb\n'); await type($('paste-head'), 'a\nc\n');
    $('paste-compare').click(); await sleep(1500);
    return (!$('paste').open && $('status').textContent.includes('Pasted text')) || 'open: ' + $('paste').open + ' / ' + $('status').textContent;
  });
  await step('the servers dialog lists the servers, with the warnings for plain http and an old version', async () => {
    $('servers-open').click(); await sleep(800);
    if (!$('servers').open) return 'the dialog did not open';
    const text = $('servers-list').textContent;
    const old = 'Diffy supports only OneDev 17.2.4 or later.';
    const ok = text.includes('https://onedev.example') && text.includes('signed in as ada')
      && text.includes('signed out') && text.includes('clear text')
      && text.split(old).length === 2;
    return ok || text;
  });
  await step('adding a server sends the token once and clears the field', async () => {
    await type($('servers-url'), 'https://new.example');
    await type($('servers-token'), 'tok-123');
    $('servers-add').click(); await sleep(800);
    const c = lastCall('add_onedev_instance');
    const i = c && c.input;
    const sent = i && i.url === 'https://new.example' && i.token === 'tok-123' && i.accept_plain_http === false;
    return (sent && $('servers-token').value === '' && $('servers-status').textContent.includes('Added')) || JSON.stringify(c) + ' / ' + $('servers-token').value + ' / ' + $('servers-status').textContent;
  });
  await step('the form asks for the token before it sends', async () => {
    const before = called('add_onedev_instance').length;
    await type($('servers-url'), 'https://other.example');
    $('servers-add').click(); await sleep(500);
    return (called('add_onedev_instance').length === before && $('servers-status').textContent.includes('access token')) || $('servers-status').textContent;
  });
  await step('Remove needs a second click, and a click that comes too fast does nothing', async () => {
    const button = () => $('servers-list').querySelector('button');
    button().click();                       // arms
    const focusKept = document.activeElement === button();
    button().click(); await sleep(100);     // too fast: ignored
    const early = called('remove_instance').length;
    const armed = button().textContent;
    await sleep(500);
    button().click(); await sleep(800);     // confirms
    const c = lastCall('remove_instance');
    return (focusKept && early === 0 && armed.includes('again') && c && c.url === 'https://onedev.example') || focusKept + ' ' + early + ' ' + armed + ' ' + JSON.stringify(c);
  });
  await step('after a removal the focus is on a Remove button, not lost', async () => {
    return (document.activeElement && document.activeElement.tagName === 'BUTTON' && $('servers-list').contains(document.activeElement)) || String(document.activeElement && document.activeElement.tagName);
  });
  await step('a failed add shows the error, keeps the dialog and the token field is empty', async () => {
    window.__fail = ['add_onedev_instance'];
    await type($('servers-url'), 'https://bad.example');
    await type($('servers-token'), 'secret-token-xyz');
    $('servers-add').click(); await sleep(800);
    window.__fail = [];
    const shown = $('servers-status').textContent;
    const page = document.body.innerHTML;
    return ($('servers').open && $('servers-token').value === '' && shown.includes('a test') && !shown.includes('secret-token-xyz') && !page.includes('secret-token-xyz')) || $('servers-token').value + ' / ' + shown;
  });
  await step('Close clears a token that was typed', async () => {
    await type($('servers-token'), 'tok-typed');
    $('servers-close').click(); await sleep(400);
    return (!$('servers').open && $('servers-token').value === '') || 'open: ' + $('servers').open + ' token: ' + $('servers-token').value;
  });
  await step('the servers dialog lists the GitHub accounts', async () => {
    $('servers-open').click(); await sleep(800);
    const text = $('github-list').textContent;
    return (text.includes('octocat: selected, signed in') && text.includes('hubot: signed in')) || text;
  });
  await step('sign-in shows the code and URL', async () => {
    window.__delay = { finish_github_sign_in: 1500 };
    $('github-sign-in').click(); await sleep(600);
    const code = $('github-user-code');
    const ok = !$('github-code').hidden && code.textContent === 'WDJB-MJHT'
      && $('github-url').textContent === 'https://github.com/login/device'
      && document.activeElement === code && called('finish_github_sign_in').length === 1
      && $('github-status').textContent.includes('Waiting');
    return ok || [$('github-code').hidden, code.textContent, $('github-url').textContent, document.activeElement && document.activeElement.id, $('github-status').textContent].join(' / ');
  });
  await step('cancel calls cancel and clears the code', async () => {
    const late = replied('finish_github_sign_in');
    $('github-cancel').click();
    const said = await waitFor(() => $('github-status').textContent.includes('cancelled'));
    // The finish answer comes after the cancel and must change nothing.
    const answered = await waitFor(() => replied('finish_github_sign_in') > late);
    await sleep(0);
    window.__delay = {};
    if (!said || !answered) return 'status: ' + $('github-status').textContent + ', finish answered: ' + answered;
    const ok = called('cancel_github_sign_in').length === 1 && $('github-code').hidden
      && $('github-user-code').textContent === '' && $('github-status').textContent.includes('cancelled')
      && document.activeElement === $('github-sign-in') && !$('github-list').textContent.includes('mona');
    return ok || [called('cancel_github_sign_in').length, $('github-code').hidden, $('github-status').textContent, document.activeElement && document.activeElement.id].join(' / ');
  });
  await step('a sign-in that works shows the account', async () => {
    const lists = called('list_github_accounts').length;
    $('github-sign-in').click(); await sleep(1000);
    const ok = $('github-code').hidden && $('github-status').textContent.includes('Signed in as mona')
      && called('list_github_accounts').length > lists;
    return ok || [$('github-code').hidden, $('github-status').textContent].join(' / ');
  });
  await step('select sends the user id', async () => {
    const b = [...$('github-list').querySelectorAll('button')].find((x) => x.getAttribute('aria-label') === 'Select hubot');
    if (!b) return 'no Select button for hubot';
    b.click(); await sleep(1000);
    const s = lastCall('select_github_account'); const c = lastCall('check_github_account');
    const ok = s && s.input.user_id === 2 && c && c.input.user_id === 2
      && $('github-status').textContent.includes('hubot is signed out: sign in again')
      && $('github-list').textContent.includes('hubot: selected, signed out');
    return ok || JSON.stringify([s, c]) + ' / ' + $('github-status').textContent + ' / ' + $('github-list').textContent;
  });
  await step('Remove of an account needs a second click', async () => {
    const button = () => [...$('github-list').querySelectorAll('button')].find((x) => /^(Remove|Click again to remove) octocat$/.test(x.getAttribute('aria-label') || ''));
    button().click(); await sleep(500);
    const early = called('remove_github_account').length;
    button().click(); await sleep(800);
    const c = lastCall('remove_github_account');
    return (early === 0 && c && c.input.user_id === 1 && $('github-status').textContent.includes('Removed octocat')) || early + ' ' + JSON.stringify(c) + ' ' + $('github-status').textContent;
  });
  await step('closing the dialog cancels a sign-in that waits', async () => {
    window.__delay = { finish_github_sign_in: 1500 };
    const before = called('cancel_github_sign_in').length;
    $('github-sign-in').click();
    await waitFor(() => !$('github-code').hidden);
    const late = replied('finish_github_sign_in');
    $('servers-close').click();
    const said = await waitFor(() => $('github-status').textContent.includes('cancelled'));
    await waitFor(() => replied('finish_github_sign_in') > late);
    window.__delay = {};
    return (said && called('cancel_github_sign_in').length === before + 1 && !$('servers').open && $('github-code').hidden) || called('cancel_github_sign_in').length + ' ' + $('servers').open + ' ' + $('github-status').textContent;
  });
  await step('a cancel after the sign-in finished says so and reads the accounts again', async () => {
    window.__delay = { finish_github_sign_in: 1500 }; window.__cancelLate = true;
    $('servers-open').click();
    await waitFor(() => $('servers').open);
    $('github-sign-in').click();
    await waitFor(() => !$('github-code').hidden);
    const lists = called('list_github_accounts').length;
    const late = replied('finish_github_sign_in');
    $('github-cancel').click();
    const said = await waitFor(() => $('github-status').textContent.includes('already finished'));
    const listed = await waitFor(() => called('list_github_accounts').length > lists);
    // Let the late finish answer arrive before the next step.
    await waitFor(() => replied('finish_github_sign_in') > late);
    window.__delay = {}; window.__cancelLate = false;
    $('servers-close').click();
    return (said && listed) || $('github-status').textContent;
  });
  await step('a cancel during a failed save shows the finish error and the entry', async () => {
    window.__delay = { finish_github_sign_in: 1500 }; window.__cancelFailed = true;
    window.__fail = ['finish_github_sign_in'];
    $('servers-open').click();
    await waitFor(() => $('servers').open);
    $('github-sign-in').click();
    await waitFor(() => !$('github-code').hidden);
    const late = replied('finish_github_sign_in');
    $('github-cancel').click();
    const said = await waitFor(() => $('github-status').textContent.includes('github:3'));
    // The finish error comes after the cancel and must not hide the line.
    await waitFor(() => replied('finish_github_sign_in') > late);
    await sleep(100);
    const text = $('github-status').textContent;
    window.__delay = {}; window.__cancelFailed = false; window.__fail = [];
    $('servers-close').click();
    return (said && text.includes('github:3') && !text.includes('Nothing was stored')) || text;
  });
  await step('Sign in to GitHub stays off until the cancel answers', async () => {
    window.__delay = { finish_github_sign_in: 1500, cancel_github_sign_in: 800 };
    $('servers-open').click();
    await waitFor(() => $('servers').open);
    $('github-sign-in').click();
    await waitFor(() => !$('github-code').hidden);
    const starts = called('start_github_sign_in').length;
    const late = replied('finish_github_sign_in');
    $('github-cancel').click();
    await sleep(0);
    const offDuring = $('github-sign-in').getAttribute('aria-disabled') === 'true';
    $('github-sign-in').click();
    await sleep(0);
    const noStart = called('start_github_sign_in').length === starts;
    const answered = await waitFor(() => replied('cancel_github_sign_in') > 0 && $('github-status').textContent.includes('cancelled'));
    await sleep(0);
    const onAfter = $('github-sign-in').getAttribute('aria-disabled') !== 'true';
    await waitFor(() => replied('finish_github_sign_in') > late);
    window.__delay = {};
    $('servers-close').click();
    return (offDuring && noStart && answered && onAfter) || [offDuring, noStart, answered, onAfter].join(' ');
  });
  await step('finish and cancel name the sign-in by its number', async () => {
    const f = lastCall('finish_github_sign_in'); const c = lastCall('cancel_github_sign_in');
    return (f && f.input.sign_in === 7 && c && c.input.sign_in === 7) || JSON.stringify([f, c]);
  });
  await step('closing the dialog while the start runs cancels that sign-in when it answers', async () => {
    window.__delay = { start_github_sign_in: 800 }; window.__cancelLate = true;
    $('servers-open').click();
    await waitFor(() => $('servers').open);
    const cancels = called('cancel_github_sign_in').length;
    const finishes = called('finish_github_sign_in').length;
    const starts = replied('start_github_sign_in');
    $('github-sign-in').click();
    await sleep(0);
    $('servers-close').click();
    const startDone = await waitFor(() => replied('start_github_sign_in') > starts);
    const cancelled = await waitFor(() => called('cancel_github_sign_in').length > cancels);
    await sleep(100);
    const c = lastCall('cancel_github_sign_in');
    const noFinish = called('finish_github_sign_in').length === finishes;
    const text = $('github-status').textContent;
    window.__delay = {}; window.__cancelLate = false;
    $('servers-open').click();
    await waitFor(() => $('servers').open);
    const again = $('github-status').textContent;
    const free = await waitFor(() => $('github-sign-in').getAttribute('aria-disabled') !== 'true');
    $('servers-close').click();
    const ok = startDone && cancelled && c && c.input.sign_in === 7 && noFinish
      && !text.includes('already') && !again.includes('already') && free && $('github-code').hidden;
    return ok || JSON.stringify({ startDone, cancelled, c, noFinish, text, again, free });
  });
  await step('the page text has no token', async () => {
    const page = document.body.innerHTML + document.body.innerText;
    return (!page.includes('gho_') && !page.includes('device_code') && !page.includes('dc_')) || 'a token or a device code is in the page';
  });
  await step('the server list starts with the GitHub account, then the servers, and asks for the project first', async () => {
    $('prs-open').click(); await sleep(800);
    if (!$('prs').open) return 'the dialog did not open';
    if (document.activeElement !== $('prs-project')) return 'the focus is not in the project field: ' + (document.activeElement && document.activeElement.id);
    const options = Array.from($('prs-server').options).map((o) => o.textContent);
    const values = Array.from($('prs-server').options).map((o) => o.value);
    const before = called('list_pull_requests').length;
    $('prs-list-button').click(); await sleep(400);
    const github = options[0] === 'GitHub (signed in as octocat)' && values[0] === 'https://github.com'
      && $('prs-project').placeholder === 'owner/repository' && $('prs-status').textContent.includes('owner/repository');
    // The OneDev server for the steps that follow.
    $('prs-server').value = 'https://onedev.example';
    $('prs-server').dispatchEvent(new Event('change'));
    $('prs-list-button').click(); await sleep(400);
    return (github && options.length === 3 && options[2].includes('signed out') && $('prs-status').textContent.includes('Type the path')
      && $('prs-project').placeholder === 'team/app'
      && called('list_pull_requests').length === before) || options.join('|') + ' / ' + $('prs-status').textContent;
  });
  await step('listing sends the server, the project and the open flag and shows the titles as text', async () => {
    await type($('prs-project'), ' team/app ');
    $('prs-list-button').click(); await sleep(800);
    const c = lastCall('list_pull_requests');
    const i = c && c.input;
    const text = $('prs-list').textContent;
    const ok = i && i.url === 'https://onedev.example' && i.project === 'team/app' && i.open_only === true
      && text.includes('#5 Fix the parser (open)') && text.includes('<b>Old</b> idea (closed)')
      && $('prs-list').querySelector('b') === null && $('prs-status').textContent.includes('2 pull requests');
    return ok || JSON.stringify(c) + ' / ' + text + ' / ' + $('prs-status').textContent;
  });
  await step('unchecking Open pull requests only sends open_only false', async () => {
    $('prs-open-only').click(); await sleep(200);
    $('prs-list-button').click(); await sleep(800);
    const c = lastCall('list_pull_requests');
    return (c && c.input.open_only === false) || JSON.stringify(c);
  });
  await step('after a list the saved servers are read again', async () => {
    const before = called('list_instances').length;
    $('prs-list-button').click(); await sleep(800);
    return called('list_instances').length > before || 'list_instances was not asked again';
  });
  await step('a reply that comes after Close is dropped, and the button works when the dialog opens again', async () => {
    window.__delay = { list_pull_requests: 1200 };
    $('prs-list-button').click(); await sleep(200);
    const offWhileBusy = $('prs-list-button').disabled;
    $('prs-close').click(); await sleep(200);
    $('prs-open').click(); await sleep(600);
    const enabledAgain = !$('prs-list-button').disabled;
    await sleep(1500);                      // the old reply has arrived by now
    window.__delay = {};
    const ok = offWhileBusy && enabledAgain && $('prs-list').children.length === 0 && $('prs-status').textContent === '';
    return ok || offWhileBusy + ' ' + enabledAgain + ' ' + $('prs-list').children.length + ' / ' + $('prs-status').textContent;
  });
  await step('a failed list shows the error and no stale list', async () => {
    window.__fail = ['list_pull_requests'];
    $('prs-list-button').click(); await sleep(800);
    window.__fail = [];
    return ($('prs-status').textContent.includes('a test') && $('prs-list').children.length === 0 && !$('prs-list-button').disabled)
      || $('prs-status').textContent + ' / ' + $('prs-list').children.length;
  });
  await step('a full page enables Next page, and Next uses the listed project and flag', async () => {
    window.__pages = true;
    await type($('prs-project'), 'team/app');
    const flagAtList = $('prs-open-only').checked;
    $('prs-list-button').click(); await sleep(800);
    const first = $('prs-list').children.length;
    const nextOn = !$('prs-next').disabled, prevOff = $('prs-prev').disabled;
    const summary1 = $('prs-status').textContent;
    await type($('prs-project'), 'other/proj');   // the form changes after the list
    $('prs-open-only').click(); await sleep(200);
    $('prs-next').focus();                         // a real click focuses the button first
    $('prs-next').click(); await sleep(800);
    const c = lastCall('list_pull_requests').input;
    const ok = first === 100 && nextOn && prevOff && summary1.includes('More may exist')
      && c.offset === 100 && c.project === 'team/app' && c.open_only === flagAtList
      && $('prs-list').children.length === 3 && $('prs-status').textContent.includes('Pull requests 101 to 103')
      && $('prs-next').disabled && !$('prs-prev').disabled && document.activeElement === $('prs-list-button');
    return ok || JSON.stringify(c) + ' / ' + first + ' ' + nextOn + ' ' + prevOff + ' / ' + $('prs-status').textContent + ' / focus ' + (document.activeElement && document.activeElement.id);
  });
  await step('Previous page goes back to the first page', async () => {
    $('prs-prev').focus();
    $('prs-prev').click(); await sleep(800);
    const c = lastCall('list_pull_requests').input;
    return (c.offset === 0 && c.project === 'team/app' && $('prs-list').children.length === 100 && $('prs-prev').disabled && !$('prs-next').disabled
      && document.activeElement === $('prs-list-button'))
      || JSON.stringify(c) + ' / ' + $('prs-list').children.length + ' / focus ' + (document.activeElement && document.activeElement.id);
  });
  await step('a new list starts at the first page with the form values', async () => {
    $('prs-next').click(); await sleep(800);
    const second = lastCall('list_pull_requests').input.offset;
    $('prs-list-button').click(); await sleep(800);
    const c = lastCall('list_pull_requests').input;
    window.__pages = false;
    await type($('prs-project'), 'team/app');
    return (second === 100 && c.offset === 0 && c.project === 'other/proj') || second + ' / ' + JSON.stringify(c);
  });
  await step('a page past the end says so, and an error after Next keeps Previous', async () => {
    window.__pages = true; window.__pagesFull = true;
    await type($('prs-project'), 'team/app');
    $('prs-list-button').click(); await sleep(800);
    $('prs-next').click(); await sleep(800);                        // offset 100: a full page
    const page2 = $('prs-list').children.length;
    $('prs-next').click(); await sleep(800);                        // offset 200: empty
    const past = $('prs-status').textContent;
    const pastOk = page2 === 100 && past === 'No more pull requests.' && $('prs-next').disabled && !$('prs-prev').disabled;
    $('prs-prev').click(); await sleep(800);                        // back to offset 100
    window.__fail = ['list_pull_requests'];
    $('prs-next').click(); await sleep(800);                        // an error at offset 200
    window.__fail = [];
    const err = $('prs-status').textContent;
    const errOk = err.includes('a test') && $('prs-next').disabled && !$('prs-prev').disabled && $('prs-list').children.length === 0;
    window.__pages = false; window.__pagesFull = false;
    return (pastOk && errOk) || page2 + ' / ' + past + ' / ' + err;
  });
  await step('a request that ends does not take the focus from the project field', async () => {
    $('prs-project').focus();
    $('prs-form').requestSubmit(); await sleep(800);
    return document.activeElement === $('prs-project') || 'focus ' + (document.activeElement && document.activeElement.id);
  });
  await step('Open on the second page asks for the project of the list, not the form', async () => {
    window.__pages = true;
    await type($('prs-project'), 'team/app');
    $('prs-list-button').click(); await sleep(800);
    $('prs-next').click(); await sleep(800);                        // page 2: 3 items
    await type($('prs-project'), 'other/proj');                     // the form changes
    const before = called('pull_request_revisions').length;
    $('prs-list').querySelector('button').click(); await sleep(1500);
    const a = lastCall('pull_request_revisions');
    const ok = called('pull_request_revisions').length === before + 1 && a.input.project === 'team/app' && a.input.number === 900;
    window.__pages = false;
    // The dialog closed after the open: open it again for the next step.
    $('prs-open').click(); await sleep(600);
    await type($('prs-project'), 'team/app');
    return ok || JSON.stringify(a);
  });
  await step('Open on a listed pull request asks for its commits, compares them and closes the dialog', async () => {
    $('prs-list-button').click(); await sleep(800);
    const open = $('prs-list').querySelector('button');
    if (!open) return 'no Open button';
    if (open.getAttribute('aria-label') !== 'Open pull request #5') return 'name: ' + open.getAttribute('aria-label');
    // The form changes after the list: Open must still use the project of the list.
    await type($('prs-project'), 'other/proj');
    $('revisions').open = false;
    open.click(); await sleep(1500);
    const a = lastCall('pull_request_revisions');
    const b = lastCall('compare_revisions');
    const ok = a && a.input.url === 'https://onedev.example' && a.input.project === 'team/app' && a.input.number === 5
      && b && b.base === 'a'.repeat(40) && b.head === 'b'.repeat(40)
      && !$('prs').open && $('rev-status').textContent.includes('Showing pull request #5')
      && $('revisions').open && $('rev-base').value === 'a'.repeat(40) && $('rev-head').value === 'b'.repeat(40);
    return ok || JSON.stringify(a) + ' / ' + JSON.stringify(b) + ' / open: ' + $('prs').open + ' / details: ' + $('revisions').open + ' / ' + $('rev-status').textContent;
  });
  await step('an empty address asks for one and reads nothing', async () => {
    $('prs-open').click(); await sleep(600);
    const before = called('parse_pull_request_url').length;
    $('prs-url-form').requestSubmit(); await sleep(200);
    const ok = $('prs').open && $('prs-address').value === '' && $('prs-status').textContent.includes('Paste the address of a pull request')
      && called('parse_pull_request_url').length === before;
    return ok || $('prs-status').textContent;
  });
  await step('a pasted address is read by Rust and the pull request opens like a row of the list', async () => {
    const address = '  https://onedev.example/team/app/~pulls/5  ';
    await type($('prs-address'), address);
    window.__parsedUrl = 'https://onedev.example/od';        // Rust names the saved server: the page must use it, not the pasted host
    const beforeOpen = called('pull_request_revisions').length;
    $('revisions').open = false;
    $('prs-url-form').requestSubmit(); await sleep(1500);
    const p = lastCall('parse_pull_request_url');
    const o = lastCall('pull_request_revisions');
    const ok = p && p.input.address === address && Object.keys(p.input).length === 1
      && called('pull_request_revisions').length === beforeOpen + 1 && o.input.url === 'https://onedev.example/od' && o.input.project === 'team/app' && o.input.number === 5
      && !$('prs').open && $('rev-status').textContent.includes('Showing pull request #5') && !$('publish-open').hidden;
    window.__parsedUrl = '';
    // Open it again from the list, so the next steps have the pull request of the stub server.
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    return ok || JSON.stringify(p) + ' / ' + JSON.stringify(o) + ' / ' + $('rev-status').textContent;
  });
  await step('a refused address says why, keeps the dialog and opens nothing', async () => {
    $('prs-open').click(); await sleep(600);
    const before = called('compare_revisions').length;
    await type($('prs-address'), 'https://evil.example/team/app/~pulls/5');
    window.__fail = ['parse_pull_request_url'];
    $('prs-url-form').requestSubmit(); await sleep(600);
    window.__fail = [];
    const ok = $('prs').open && $('prs-status').textContent.includes('a test') && called('compare_revisions').length === before;
    $('prs-close').click(); await sleep(300);
    return ok || $('prs-status').textContent;
  });
  await step('an address that is refused while a list request is running leaves the list working', async () => {
    $('prs-open').click(); await sleep(600);
    await type($('prs-project'), 'team/app');
    window.__delay = { list_pull_requests: 1500 };
    $('prs-list-button').click(); await sleep(100);
    await type($('prs-address'), 'https://evil.example/team/app/~pulls/5');
    window.__fail = ['parse_pull_request_url'];
    $('prs-url-form').requestSubmit(); await sleep(300);
    window.__fail = [];
    await sleep(1500);
    window.__delay = {};
    const ok = !$('prs-list-button').disabled && $('prs-list').children.length > 0;
    $('prs-close').click(); await sleep(300);
    return ok || 'list disabled ' + $('prs-list-button').disabled + ' / items ' + $('prs-list').children.length;
  });
  await step('an address that is read after the dialog was closed opens nothing', async () => {
    $('prs-open').click(); await sleep(600);
    const before = called('pull_request_revisions').length;
    await type($('prs-address'), 'https://onedev.example/team/app/~pulls/5');
    window.__delay = { parse_pull_request_url: 500 };
    $('prs-url-form').requestSubmit(); await sleep(100);
    $('prs-close').click(); await sleep(1000);
    window.__delay = {};
    return called('pull_request_revisions').length === before || 'it opened after Close';
  });
  await step('a GitHub list sends https://github.com and owner/repo', async () => {
    $('prs-open').click(); await sleep(600);
    $('prs-server').value = 'https://github.com';
    $('prs-server').dispatchEvent(new Event('change'));
    await type($('prs-project'), 'Octo-Org/App');
    $('prs-list-button').click(); await sleep(800);
    const c = lastCall('list_pull_requests');
    const ok = c && c.input.url === 'https://github.com' && c.input.project === 'Octo-Org/App'
      && $('prs-list').children.length === 2 && $('prs-server').value === 'https://github.com';
    return ok || JSON.stringify(c) + ' / ' + $('prs-server').value;
  });
  await step('a pasted GitHub address opens the pull request and offers Publish findings', async () => {
    await type($('prs-address'), 'https://github.com/Octo-Org/App/pull/12/files');
    window.__parsedGithub = true;
    $('prs-url-form').requestSubmit(); await sleep(1500);
    window.__parsedGithub = false;
    const o = lastCall('pull_request_revisions');
    const ok = o && o.input.url === 'https://github.com' && o.input.project === 'octo-org/app' && o.input.number === 12
      && !$('prs').open && $('rev-status').textContent.includes('Showing pull request #12')
      && !$('publish-open').hidden && !$('pr-check').hidden;
    return ok || JSON.stringify(o) + ' / publish hidden ' + $('publish-open').hidden + ' / ' + $('rev-status').textContent;
  });
  await step('Open loads the discussions and shows comment text as text', async () => {
    const c = lastCall('pull_request_discussions');
    const items = [...$('discussions-list').querySelectorAll('li.discussion')];
    const first = items[0] && items[0].querySelector('.discussion-body');
    const ok = c && c.input.url === 'https://github.com' && c.input.project === 'octo-org/app' && c.input.number === 12
      && !$('discussions').hidden && items.length === 3
      && first && first.textContent === 'Why <b>200</b>?' && !first.querySelector('b')
      && $('discussions-list').textContent.includes('Resolved') && $('discussions-list').textContent.includes('Outdated on GitHub')
      && $('discussions-list').textContent.includes('On another commit')
      && $('discussions-status').textContent.includes('3 discussions on github.com/octo-org/app #12, read as octocat');
    return ok || JSON.stringify(c) + ' / ' + items.length + ' / ' + (first && first.innerHTML) + ' / ' + $('discussions-status').textContent;
  });
  await step('Go to lines opens the file and marks the line of the discussion', async () => {
    const item = $('discussions-list').querySelector('li[data-id="PRRC_a"]');
    const go = item.querySelector('button[data-goto]');
    const opens = called('open_repository_file').length;
    go.click();
    const marked = () => [...document.querySelectorAll('#right .line-numbers.diffy-discussion')].map((e) => e.textContent.trim());
    await waitFor(() => called('open_repository_file').length > opens && marked().length > 0);
    const o = lastCall('open_repository_file');
    return (o && o.path === 'src/main.rs' && marked().join(',') === '20') || JSON.stringify(o) + ' / marks ' + marked().join(',');
  });
  await step('Reply needs two presses, names the target and sends the root id only', async () => {
    const item = $('discussions-list').querySelector('li[data-id="PRRC_a"]');
    const text = item.querySelector('textarea');
    await type(text, 'Fixed, thanks.');
    const reply = item.querySelector('button[data-action="reply"]');
    const before = called('reply_to_discussion').length;
    reply.click();
    await waitFor(() => reply.textContent === 'Press again to reply');
    const armed = called('reply_to_discussion').length === before
      && $('discussions-status').textContent.includes('Reply as octocat on github.com/octo-org/app #12, src/main.rs line 20');
    // The second press counts only after the confirm delay of 300 ms.
    await sleep(350);
    reply.click();
    await waitFor(() => $('discussions-status').textContent.includes('Replied as octocat'));
    const c = lastCall('reply_to_discussion');
    const sent = called('reply_to_discussion').length === before + 1 && c.input.id === 'PRRC_a' && c.input.text === 'Fixed, thanks.'
      && c.input.pull_request.number === 12 && Object.keys(c.input).sort().join(',') === 'id,pull_request,text'
      && $('discussions-status').textContent.includes('Replied as octocat');
    return (armed && sent) || armed + ' / ' + JSON.stringify(c) + ' / ' + $('discussions-status').textContent;
  });
  await step('while a write runs, Refresh and Go to lines are off, and its outcome is said', async () => {
    await waitFor(() => !$('discussions-refresh').disabled && $('discussions-list').querySelector('li[data-id="PRRC_a"]'));
    const item = $('discussions-list').querySelector('li[data-id="PRRC_a"]');
    const resolve = item.querySelector('button[data-action="resolve"]');
    window.__delay = { set_discussion_resolved: 800 };
    resolve.click();
    await waitFor(() => resolve.textContent === 'Press again to resolve');
    await sleep(350);
    resolve.click();
    const off = await waitFor(() => $('discussions-refresh').disabled);
    const goOff = item.querySelector('button[data-goto]').disabled;
    const reads = called('pull_request_discussions').length;
    $('discussions-refresh').click();
    const noRead = called('pull_request_discussions').length === reads;
    const said = await waitFor(() => $('discussions-status').textContent.includes('Resolved as octocat'));
    window.__delay = {};
    const on = await waitFor(() => !$('discussions-refresh').disabled);
    return (off && goOff && noRead && said && on) || [off, goOff, noRead, said, on, $('discussions-status').textContent].join(' / ');
  });
  await step('a disabled Resolve says why and sends nothing', async () => {
    await waitFor(() => $('discussions-list').querySelector('li[data-id="PRRC_c"]'));
    const item = $('discussions-list').querySelector('li[data-id="PRRC_c"]');
    const resolve = item.querySelector('button[data-action="resolve"]');
    const why = $(resolve.getAttribute('aria-describedby'));
    const before = called('set_discussion_resolved').length;
    resolve.click();
    await waitFor(() => $('discussions-status').textContent.includes('does not let octocat resolve'));
    resolve.click();
    const ok = resolve.getAttribute('aria-disabled') === 'true' && why && why.textContent.includes('GitHub does not let octocat resolve')
      && $('discussions-status').textContent.includes('does not let octocat resolve')
      && called('set_discussion_resolved').length === before;
    return ok || resolve.outerHTML + ' / ' + (why && why.textContent);
  });
  await step('the GitHub Publish dialog names the target, and Publish stays disabled until an event is picked', async () => {
    const before = called('publish_github_review').length;
    $('publish-open').click();
    await waitFor(() => $('publish-list').children.length === 2);
    const c = lastCall('preview_github_review');
    const radios = [...$('publish-events').querySelectorAll('input[type=radio]')];
    const ok = $('publish').open && c && c.input.url === 'https://github.com' && c.input.number === 12
      && called('preview_onedev_publication').every((x) => x.input.url !== 'https://github.com')
      && $('publish-review').hidden && !$('publish-event').hidden
      && radios.map((r) => r.value).join(',') === 'comment,request_changes,approve' && radios.every((r) => !r.checked)
      && $('publish-target').textContent === 'As octocat on github.com/octo-org/app #12 at commit bbbbbbbbbbbb: choose an event. 2 findings.'
      && $('publish-send').disabled && $('publish-send').textContent === 'Publish'
      && $('publish-check').hidden
      && called('publish_github_review').length === before;
    return ok || [JSON.stringify(c), radios.length, $('publish-target').textContent, $('publish-send').disabled].join(' / ');
  });
  await step('the body findings are listed with where each goes, as text', async () => {
    const text = $('publish-list').textContent;
    const ok = text.includes('src/main.rs line 20, major, correctness: inline comment on the head side, line 20')
      && text.includes('<b>x</b>.rs line 3, nit, style: in the review body: its lines are not in the diff that GitHub shows')
      && $('publish-list').querySelector('b') === null && $('publish-skipped').textContent.includes('1 resolved finding');
    return ok || text;
  });
  await step('Request changes needs two presses, and the request has the event, the head and the account', async () => {
    const radio = $('publish-events').querySelector('input[value=request_changes]');
    radio.click();
    const enabled = await waitFor(() => !$('publish-send').disabled
      && $('publish-target').textContent.includes(': Request changes with 2 findings.'));
    const before = called('publish_github_review').length;
    $('publish-send').click();
    const armed = await waitFor(() => $('publish-send').textContent === 'Press again to request changes'
      && $('publish-status').textContent.includes('Nothing is sent until then')) && called('publish_github_review').length === before;
    $('publish-send').click(); // too fast (under 300 ms): ignored
    const fast = called('publish_github_review').length === before && $('publish-send').textContent === 'Press again to request changes';
    // The second press counts only after the confirm delay of 300 ms.
    await sleep(350);
    $('publish-send').click();
    await waitFor(() => $('publish-results').children.length === 2);
    const calls = called('publish_github_review');
    const a = calls[calls.length - 1] && calls[calls.length - 1].input;
    const sent = calls.length === before + 1 && a.event === 'request_changes' && a.head === 'b'.repeat(40) && a.account === 'octocat'
      && a.number === 12 && a.findings.map((f) => f.id + ':' + f.digest).join(',') === '7:d7,8:d8'
      && Object.keys(a).sort().join(',') === 'account,event,findings,head,number,project,url';
    const said = await waitFor(() => $('publish-results').textContent.includes('Finding 7: published.')
      && $('publish-results').textContent.includes('Finding 8: unknown')
      && $('publish-status').textContent.includes('publish again and Diffy checks first')
      && $('publish-send').textContent === 'Publish again');
    return (enabled && armed && fast && sent && said) || JSON.stringify([enabled, armed, fast, sent, said, a]) + ' / ' + $('publish-status').textContent;
  });
  await step('Comment sends with one press', async () => {
    $('publish-events').querySelector('input[value=comment]').click();
    await waitFor(() => $('publish-target').textContent.includes(': Comment with'));
    const before = called('publish_github_review').length;
    $('publish-send').click();
    const once = await waitFor(() => called('publish_github_review').length === before + 1);
    const a = lastCall('publish_github_review').input;
    // The dialog cannot close while a review is sent: wait for the answer.
    const done = await waitFor(() => !$('publish-status').textContent.includes('Publishing') && $('publish-send').textContent === 'Publish again');
    return (once && done && a.event === 'comment') || JSON.stringify([once, done, a]);
  });
  await step('a lost answer shows Check GitHub, and the check reads and resends nothing', async () => {
    const shown = !$('publish-check').hidden;
    const publishes = called('publish_github_review').length;
    $('publish-check').click();
    const said = await waitFor(() => $('publish-results').textContent.includes('Finding 7: on GitHub.')
      && $('publish-results').textContent.includes('Finding 8: not on GitHub.')
      && $('publish-status').textContent.includes('Nothing was sent')
      && $('publish-status').textContent.includes('in 2 minutes'));
    const c = lastCall('reconcile_github_review');
    const input = c && c.input;
    const ok = shown && said && input && Object.keys(input).sort().join(',') === 'account,findings,head,number,project,url'
      && input.head === 'b'.repeat(40) && called('publish_github_review').length === publishes;
    return ok || JSON.stringify([shown, said, input]) + ' / ' + $('publish-status').textContent;
  });
  await step('Publish again in the quiet time says when, and nothing is resent', async () => {
    window.__quiet = true;
    $('publish-send').click();
    const said = await waitFor(() => $('publish-results').textContent.includes('Finding 7: not sent yet')
      && $('publish-status').textContent.includes('Publish again in 2 minutes, or Check GitHub'));
    window.__quiet = false;
    const ok = said && !$('publish-check').hidden && $('publish-send').textContent === 'Publish again';
    return ok || $('publish-status').textContent + ' / ' + $('publish-results').textContent;
  });
  await step('a rate-limited Check says when to try again', async () => {
    await waitFor(() => !$('publish-check').disabled);
    window.__limited = true;
    $('publish-check').click();
    const said = await waitFor(() => $('publish-status').textContent.includes('try again in 3 minutes')
      && $('publish-status').textContent.includes('Nothing was sent'));
    window.__limited = false;
    const on = await waitFor(() => !$('publish-check').disabled);
    return (said && on) || $('publish-status').textContent;
  });
  await step('a rate-limited Check for new commits says when to try again', async () => {
    const closed = await closePublish();
    const visible = !$('pr-check').hidden;
    window.__limited = true;
    $('pr-check').click();
    const said = await waitFor(() => $('rev-status').textContent.includes('try again in 3 minutes'));
    window.__limited = false;
    await waitFor(() => !$('pr-check').disabled);
    return (closed && visible && said) || JSON.stringify([closed, visible]) + ' / ' + $('rev-status').textContent;
  });
  await step('your own pull request shows only Comment and says why', async () => {
    const closed = await closePublish();
    window.__ownPr = true;
    $('publish-open').click();
    const opened = await waitFor(() => $('publish-list').children.length === 2 && $('publish-events').children.length === 1);
    window.__ownPr = false;
    const radios = [...$('publish-events').querySelectorAll('input[type=radio]')];
    const ok = radios.length === 1 && radios[0].value === 'comment' && !radios[0].checked
      && $('publish-event-note').textContent.includes('your own pull request') && $('publish-send').disabled;
    await closePublish();
    return ok || JSON.stringify([closed, opened, radios.map((r) => r.value)]) + ' / ' + $('publish-event-note').textContent;
  });
  await step('a finding that Rust would refuse is unchecked and says why', async () => {
    window.__refused = true;
    $('publish-open').click();
    await waitFor(() => $('publish-list').textContent.includes('not published:'));
    window.__refused = false;
    const boxes = [...$('publish-list').querySelectorAll('input[type=checkbox]')];
    const ok = boxes.length === 2 && boxes[0].checked && !boxes[1].checked
      && $('publish-list').textContent.includes('not published: the note holds a Diffy marker')
      && $('publish-choice').textContent === '1 finding will be sent.';
    await closePublish();
    return ok || boxes.map((b) => b.checked).join(',') + ' / ' + $('publish-list').textContent;
  });
  await step('no token in the page text after a GitHub review', async () => {
    const page = document.body.innerHTML + document.body.innerText;
    return (!page.includes('gho_') && !page.toLowerCase().includes('token":')) || 'a token is in the page';
  });
  await step('Check for new commits uses pull_request_revisions for a GitHub pull request', async () => {
    const before = called('pull_request_revisions').length;
    $('pr-check').click(); await sleep(600);
    const c = lastCall('pull_request_revisions');
    const ok = called('pull_request_revisions').length === before + 1 && c.input.url === 'https://github.com'
      && c.input.number === 12 && $('rev-status').textContent.includes('No new commits: pull request #12')
      && !$('publish-open').hidden;
    // Open the OneDev pull request again, so the next steps have it.
    $('prs-open').click(); await sleep(600);
    $('prs-server').value = 'https://onedev.example';
    $('prs-server').dispatchEvent(new Event('change'));
    await type($('prs-project'), 'team/app');
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    const back = !$('publish-open').hidden && $('rev-status').textContent.includes('Showing pull request #5');
    return (ok && back) || JSON.stringify(c) + ' / ' + $('rev-status').textContent + ' / back ' + back;
  });
  await step('a OneDev pull request shows its discussions as text, with no write', async () => {
    const c = lastCall('pull_request_discussions');
    const items = [...$('discussions-list').querySelectorAll('li.discussion')];
    const body = items[0] && items[0].querySelector('.discussion-body');
    const status = $('discussions-status').textContent;
    const ok = c && c.input.url === 'https://onedev.example' && c.input.number === 5
      && !$('discussions').hidden && items.length === 1
      && body && body.textContent === 'Is <i>200</i> right?' && !body.querySelector('i')
      && items[0].querySelector('button[data-goto]') && !items[0].querySelector('textarea')
      && !items[0].querySelector('button[data-action]')
      && status.includes('1 discussion on https://onedev.example/team/app #5, read as ada.')
      && status.includes('1 code comment is not shown')
      && status.includes('Diffy cannot reply to or resolve a OneDev discussion yet');
    return ok || JSON.stringify(c) + ' / ' + items.length + ' / ' + (body && body.innerHTML) + ' / ' + status;
  });
  await step('Go to lines works for a OneDev discussion', async () => {
    const item = $('discussions-list').querySelector('li[data-id="10"]');
    item.querySelector('button[data-goto]').click();
    const marked = () => [...document.querySelectorAll('#right .line-numbers.diffy-discussion')].map((e) => e.textContent.trim());
    const ok = await waitFor(() => marked().includes('20') && marked().includes('21'));
    return ok || marked().join(',') + ' / ' + $('discussions-status').textContent;
  });
  await step('Check for new commits says that nothing is new when the commits are the same', async () => {
    if ($('pr-check').hidden) return 'the button is hidden';
    $('revisions').open = false;
    const writes = ['compare_revisions', 'publish_to_onedev', 'preview_onedev_publication', 'remove_instance', 'add_onedev_instance'].map((c) => called(c).length);
    $('pr-check').click(); await sleep(600);
    const same = ['compare_revisions', 'publish_to_onedev', 'preview_onedev_publication', 'remove_instance', 'add_onedev_instance'].every((c, i) => called(c).length === writes[i]);
    if (!same) return 'the check called a command that changes something';
    const ok = $('revisions').open && $('rev-status').textContent === 'No new commits: pull request #5 is still at ' + 'b'.repeat(12) + '.' && !$('pr-check').disabled;
    return ok || $('rev-status').textContent + ' / disabled ' + $('pr-check').disabled;
  });
  await step('Check for new commits names the new head, and an error is said and keeps the comparison', async () => {
    window.__prHead = 'c'.repeat(40);
    $('pr-check').click(); await sleep(600);
    window.__prHead = '';
    const text = $('rev-status').textContent;
    const moved = text.includes('has changed') && text.includes('now at ' + 'c'.repeat(12) + ' (it was at ' + 'b'.repeat(12) + ')');
    window.__fail = ['pull_request_revisions'];
    $('pr-check').click(); await sleep(600);
    window.__fail = [];
    const failed = $('rev-status').textContent.includes('was not checked') && !$('pr-check').disabled && !$('pr-check').hidden && $('rev-base').value === 'a'.repeat(40);
    return (moved && failed) || text + ' / ' + $('rev-status').textContent;
  });
  await step('Open new commits is offered after a check finds them, opens them and says what moved', async () => {
    window.__prHead = 'c'.repeat(40);
    $('pr-check').click(); await sleep(600);
    window.__prHead = '';
    if ($('pr-open-new').hidden) return 'the button is hidden after a check found new commits';
    window.__carriedFindings = true;
    $('pr-open-new').click(); await sleep(1500);
    const text = $('rev-status').textContent;
    const args = lastCall('open_new_commits');
    // The same pull request as the check asked about, and no commit.
    const checked = lastCall('pull_request_revisions');
    const sent = args && JSON.stringify(args) === JSON.stringify(checked) && Object.keys(args.input).join() === 'url,project,number';
    const findings = $('findings').textContent;
    window.__carriedFindings = false;
    const ok = sent && text.startsWith('Showing pull request #5 at ' + 'c'.repeat(12) + '. 2 findings moved to the new commits. 1 finding is outdated')
      && $('rev-head').value === 'c'.repeat(40) && $('pr-open-new').hidden && !$('pr-check').hidden && !$('publish-open').hidden
      && findings.includes('Outdated: major correctness src/main.rs:3-3 carried');
    return ok || 'sent ' + JSON.stringify(args) + ' / ' + text + ' / ' + findings + ' / hidden ' + $('pr-open-new').hidden;
  });
  await step('Open new commits that fails says why and keeps the pull request open', async () => {
    window.__prHead = 'd'.repeat(40);
    $('pr-check').click(); await sleep(600);
    window.__prHead = '';
    window.__fail = ['open_new_commits'];
    $('pr-open-new').click(); await sleep(800);
    window.__fail = [];
    const text = $('rev-status').textContent;
    return (text.includes('The new commits were not opened') && !$('pr-check').hidden && !$('publish-open').hidden && $('pr-open-new').hidden) || text;
  });
  await step('a cancelled or failed Open files keeps the pull request view, and an opened pair ends it', async () => {
    if ($('pr-check').hidden) return 'the pull request is not open';
    window.__cancelFiles = true;
    $('open-files').click(); await sleep(600);
    window.__cancelFiles = false;
    const keptAfterCancel = !$('pr-check').hidden;
    window.__fail = ['open_files'];
    $('open-files').click(); await sleep(600);
    window.__fail = [];
    const keptAfterFailure = !$('pr-check').hidden;
    $('open-files').click(); await sleep(800);
    const ended = $('pr-check').hidden;
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    if ($('prs').open) $('prs-close').click();
    await sleep(300);
    return (keptAfterCancel && keptAfterFailure && ended && !$('pr-check').hidden)
      || JSON.stringify({ keptAfterCancel, keptAfterFailure, ended, reopened: !$('pr-check').hidden });
  });
  await step('Open of a newer head offers the carry', async () => {
    window.__carryOffer = { from_head: 'f'.repeat(40), findings: 3 };
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    if ($('prs').open) $('prs-close').click();
    await sleep(300);
    const text = $('rev-status').textContent;
    const args = lastCall('pull_request_carry_offer');
    const sent = args && Object.keys(args.input).join() === 'url,project,number' && args.input.number === 5;
    const ok = sent && text.startsWith('Showing pull request #5') && text.includes('The review of ' + 'f'.repeat(12) + ' has 3 findings that this review does not have.')
      && !$('pr-carry').hidden && !$('pr-check').hidden;
    return ok || 'sent ' + JSON.stringify(args) + ' / ' + text + ' / hidden ' + $('pr-carry').hidden;
  });
  await step('Carry findings says what moved', async () => {
    window.__carriedFindings = true;
    $('pr-carry').click(); await sleep(1200);
    const text = $('rev-status').textContent;
    const args = lastCall('carry_last_review');
    const sent = args && JSON.stringify(args) === JSON.stringify(lastCall('pull_request_carry_offer'));
    const findings = $('findings').textContent;
    window.__carriedFindings = false;
    window.__carryOffer = null;
    const ok = sent && text.startsWith('Showing pull request #5 at ' + 'b'.repeat(12) + '. 2 findings moved to the new commits. 1 finding is outdated')
      && $('pr-carry').hidden && !$('pr-check').hidden && !$('publish-open').hidden && findings.includes('carried');
    return ok || 'sent ' + JSON.stringify(args) + ' / ' + text + ' / ' + findings + ' / hidden ' + $('pr-carry').hidden;
  });
  await step('an Open whose offer fails still opens the pull request, with no Carry findings', async () => {
    window.__carryOffer = { from_head: 'f'.repeat(40), findings: 3 };
    window.__fail = ['pull_request_carry_offer'];
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    if ($('prs').open) $('prs-close').click();
    await sleep(300);
    window.__fail = [];
    window.__carryOffer = null;
    const text = $('rev-status').textContent;
    const ok = text.startsWith('Showing pull request #5') && text.includes('The findings of an earlier review were not checked')
      && $('pr-carry').hidden && !$('pr-check').hidden && !$('publish-open').hidden;
    return ok || text + ' / hidden ' + $('pr-carry').hidden;
  });
  await step('a live refresh during a carry is read after the carry', async () => {
    window.__carryOffer = { from_head: 'f'.repeat(40), findings: 1 };
    $('pr-check').click(); await sleep(800);
    window.__carryOffer = null;
    if ($('pr-carry').hidden) return 'not offered after a check';
    const loads = () => called('current_comparison').length;
    const lists = () => called('repository_files').length;
    const before = [loads(), lists()];
    window.__delay = { carry_last_review: 1200 };
    $('pr-carry').click(); await sleep(200);
    window.__fireEvent('diffy-live-refreshed'); await sleep(300);
    const waited = loads() === before[0];
    await sleep(2500);
    window.__delay = {};
    const after = [loads(), lists()];
    return (waited && after[0] > before[0] && after[1] > before[1]) || JSON.stringify({ waited, before, after });
  });
  await step('a failed carry keeps the review', async () => {
    // A check that finds no new commits offers the carry again.
    window.__carryOffer = { from_head: 'f'.repeat(40), findings: 1 };
    $('pr-check').click(); await sleep(800);
    const offered = $('rev-status').textContent;
    if ($('pr-carry').hidden || !offered.startsWith('No new commits') || !offered.includes('has 1 finding')) return 'not offered after a check: ' + offered;
    window.__fail = ['carry_last_review'];
    $('pr-carry').click(); await sleep(800);
    window.__fail = [];
    window.__carryOffer = null;
    const text = $('rev-status').textContent;
    const ok = text.includes('The findings were not carried') && !$('pr-carry').hidden && !$('pr-carry').disabled
      && !$('pr-check').hidden && !$('publish-open').hidden && $('rev-head').value === 'b'.repeat(40);
    return ok || text + ' / hidden ' + $('pr-carry').hidden;
  });
  await step('Publish findings is offered for the open pull request, shows what would be sent and sends nothing yet', async () => {
    if ($('publish-open').hidden) return 'the button is hidden';
    const before = called('publish_to_onedev').length;
    $('publish-open').click(); await sleep(600);
    if (!$('publish').open) return 'the dialog did not open';
    const boxes = Array.from($('publish-list').querySelectorAll('input[type=checkbox]'));
    const text = $('publish-list').textContent;
    const ok = boxes.length === 2 && boxes.every((b) => b.checked)
      && text.includes('src/main.rs lines 1 to 2, major, correctness: inline comment if OneDev can place it, else a pull request comment')
      && text.includes('<b>x</b>.rs line 3, nit, style: pull request comment') && $('publish-list').querySelector('b') === null
      && $('publish-skipped').textContent.includes('1 resolved finding')
      && $('publish-target').textContent === 'Pull request #5 of team/app on https://onedev.example'
      && $('publish-choice').textContent === '2 findings will be sent.' && !$('publish-send').disabled
      && called('publish_to_onedev').length === before;
    return ok || text + ' / ' + $('publish-choice').textContent;
  });
  await step('the review section shows the status and offers Approve and Request changes to a reviewer', async () => {
    const ok = $('publish-review-state').textContent === 'Your review of this pull request is pending.'
      && !$('publish-approve').hidden && !$('publish-request').hidden
      && $('publish-approve').textContent === 'Approve' && $('publish-request').textContent === 'Request changes'
      && called('review_onedev_pull_request').length === 0;
    return ok || $('publish-review-state').textContent + ' / ' + $('publish-approve').hidden;
  });
  await step('the first press of Approve only arms it, a fast second press does nothing, and a slow one sends once', async () => {
    $('publish-approve').click(); await sleep(50);
    const armed = $('publish-approve').textContent === 'Press again to approve' && $('publish-review-status').textContent.includes('Nothing is sent until then')
      && called('review_onedev_pull_request').length === 0;
    $('publish-approve').click(); await sleep(100);      // too fast: ignored
    const fast = called('review_onedev_pull_request').length === 0;
    await sleep(300);
    $('publish-approve').click(); await sleep(500);
    const calls = called('review_onedev_pull_request');
    const a = calls[0] && calls[0].input;
    const ok = armed && fast && calls.length === 1 && a.url === 'https://onedev.example' && a.project === 'team/app' && a.number === 5 && a.action === 'approve'
      && Object.keys(a).length === 4
      && $('publish-review-state').textContent === 'You approved this pull request.' && $('publish-review-status').textContent === 'You approved the pull request.'
      && $('publish-approve').textContent === 'Approve';
    return ok || JSON.stringify([armed, fast, calls.length]) + ' / ' + $('publish-review-status').textContent;
  });
  await step('pressing the other button arms that one instead, and Request changes sends after two presses', async () => {
    const before = called('review_onedev_pull_request').length;
    $('publish-request').click(); await sleep(50);
    $('publish-approve').click(); await sleep(50);       // arms Approve, disarms Request changes
    const swapped = $('publish-approve').textContent === 'Press again to approve' && $('publish-request').textContent === 'Request changes'
      && called('review_onedev_pull_request').length === before;
    $('publish-request').click(); await sleep(400);
    $('publish-request').click(); await sleep(500);
    const calls = called('review_onedev_pull_request');
    const ok = swapped && calls.length === before + 1 && calls[calls.length - 1].input.action === 'request_changes'
      && $('publish-review-state').textContent === 'You requested changes on this pull request.';
    return ok || JSON.stringify([swapped, calls.length - before]) + ' / ' + $('publish-review-state').textContent;
  });
  await step('a result that is not done keeps the status and says what to do', async () => {
    window.__reviewResult = { status: 'failed', reason: 'not confirmed: the server answered with the status 500' };
    $('publish-approve').click(); await sleep(400);
    $('publish-approve').click(); await sleep(500);
    window.__reviewResult = null;
    const t = $('publish-review-status').textContent;
    const ok = t.includes('Not done: not confirmed') && t.includes('Check the pull request on the server')
      && $('publish-review-state').textContent === 'You requested changes on this pull request.' && !$('publish-approve').disabled;
    return ok || t + ' / ' + $('publish-review-state').textContent;
  });
  await step('a held key never confirms: a keydown with no keyup in between is a repeat', async () => {
    const before = called('review_onedev_pull_request').length;
    const b = $('publish-approve');
    const key = (type) => b.dispatchEvent(new KeyboardEvent(type, { key: 'Enter', bubbles: true, cancelable: true }));
    b.focus();
    key('keydown'); b.click(); await sleep(50);             // the first press arms
    const armed = b.textContent === 'Press again to approve';
    await sleep(500);                                       // the key is still down: the repeats start
    key('keydown'); b.click(); key('keydown'); b.click(); await sleep(100);
    const held = called('review_onedev_pull_request').length === before && b.textContent === 'Press again to approve';
    key('keyup'); await sleep(400);                         // released, then a new, deliberate press
    key('keydown'); b.click(); key('keyup'); await sleep(500);
    const calls = called('review_onedev_pull_request');
    const ok = armed && held && calls.length === before + 1 && b.textContent === 'Approve';
    return ok || JSON.stringify([armed, held, calls.length - before]) + ' / ' + b.textContent;
  });
  await step('after a slow action the focus goes back to the button that was pressed', async () => {
    window.__delay = { review_onedev_pull_request: 700 };
    const b = $('publish-approve');
    b.focus(); b.click(); await sleep(400); b.click(); await sleep(300);
    const during = b.disabled;
    await sleep(900);
    window.__delay = {};
    const f = document.activeElement && document.activeElement.id;
    return (during && f === 'publish-approve') || 'disabled during ' + during + ', focus is on ' + f;
  });
  await step('an armed button times out and the status says that nothing was sent', async () => {
    const before = called('review_onedev_pull_request').length;
    $('publish-request').click(); await sleep(100);
    const armed = $('publish-request').textContent === 'Press again to request changes';
    await sleep(8400);
    const ok = armed && $('publish-request').textContent === 'Request changes' && $('publish-review-status').textContent.includes('timed out')
      && called('review_onedev_pull_request').length === before;
    return ok || $('publish-request').textContent + ' / ' + $('publish-review-status').textContent;
  });
  await step('Close disarms a button, and a user who is not a reviewer gets no buttons and the reason', async () => {
    $('publish-approve').click(); await sleep(50);
    $('publish-close').click(); await sleep(300);
    window.__notReviewer = true;
    $('publish-open').click(); await sleep(700);
    const t = $('publish-review-state').textContent;
    const ok = $('publish-approve').hidden && $('publish-request').hidden && t.includes('not a reviewer') && t.includes('does not add you as a reviewer')
      && $('publish-approve').textContent === 'Approve' && $('publish-review-status').textContent === '';
    window.__notReviewer = false;
    $('publish-close').click(); await sleep(300);
    $('publish-open').click(); await sleep(700);          // the next steps need the dialog open with a reviewer
    return (ok && !$('publish-approve').hidden && $('publish-approve').textContent === 'Approve') || t;
  });
  await step('Enter on a checkbox does not publish: only the Publish button does', async () => {
    const before = called('publish_to_onedev').length;
    const box = $('publish-list').querySelector('input[type=checkbox]');
    box.focus();
    box.form.requestSubmit();
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await sleep(400);
    return (called('publish_to_onedev').length === before && $('publish-send').type === 'button') || 'sent: ' + (called('publish_to_onedev').length - before);
  });
  await step('unchecking every finding turns Publish off, and Publish sends the checked ones with their digests', async () => {
    const boxes = Array.from($('publish-list').querySelectorAll('input[type=checkbox]'));
    boxes.forEach((b) => b.click());
    const off = $('publish-send').disabled && $('publish-choice').textContent.includes('Choose at least one');
    boxes[0].click();
    $('publish-send').click(); await sleep(600);
    const a = lastCall('publish_to_onedev');
    const ok = off && a && a.input.url === 'https://onedev.example' && a.input.project === 'team/app' && a.input.number === 5
      && JSON.stringify(a.input.findings) === JSON.stringify([{ id: 7, digest: 'd7' }]) && !('attempt' in a.input);
    return ok || off + ' / ' + JSON.stringify(a);
  });
  await step('the results are said in words and a failure offers Publish again', async () => {
    const text = $('publish-results').textContent;
    const ok = text.includes('Finding 7: published.') && text.includes('Finding 8: failed, connection reset')
      && $('publish-status').textContent === '1 of 2 published, 1 not.' && $('publish-send').textContent === 'Publish again';
    return ok || text + ' / ' + $('publish-status').textContent + ' / ' + $('publish-send').textContent;
  });
  await step('a failed publish says that nothing was confirmed and that trying again is safe', async () => {
    window.__fail = ['publish_to_onedev'];
    $('publish-send').click(); await sleep(600);
    window.__fail = [];
    const t = $('publish-status').textContent;
    return (t.includes('Nothing was confirmed') && t.includes('safe') && !$('publish-send').disabled) || t;
  });
  await step('a reply that comes after Close is dropped and does not show in the next dialog', async () => {
    window.__delay = { publish_to_onedev: 500 };
    $('publish-send').click(); await sleep(100);
    $('publish-close').click(); await sleep(100);
    // Open again while the first reply is still on its way: it must not show here.
    const keep = window.__delay; window.__delay = {};
    $('publish-open').click(); await sleep(1000);
    window.__delay = keep;
    const ok = $('publish-results').children.length === 0 && !$('publish-status').textContent.includes('published');
    $('publish-close').click(); await sleep(200);
    $('publish-open').click(); await sleep(300);
    window.__delay = { preview_onedev_publication: 500 };
    $('publish-close').click(); await sleep(100);
    $('publish-open').click(); await sleep(100);
    $('publish-close').click(); await sleep(900);
    window.__delay = {};
    return (ok && $('publish-list').children.length === 0) || 'results ' + $('publish-results').children.length + ' / ' + $('publish-status').textContent + ' / list ' + $('publish-list').children.length;
  });
  await step('the dialog is shown again with the findings after a late reply was dropped', async () => {
    $('publish-open').click(); await sleep(700);
    return ($('publish-list').children.length === 2 && !$('publish-send').disabled) || 'list ' + $('publish-list').children.length;
  });
  await step('a OneDev finding that Rust would refuse is named and left unchosen', async () => {
    $('publish-close').click(); await sleep(300);
    window.__onedevRefused = true;
    $('publish-open').click(); await sleep(700);
    window.__onedevRefused = false;
    const boxes = Array.from($('publish-list').querySelectorAll('input[type=checkbox]'));
    const items = Array.from($('publish-list').children).map((li) => li.textContent);
    const ok = boxes.length === 2 && boxes[0].checked && !boxes[1].checked
      && items[0].endsWith(': inline comment if OneDev can place it, else a pull request comment') && items[1].includes('not published: the text leaves a code block')
      && $('publish-choice').textContent === '1 finding will be sent.';
    return ok || items.join(' | ') + ' / ' + $('publish-choice').textContent;
  });
  await step('a finding carried from earlier commits is not chosen at first and says why', async () => {
    $('publish-close').click(); await sleep(300);
    window.__carried = true;
    $('publish-open').click(); await sleep(700);
    window.__carried = false;
    const boxes = Array.from($('publish-list').querySelectorAll('input[type=checkbox]'));
    const items = Array.from($('publish-list').children).map((li) => li.textContent);
    const ok = boxes.length === 2 && boxes[0].checked && !boxes[1].checked
      && !items[0].includes('earlier commits') && items[1].includes('From earlier commits. Outdated: its lines changed or its file is gone. It can already be on OneDev.')
      && $('publish-choice').textContent === '1 finding will be sent.';
    return ok || items.join(' | ') + ' / ' + $('publish-choice').textContent;
  });
  await step('Close gives the focus back, and a later change of the comparison hides the button', async () => {
    $('publish-close').click(); await sleep(300);
    const focus = !$('publish').open && document.activeElement === $('publish-open') && $('publish-send').textContent === 'Publish';
    $('swap').click(); await sleep(800);
    return (focus && $('publish-open').hidden) || 'focus ' + focus + ' hidden ' + $('publish-open').hidden;
  });
  await step('a check reply that comes after the comparison changed is dropped', async () => {
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    $('prs-list').querySelector('button').click(); await sleep(1500);
    if ($('pr-check').hidden) return 'the pull request did not open again';
    window.__delay = { pull_request_revisions: 500 };
    window.__prHead = 'c'.repeat(40);
    $('pr-check').click(); await sleep(100);
    $('swap').click(); await sleep(900);
    window.__delay = {}; window.__prHead = '';
    const t = $('rev-status').textContent;
    return ($('pr-check').hidden && !t.includes('has changed') && !t.startsWith('Checking pull request')) || 'hidden ' + $('pr-check').hidden + ' / ' + t;
  });
  await step('a check while the rename search runs keeps its result when the search ends', async () => {
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    window.__delay = { detect_renames: 700 };
    $('prs-list').querySelector('button').click(); await sleep(400);
    window.__prHead = 'c'.repeat(40);
    $('pr-check').click(); await sleep(300);
    window.__prHead = '';
    const during = $('rev-status').textContent;
    await sleep(900);
    window.__delay = {};
    const after = $('rev-status').textContent;
    return (during.includes('has changed') && after === during) || during + ' / ' + after;
  });
  await step('a pull request that cannot be opened says why and keeps the dialog open', async () => {
    $('prs-open').click(); await sleep(600);
    $('prs-list-button').click(); await sleep(800);
    const before = called('compare_revisions').length;
    window.__fail = ['pull_request_revisions'];
    $('prs-list').querySelector('button').click(); await sleep(1000);
    window.__fail = [];
    const text = $('prs-status').textContent;
    return ($('prs').open && text.includes('was not opened') && text.includes('a test') && called('compare_revisions').length === before)
      || 'open: ' + $('prs').open + ' / ' + text;
  });
  await step('a failure that comes after Close is shown in the revisions section', async () => {
    $('prs-list-button').click(); await sleep(800);
    $('revisions').open = false;
    window.__delay = { pull_request_revisions: 600 };
    window.__fail = ['pull_request_revisions'];
    $('prs-list').querySelector('button').click(); await sleep(150);
    $('prs-close').click(); await sleep(1200);
    window.__delay = {}; window.__fail = [];
    const text = $('rev-status').textContent;
    $('prs-open').click(); await sleep(600);
    return ($('revisions').open && text.includes('was not opened') && $('prs-status').textContent === '')
      || 'details: ' + $('revisions').open + ' / ' + text + ' / ' + $('prs-status').textContent;
  });
  await step('the pull requests dialog closes and gives the focus back', async () => {
    $('prs-close').click(); await sleep(400);
    return (!$('prs').open && document.activeElement === $('prs-open')) || 'open: ' + $('prs').open + ' focus: ' + (document.activeElement && document.activeElement.id);
  });
  await step('with the remote review, the Servers and Pull requests buttons show', async () => {
    return (!$('servers-open').hidden && !$('prs-open').hidden) || 'hidden: ' + $('servers-open').hidden + ' ' + $('prs-open').hidden;
  });
  await step('a local only build hides the Servers and Pull requests buttons (Q96)', async () => {
    const frame = document.createElement('iframe');
    frame.style.width = '1000px'; frame.style.height = '400px';
    frame.src = location.pathname + '?local-only';
    document.body.append(frame);
    const d = () => frame.contentDocument;
    const ready = await waitFor(() => d() && d().getElementById('save-session') && (d().defaultView.__calls || []).some((c) => c[0] === 'list_app_features'), 15000);
    await sleep(1000);
    const s = d() && d().getElementById('servers-open'); const p = d() && d().getElementById('prs-open');
    const ok = ready && s && p && s.hidden && p.hidden && s.offsetParent === null && p.offsetParent === null;
    frame.remove();
    return ok || 'ready ' + ready + ', hidden: ' + (s && s.hidden) + ' ' + (p && p.hidden);
  });
  await step('the revision form reports what it compares', async () => {
    $('revisions').open = true;
    await type($('rev-base'), 'main'); await type($('rev-head'), 'topic');
    $('rev-compare').click(); await sleep(2500);
    return $('rev-status').textContent.includes('from main to topic') || $('rev-status').textContent;
  });
  await step('a refused revision name shows the error', async () => {
    await type($('rev-base'), 'bad');
    $('rev-compare').click(); await sleep(1500);
    return $('rev-status').textContent.includes('not compared') || $('rev-status').textContent;
  });
  window.__flows = results;
})();
"""

win = Gtk.OffscreenWindow()
win.set_default_size(1280, 720)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(make_stub("light"), WebKit2.UserContentInjectedFrames.ALL_FRAMES,
                                  WebKit2.UserScriptInjectionTime.START, None, None))
view = WebKit2.WebView.new_with_user_content_manager(ucm)
win.add(view)
win.show_all()
view.load_uri(URL)
code = {"exit": 1}


def poll():
    def done(v, res):
        raw = v.run_javascript_finish(res).get_js_value().to_string()
        if raw in ("undefined", "null"):
            GLib.timeout_add(500, poll)
            return
        failed = 0
        for r in json.loads(raw):
            print(("ok   " if r["ok"] else "FAIL ") + r["name"] + ("" if r["ok"] else ": " + r["detail"]))
            failed += 0 if r["ok"] else 1
        print("FAIL: %d step(s)" % failed if failed else "ok: every flow works")
        code["exit"] = 1 if failed else 0
        Gtk.main_quit()
    view.run_javascript("window.__flows ? JSON.stringify(window.__flows) : undefined", None, done)
    return False


GLib.timeout_add(4000, lambda: (view.run_javascript(SCENARIO, None, None), GLib.timeout_add(500, poll), False)[2])
GLib.timeout_add(240000, Gtk.main_quit)
Gtk.main()
sys.exit(code["exit"])
