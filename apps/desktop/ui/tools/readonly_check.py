"""Check that the comparison view is read-only and that selection and copy work.

It sends real GDK events to the page in WebKit (with the stub backend of
stub.py, so it is not the app and it does not test the Rust commands):

1. a click on a code line of the editor (the head editor by default, or the base
   editor, or the unified view: see the argument below). The editor must have the focus,
   and it must have no selection yet;
2. the keys x, Y, Backspace and Enter: the text of the editor must not change
   (C-05, Q85). The first check makes this one count: the keys had a target;
3. Ctrl+A: the editor must show a selection, where it had none before;
4. the editor textarea keeps its readonly attribute (assistive technology);
5. Ctrl+C: a copy event must come, and what is put on the clipboard must be the
   text of the editor (read from the event, not from the system clipboard).

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11 or XWayland).

    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    DISPLAY=:0 GDK_BACKEND=x11 python3 tools/readonly_check.py http://127.0.0.1:8765/ [right|left|unified]

It prints each result and exits with 0 when every check passes, 1 otherwise.
"""
import gi, sys, json
gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gtk, WebKit2, GLib, Gdk
from stub import make_stub

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"
# Which editor is checked: the head editor, the base editor or the unified view.
SIDE = sys.argv[2] if len(sys.argv) > 2 else "right"
assert SIDE in ("right", "left", "unified"), "the side is right, left or unified"
CTRL = Gdk.ModifierType.CONTROL_MASK

win = Gtk.OffscreenWindow()
win.set_default_size(1280, 720)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(make_stub("light"), WebKit2.UserContentInjectedFrames.ALL_FRAMES, WebKit2.UserScriptInjectionTime.START, None, None))
view = WebKit2.WebView.new_with_user_content_manager(ucm)
win.add(view)
win.show_all()
view.load_uri(URL)
results = {}


def js(code, key, then=None):
    """Run a script and keep its result, then call `then` (after a short pause)."""
    def done(v, res):
        results[key] = v.run_javascript_finish(res).get_js_value().to_string()
        if then:
            GLib.timeout_add(300, lambda: (then(), False)[1])
    view.run_javascript(code, None, done)


def click(x, y):
    for kind in (Gdk.EventType.BUTTON_PRESS, Gdk.EventType.BUTTON_RELEASE):
        ev = Gdk.Event.new(kind)
        ev.window = view.get_window(); ev.button = 1; ev.x = x; ev.y = y; ev.time = Gdk.CURRENT_TIME
        ev.set_device(Gdk.Display.get_default().get_default_seat().get_pointer())
        view.event(ev)


def key(keyval, state=0):
    keymap = Gdk.Keymap.get_for_display(Gdk.Display.get_default())
    found, entries = keymap.get_entries_for_keyval(keyval)
    for kind in (Gdk.EventType.KEY_PRESS, Gdk.EventType.KEY_RELEASE):
        ev = Gdk.Event.new(kind)
        ev.window = view.get_window(); ev.keyval = keyval; ev.state = state; ev.time = Gdk.CURRENT_TIME
        ev.set_device(Gdk.Display.get_default().get_default_seat().get_keyboard())
        if found:
            ev.hardware_keycode = entries[0].keycode
        view.event(ev)


TEXT = "Array.from(document.querySelectorAll('#" + SIDE + " .view-line')).map(e => e.textContent).join('|')"
FOCUSED = "String(document.activeElement === document.querySelector('#" + SIDE + " textarea'))"
SELECTED = "String(document.querySelectorAll('#" + SIDE + " .selected-text').length)"
# A bubbling listener on the document runs after the handler of the editor, so
# the data that the editor put on the clipboard can be read from the event.
LISTEN = """(() => { window.__copies = []; document.addEventListener('copy', e => {
  window.__copies.push((e.clipboardData && e.clipboardData.getData('text/plain')) || ''); }); return 'ok'; })()"""
COPIED = "JSON.stringify(window.__copies || [])"
# The centre of the first code line of the head editor (not a folded marker row).
LINE = """(() => { const l = Array.from(document.querySelectorAll('#__SIDE__ .view-line'))
  .find(e => e.textContent.includes('value_')); const r = l.getBoundingClientRect();
  return JSON.stringify([r.left + r.width / 2, r.top + r.height / 2]); })()""".replace('__SIDE__', SIDE)


def check():
    failures = []

    def expect(ok, message):
        print(("PASS " if ok else "FAIL ") + message)
        if not ok:
            failures.append(message)

    expect(results.get("focus") == "true", "the click puts the focus in the editor ("+SIDE+")")
    expect(results.get("selected_before") == "0", "there is no selection before select all")
    expect(bool(results.get("before")) and results.get("before") == results.get("after_typing"),
           "typing x, Y, Backspace and Enter does not change the text")
    expect(results.get("selected_after", "0") != "0", "Ctrl+A shows a selection")
    expect(results.get("readonly") == "true", "the editor textarea keeps its readonly attribute")
    copies = json.loads(results.get("copied", "[]"))
    expect(len(copies) >= 1, "Ctrl+C gives a copy event")
    expect(any("value_17" in c and "value_33" in c for c in copies),
           "the copy event carries the text of the editor")
    print(json.dumps({k: v[:50] for k, v in results.items()}))
    sys.exit(1 if failures else 0)


def step_copy():
    key(Gdk.KEY_c, CTRL)
    GLib.timeout_add(700, lambda: (js(COPIED, "copied", check), False)[1])


def step_select_all():
    key(Gdk.KEY_a, CTRL)
    GLib.timeout_add(500, lambda: (js(SELECTED, "selected_after",
        lambda: js("String(document.querySelector('#" + SIDE + " textarea').hasAttribute('readonly'))", "readonly",
            lambda: js(LISTEN, "listen", step_copy))), False)[1])


def step_type():
    for k in (Gdk.KEY_x, Gdk.KEY_Y, Gdk.KEY_BackSpace, Gdk.KEY_Return):
        key(k)
    GLib.timeout_add(500, lambda: (js(TEXT, "after_typing", step_select_all), False)[1])


def step_clicked():
    js(FOCUSED, "focus", lambda: js(SELECTED, "selected_before", lambda: js(TEXT, "before", step_type)))


def step_click(tries=[0]):
    # Wait until the editor has drawn a code line, then click on it.
    tries[0] += 1
    def got(*_):
        pass
    def done(v, res):
        value = v.run_javascript_finish(res).get_js_value().to_string()
        if value == "null" or value == "undefined" or not value.startswith("["):
            if tries[0] > 60:
                print("FAIL the page did not draw a code line")
                sys.exit(1)
            GLib.timeout_add(250, lambda: (step_click(), False)[1])
            return
        x, y = json.loads(value)
        click(x, y)
        GLib.timeout_add(500, lambda: (step_clicked(), False)[1])
    view.run_javascript("(() => { try { return " + LINE.strip() + "; } catch (e) { return 'null'; } })()", None, done)


def start():
    if SIDE == "unified":
        # Show the unified view first, as the person does with the button.
        view.run_javascript("document.getElementById('view-mode').click()", None, None)
        GLib.timeout_add(1500, lambda: (step_click(), False)[1])
    else:
        step_click()


GLib.timeout_add(1500, lambda: (start(), False)[1])
GLib.timeout_add(40000, lambda: (print("FAIL timed out"), sys.exit(1)))
Gtk.main()
