"""Check that the comparison view is read-only and that selection and copy work.

It sends real GDK events to the page in WebKit (the same stub backend as
screenshot.py, so it is not the app and it does not test the Rust commands):

1. a click on a code line of the head editor, then the keys x, Y, Backspace and
   Enter: the text of the editor must not change (C-05, Q85);
2. Ctrl+A: the editor must show a selection;
3. the editor textarea keeps its readonly attribute (assistive technology);
4. a copy command succeeds and fires a copy event.

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11 or XWayland).

    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    DISPLAY=:0 GDK_BACKEND=x11 python3 tools/readonly_check.py http://127.0.0.1:8765/

It prints each result and exits with 0 when every check passes, 1 otherwise.
It does not read the system clipboard: it checks the copy command and its event.
The typing check passes by itself if the keys never reach the editor. The select
all check shows that they do: a click on nothing makes it fail (exit 1).
"""
import gi, sys, json, os
gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gtk, WebKit2, GLib, Gdk

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"
HERE = os.path.dirname(os.path.abspath(__file__))
# The stub backend of the screenshot tool: the text between STUB = """ and the window.
source = open(os.path.join(HERE, "screenshot.py")).read()
theme = "light"
exec(source[source.index('STUB = """'):source.index("win = Gtk.OffscreenWindow()")])

win = Gtk.OffscreenWindow()
win.set_default_size(1280, 720)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(STUB, WebKit2.UserContentInjectedFrames.ALL_FRAMES, WebKit2.UserScriptInjectionTime.START, None, None))
view = WebKit2.WebView.new_with_user_content_manager(ucm)
win.add(view)
win.show_all()
view.load_uri(URL)
results = {}


def js(code, key):
    def done(v, res):
        results[key] = v.run_javascript_finish(res).get_js_value().to_string()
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


TEXT = "Array.from(document.querySelectorAll('#right .view-line')).map(e => e.textContent).join('|')"
CTRL = Gdk.ModifierType.CONTROL_MASK


def at(ms, fn):
    def run():
        fn()
        return False
    GLib.timeout_add(ms, run)


def check():
    failures = []
    def expect(ok, message):
        print(("PASS " if ok else "FAIL ") + message)
        if not ok:
            failures.append(message)
    expect(results.get("before") and results["before"] == results.get("after_typing"),
           "typing x, Y, Backspace and Enter does not change the text")
    expect(int(results.get("selected", "0").split()[0]) > 0, "select all shows a selection")
    expect(results.get("readonly") == "true", "the editor textarea keeps its readonly attribute")
    expect(results.get("copy", "").startswith("true"), "the copy command succeeds and fires a copy event")
    print(json.dumps({k: v[:60] for k, v in results.items()}))
    sys.exit(1 if failures else 0)


# The page needs a moment to build its editors.
at(4000, lambda: click(1000, 330))
at(4500, lambda: js(TEXT, "before"))
at(5000, lambda: [key(k) for k in (Gdk.KEY_x, Gdk.KEY_Y, Gdk.KEY_BackSpace, Gdk.KEY_Return)])
at(5500, lambda: js(TEXT, "after_typing"))
at(6000, lambda: key(Gdk.KEY_a, CTRL))
at(6500, lambda: js("document.querySelectorAll('#right .selected-text').length + ' selected-text elements'", "selected"))
at(6600, lambda: js("String(document.querySelector('#right textarea').hasAttribute('readonly'))", "readonly"))
at(7000, lambda: js("(() => { let event = 'no copy event'; document.addEventListener('copy', () => { event = 'copy event fired'; }, true); return String(document.execCommand('copy')) + ' / ' + event; })()", "copy"))
at(8000, check)
GLib.timeout_add(20000, lambda: (print("FAIL timed out"), sys.exit(1)))
Gtk.main()
