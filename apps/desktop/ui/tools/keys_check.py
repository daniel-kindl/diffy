"""Check the keyboard controls in the page with real key events (a developer tool, C-06).

The page is loaded in WebKit with the stub backend (tools/stub.py). With the
focus in the head editor, the tool sends real GDK key presses (a synthetic DOM
event does not reach Monaco's own key handling) and reads what the page did:
the next and previous change (F3, Shift+F3, Alt+Down, Alt+Up) must move the
cursor to the next and previous changed line and must not open Monaco's find
widget, Ctrl+F must open the find widget, Ctrl+G must open the go to line
dialog, F6 must move the focus to the other editor, and Tab must move the focus
out of the editor (no keyboard trap), the polite live region names the side, the line and
the change kind of the caret line (Q85), and the control that Tab focuses next shows a
visible outline. It exits with 1 when a key fails.

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11, XWayland or Xvfb).

    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    GDK_BACKEND=x11 python3 tools/keys_check.py http://127.0.0.1:8765/
"""
import json
import os
import sys

import gi
gi.require_version('Gdk', '3.0'); gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gdk, GLib, Gtk, WebKit2

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stub import make_stub

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"
CTRL, ALT, SHIFT = Gdk.ModifierType.CONTROL_MASK, Gdk.ModifierType.MOD1_MASK, Gdk.ModifierType.SHIFT_MASK

# What the page shows: the line number of the cursor in the head editor, whether
# Monaco's find widget or the go to line dialog is open, and where the focus is.
STATE = """(() => {
  const active = document.querySelector('#right .line-numbers.active-line-number');
  const find = document.querySelector('#right .find-widget');
  const focused = document.activeElement;
  const inside = (id) => !!(focused && document.getElementById(id) && document.getElementById(id).contains(focused));
  return JSON.stringify({
    line: active ? active.textContent.trim() : null,
    find: !!(find && find.classList.contains('visible')),
    goto: !!document.querySelector('dialog#goto[open]'),
    inLeft: inside('left'), inRight: inside('right'),
    tag: focused ? focused.tagName : null,
    caret: (document.getElementById('caret-status') || {}).textContent || '',
  });
})()"""

win = Gtk.OffscreenWindow()
win.set_default_size(1280, 720)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(make_stub("light"), WebKit2.UserContentInjectedFrames.ALL_FRAMES,
                                  WebKit2.UserScriptInjectionTime.START, None, None))
view = WebKit2.WebView.new_with_user_content_manager(ucm)
win.add(view)
win.show_all()
view.load_uri(URL)
seat = Gdk.Display.get_default().get_default_seat()
pointer, keyboard = seat.get_pointer(), seat.get_keyboard()
keymap = Gdk.Keymap.get_for_display(Gdk.Display.get_default())
failures = []


def focus_in():
    """An offscreen page has no window focus, so it gets no focus events. Give it one."""
    view.grab_focus()
    e = Gdk.Event.new(Gdk.EventType.FOCUS_CHANGE)
    e.window = view.get_window()
    e.focus_change.window = view.get_window()
    e.focus_change.in_ = 1
    view.event(e)


def click(x, y):
    for kind in (Gdk.EventType.BUTTON_PRESS, Gdk.EventType.BUTTON_RELEASE):
        e = Gdk.Event.new(kind)
        e.window = view.get_window()
        e.x, e.y, e.button, e.time = x, y, 1, Gdk.CURRENT_TIME
        e.set_device(pointer)
        view.event(e)


def press(keyval, state=0):
    ok, keys = keymap.get_entries_for_keyval(keyval)
    for kind in (Gdk.EventType.KEY_PRESS, Gdk.EventType.KEY_RELEASE):
        e = Gdk.Event.new(kind)
        e.window = view.get_window()
        e.keyval, e.state, e.time = keyval, state, Gdk.CURRENT_TIME
        e.hardware_keycode = keys[0].keycode if ok and keys else 0
        e.group = keys[0].group if ok and keys else 0
        e.set_device(keyboard)
        view.event(e)


def read(then):
    def done(v, res):
        then(json.loads(v.run_javascript_finish(res).get_js_value().to_string()))
    view.run_javascript(STATE, None, done)


def check(name, keyval, state, ok_when, prepare=None):
    """Queue one key: press it, wait, read the state and test it."""
    def run(next_step):
        if prepare:
            prepare()
        def after():
            def got(s):
                good = ok_when(s)
                print(("ok   " if good else "FAIL ") + name + " " + json.dumps(s))
                if not good:
                    failures.append(name)
                next_step()
            read(got)
            return False
        press(keyval, state)
        GLib.timeout_add(700, after)
    return run


def escape():
    press(Gdk.KEY_Escape)


