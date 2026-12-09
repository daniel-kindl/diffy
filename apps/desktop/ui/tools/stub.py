"""The stub backend of the developer tools: a replacement for Tauri with fixed data.

screenshot.py and readonly_check.py inject it before the page runs, so only the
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
    list_profiles: [{ name: 'quiet review' }, { name: 'strict' }],
    // The remote review is built, unless the address has ?local-only (Q96).
    list_app_features: { remote: !location.search.includes('local-only') },
    // The update check (spec section 17). ?update shows an available update.
    update_not_installed: null,
    check_for_update: location.search.includes('update') ? { state: 'available', version: '0.0.3' } : { state: 'current' },
    install_update: null,
    save_profile: null,
    list_instances: [
      { url: 'https://onedev.example', provider: 'onedev', version: '17.2.4', user: 'ada', signed_in: true, plain_http: false, old_version: false },
      { url: 'http://lab.example:6610', provider: 'onedev', version: '16.0.0', user: 'bob', signed_in: false, plain_http: true, old_version: true }],
    add_onedev_instance: { url: 'https://new.example', provider: 'onedev', version: '17.2.4', user: 'eve', signed_in: true, plain_http: false, old_version: false },
    remove_instance: null,
    // The GitHub accounts (G-01). No answer has a token or a device code.
    list_github_accounts: [
      { user_id: 1, login: 'octocat', signed_in: true, selected: true },
      { user_id: 2, login: 'hubot', signed_in: true, selected: false }],
    start_github_sign_in: { sign_in: 7, user_code: 'WDJB-MJHT', verification_uri: 'https://github.com/login/device', expires_in: 900 },
    finish_github_sign_in: { user_id: 3, login: 'mona', signed_in: true, selected: true },
    parse_pull_request_url: { url: 'https://onedev.example', project: 'team/app', number: 5 },
    pull_request_revisions: { base: 'a'.repeat(40), head: 'b'.repeat(40) },
    list_pull_requests: [
      { number: 5, title: 'Fix the parser', open: true },
      { number: 4, title: '<b>Old</b> idea', open: false }],
    preview_onedev_publication: {
      server: 'https://onedev.example', project: 'team/app', number: 5, base: 'a'.repeat(40), head: 'b'.repeat(40), resolved_skipped: 1,
      review: { can_review: true, status: 'pending', reason: null },
      findings: [
        { id: 7, path: 'src/main.rs', start_line: 1, end_line: 2, severity: 'major', category: 'correctness', notes: 'check it', digest: 'd7', inline: true, refused: null, carried: false, outdated: false },
        { id: 8, path: '<b>x</b>.rs', start_line: 3, end_line: 3, severity: 'nit', category: 'style', notes: '', digest: 'd8', inline: false, refused: null, carried: false, outdated: false }] },
    pull_request_carry_offer: null,
    // The preview and the result of a GitHub review (G-04). No answer has a token.
    preview_github_review: { account: 'octocat', target: 'github.com/octo-org/app #12', url: 'https://github.com', project: 'octo-org/app', number: 12,
      head: 'b'.repeat(40), short_head: 'bbbbbbbbbbbb', own_pull_request: false, events: ['comment', 'request_changes', 'approve'], resolved_skipped: 1,
      findings: [
        { id: 7, path: 'src/main.rs', start_line: 20, end_line: 20, severity: 'major', category: 'correctness', notes: 'check it', digest: 'd7', place: 'inline', place_text: 'inline comment on the head side, line 20', carried: false, outdated: false },
        { id: 8, path: '<b>x</b>.rs', start_line: 3, end_line: 3, severity: 'nit', category: 'style', notes: '', digest: 'd8', place: 'body', place_text: 'in the review body: its lines are not in the diff that GitHub shows', carried: false, outdated: false }] },
    publish_github_review: { sent: true, signed_out: false, wait: null, note: null, results: [
      { id: 7, status: 'published', review_id: '80', reason: null },
      { id: 8, status: 'unknown', review_id: null, reason: 'the result is unknown: GitHub gave no clear answer (no answer came)' }] },
    // Check GitHub (G-05): it reads the markers and never posts.
    reconcile_github_review: { unknown: true, wait: 'in 2 minutes', results: [
      { id: 7, status: 'already', review_id: '80', reason: null },
      { id: 8, status: 'missing', review_id: null, reason: null }] },
    // The discussions of a GitHub pull request (G-03). No answer has a token, a REST ID or a thread ID.
    pull_request_discussions: { provider: 'github', account: 'octocat', target: 'github.com/octo-org/app #12', comments_capped: false, threads_capped: false, unreadable: 0, discussions: [
      { id: 'PRRC_a', path: 'src/main.rs', placement: 'lines', side: 'head', start_line: 20, end_line: 20, reason: null, moved: false,
        resolved: false, outdated: false, state_known: true, can_reply: true, can_resolve: true, can_reopen: false,
        comments: [{ author: 'alice', body: 'Why <b>200</b>?\\n\\n<!-- diffy:f=3 a=r0123 -->' }, { author: 'bob', body: 'Because.' }] },
      { id: 'PRRC_b', path: 'src/main.rs', placement: 'lines', side: 'base', start_line: 3, end_line: 4, reason: null, moved: true,
        resolved: true, outdated: false, state_known: true, can_reply: true, can_resolve: false, can_reopen: true,
        comments: [{ author: 'carol', body: 'Old lines.' }] },
      { id: 'PRRC_c', path: 'src/old.rs', placement: 'listed', side: null, start_line: 7, end_line: 7,
        reason: 'outdated on GitHub: it was at line 7 of commit 000000000000', moved: false,
        resolved: false, outdated: true, state_known: true, can_reply: true, can_resolve: false, can_reopen: false,
        comments: [{ author: 'ghost', body: 'Gone now.' }] }] },
    reply_to_discussion: { outcome: 'done', message: 'Replied as octocat on github.com/octo-org/app #12, src/main.rs line 20.' },
    set_discussion_resolved: { outcome: 'done', message: 'Resolved as octocat on github.com/octo-org/app #12, src/main.rs line 20.' },
    carry_last_review: { base: 'a'.repeat(40), head: 'b'.repeat(40), moved: 2, outdated: 1, skipped: 0 },
    open_new_commits: { base: 'a'.repeat(40), head: 'c'.repeat(40), moved: 2, outdated: 1, skipped: 0 },
    review_onedev_pull_request: { status: 'done', reason: null },
    publish_to_onedev: { token_refused: false, results: [
      { id: 7, status: 'published', remote_id: '11', reason: null },
      { id: 8, status: 'failed', remote_id: null, reason: 'connection reset' }] },
    delete_profile: null,
    rename_session: null,
    restore_session: { restored: true, left: 'changed', right: 'missing', left_path: '/a/main.rs', right_path: '/b/main.rs', view: 'unified', intraline: 'character', collapse: false, scroll_line: 40, repository: false, selected_file: null, note: null },
    repository_files: { files: [
      { path: "README.md", status: "modified", generated: false, reviewed: false },
      { path: "crates/core/src/live.rs", status: "modified", generated: false, reviewed: false },
      { path: "crates/core/src/tabs.rs", status: "added", generated: false, reviewed: false },
      { path: "src/lib.rs", status: "added", generated: false, reviewed: false },
      { path: "src/main.rs", status: "modified", generated: false, reviewed: true } ],
      total: 4, hidden: 1, generated: 1 },
    review_findings: { review_key: 0, findings: [ { id: 0, path: "src/main.rs",
      start_line: 3, end_line: 3, severity: "major", category: "correctness",
      notes: "b changed to 3: is that intended?", resolved: false, carried: false, outdated: false } ] },
  };
  window.__TAURI_INTERNALS__ = {
    // Keep the callbacks, so a test can fire an event: window.__fire().
    transformCallback: (cb) => { window.__callbacks = window.__callbacks || []; window.__callbacks.push(cb); return window.__callbacks.length; },
    unregisterCallback: () => {},
    convertFileSrc: (p) => p,
    invoke: async (cmd, args) => {
      // A test reads what the page asked for: window.__calls.
      (window.__calls = window.__calls || []).push([cmd, args]);
      // Test flags, set before the page loads: window.__fail names commands that
      // fail, window.__empty empties the lists, window.__longPaths gives long paths.
      // window.__delay maps a command to a delay in ms, so a test can close a dialog while a reply is on its way.
      if (window.__delay && window.__delay[cmd]) { await new Promise((r) => setTimeout(r, window.__delay[cmd])); (window.__replied = window.__replied || []).push(cmd); }
      if ((window.__fail || []).includes(cmd)) throw new Error('the repository cannot be read: permission denied (a test)');
      // window.__pages: the list has a full first page (100), a short second one (3) and then nothing.
      // With window.__pagesFull the second page is full too, so a third one is asked for and is empty.
      if (cmd === 'list_pull_requests' && window.__pages) {
        const off = (args && args.input && args.input.offset) || 0;
        const n = off === 0 ? 100 : (off === 100 ? (window.__pagesFull ? 100 : 3) : 0);
        return Array.from({ length: n }, (_, i) => ({ number: 1000 - off - i, title: 'Change ' + (off + i + 1), open: true }));
      }
      // The discussions of a OneDev pull request (O-03): read only, no write.
      if (cmd === 'pull_request_discussions' && args && args.input && !String(args.input.url).startsWith('https://github.com')) return {
        provider: 'onedev', account: 'ada', target: 'https://onedev.example/team/app #5', comments_capped: false, threads_capped: false, unreadable: 1, discussions: [
          { id: '10', path: 'src/main.rs', placement: 'lines', side: 'head', start_line: 20, end_line: 21, reason: null, moved: false,
            resolved: false, outdated: false, state_known: true, can_reply: false, can_resolve: false, can_reopen: false,
            comments: [{ author: 'user 2', body: 'Is <i>200</i> right?\\n\\n<!-- diffy:f=3 a=r0123 -->' }, { author: 'user 1', body: 'Yes.' }] }] };
      if (cmd === 'pull_request_revisions' && window.__prHead) return { base: 'a'.repeat(40), head: window.__prHead };
      if (cmd === 'preview_onedev_publication' && window.__notReviewer) { const p = JSON.parse(JSON.stringify(data.preview_onedev_publication)); p.review = { can_review: false, status: 'none', reason: 'you are not a reviewer of this pull request, so there is no approve and no request changes. Diffy does not add you as a reviewer' }; return p; }
      if (cmd === 'review_onedev_pull_request' && window.__reviewResult) return window.__reviewResult;
      // window.__quiet: a Publish in the quiet time after a lost answer sends nothing (G-05).
      if (cmd === 'publish_github_review' && window.__quiet) return { sent: false, signed_out: false, wait: 'in 2 minutes', note: null, results: [
        { id: 7, status: 'waiting', review_id: null, reason: 'the last Publish got no clear answer from GitHub, and the review can still show on GitHub: it was not sent. Publish again in 2 minutes, or Check GitHub' }] };
      // window.__limited: the GitHub account is rate-limited (G-05).
      if (window.__limited && (cmd === 'reconcile_github_review' || cmd === 'pull_request_revisions')) throw new Error('the GitHub rate limit of octocat is reached: try again in 3 minutes. Diffy does not try again by itself');
      // window.__ownPr: the signed-in account wrote the GitHub pull request: only Comment.
      // window.__refused: Rust would refuse finding 8 of the GitHub preview.
      if (cmd === 'preview_github_review' && window.__refused) { const p = JSON.parse(JSON.stringify(data.preview_github_review)); p.findings[1].place = 'unsupported'; p.findings[1].place_text = 'not published: the note holds a Diffy marker (<!-- diffy:), which is kept for published findings: remove it'; return p; }
      if (cmd === 'preview_github_review' && window.__ownPr) return { ...data.preview_github_review, own_pull_request: true, events: ['comment'] };
      // window.__carried: finding 8 of the preview was carried from earlier commits (O-05) and is outdated.
      // window.__onedevRefused: Rust would refuse finding 8 of the OneDev preview.
      if (cmd === 'preview_onedev_publication' && window.__onedevRefused) { const p = JSON.parse(JSON.stringify(data.preview_onedev_publication)); p.findings[1].refused = 'the text leaves a code block (``` or ~~~) open before the marker: start the code block on its own line after a line of text, and close it'; return p; }
      if (cmd === 'preview_onedev_publication' && window.__carried) { const p = JSON.parse(JSON.stringify(data.preview_onedev_publication)); p.findings[1].carried = true; p.findings[1].outdated = true; return p; }
      // window.__carriedFindings: the review has a carried finding that is outdated.
      if (cmd === 'review_findings' && window.__carriedFindings) return { review_key: 1, findings: [{ id: 0, path: 'src/main.rs', start_line: 3, end_line: 3, severity: 'major', category: 'correctness', notes: 'carried', resolved: false, carried: true, outdated: true }] };
      // window.__carryOffer: the offer to carry the findings of the last review (Q94).
      if (cmd === 'pull_request_carry_offer' && window.__carryOffer) return window.__carryOffer;
      // Select marks the account selected; the check then says that it is signed out.
      if (cmd === 'select_github_account') return data.list_github_accounts.map((a) => ({ ...a, selected: a.user_id === args.input.user_id }));
      if (cmd === 'check_github_account') { const a = data.list_github_accounts.find((x) => x.user_id === args.input.user_id); return { ...a, selected: true, signed_in: false }; }
      // window.__cancelLate: the sign-in had finished before the cancel.
      // window.__cancelFailed: the save failed and the store kept the token (#438).
      if (cmd === 'cancel_github_sign_in' && window.__cancelFailed) return { outcome: 'failed', error: 'the account could not be saved in the database, and the credential store did not take back the new token. The entry github:3 can hold it: sign in again, or delete the entry in the credential store' };
      if (cmd === 'cancel_github_sign_in') return { outcome: window.__cancelLate ? 'signed_in' : 'stopped' };
      if (cmd === 'remove_github_account') return data.list_github_accounts.filter((a) => a.user_id !== args.input.user_id);
      if (cmd === 'parse_pull_request_url' && window.__parsedUrl) return { url: window.__parsedUrl, project: 'team/app', number: 5 };
      // window.__parsedGithub: Rust read a GitHub pull request address (G-02).
      if (cmd === 'parse_pull_request_url' && window.__parsedGithub) return { url: 'https://github.com', project: 'octo-org/app', number: 12 };
      if (window.__empty) {
        if (cmd === 'repository_files') return { files: [], total: 0, hidden: 0, generated: 0 };
        if (cmd === 'review_findings') return { review_key: 0, findings: [] };
        if (cmd === 'list_sessions' || cmd === 'list_profiles' || cmd === 'list_instances' || cmd === 'list_github_accounts' || cmd === 'list_pull_requests') return [];
        if (cmd === 'review_overview') return { files_total: 0, files_reviewed: 0, findings_total: 0, findings_unresolved: 0, blockers_unresolved: 0, outdated: 0, progress_percent: 0 };
      }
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
      // window.__manyFiles = n: a repository with n untracked files, 100 in each folder (#469).
      if (window.__manyFiles && cmd === 'repository_files') {
        // window.__mixedNames: every 7th name is in Arabic script, which has taller lines.
        const name = (i) => (window.__mixedNames && i % 7 === 0 ? 'ملف-' : 'f') + i + '.txt';
        const files = Array.from({ length: window.__manyFiles }, (_, i) => ({ path: 'junk/d' + Math.floor(i / 100) + '/' + name(i), status: 'added', reviewed: false, generated: false }));
        return { files, total: files.length, hidden: 0, generated: 0 };
      }
      if (window.__longPaths && cmd === 'repository_files') {
        const deep = 'very-long-directory-name-that-keeps-going-' + 'x'.repeat(60) + '/another-extremely-long-folder-' + 'y'.repeat(60) + '/';
        const files = data.repository_files.files.map((f, i) => ({ ...f, path: deep + (i % 2 ? 'nested-' + 'z'.repeat(40) + '/' : '') + 'a-file-with-a-name-that-is-far-too-long-' + 'w'.repeat(80) + '-' + i + '.rs' }));
        return { files, total: files.length, hidden: 0, generated: 0 };
      }
      if (cmd === 'set_live_paused') return { status: args.paused ? 'paused' : 'live', paused: args.paused, waiting: args.paused, error: null };
      if (cmd === 'restore_session' && window.__repo) return { restored: true, left: 'unchanged', right: 'unchanged', left_path: '/home/me/project', right_path: '/home/me/project', view: 'side', intraline: 'word', collapse: true, scroll_line: 0, repository: true, selected_file: 'src/main.rs', note: 'src/old.rs is no longer changed' };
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
      if (cmd === 'compare_revisions') return args.base === 'bad' ? Promise.reject('no-such-branch: not found') : null;
      if (cmd === 'compare_worktree') return null;
      if (cmd === 'detect_renames') return { renames: 1, complete: true, cancelled: false, not_applicable: false };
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
      if (cmd === 'current_comparison') {
        // The second load is marked, and window.__other = true makes it another comparison.
        window.__loads = (window.__loads || 0) + 1;
        if (window.__loads > 1) {
          const c = JSON.parse(JSON.stringify(data.current_comparison));
          c.sides[0].encoding = 'REFRESHED ' + window.__loads;  // differs each load, so the page rebuilds the editors
          if (window.__other) c.sides[1].label = 'src/other.rs';
          return c;
        }
      }
      if (cmd === 'open_files') return window.__cancelFiles ? 'cancelled' : 'opened';
      if (cmd === 'open_text') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.sides = [{ label: 'Pasted text (base)', encoding: 'UTF-8', encoding_override: null, first_error: null }, { label: 'Pasted text (head)', encoding: 'UTF-8', encoding_override: null, first_error: null }];
        return c;
      }
      if (cmd === 'repository_files') {
        // The listing follows the filters of the page, as Rust does.
        const i = args.input || {};
        const all = data.repository_files.files;
        const shown = all.filter((f) =>
          (!i.search || f.path.toLowerCase().includes(i.search.toLowerCase())) &&
          (!i.status || f.status === i.status) &&
          (i.reviewed === null || i.reviewed === undefined || f.reviewed === i.reviewed) &&
          (i.show_generated || !f.generated));
        return { files: shown, total: all.length, hidden: all.length - shown.length, generated: 0 };
      }
      if (cmd === 'open_repository_file') {
        const c = JSON.parse(JSON.stringify(data.current_comparison));
        c.sides[1].label = args.path;
        return c;
      }
      if (cmd === 'intraline_marks') return [ { side: 'base', line: 20, ranges: [[19, 21]] }, { side: 'head', line: 20, ranges: [[19, 22]] } ];
      if (cmd in data) return data[cmd];
      if (cmd === 'plugin:event|listen') {
        // Remember who listens to which event, so a test can fire one by name.
        window.__listeners = window.__listeners || {};
        (window.__listeners[args.event] = window.__listeners[args.event] || []).push(args.handler);
        return args.handler;
      }
      if (cmd.startsWith("plugin:event")) return 0;
      return null;
    },
  };
  window.__fireEvent = (name, payload) => ((window.__listeners || {})[name] || []).forEach((id) => window.__callbacks[id - 1]({ event: name, id: 0, payload: payload === undefined ? null : payload }));
  window.__fire = () => (window.__callbacks || []).forEach((cb) => cb({ event: 'diffy-changed', id: 0, payload: null }));
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  """ + ("try { localStorage.setItem('diffy.theme','%s'); } catch (e) {}" % theme if theme else "") + """
})();
"""
