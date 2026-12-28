"""Time two actions in the real Diffy window through AT-SPI (a developer tool).

Spec section 18 has a target for the settled live refresh and for the cancel
acknowledgement. This tool measures both in the app window, not in a stub.

    python3 tools/window_time.py live <binary> <repository> <runs>

opens `small.txt` of the repository (at least 5 lines), then writes a new line
5 to it on disk in each run and records the time until the After editor shows that line. The
repository must have `small.txt` as a changed file. The tool writes the file
back to its first text at the end.

    python3 tools/window_time.py switch <binary> <repository> <runs>

clicks `big.txt` of the repository, waits 2 s, clicks `small.txt` and records
the time until the page shows `small.txt` (at most 120 s). Use the 50 MB pair of
`proc_sample.py pair` as `big.txt`.

Each run of `switch`, and each series of `live`, starts the binary with its own
data folder, never the Diffy data of the user. Each poll reads the
accessibility tree again (about 70 ms), so a time is an upper bound. The time
ends when the accessible text shows the change, not when Monaco paints it. It
needs a desktop session with AT-SPI, as `launch_time.py` does. Close other
Diffy windows first. The tool deletes its data folders at the end.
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

SMALL = "Modified, small.txt"
DATA_FOLDERS = []
BIG = "Modified, big.txt"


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


def read(app):
    """The file buttons, the After editor and the texts of the status regions."""
    found = {"buttons": {}, "head": None, "status": []}

    def walk(node, depth):
        if depth > 25:
            return
        try:
            role, name = node.get_role_name(), node.get_name() or ""
            if role == "button" and name.startswith("Modified,"):
                found["buttons"][name] = node
            elif role == "entry" and name == "After":
                found["head"] = node
            elif role == "status bar":
                found["status"].append(text(node))
            for i in range(min(node.get_child_count(), 40)):
                walk(node.get_child_at_index(i), depth + 1)
        except Exception:
            pass

    if app:
        walk(app, 0)
    return found


def text(node):
    try:
        return Atspi.Text.get_text(node, 0, 200)
    except Exception:
        return ""


def start(binary, repo):
    data = tempfile.mkdtemp(prefix="diffy-window-time-")
    DATA_FOLDERS.append(data)
    env = dict(
        os.environ,
        XDG_DATA_HOME=os.path.join(data, "data"),
        XDG_CONFIG_HOME=os.path.join(data, "config"),
        XDG_CACHE_HOME=os.path.join(data, "cache"),
    )
    proc = subprocess.Popen([binary, repo], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        time.sleep(0.1)
        found = read(find_app(proc.pid))
        if SMALL in found["buttons"]:
            return proc, found
    stop(proc)
    sys.exit("the window shows no small.txt within 30 s")


def stop(proc):
    proc.terminate()
    try:
        proc.wait(10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait()


def wait_for(proc, check, limit):
    begin = time.monotonic()
    while time.monotonic() - begin < limit:
        if check(read(find_app(proc.pid))):
            return round((time.monotonic() - begin) * 1000)
        time.sleep(0.01)
    return None


def live(binary, repo, runs):
    path = os.path.join(repo, "small.txt")
    with open(path) as f:
        first = f.read()
    lines = first.splitlines(keepends=True)
    proc, found = start(binary, repo)
    times = []
    try:
        found["buttons"][SMALL].do_action(0)
        time.sleep(3)
        for n in range(runs):
            token = f"live{n}x"
            lines[4] = token + "\n"
            with open(path, "w") as f:
                f.writelines(lines)
            ms = wait_for(proc, lambda r, t=token: r["head"] is not None and t in text(r["head"]), 10)
            times.append(ms)
            print(json.dumps({"run": n + 1, "settled_ms": ms}), flush=True)
            time.sleep(1.5)
    finally:
        stop(proc)
        with open(path, "w") as f:
            f.write(first)
    summary(times, "settled_ms")


def switch(binary, repo, runs):
    times = []
    for n in range(runs):
        proc, found = start(binary, repo)
        try:
            found["buttons"][BIG].do_action(0)
            time.sleep(2)
            busy = any(s.startswith("Comparing") for s in read(find_app(proc.pid))["status"])
            found["buttons"][SMALL].do_action(0)
            ms = wait_for(proc, lambda r: any(s.startswith("HEAD:small.txt") for s in r["status"]), 120)
        finally:
            stop(proc)
        times.append(ms)
        print(json.dumps({"run": n + 1, "comparing_at_click": busy, "switch_ms": ms}), flush=True)
    summary(times, "switch_ms")


def summary(times, key):
    done = sorted(t for t in times if t is not None)
    print(
        json.dumps(
            {
                "runs": len(times),
                "failed": len(times) - len(done),
                f"median_{key}": done[len(done) // 2] if done else None,
                f"max_{key}": done[-1] if done else None,
            }
        )
    )
    if len(done) < len(times):
        sys.exit(1)


if __name__ == "__main__":
    if len(sys.argv) != 5 or sys.argv[1] not in ("live", "switch"):
        sys.exit(__doc__)
    try:
        {"live": live, "switch": switch}[sys.argv[1]](sys.argv[2], sys.argv[3], int(sys.argv[4]))
    finally:
        for folder in DATA_FOLDERS:
            shutil.rmtree(folder, ignore_errors=True)