# The stub has two changes: line 20 (modified) and line 34 (added), in the head editor.
LINES = {}
def tab_step(next_step):
    seen = []

    def one(count):
        def got(s):
            seen.append(s["inLeft"] or s["inRight"])
            if not (s["inLeft"] or s["inRight"]):
                print("ok   Tab leaves the editors after " + str(count) + " presses " + json.dumps(s))
                next_step()
            elif count >= 40:
                print("FAIL Tab never left the editors in 40 presses")
                failures.append("Tab trap")
                next_step()
            else:
                press(Gdk.KEY_Tab)
                GLib.timeout_add(80, lambda: one(count + 1) or False)
        read(got)

    press(Gdk.KEY_Tab)
    GLib.timeout_add(150, lambda: one(1) or False)


def focus_step(next_step):
    """Focus is visible: a control that gets the focus from Tab has an outline."""
    probe = (
        "(() => { const e = document.activeElement; const c = e ? getComputedStyle(e) : null;"
        " return JSON.stringify({ tag: e && e.tagName, id: e && e.id, style: c && c.outlineStyle,"
        " width: c && parseFloat(c.outlineWidth) }); })()"
    )

    def one(count):
        def done(v, res):
            info = json.loads(v.run_javascript_finish(res).get_js_value().to_string())
            if info["tag"] in ("BUTTON", "SELECT", "INPUT"):
                good = info["style"] not in (None, "none") and (info["width"] or 0) >= 2
                print(("ok   " if good else "FAIL ") + "focus is visible on " + info["tag"] + "#" + info["id"] + " " + json.dumps(info))
                if not good:
                    failures.append("focus is not visible")
                next_step()
            elif count >= 40:
                print("FAIL no control got the focus from Tab in 40 presses")
                failures.append("no control focused")
                next_step()
            else:
                press(Gdk.KEY_Tab)
                GLib.timeout_add(80, lambda: one(count + 1) or False)

        view.run_javascript(probe, None, done)

    press(Gdk.KEY_Tab)
    GLib.timeout_add(150, lambda: one(1) or False)


def key_event(kind, keyval):
    ok, keys = keymap.get_entries_for_keyval(keyval)
    e = Gdk.Event.new(kind)
    e.window = view.get_window()
    e.keyval, e.state, e.time = keyval, 0, Gdk.CURRENT_TIME
    e.hardware_keycode = keys[0].keycode if ok and keys else 0
    e.group = keys[0].group if ok and keys else 0
    e.set_device(keyboard)
    view.event(e)


def js(code, then=None):
    def done(v, res):
        r = v.run_javascript_finish(res).get_js_value().to_string()
        if then:
            then(r)
    view.run_javascript(code, None, done)


def held_enter_step(next_step):
    """A held Enter on Approve must not confirm it (the review of PR 424).

    Open a pull request and its Publish dialog through the page, focus Approve,
    and send real GDK events: one key press, then auto-repeat presses with no
    release (a held key), then the release. The page must have sent nothing.
    """
    calls = "(window.__calls || []).filter((c) => c[0] === 'review_onedev_pull_request').length"
    wait = lambda ms, f: GLib.timeout_add(ms, lambda: f() or False)

    def setup3():
        js("document.getElementById('publish-open').click()")
        wait(900, focus_approve)

    def focus_approve():
        js("document.getElementById('publish-approve').focus(); document.activeElement.id")
        wait(200, hold)

    def hold():
        key_event(Gdk.EventType.KEY_PRESS, Gdk.KEY_Return)          # the first press arms
        wait(500, lambda: repeat(0))                                 # the repeats start after a delay

    def repeat(n):
        if n < 15:
            key_event(Gdk.EventType.KEY_PRESS, Gdk.KEY_Return)       # no release: a held key
            wait(33, lambda: repeat(n + 1))
        else:
            key_event(Gdk.EventType.KEY_RELEASE, Gdk.KEY_Return)
            wait(300, read_result)

    def read_result():
        js("JSON.stringify({ calls: " + calls + ", label: document.getElementById('publish-approve').textContent })", finish)

    def finish(r):
        s = json.loads(r)
        good = s["calls"] == 0 and s["label"] == "Press again to approve"
        print(("ok   " if good else "FAIL ") + "a held Enter on Approve arms it and never sends " + r)
        if not good:
            failures.append("held Enter confirms")
        next_step()

    js("document.getElementById('prs-open').click()")
    wait(800, lambda: (js("document.getElementById('prs-server').value = 'https://onedev.example'; document.getElementById('prs-server').dispatchEvent(new Event('change')); document.getElementById('prs-project').value = 'team/app'; document.getElementById('prs-list-button').click()"), wait(900, lambda: (js("document.getElementById('prs-list').querySelector('button').click()"), wait(1600, setup3)))))


