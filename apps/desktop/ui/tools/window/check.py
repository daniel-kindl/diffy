"""Drive the core jobs of Diffy in its real window. window.sh runs this file in
its container: it needs Xvfb, openbox, xdotool and AT-SPI.

    python3 check.py <app> <folder for the evidence of a failure>

It uses the accessibility tree, as a screen reader does, and the keyboard. Each
wait ends after LIMIT seconds, and a failed check does not stop the others.
"""
import os
import shutil
import signal
import subprocess
import struct
import sys
import tempfile
import time
import zlib

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

LIMIT = 10
APP, OUT = sys.argv[1], sys.argv[2]
WORK = tempfile.mkdtemp(prefix="diffy-window-")
HOME = os.path.join(WORK, "home")
LOG = os.path.join(HOME, ".local/share/dev.diffy.app/diffy.log")
failed = []


def path(name):
    return os.path.join(WORK, name)


def write(name, text):
    os.makedirs(os.path.dirname(path(name)), exist_ok=True)
    with open(path(name), "w") as f:
        f.write(text)


def read(file):
    """The text of a file, or nothing when there is no file yet."""
    try:
        with open(file) as f:
            return f.read()
    except FileNotFoundError:
        return ""


def write_png(name, size, color):
    """A square image of one color."""
    pixels = (b"\0" + bytes(color) * size) * size
    raw = b"\x89PNG\r\n\x1a\n"
    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    for kind, data in ((b"IHDR", header), (b"IDAT", zlib.compress(pixels)), (b"IEND", b"")):
        raw += struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    with open(path(name), "wb") as f:
        f.write(raw)


def git(*args):
    subprocess.run(["git", "-C", path("repo"), *args], check=True, stdout=subprocess.DEVNULL)


def fixtures():
    """A repository with a changed, a new, a deleted and a binary file, an image, and two folders."""
    write("home/.local/share/dev.diffy.app/diffy.toml", "[app]\ncheck_updates = false\n")  # No network.
    lines = [f"line {n}\n" for n in range(1, 61)]
    write("repo/changed.txt", "".join(lines))
    write("repo/deleted.txt", "gone\n")
    write("repo/blob.bin", "\0a")
    write_png("repo/logo.png", 64, (200, 0, 0))
    git("init", "-q", "-b", "main")
    git("config", "user.name", "t")
    git("config", "user.email", "t@example.com")
    git("add", ".")
    git("commit", "-qm", "first")
    write("repo/since.txt", "since\n")
    git("add", ".")
    git("commit", "-qm", "second")
    lines[29] = "another line\n"
    write("repo/changed.txt", "".join(lines))
    write("repo/new.txt", "new\n")
    write("repo/blob.bin", "\0b")
    write_png("repo/logo.png", 96, (0, 0, 200))
    os.remove(path("repo/deleted.txt"))
    for side, text in (("old", "a\n"), ("new", "b\n")):
        write(f"{side}/same.txt", "same\n")
        write(f"{side}/differs.txt", text)
    write("old/only-old.txt", "x\n")
    os.symlink(path("repo"), path("home/repo"))  # For the dialog, which starts at home.
    # The stand-in for the browser and the file manager writes down what it gets.
    write("bin/xdg-open", f'#!/bin/sh\nenv > "{path("opened")}.new"\necho "TARGET=$1" >> "{path("opened")}.new"\nmv "{path("opened")}.new" "{path("opened")}"\n')
    os.chmod(path("bin/xdg-open"), 0o755)


# The accessibility tree.


def nodes():
    """Each node of the window that shows, with its role, its name and its text."""

    def walk(node, depth):
        if node is None or depth > 60:
            return
        try:
            if node.get_state_set().contains(Atspi.StateType.VISIBLE):
                yield node, node.get_role_name(), (node.get_name() or "").strip()
            children = [node.get_child_at_index(i) for i in range(min(node.get_child_count(), 500))]
        except Exception:  # The page replaced the node during the walk.
            return
        for child in children:
            yield from walk(child, depth + 1)

    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        try:
            app = desktop.get_child_at_index(i)
            ours = app and "diffy" in (app.get_name() or "").lower()
        except Exception:  # The app ended during the look.
            continue
        if ours:
            yield from walk(app, 0)


