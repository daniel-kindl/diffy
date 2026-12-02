"""Check that a refresh keeps the place of the person (a developer tool, L-04).

The page is loaded in WebKit with the stub backend (tools/stub.py). The tool
puts the cursor on a line, then selects text with a real mouse drag (a synthetic
DOM event does not drive Monaco), fires the refresh that a file change gives
(window.__fire()), and compares what the editor shows before and after: the
cursor row, and the rows and widths of the selection. It exits with 1 when the
refresh lost the cursor or the selection.

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display (X11, XWayland or Xvfb).

    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    GDK_BACKEND=x11 python3 tools/memory_check.py http://127.0.0.1:8765/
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
# Where the first changed line of the stub shows in the head editor (x, y) when
# the page has loaded, and the drag to the lower right.
START = (880, 227)
DRAG = [(START[0] + i * 25, START[1] + i * 5) for i in range(1, 9)]

# The selection rectangles and the cursors of the editors, as a JSON string.
STATE = """(() => {
  const r = (e) => e.getBoundingClientRect();
  const selected = [...document.querySelectorAll('.selected-text')].map((e) => [r(e).top, r(e).width]);
  const cursors = [...document.querySelectorAll('.cursors-layer .cursor')].map((e) => [r(e).left, r(e).top]);
  return JSON.stringify({ selected, cursors });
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
pointer = Gdk.Display.get_default().get_default_seat().get_pointer()
result = {"exit": 1, "before": None, "after": None}


def mouse(kind, x, y):
    event = Gdk.Event.new(kind)
    event.window = view.get_window()
    event.x, event.y = x, y
    event.time = Gdk.CURRENT_TIME
    event.set_device(pointer)
    if kind == Gdk.EventType.MOTION_NOTIFY:
        event.state = Gdk.ModifierType.BUTTON1_MASK
    else:
        event.button = 1
    view.event(event)


def read(then):
    def done(v, res):
        then(json.loads(v.run_javascript_finish(res).get_js_value().to_string()))
    view.run_javascript(STATE, None, done)


def normalized(state):
    """The state without the page offset: the header can wrap differently after a load."""
    rects = state["selected"] + state["cursors"]
    top = min([t for t, _ in state["selected"]] + [c[1] for c in state["cursors"]] or [0])
    return {
        "selected": sorted((round(t - top), round(w)) for t, w in state["selected"]),
        "cursors": sorted((round(x), round(y - top)) for x, y in state["cursors"]),
    }


def select():
    mouse(Gdk.EventType.BUTTON_PRESS, *START)
    for point in DRAG:
        mouse(Gdk.EventType.MOTION_NOTIFY, *point)
    mouse(Gdk.EventType.BUTTON_RELEASE, *DRAG[-1])
    GLib.timeout_add(800, before)
    return False


def before():
    def got(state):
        result["before"] = state
        view.run_javascript("window.__fire()", None, None)
        GLib.timeout_add(3000, after)
    read(got)
    return False


def after():
    def got(state):
        result["after"] = state
        b, a = result["before"], state
        print("before:", json.dumps(normalized(b)))
        print("after: ", json.dumps(normalized(a)))
        if not b["selected"]:
            print("FAIL: the drag selected nothing, so the check did not run")
        elif normalized(b) != normalized(a):
            print("FAIL: the refresh did not keep the cursor and the selection")
        else:
            print("ok: the cursor and the selection stay after a refresh")
            result["exit"] = 0
        Gtk.main_quit()
    read(got)
    return False


GLib.timeout_add(5000, select)
GLib.timeout_add(40000, Gtk.main_quit)
Gtk.main()
sys.exit(result["exit"])