def held_enter_github_step(next_step):
    """A held Enter on Publish of a GitHub review with Approve must arm it and
    never send (G-04). The same real GDK events as held_enter_step."""
    calls = "(window.__calls || []).filter((c) => c[0] === 'publish_github_review').length"
    wait = lambda ms, f: GLib.timeout_add(ms, lambda: f() or False)

    def poll(cond, then, left=100):
        """Run `then` when the JavaScript `cond` is true; give up after 100 tries of 50 ms."""
        def got(r):
            if r == "true" or left <= 0:
                then()
            else:
                wait(50, lambda: poll(cond, then, left - 1))
        js("String(Boolean(" + cond + "))", got)

    def open_pr():
        js("document.getElementById('publish').close(); window.__parsedGithub = true; document.getElementById('prs-open').click()")
        poll("document.getElementById('prs').open", paste)

    def paste():
        js("document.getElementById('prs-address').value = 'https://github.com/octo-org/app/pull/12'; document.getElementById('prs-url-form').requestSubmit()")
        poll("!document.getElementById('prs').open && !document.getElementById('publish-open').hidden && document.getElementById('rev-status').textContent.includes('#12')", open_dialog)

    def open_dialog():
        js("document.getElementById('publish-open').click()")
        poll("document.querySelector('#publish-events input[value=approve]')", choose)

    def choose():
        js("document.querySelector('#publish-events input[value=approve]').click(); document.getElementById('publish-send').focus()")
        poll("!document.getElementById('publish-send').disabled && document.activeElement.id === 'publish-send'", hold)

    def hold():
        key_event(Gdk.EventType.KEY_PRESS, Gdk.KEY_Return)          # the first press arms
        wait(500, lambda: repeat(0))                                 # the repeats start after a delay

    def repeat(n):
        if n < 15:
            key_event(Gdk.EventType.KEY_PRESS, Gdk.KEY_Return)       # no release: a held key
            wait(33, lambda: repeat(n + 1))
        else:
            key_event(Gdk.EventType.KEY_RELEASE, Gdk.KEY_Return)
            wait(300, read_result)

    def read_result():
        js("JSON.stringify({ calls: " + calls + ", label: document.getElementById('publish-send').textContent })", finish)

    def finish(r):
        s = json.loads(r)
        good = s["calls"] == 0 and s["label"] == "Press again to approve"
        print(("ok   " if good else "FAIL ") + "a held Enter on Publish with Approve arms it and never sends " + r)
        if not good:
            failures.append("held Enter publishes a GitHub review")
        next_step()

    open_pr()

steps = [
    check("F3 goes to the first change and the live region names it", Gdk.KEY_F3, 0, lambda s: s["line"] == "20" and not s["find"] and s["caret"] == "Head, line 20, modified"),
    check("F3 goes to the next change and the live region names it", Gdk.KEY_F3, 0, lambda s: s["line"] == "34" and not s["find"] and s["caret"] == "Head, line 34, added"),
    check("Shift+F3 goes back", Gdk.KEY_F3, SHIFT, lambda s: s["line"] == "20" and not s["find"]),
    check("Alt+Down goes to the next change", Gdk.KEY_Down, ALT, lambda s: s["line"] == "34"),
    check("Alt+Up goes back", Gdk.KEY_Up, ALT, lambda s: s["line"] == "20"),
    check("Ctrl+F opens the find widget", Gdk.KEY_f, CTRL, lambda s: s["find"]),
    check("Escape closes it", Gdk.KEY_Escape, 0, lambda s: not s["find"]),
    check("Ctrl+G opens the go to line dialog", Gdk.KEY_g, CTRL, lambda s: s["goto"]),
    # A modal dialog owns the keys: with it open, Alt+Down must not move the cursor.
    check("Alt+Down does nothing behind the open dialog", Gdk.KEY_Down, ALT, lambda s: s["goto"] and s["line"] == "20"),
    check("Escape closes the dialog", Gdk.KEY_Escape, 0, lambda s: not s["goto"]),
    check("F6 moves the focus to the other editor", Gdk.KEY_F6, 0, lambda s: s["inLeft"]),
    check("F6 moves it back", Gdk.KEY_F6, 0, lambda s: s["inRight"]),
    # Tab is never a trap: within 40 presses the focus leaves the two editors.
    tab_step,
    focus_step,
    held_enter_step,
    held_enter_github_step,
]


def start():
    focus_in()
    click(880, 160)  # a line of the head editor, before the first change
    GLib.timeout_add(600, lambda: run_next() or False)
    return False


def run_next():
    if not steps:
        print("FAIL: " + ", ".join(failures) if failures else "ok: every key works")
        Gtk.main_quit()
        return
    step = steps.pop(0)
    step(lambda: GLib.timeout_add(100, lambda: run_next() or False))


GLib.timeout_add(5000, start)
GLib.timeout_add(60000, Gtk.main_quit)
Gtk.main()
sys.exit(1 if failures or steps else 0)