def text(node):
    try:
        return Atspi.Text.get_text(node, 0, -1) or ""
    except Exception:
        return ""


def named(name, role=None):
    """The first node whose name starts with `name`."""
    for node, its_role, its_name in nodes():
        if its_name.startswith(name) and role in (None, its_role):
            return node
    return None


def says(words):
    """Whether a text of the page, such as a status, has these words."""
    return any(words in text(node) for node, _, _ in nodes())


def shows(node, color):
    """Whether the middle of the node has this color on the screen."""
    box = node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
    place = f"1x1+{box.x + box.width // 2}+{box.y + box.height // 2}"
    crop = ["import", "-window", "root", "-crop", place, "-depth", "8", "txt:-"]
    return color in subprocess.run(crop, capture_output=True, text=True).stdout


def wait(check, limit=LIMIT):
    """The first true answer of `check`, or its last answer at the time limit."""
    end = time.monotonic() + limit
    while True:
        answer = check()
        if answer or time.monotonic() > end:
            return answer
        time.sleep(0.1)


def gone(name):
    """Whether the name is away. One look can miss a node that the page replaces."""

    def away():
        for _ in range(3):
            if named(name):
                return False
            time.sleep(0.1)
        return True

    return wait(away)


def need(name, role=None):
    node = wait(lambda: named(name, role))
    if not node:
        raise AssertionError(f"the window has no {role or 'element'} {name!r}")
    return node


def click(name, role=None):
    need(name, role).do_action(0)


def focus(name, role=None):
    need(name, role).grab_focus()
    time.sleep(0.2)


def key(*keys):
    subprocess.run(["xdotool", "key", *keys], check=True)
    time.sleep(0.2)


def type_text(words):
    subprocess.run(["xdotool", "type", "--delay", "20", words], check=True)
    time.sleep(0.2)


def menu(item):
    """Open the menu of the bar and select an item with the keyboard and the tree."""
    focus("Menu")
    key("space")
    click(item)


def choose_version(side, words):
    """Open the picker of a side with the keyboard, type and take the first version."""
    # The name of the button has the version too: "Before Last commit".
    focus(f"{side} ")
    key("space")
    need(f"{side}: branch, tag or commit")
    type_text(words)
    time.sleep(0.3)
    key("Return")
    expect(gone(f"{side}: branch, tag or commit"), "the picker does not close")


# The app.


