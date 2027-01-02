"""The stub backend of the developer tools: a replacement for Tauri with fixed data.

axe_check.py, scroll_webkit.py and cdp.mjs inject it before the page runs, so only the
page is shown. It is not the app and it does not test the Rust commands.
"""


def make_stub(theme=""):
    return """
(function () {
  // A longer file, so the unchanged runs can collapse: line 20 changes and one line is added after line 33.
  const lines = Array.from({ length: 120 }, (_, i) => "    let value_" + (i + 1) + " = " + (i + 1) + ";");
  const base = lines.join("\\n") + "\\n";
  const headLines = lines.slice();
  headLines[19] = "    let value_20 = 200;";
  headLines.splice(33, 0, "    let extra = 0;");
  const head = headLines.join("\\n") + "\\n";
  const data = {
    current_comparison: { whitespace: 'exact', ignore_cr: false, ignore_blank_lines: false, base, head, sides: [
      { label: "HEAD:src/main.rs", encoding: "UTF-8", encoding_override: "", first_error: null },
      { label: "src/main.rs", encoding: "UTF-8", encoding_override: "", first_error: null }],
      hunks: [ { base: {start: 19, end: 20}, head: {start: 19, end: 20} },
               { base: {start: 33, end: 33}, head: {start: 33, end: 34} } ] },
    list_sessions: [{ id: 2, name: 'main.rs ↔ main.rs (2026-12-01 16:40)' }, { id: 1, name: 'old.rs ↔ new.rs (2026-11-30 09:00)' }],
    live_status: { status: 'live', paused: false, waiting: false, error: null },
    review_overview: { files_total: 5, files_reviewed: 3, findings_total: 4, findings_unresolved: 3, blockers_unresolved: 1, outdated: 2, progress_percent: 60 },
    delete_session: null,
    // The facts of the file rows and the projects of the start screen (#688).
    line_counts: [{ path: 'README.md', added: 9, removed: 4 }, { path: 'crates/core/src/live.rs', added: 1284, removed: 312 }, { path: 'crates/core/src/tabs.rs', added: 61, removed: 0 }, { path: 'src/main.rs', added: 2, removed: 1 }],
    recent_projects: [{ id: '1', name: 'diffy', place: '~/projects/diffy', branch: null, linked: false }, { id: '2', name: 'a-project-with-a-long-name', place: '~/work/clients/2026/a-project-with-a-long-name', branch: null, linked: false }],
    find_projects: [['axview', '~/projects/axview', 'main'], ['diffy', '~/projects/diffy', 'feat/side-pickers'], ['diffy-about', '~/projects/diffy-about', 'feat/about-update-progress', true], ...['docket', 'folium', 'herald', 'kynex', 'ocho', 'pleat', 'warden'].map((n) => [n, '~/projects/' + n, 'main'])].map(([name, place, branch, linked]) => ({ id: name === 'diffy' ? '1' : name, name, place, branch, linked: Boolean(linked) })),
    open_listed_project: { state: 'opened' },
    swap_waiting: null,
    clear_waiting: null,
    list_profiles: [{ name: 'quiet review' }, { name: 'strict' }],
    // The update check (spec section 17). ?update shows an available update.
    update_not_installed: null,
    update_installed: false,
    // The data folder of the run (A-01).
    data_folder: { mode: 'app_data', path: '/home/a/.local/share/dev.diffy.app' },
    // The settings of diffy.toml (A-02).
    get_settings: { settings: { theme: '""" + (theme or "system") + """', view: 'side_by_side', context_lines: 3, intraline: 'word', wrap: 'always', wrap_indent: true, all_lines: false, whitespace: 'exact', ignore_blank_lines: false, ignore_cr: false, generated_globs: [], list_width: 288, keys: {}, check_updates: true, log_level: 'info' }, warnings: [] },
    change_settings: { settings: { theme: 'system', view: 'side_by_side', context_lines: 3, intraline: 'word', wrap: 'always', wrap_indent: true, all_lines: false, whitespace: 'exact', ignore_blank_lines: false, ignore_cr: false, generated_globs: [], list_width: 288, keys: {}, check_updates: true, log_level: 'info' }, warnings: [] },
    import_browser_settings: true,
    // The About page (A-04).
    about: { build: { version: '0.1.0', commit: '0123456789abcdef0123456789abcdef01234567', date: '2026-12-10', kind: 'local' }, os: 'linux', arch: 'x86_64', channel: 'prerelease', channel_note: null, data: { Ok: { mode: 'app_data', folder: '/home/a/.local/share/dev.diffy.app', database: '/home/a/.local/share/dev.diffy.app/diffy.db', settings: '/home/a/.local/share/dev.diffy.app/diffy.toml', log: '/home/a/.local/share/dev.diffy.app/diffy.log' } } },
    open_place: null,
    open_link: null,
    check_for_update: location.search.includes('update') ? { state: 'available', version: '0.0.3' } : { state: 'current' },
    save_profile: null,
    delete_profile: null,
    rename_session: null,
    restore_session: { restored: true, left: 'changed', right: 'missing', left_path: '/a/main.rs', right_path: '/b/main.rs', view: 'unified', intraline: 'character', collapse: false, scroll_line: 40, repository: false, selected_file: null, note: null },
    list_versions: { worktrees: [{ folder: '/home/a/diffy', name: 'diffy', branch: 'main' }, { folder: '/home/a/diffy-pickers', name: 'diffy-pickers', branch: 'feat/side-pickers' }],
      branches: [{ name: 'main', reference: 'refs/heads/main', time: Date.now() / 1000 }, { name: 'feat/side-pickers', reference: 'refs/heads/feat/side-pickers', time: Date.now() / 1000 - 90000 }, { name: 'origin/main', reference: 'refs/remotes/origin/main', time: Date.now() / 1000 - 90000 }],
      commits: [{ id: '188a8507d66c28820b25659927dd440fbb08dd3c', subject: 'chore(deps): update toml_edit to v0.25.22 (#704)' }, { id: '83358a7000000000000000000000000000000000', subject: 'ci: make the required checks faster (#703)' }],
      tags: [{ name: 'v1.2.0', reference: 'refs/tags/v1.2.0', time: Date.now() / 1000 - 260000 }] },
    repository_files: { sides: { project: 'diffy', branch: 'feat/work', before: { kind: 'last_commit' }, after: { kind: 'working_copy', folder: null, path: '/home/a/diffy' } }, files: [
      { path: "README.md", status: "modified", generated: false, reviewed: false },
      { path: "crates/core/src/live.rs", status: "modified", generated: false, reviewed: false },
      { path: "crates/core/src/tabs.rs", status: "added", generated: false, reviewed: false },
      { path: "src/lib.rs", status: "added", generated: false, reviewed: false },
      { path: "src/main.rs", status: "modified", generated: false, reviewed: true } ],
      total: 5, hidden: 0, generated: 1, reviewed: ['src/main.rs'] },
    review_findings: { review_key: 0, findings: [ { id: 0, path: "src/main.rs",
      start_line: 3, end_line: 3, severity: "major", category: "correctness",
      notes: "b changed to 3: is that intended?", resolved: false},
      { id: 1, path: "src/main.rs", start_line: 20, end_line: 20, severity: "minor", category: "style",
      notes: "The value is ten times higher.", resolved: false} ] },
  };
  window.__TAURI_INTERNALS__ = {
    transformCallback: (callback) => (window.__callbacks = window.__callbacks || []).push(callback) - 1,
    unregisterCallback: () => {},
    convertFileSrc: (p) => p,
    invoke: async (cmd, args) => {
      // A test reads what the page asked for: window.__calls.
      (window.__calls = window.__calls || []).push([cmd, args]);
      // window.__delay maps a command to a delay in ms.
      if (window.__delay && window.__delay[cmd]) await new Promise((r) => setTimeout(r, window.__delay[cmd]));
      // A new tab has no input: the start screen shows. window.__noFile: a list with
      // each file reviewed, and no open file.
      const empty = (window.__tabs || []).some((t) => t.active && t.title === 'New tab');
      if (empty && ['current_comparison', 'repository_files', 'folder_files', 'review_findings', 'review_overview', 'live_status'].includes(cmd)) return null;
      // Rust answers with no sides (nothing_selected in folders.rs).
      // window.__fails: the input of the tab cannot be read.
      if (window.__fails && cmd === 'current_comparison') throw window.__fails;
      if (window.__noFile && cmd === 'current_comparison')
        return { base: '', head: '', hunks: [], sides: [], whitespace: 'exact', ignore_cr: false, ignore_blank_lines: false, notice: 'Select a file in the list.', images: null };
      if (window.__big && cmd === 'current_comparison') {
        // A large comparison: window.__big lines, a change in every 20th line.
        const n = window.__big;
        const baseLines = Array.from({ length: n }, (_, i) => '    let value_' + i + ' = ' + i + ';');
        const headLines = baseLines.slice();
        const hunks = [];
        for (let i = 10; i < n; i += 20) {
          headLines[i] = headLines[i] + ' // changed';
          hunks.push({ base: { start: i, end: i + 1 }, head: { start: i, end: i + 1 } });
        }
        return { whitespace: 'exact', ignore_cr: false, ignore_blank_lines: false, base: baseLines.join('\\n') + '\\n', head: headLines.join('\\n') + '\\n',
          sides: [{ label: 'HEAD:big.rs', encoding: 'UTF-8', encoding_override: '', first_error: null }, { label: 'big.rs', encoding: 'UTF-8', encoding_override: '', first_error: null }], hunks };
      }
      // window.__prose: a text with long lines, for the wrap (wrap_check.mjs).
      if (window.__prose && cmd === 'current_comparison') {
        const long = (i, words) => i + ' ' + Array.from({ length: words }, (_, k) => 'word' + (k % 7)).join(' ');
        const baseLines = Array.from({ length: 30 }, (_, i) => long(i, i % 4 === 0 ? 90 : 3));
        const headLines = baseLines.slice();
        headLines[5] = long(5, 120);
        headLines[8] = long(8, 4);
        headLines.splice(15, 0, long('new', 100), 'new');
        const at = (b, bn, h, hn) => ({ base: { start: b, end: b + bn }, head: { start: h, end: h + hn } });
        return { whitespace: 'exact', ignore_cr: false, ignore_blank_lines: false, base: baseLines.join('\\n') + '\\n', head: headLines.join('\\n') + '\\n',
          sides: [{ label: 'HEAD:notes.md', encoding: 'UTF-8', encoding_override: '', first_error: null }, { label: 'notes.md', encoding: 'UTF-8', encoding_override: '', first_error: null }],
          hunks: [at(5, 1, 5, 1), at(8, 1, 8, 1), at(15, 0, 15, 2)] };
      }
      // window.__manyFiles = n: a repository with n untracked files, 100 in each folder (#469).
      if (window.__manyFiles && cmd === 'repository_files') {
        // window.__mixedNames: every 7th name is in Arabic script, which has taller lines.
        const name = (i) => (window.__mixedNames && i % 7 === 0 ? 'ملف-' : 'f') + i + '.txt';
        const files = Array.from({ length: window.__manyFiles }, (_, i) => ({ path: 'junk/d' + Math.floor(i / 100) + '/' + name(i), status: 'added', reviewed: false, generated: false }));
        return { sides: data.repository_files.sides, files, total: files.length, hidden: 0, generated: 0 };
      }
      if (cmd === 'set_live_paused') return { status: args.paused ? 'paused' : 'live', paused: args.paused, waiting: args.paused, error: null };
      if (cmd === 'apply_profile') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.whitespace = args.name ? 'all' : 'exact'; c.hunks = args.name ? [c.hunks[1]] : c.hunks;
        return { comparison: c, intraline: args.name ? 'character' : 'word', collapse: !args.name, context_lines: args.name ? 5 : 3, show_generated: !!args.name, generated_globs: args.name ? ['vendor/**'] : [] };
      }
      if (cmd === 'select_ignore_cr') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.ignore_cr = args.ignore;
        if (args.ignore) c.hunks = [c.hunks[1]];
        return c;
      }
      // An install that runs on: window.__update(view) gives the events of Rust
      // for the first install.
      if (cmd === 'install_update') return new Promise(() => {});
      if (cmd === 'plugin:event|listen' && args.event === 'diffy-update-progress') {
        window.__update = (payload) => window.__callbacks[args.handler]({ event: args.event, id: 1, payload: { attempt: 1, ...payload } });
        return 1;
      }
      if (cmd === 'save_session') { data.list_sessions.unshift({ id: 3, name: args.input.name }); return 3; }
      if (cmd === 'list_tabs' || cmd === 'new_tab' || cmd === 'select_tab' || cmd === 'close_tab') {
        const tabs = window.__tabs = window.__tabs || [{ id: 1, title: 'main.rs \u2194 main.rs', active: true }];
        if (cmd === 'new_tab') {
          tabs.forEach((t) => { t.active = false; });
          tabs.push({ id: Math.max(...tabs.map((t) => t.id)) + 1, title: 'New tab', active: true });
        } else if (cmd === 'select_tab') {
          tabs.forEach((t) => { t.active = t.id === args.id; });
        } else if (cmd === 'close_tab' && tabs.length > 1) {
          const at = tabs.findIndex((t) => t.id === args.id);
          const wasActive = tabs[at].active;
          tabs.splice(at, 1);
          if (wasActive) tabs[Math.max(0, at - 1)].active = true;
        }
        return { tabs: tabs.map((t) => ({ ...t })) };
      }
      if (cmd === 'choose_version' || cmd === 'compare_worktree' || (cmd === 'swap_sides' && !window.__folders)) {
        const { sides } = data.repository_files;
        if (cmd === 'swap_sides') data.repository_files.sides = { ...sides, before: sides.after, after: sides.before };
        else if (cmd === 'compare_worktree') data.repository_files.sides = { ...sides, before: { kind: 'last_commit' }, after: { kind: 'working_copy', folder: null, path: '/home/a/diffy' } };
        else if (args.choice.name === 'bad') return Promise.reject('bad: not found');
        else if (args.choice.kind === 'revision') sides[args.side] = { kind: 'commit', name: args.choice.name, id: '188a850' };
        else {
          const path = args.choice.folder ?? '/home/a/diffy';
          sides[args.side] = { kind: 'working_copy', folder: null, path };
          // Two working copies have their names.
          const copies = [sides.before, sides.after].filter((side) => side.kind === 'working_copy');
          copies.forEach((side) => { side.folder = copies.length === 2 || side.path !== '/home/a/diffy' ? side.path.split('/').pop() : null; });
        }
        if (cmd !== 'swap_sides') return data.repository_files.sides;
      }
      if (cmd === 'repository_sides') return window.__folders ? null : data.repository_files.sides;
      if (cmd === 'detect_renames') return { renames: 1, paths: [], complete: true, cancelled: false, not_applicable: false };
      if (cmd === 'cancel_renames') return null;
      if (cmd === 'select_ignore_blank_lines') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.ignore_blank_lines = args.ignore;
        if (args.ignore) c.hunks[0].ignored = true;
        return c;
      }
      if (cmd === 'select_whitespace') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.whitespace = args.mode;
        if (args.mode !== 'exact') c.hunks = [c.hunks[1]];
        return c;
      }
      // The first side waits for the other one, as in files.rs.
      if (cmd === 'choose_side') {
        const waits = args.keep && window.__side && window.__side !== args.side;
        window.__side = waits ? undefined : args.side;
        return waits ? { state: 'opened' } : { state: 'waiting', name: args.folder ? 'src' : 'main.rs' };
      }
      if (cmd === 'open_text') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.sides = [{ label: 'Pasted text (before)', encoding: 'UTF-8', encoding_override: null, first_error: null }, { label: 'Pasted text (after)', encoding: 'UTF-8', encoding_override: null, first_error: null }];
        return c;
      }
      // window.__folders: the active tab shows two folders (FD-01), one status of each kind.
      if (window.__folders && cmd === 'repository_files') return null;
      if (window.__folders && cmd === 'folder_files') {
        const file = (path, status) => ({ path, status, reviewed: false, generated: false });
        return { files: [file('README.md', 'identical'), file('logo.png', 'modified'), file('src/added.rs', 'added'), file('src/case.rs', 'renamed'), file('src/deleted.rs', 'deleted'),
            file('src/locked.rs', 'unreadable'), file('src/main.rs', 'modified'), file('src/space.rs', 'equivalent')], total: 8, hidden: 0, generated: 0,
          folders: [{ path: 'void', status: 'deleted' }], notes: { 'src/case.rs': 'The name was src/Case.rs. The content is the same.' },
          base: '/a/old', head: '/a/new', state: { kind: window.__folders, done: 3, total: 7, message: null }, problems: 1, first_problem: 'src/locked.rs: Permission denied',
          gitignore: true, whitespace: 'exact', ignore_cr: false, ignore_blank_lines: false };
      }
      if (window.__folders && cmd === 'open_folder_file') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.sides = ['old', 'new'].map((side) => ({ label: `/a/${side}/${args.path}`, encoding: 'UTF-8', encoding_override: '', first_error: null }));
        c.notice = args.path === 'src/locked.rs' ? 'Not compared: Permission denied' : null;
        // An image: a new version of 1 × 1 pixel, and a head that is too large to show.
        if (args.path === 'logo.png') {
          c.notice = 'This is an image. The bytes of the two files are different.';
          c.images = [{ size: [1, 1], bytes: 43, url: 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7' }, { size: [9000, 9000], bytes: 50000000, url: null }];
        }
        return c;
      }
      if (cmd === 'change_settings' && (args.change.generated_globs || []).includes('['))
        throw 'the pattern [ is not valid';
      if (cmd === 'repository_files') {
        // The listing follows the filters of the page, as Rust does.
        const i = args.input || {};
        if ((i.generated_globs || []).includes('[')) throw 'Generated file patterns: the pattern [ is not valid';
        const all = data.repository_files.files;
        const shown = all.filter((f) =>
          (!i.search || f.path.toLowerCase().includes(i.search.toLowerCase())) &&
          (!i.status || f.status === i.status) &&
          (i.reviewed === null || i.reviewed === undefined || f.reviewed === i.reviewed) &&
          (i.show_generated || !f.generated));
        return { sides: data.repository_files.sides, files: shown, total: all.length, hidden: all.length - shown.length, generated: 0,
          reviewed: all.filter((f) => f.reviewed || window.__noFile).map((f) => f.path) };
      }
      if (cmd === 'open_repository_file') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.sides[1].label = args.path;
        return c;
      }
      if (cmd === 'intraline_marks') return [ { side: 'base', line: 20, ranges: [[19, 21]] }, { side: 'head', line: 20, ranges: [[19, 22]] } ];
      if (cmd in data) return data[cmd];
      if (cmd === 'plugin:event|listen') return args.handler;
      if (cmd.startsWith("plugin:event")) return 0;
      return null;
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
})();
"""
