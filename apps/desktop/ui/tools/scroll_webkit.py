"""Measure the smoothness of scrolling in WebKitGTK, in a real window (a developer tool).

This is scroll_check.mjs for the engine of the Linux app (spec section 18: 60
FPS normal scrolling). It shows the built page with the stub backend
(tools/stub.py) in a GTK window on the desktop, with a comparison of 20,000
lines and a change in every 20th line, folds nothing, and sends the head editor
one wheel notch every 16 ms for 4 s as GDK scroll events. The page records the
time of every animation frame. It prints one JSON line with the frames per
second and the longest frames.

It is WebKitGTK 4.1 in a GTK 3 window, as the app uses, but not the app: the
stub stands in for Rust. It opens a window on the desktop for about 15 s.

Needs PyGObject with GTK 3 and WebKit2 4.1, and a display.
    npm run build
    (cd dist && python3 -m http.server 8765 --bind 127.0.0.1) &
    python3 tools/scroll_webkit.py http://127.0.0.1:8765/

It exits with 0 when the editor scrolled, the median frame is 17 ms or less
(60 FPS) and no frame is longer than 100 ms, and with 1 otherwise.
"""
import json
import math
import os
import sys
import time

import gi

gi.require_version('Gdk', '3.0'); gi.require_version('Gtk', '3.0'); gi.require_version('WebKit2', '4.1')
from gi.repository import Gdk, GLib, Gtk, WebKit2

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from stub import make_stub

URL = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:8765/"
LINES = int(os.environ.get("LINES", "20000"))

win = Gtk.Window(title="Diffy scroll check")
win.set_default_size(1280, 720)
ucm = WebKit2.UserContentManager()
ucm.add_script(WebKit2.UserScript(f"window.__big = {LINES};\n" + make_stub("light"),
                                  WebKit2.UserContentInjectedFrames.ALL_FRAMES,
                                  WebKit2.UserScriptInjectionTime.START, None, None))
view = WebKit2.WebView.new_with_user_content_manager(ucm)
win.add(view)
win.show_all()
view.load_uri(URL)
pointer = Gdk.Display.get_default().get_default_seat().get_pointer()
result = {}


def js(code, then=None):
    def done(v, res):
        r = v.run_javascript_finish(res).get_js_value().to_string()
        if then:
            then(r)
    view.run_javascript(code, None, done)


FIRST_LINE = "(() => { const n = document.querySelector('#right .margin-view-overlays .line-numbers'); return String(n ? Number(n.textContent) : 0); })()"

START = r"""(() => {
  const button = document.getElementById('collapse-mode');
  if (button.textContent.includes('collapsed')) button.click();
  return 'ok';
})()"""

RECORD = r"""(() => {
  window.__frames = [];
  window.__recording = true;
  const frame = (t) => { window.__frames.push(t); if (window.__recording) requestAnimationFrame(frame); };
  requestAnimationFrame(frame);
  return 'ok';
})()"""


def notch():
    """One wheel notch down over the head editor, as a mouse wheel gives it."""
    e = Gdk.Event.new(Gdk.EventType.SCROLL)
    e.window = view.get_window()
    e.x, e.y, e.time = 900.0, 400.0, Gtk.get_current_event_time()
    e.direction = Gdk.ScrollDirection.DOWN
    e.set_device(pointer)
    view.event(e)


def scroll(_=None):
    start = time.monotonic()

    def tick():
        if time.monotonic() - start >= 4.0:
            js("window.__recording = false; 'ok'", lambda _: GLib.timeout_add(200, finish))
            return False
        notch()
        return True
    GLib.timeout_add(16, tick)


def finish():
    def got_frames(raw):
        times = json.loads(raw)
        deltas = sorted(b - a for a, b in zip(times, times[1:]))

        def at(q):
            return deltas[min(len(deltas) - 1, math.ceil(len(deltas) * q) - 1)]
        result.update(
            case=f"scroll a comparison of {LINES} lines in WebKitGTK",
            frames=len(times),
            seconds=round((times[-1] - times[0]) / 1000, 2),
            fps=round(1000 / (sum(deltas) / len(deltas)), 1),
            median_ms=round(at(0.5), 1),
            p95_ms=round(at(0.95), 1),
            max_ms=round(deltas[-1], 1),
            over_33_ms=sum(1 for d in deltas if d > 33.4),
            over_100_ms=sum(1 for d in deltas if d > 100),
            webkit=f"{WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}",
        )
        js(FIRST_LINE, got_line)

    def got_line(raw):
        result["to_line"] = int(raw)
        Gtk.main_quit()
    js("JSON.stringify(window.__frames)", got_frames)
    return False


def record(_=None):
    # The first line just before the first notch, as scroll_check.mjs reads it.
    def got(raw):
        result.update(scrolled_from_line=int(raw))
        js(RECORD, scroll)
    js(FIRST_LINE, got)
    return False


def begin():
    js(START, lambda _: GLib.timeout_add(3000, record))
    return False


def give_up():
    result["timeout"] = True
    Gtk.main_quit()
    return False


GLib.timeout_add(4000, begin)
GLib.timeout_add(60000, give_up)
Gtk.main()

print(json.dumps(result))
if result.get("timeout"):
    print("FAIL the page did not answer in 60 s")
    sys.exit(1)
scrolled = result.get("to_line", 0) > result.get("scrolled_from_line", 0) + 100
if not scrolled:
    print("FAIL the editor did not scroll")
sys.exit(0 if scrolled and result.get("median_ms", 99) <= 17 and result.get("over_100_ms", 1) == 0 else 1)