def start(*args):
    """Start the app and wait for its window. A second start ends by itself."""
    env = dict(os.environ, HOME=HOME, APPIMAGE_EXTRACT_AND_RUN="1", PATH=path("bin") + ":" + os.environ["PATH"])
    with open(os.path.join(OUT, "app.log"), "a") as log:
        process = subprocess.Popen([APP, *args], cwd=WORK, env=env, stdout=log, stderr=log, start_new_session=True)
    # Let the page start before the first look at the tree. A look each 0.1 s while WebKit connects
    # its accessibility can block WebKit: the window then stays empty (5 of 9 starts).
    subprocess.run(["timeout", str(LIMIT), "xdotool", "search", "--sync", "--name", "^Diffy"], stdout=subprocess.DEVNULL)
    time.sleep(2)
    need("Menu")
    # The window needs the focus of the display for the keyboard.
    windows = subprocess.run(["xdotool", "search", "--name", "^Diffy"], capture_output=True, text=True).stdout.split()
    subprocess.run(["xdotool", "windowactivate", windows[-1]], stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    return process


def stop(process):
    """End the app. An AppImage is a parent with the app as its child: end both."""
    os.killpg(process.pid, signal.SIGTERM)
    process.wait(LIMIT)
    expect(gone("Menu"), "the app does not stop")


def fail(title, error):
    """Report a failure and keep its evidence: a screenshot and the tree."""
    failed.append(title)
    print(f"FAIL {title}: {error or type(error).__name__}", flush=True)
    name = os.path.join(OUT, f"{len(failed)}-{title.replace(' ', '-')}")
    subprocess.run(["import", "-window", "root", f"{name}.png"])
    with open(f"{name}.txt", "w") as f:
        f.writelines(f"{role} {its!r} {text(node)[:200]!r}\n" for node, role, its in nodes())


def check(title):
    """Run a check now. A failure keeps its evidence and lets the next one run."""

    def run(job):
        begin = time.monotonic()
        try:
            job()
            print(f"PASS {title} ({time.monotonic() - begin:.1f} s)", flush=True)
        except Exception as e:
            fail(title, e)
        key("Escape")

    return run


def expect(answer, words):
    if not answer:
        raise AssertionError(words)


def jobs():
    app = start(path("repo"))

    @check("a repository lists its changed files")
    def _():
        for name in ("Modified, changed.txt", "Deleted, deleted.txt", "Added, new.txt"):
            need(name)

    @check("a changed file opens with both sides")
    def _():
        click("Modified, changed.txt")
        expect(wait(lambda: says("HEAD:changed.txt")), "the status does not name the file")
        expect(wait(lambda: says("line 30")), "the old line does not show")
        expect(wait(lambda: says("another line")), "the new line does not show")

    @check("a fold opens step by step beside its change")
    def _():
        # The caret goes to the change, over its 3 lines of context, to the fold.
        key("F3")
        expect(wait(lambda: says("26 unchanged lines")), "the lines before the change are not folded")
        key("Up", "Up", "Up", "Up", "Return")
        expect(wait(lambda: says("6 unchanged lines") and not says("26 unchanged lines")), "the fold does not open by 20 lines")
        expect(says("another line"), "the change does not stay in the window")

    @check("a binary file has a notice")
    def _():
        click("Modified, blob.bin")
        expect(wait(lambda: says("This is a binary file, so it has no text to show.")), "there is no notice")
        click("Modified, changed.txt")
        expect(wait(lambda: says("another line")), "the text does not come back")

    @check("an image shows both versions")
    def _():
        click("Modified, logo.png")
        expect(wait(lambda: says("Before: 64 × 64 pixels")), "the size of the base image does not show")
        expect(wait(lambda: says("After: 96 × 96 pixels")), "the size of the head image does not show")
        for name, color in (("Before image", "#C80000"), ("After image", "#0000C8")):
            expect(wait(lambda: shows(need(name), color)), f"the {name} does not show its color")
        write_png("repo/logo.png", 32, (0, 200, 0))
        expect(wait(lambda: says("After: 32 × 32 pixels")), "the size does not follow the file")
        expect(wait(lambda: shows(need("After image"), "#00C800")), "the image does not follow the file")
        click("Modified, changed.txt")
        expect(wait(lambda: says("another line")), "the text does not come back")

    @check("the list follows the worktree")
    def _():
        write("repo/live.txt", "live\n")
        need("Added, live.txt")

    @check("a finding and a reviewed file are kept")
    def _():
        need("Modified, changed.txt, 1 added, 1 removed")
        expect(wait(lambda: says("0 of ")), "the progress does not show")
        key("alt+r")
        # The reviewed files are folded away at first.
        click("Reviewed, 1 file")
        need("Modified, changed.txt, reviewed")
        # The next change is line 30. The selection has it and line 31.
        key("F3")
        key("shift+Down", "shift+Down")
        menu("Add finding")
        # The form below the line has the focus.
        need("Notes")
        time.sleep(0.3)
        type_text("check this")
        click("Save finding")
        need("Finding, lines 30–31")
        expect(wait(lambda: says("check this")), "the card does not show the notes")

    @check("a mark goes away, and one button marks the file and opens the next")
    def _():
        key("alt+r")
        expect(gone("Modified, changed.txt, reviewed"), "the mark stays")
        click("Mark reviewed")
        need("Modified, changed.txt, reviewed")
        expect(wait(lambda: not says("another line")), "no other file opens")

    @check("a finding in the list leads to its lines")
    def _():
        click("Findings", "page tab")
        click("Major Lines 30–31")
        expect(wait(lambda: says("another line")), "the file of the finding does not open")
        need("Finding, lines 30–31")
        click("Files", "page tab")

    @check("the findings reach the clipboard")
    def _():
        click("Findings", "page tab")
        click("Copy findings")
        expect(wait(lambda: says("Copied to the clipboard.")), "the page does not say that it copied")
        click("Files", "page tab")
        # The clipboard of the display, not the one that a test stands in for.
        focus("Search")
        key("ctrl+v")
        # The card of the finding has the same words, so only the text of the field counts.
        pasted = wait(lambda: "check this" in text(need("Search")))
        expect(pasted, "the clipboard does not have the finding")
        key("ctrl+a", "BackSpace")
        need("Modified, changed.txt, reviewed")

    @check("a reviewed file that is not open loses its mark when it changes")
    def _():
        click("Added, new.txt")
        expect(wait(lambda: says("new.txt")), "the other file does not open")
        reviewed = read(path("repo/changed.txt"))
        write("repo/changed.txt", reviewed + "one more line\n")
        expect(gone("Modified, changed.txt, reviewed"), "the mark stays")
        write("repo/changed.txt", reviewed)
        need("Modified, changed.txt, reviewed")
        click("Modified, changed.txt")
        expect(wait(lambda: says("another line")), "the text does not come back")

    @check("a report is saved")
    def _():
        click("Findings", "page tab")
        focus("Export")
        key("space")
        click("Markdown")
        time.sleep(1.5)  # The dialog of GTK is another window: it has no signal here.
        key("ctrl+a")
        type_text(path("report.md"))
        key("Return")
        expect(wait(lambda: "check this" in read(path("report.md"))), "no report has the finding")
        click("Files", "page tab")

    @check("a session is saved")
    def _():
        menu("Sessions")
        click("Save current")
        expect(wait(lambda: says("Saved:")), "the status does not say that it is saved")

    @check("a link and a folder open outside the window")
    def _():
        for item, target in (
            ("Repository", "https://github.com/daniel-kindl/diffy"),
            ("Show the data folder", os.path.dirname(LOG)),
        ):
            if os.path.exists(path("opened")):
                os.remove(path("opened"))
            menu("About Diffy")
            click(item)
            expect(wait(lambda: os.path.exists(path("opened"))), f"{item} opens nothing")
            got = read(path("opened")).splitlines()
            expect(f"TARGET={target}" in got, f"{item} opens {got[-1]}")
            # With the libraries of the AppImage, a program of the system does not start (#665).
            own = [v for v in got if v.startswith(("APPDIR=", "LD_LIBRARY_PATH=", "PYTHONHOME=", "GTK_PATH="))]
            expect(not own, f"{item} hands over {own}")
            key("Escape")

    @check("two revisions have no live status")
    def _():
        expect(wait(lambda: says("Live")), "the status does not say that it is live")
        choose_version("Before", "HEAD~1")
        need("Added, since.txt")
        need("Added, new.txt")
        expect(wait(lambda: says("Live")), "an older commit and the working copy are not live")
        choose_version("After", "HEAD")
        expect(gone("Added, new.txt"), "the working copy still shows")
        need("Added, since.txt")
        expect(wait(lambda: not says("Live")), "the status still says that it is live")
        choose_version("After", "uncommitted")
        need("Added, new.txt")
        need("Findings 1", "page tab")
        expect(wait(lambda: says("Live")), "the status does not say that it is live again")

    @check("a second start opens two folders in a tab")
    def _():
        start(path("old"), path("new")).wait(LIMIT)
        need("Modified, differs.txt")
        need("Deleted, only-old.txt")
        need("repo", "page tab")

    stop(app)
    app = start()

    @check("the start screen takes a file for each side")
    def _():
        for side, folder in (("After", "new"), ("Before", "old")):
            click(f"{side}: File")
            need(f"Choose the {side} file")
            time.sleep(1)  # The tree has the dialog before it takes keys.
            key("ctrl+l")  # Open the field first: a typed "/" opens it too, but the next letter can get lost.
            key("ctrl+a")
            type_text(path(f"{folder}/differs.txt"))
            key("Return")
            expect(gone(f"Choose the {side} file"), "the dialog does not close")
            if side == "After":
                expect(wait(lambda: says("differs.txt")), "the half does not name its file")
        need("differs.txt", "document frame")

    @check("the start screen opens a project")
    def _():
        menu("New comparison")
        click("Open folder")
        # The dialog starts in the home folder, where a link leads to the repository.
        box = need("repo", "table cell").get_component_iface().get_extents(Atspi.CoordType.SCREEN)
        subprocess.run(["xdotool", "mousemove", str(box.x + 20), str(box.y + box.height // 2), "click", "1"], check=True)
        time.sleep(0.3)
        # "Open folder" of the window starts with the same word.
        next(node for node, role, name in nodes() if name == "Open" and role == "push button").do_action(0)
        expect(gone("Choose the project folder"), "the dialog does not close")
        click("Reviewed, 1 file")
        need("Modified, changed.txt, reviewed")

    @check("the start screen opens a recent project")
    def _():
        menu("New comparison")
        # The search has the focus, and Enter takes the first project.
        need("Search projects")
        time.sleep(1)
        type_text("repo")
        key("Return")
        need("Modified, changed.txt")

    @check("a session comes back after a restart")
    def _():
        menu("Sessions")
        click("Open changed.txt")
        need("Modified, changed.txt, reviewed")
        need("Finding, lines 30–31")

    @check("the close of the window asks before a finding is lost")
    def _():
        key("alt+a")
        need("Notes")
        type_text("lost")
        time.sleep(0.5)
        key("alt+F4")
        expect(wait(lambda: says("The finding is not saved.")), "nothing asks")
        time.sleep(0.5)
        expect(app.poll() is None, "the app is gone")
        key("alt+F4")
        app.wait(LIMIT)

    if app.poll() is None:
        stop(app)

    @check("the log has two starts and no error")
    def _():
        log = read(LOG).splitlines()
        starts = sum("Diffy started" in line for line in log)
        expect(starts == 2, f"the log has {starts} starts")
        bad = [line.strip() for line in log if " ERROR " in line or " WARN " in line]
        expect(not bad, "; ".join(bad))

    @check("the repository was not written to")
    def _():
        found = subprocess.run(
            ["git", "-C", path("repo"), "status", "--short"], check=True, capture_output=True, text=True
        ).stdout.split("\n")
        expected = [" M blob.bin", " M changed.txt", " D deleted.txt", " M logo.png", "?? live.txt", "?? new.txt", ""]
        expect(found == expected, f"git status gives {found}")


def main():
    os.environ.update(DISPLAY=":9", GTK_MODULES="gail:atk-bridge", LANG="C.UTF-8", LIBGL_ALWAYS_SOFTWARE="1")
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    helpers = [subprocess.Popen(["Xvfb", ":9", "-screen", "0", "1400x900x24"], **quiet)]
    wait(lambda: os.path.exists("/tmp/.X11-unix/X9"))
    helpers.append(subprocess.Popen(["openbox"], **quiet))
    helpers.append(subprocess.Popen(["/usr/libexec/at-spi-bus-launcher", "--launch-immediately"], **quiet))
    time.sleep(1)
    try:
        fixtures()
        jobs()
    except Exception as e:  # The checks after a failed start or stop cannot run.
        fail("the app starts and stops", e)
    finally:
        if failed and os.path.exists(LOG):
            shutil.copy(LOG, OUT)
        for helper in helpers:
            helper.terminate()
        shutil.rmtree(WORK, ignore_errors=True)
    print(f"{len(failed)} failed", flush=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
