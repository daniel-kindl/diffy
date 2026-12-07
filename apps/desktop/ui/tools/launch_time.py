"""Time the start of Diffy in the real window (a developer tool, issue 153).

Each run starts a new Diffy process and polls the accessibility tree (AT-SPI)
of the desktop. It records two times from the exec:

- window_ms: the app is in the AT-SPI tree, so its window exists.
- tab_ms: the page shows a tab whose name has TAB_TEXT. Rust has read the
  inputs, and the page has drawn its tabs. The Monaco paint of the diff is not
  in it: Monaco hides its lines from AT-SPI.

The poll asks the app through AT-SPI, so it costs the app a little time. The
times are an upper bound.

Each run uses its own data folder (XDG_DATA_HOME, XDG_CONFIG_HOME and
XDG_CACHE_HOME under DATA), so it never touches the Diffy data of the user.
Close every Diffy window first: a running Diffy would get the inputs of the
second process (single instance), and the run would time the wrong window.

Needs a desktop session with AT-SPI and PyGObject with Atspi 2.0.

    cargo build --release -p diffy-desktop --features tauri/custom-protocol
    python3 tools/launch_time.py <binary> <runs> <TAB_TEXT> <diffy arguments>...

    # two files: the tab is named "left.txt ↔ right.txt"
    python3 tools/launch_time.py ../../../target/release/diffy-desktop 20 '↔' a.txt b.txt
    # a repository: the tab has the name of its folder
    python3 tools/launch_time.py ../../../target/release/diffy-desktop 20 app /path/to/app

Environment: DATA (the data folder, default a new temporary folder), FRESH=1
(delete the data folder before each run, so each run is a first start), POLL
(seconds between two polls, default 0.01), OUT (a JSON file for the runs).
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

if len(sys.argv) < 5:
    sys.exit(__doc__)
binary, runs, tab_text, args = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4:]
data = os.environ.get("DATA") or tempfile.mkdtemp(prefix="diffy-launch-")
fresh = os.environ.get("FRESH") == "1"
poll = float(os.environ.get("POLL", "0.01"))
env = dict(
    os.environ,
    XDG_DATA_HOME=os.path.join(data, "data"),
    XDG_CONFIG_HOME=os.path.join(data, "config"),
    XDG_CACHE_HOME=os.path.join(data, "cache"),
)


def find_app(pid):
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        try:
            if app and app.get_process_id() == pid:
                return app
        except Exception:
            pass
    return None


def find_tab(node, depth=0):
    """The name of the first page tab with TAB_TEXT. The tab list is near the
    top of the page, so the search stays in the first 12 children of each
    node, 12 levels deep."""
    if depth > 12:
        return None
    try:
        if node.get_role_name() == "page tab" and tab_text in (node.get_name() or ""):
            return node.get_name()
        for i in range(min(node.get_child_count(), 12)):
            child = node.get_child_at_index(i)
            found = child and find_tab(child, depth + 1)
            if found:
                return found
    except Exception:
        return None
    return None


def nearest_rank(values, percent):
    ordered = sorted(values)
    return ordered[max(0, -(-percent * len(ordered) // 100) - 1)]


results = []
for n in range(runs):
    if fresh:
        shutil.rmtree(data, ignore_errors=True)
    start = time.monotonic()
    proc = subprocess.Popen([binary, *args], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = tab = None
    while time.monotonic() - start < 30:
        app = find_app(proc.pid)
        if app and window is None:
            window = time.monotonic() - start
        if app and find_tab(app):
            tab = time.monotonic() - start
            break
        time.sleep(poll)
    proc.terminate()
    proc.wait(10)
    row = {
        "run": n + 1,
        "window_ms": round(window * 1000) if window is not None else None,
        "tab_ms": round(tab * 1000) if tab is not None else None,
    }
    results.append(row)
    print(json.dumps(row), flush=True)
    time.sleep(1.5)

for key in ("window_ms", "tab_ms"):
    values = [r[key] for r in results if r[key] is not None]
    if not values:
        print(json.dumps({key: None, "runs": runs}))
        continue
    print(json.dumps({
        key: {
            "runs": runs,
            "found": len(values),
            "median": nearest_rank(values, 50),
            "p95": nearest_rank(values, 95),
            "max": max(values),
        }
    }))
if os.environ.get("OUT"):
    with open(os.environ["OUT"], "w") as f:
        json.dump(results, f)
