"""Run axe-core on the page in WebKit and print the accessibility violations.

It uses the stub backend of stub.py, like screenshot.py, so it checks the page
(its markup, its styles and its Monaco editors) and not the Rust commands. The
page is checked in the light and in the dark theme. axe-core is the version in
package.json (a dev dependency).

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11 or XWayland).

    npm install
    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    DISPLAY=:0 GDK_BACKEND=x11 python3 tools/axe_check.py http://127.0.0.1:8765/

To check a late stylesheet (issue 403), run it against tools/slow_server.py
instead of http.server: the page must still pass.

It prints each violation with its impact and its elements, and exits with 1
when a violation of any impact is found, otherwise 0. A rule that axe cannot
decide (an "incomplete" result, for example a contrast over a background
image) is listed but does not fail the run.
"""
import gi, sys, json, os
gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gtk, WebKit2, GLib
from stub import make_stub

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"
HERE = os.path.dirname(os.path.abspath(__file__))
AXE = open(os.path.join(HERE, "..", "node_modules", "axe-core", "axe.min.js")).read()
THEMES = ["light", "dark"]
# The states that are checked: the page as it opens, the folded section of the
# patterns open, each disclosure of the bar open, and each dialog open (a modal dialog hides the rest of the page).
STATES = [
    ("page", ""),
    ("patterns open", "document.querySelector('#explorer > details:not(#revisions)').open = true;"),
    ("revisions open", "document.getElementById('revisions').open = true;"),
    ("options open", "document.getElementById('options-menu').open = true;"),
    ("sessions open", "document.getElementById('sessions-menu').open = true;"),
    ("profile open", "document.getElementById('profile-menu').open = true;"),
    ("go to line dialog", "document.getElementById('goto').showModal();"),
    ("rename dialog", "document.getElementById('rename').showModal();"),
    ("paste dialog", "document.getElementById('paste').showModal();"),
    ("profile dialog", "document.getElementById('profile-dialog').showModal();"),
    ("servers dialog", "document.getElementById('servers-open').click();"),
    ("github sign-in code shown", "window.__delay = { finish_github_sign_in: 600000 }; document.getElementById('servers-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('github-sign-in').click(); await new Promise((r) => setTimeout(r, 800));"),
    ("pull requests dialog", "document.getElementById('prs-open').click();"),
    ("pull requests listed", "document.getElementById('prs-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-server').value = 'https://onedev.example'; document.getElementById('prs-server').dispatchEvent(new Event('change')); document.getElementById('prs-project').value = 'team/app'; document.getElementById('prs-list-button').click(); await new Promise((r) => setTimeout(r, 800));"),
    ("publish dialog", "document.getElementById('prs-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-server').value = 'https://onedev.example'; document.getElementById('prs-server').dispatchEvent(new Event('change')); document.getElementById('prs-project').value = 'team/app'; document.getElementById('prs-list-button').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-list').querySelector('button').click(); await new Promise((r) => setTimeout(r, 1500)); document.getElementById('publish-open').click(); await new Promise((r) => setTimeout(r, 800));"),
    ("publish results", "document.getElementById('prs-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-server').value = 'https://onedev.example'; document.getElementById('prs-server').dispatchEvent(new Event('change')); document.getElementById('prs-project').value = 'team/app'; document.getElementById('prs-list-button').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-list').querySelector('button').click(); await new Promise((r) => setTimeout(r, 1500)); document.getElementById('publish-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('publish-send').click(); await new Promise((r) => setTimeout(r, 800));"),
    ("github discussions shown", "const until = async (f) => { const end = Date.now() + 10000; while (!f() && Date.now() < end) await new Promise((r) => setTimeout(r, 50)); }; window.__parsedGithub = true; document.getElementById('prs-open').click(); await until(() => document.getElementById('prs').open); document.getElementById('prs-address').value = 'https://github.com/octo-org/app/pull/12'; document.getElementById('prs-url-form').requestSubmit(); await until(() => document.querySelector('#discussions-list button[data-action=\"reply\"]')); const reply = document.querySelector('#discussions-list button[data-action=\"reply\"]'); reply.click(); await until(() => reply.textContent.startsWith('Press again'));"),
    ("onedev discussions shown", "const until = async (f) => { const end = Date.now() + 10000; while (!f() && Date.now() < end) await new Promise((r) => setTimeout(r, 50)); }; document.getElementById('prs-open').click(); await until(() => document.getElementById('prs').open); document.getElementById('prs-address').value = 'https://onedev.example/team/app/~pulls/5'; document.getElementById('prs-url-form').requestSubmit(); await until(() => document.querySelector('#discussions-list li[data-id=\"10\"]'));"),
    ("github review dialog", "const until = async (f) => { const end = Date.now() + 10000; while (!f() && Date.now() < end) await new Promise((r) => setTimeout(r, 50)); }; window.__parsedGithub = true; document.getElementById('prs-open').click(); await until(() => document.getElementById('prs').open); document.getElementById('prs-address').value = 'https://github.com/octo-org/app/pull/12'; document.getElementById('prs-url-form').requestSubmit(); await until(() => !document.getElementById('publish-open').hidden && !document.getElementById('prs').open); document.getElementById('publish-open').click(); await until(() => document.querySelector('#publish-events input[value=approve]')); document.querySelector('#publish-events input[value=approve]').click(); document.getElementById('publish-send').click(); await until(() => document.getElementById('publish-send').textContent.startsWith('Press again'));"),
    ("publish not a reviewer", "window.__notReviewer = true; document.getElementById('prs-open').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-server').value = 'https://onedev.example'; document.getElementById('prs-server').dispatchEvent(new Event('change')); document.getElementById('prs-project').value = 'team/app'; document.getElementById('prs-list-button').click(); await new Promise((r) => setTimeout(r, 800)); document.getElementById('prs-list').querySelector('button').click(); await new Promise((r) => setTimeout(r, 1500)); document.getElementById('publish-open').click(); await new Promise((r) => setTimeout(r, 800));"),
]
all_results = {}
exit_code = [1]  # 1 until the report says otherwise, so a run that stalls fails


def check(theme, state, setup, done):
    win = Gtk.OffscreenWindow()
    win.set_default_size(1280, 720)
    ucm = WebKit2.UserContentManager()
    ucm.add_script(WebKit2.UserScript(make_stub(theme), WebKit2.UserContentInjectedFrames.ALL_FRAMES, WebKit2.UserScriptInjectionTime.START, None, None))
    view = WebKit2.WebView.new_with_user_content_manager(ucm)
    win.add(view)
    win.show_all()
    view.load_uri(URL)

    def run_axe():
        # axe runs in the page and keeps its result in a global, read next.
        # A state's setup runs inside the async function, so it can await (a list
        # that has to arrive before axe looks at the page).
        code = AXE + """
;(async () => { try {
""" + setup + """
  const r = await axe.run(document, { resultTypes: ['violations', 'incomplete'] });
  const slim = (list) => list.map(v => ({ id: v.id, impact: v.impact, help: v.help,
    nodes: v.nodes.slice(0, 5).map(n => ({ target: n.target.join(' '), summary: (n.failureSummary || '').split('\\n').slice(0, 3).join(' | ') })) }));
  window.__axe = JSON.stringify({ violations: slim(r.violations), incomplete: slim(r.incomplete) });
} catch (e) { window.__axe = JSON.stringify({ error: String(e) }); } })();
"""
        view.run_javascript(code, None, None)
        GLib.timeout_add(500, lambda: poll(0))
        return False

    def poll(tries):
        # Read the result as soon as axe has set it, for 30 seconds at most.
        def got(v, res):
            try:
                value = v.run_javascript_finish(res).get_js_value().to_string()
            except Exception as e:  # the page failed to load, or the script failed
                value = json.dumps({"error": f"could not read the result: {e}"})
            if value in ("undefined", "null", "") and tries < 60:
                GLib.timeout_add(500, lambda: poll(tries + 1))
                return
            all_results[f"{theme}, {state}"] = (
                json.loads(value) if value not in ("undefined", "null", "") else {"error": "axe did not finish"}
            )
            win.destroy()
            done()
        view.run_javascript("window.__axe", None, got)
        return False

    GLib.timeout_add(4000, run_axe)


def run_all(i=0):
    cases = [(t, name, setup) for t in THEMES for name, setup in STATES]
    if i == len(cases):
        report()
        return
    theme, name, setup = cases[i]
    check(theme, name, setup, lambda: run_all(i + 1))


def report():
    failed = False
    for theme, r in all_results.items():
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
