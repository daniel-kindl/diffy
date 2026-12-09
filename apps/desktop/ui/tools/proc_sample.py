"""Sample the CPU and the memory of a Diffy start, and make a stress pair (a developer tool).

Spec section 18 asks to record memory, CPU and stalls for the 50 MB stress
input. This tool has two commands.

    python3 tools/proc_sample.py pair <folder> [<lines> <step>]

writes `left.txt` and `right.txt` to the folder: 715,000 unique lines (about 50
MB each), with one changed line in every 20 lines (35,750 hunks). The lines
come from a fixed seed, so every run makes the same pair. With `<lines>` and
`<step>`, the pair has that many lines and a changed line in every `<step>`
lines: `14000 140` makes about 1 MB with 100 changes, `140000 140` about 10 MB
with 1,000 changes.

    python3 tools/proc_sample.py run <seconds> <binary> <diffy arguments>

starts the binary with its own data folder (XDG_DATA_HOME, XDG_CONFIG_HOME and
XDG_CACHE_HOME under a new temporary folder, never the Diffy data of the user),
and prints one JSON line each second: the CPU seconds of each busy thread of
the app and of its child processes (the WebKit processes) in that second, and
the RSS of each process. At the end it prints the peak RSS of each process and
the seconds in which the main thread of the app was busy (over 0.9 CPU
seconds). A busy main thread cannot paint or answer the window. Then it stops
the app. Linux only: it reads /proc.
"""
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile
import time


def make_pair(folder, count=715000, step=20):
    os.makedirs(folder, exist_ok=True)
    random.seed(7)
    lines = [f"line {i:08d} {'x' * random.randint(20, 90)}\n" for i in range(count)]
    with open(os.path.join(folder, "left.txt"), "w") as f:
        f.writelines(lines)
    for i in range(0, len(lines), step):
        lines[i] = lines[i].replace("line", "LINE", 1)
    with open(os.path.join(folder, "right.txt"), "w") as f:
        f.writelines(lines)


def cpu_seconds(path):
    """User and system CPU seconds from a /proc stat file."""
    stat = open(path).read()
    fields = stat[stat.rindex(")") + 2:].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def rss_mb(pid):
    for line in open(f"/proc/{pid}/status"):
        if line.startswith("VmRSS"):
            return int(line.split()[1]) // 1024
    return 0


def children(pid):
    found = []
    for entry in os.listdir("/proc"):
        if entry.isdigit():
            try:
                stat = open(f"/proc/{entry}/stat").read()
                if int(stat[stat.rindex(")") + 2:].split()[1]) == pid:
                    found.append(int(entry))
            except (OSError, ValueError):
                pass
    return found


def name(pid):
    try:
        return open(f"/proc/{pid}/comm").read().strip()
    except OSError:
        return "?"


def run(seconds, binary, args):
    data = tempfile.mkdtemp(prefix="diffy-sample-")
    env = dict(os.environ, XDG_DATA_HOME=f"{data}/data", XDG_CONFIG_HOME=f"{data}/config", XDG_CACHE_HOME=f"{data}/cache")
    app = subprocess.Popen([binary, *args], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    before, peak, main_busy = {}, {}, []
    try:
        for second in range(1, seconds + 1):
            time.sleep(1)
            sample = {"second": second, "cpu": {}, "rss_mb": {}}
            for pid in [app.pid] + children(app.pid):
                label = "app" if pid == app.pid else f"{name(pid)}:{pid}"
                try:
                    sample["rss_mb"][label] = rss_mb(pid)
                    peak[label] = max(peak.get(label, 0), sample["rss_mb"][label])
                    for tid in os.listdir(f"/proc/{pid}/task"):
                        key = f"{pid}/{tid}"
                        now = cpu_seconds(f"/proc/{pid}/task/{tid}/stat")
                        used = now - before.get(key, 0.0)
                        before[key] = now
                        if used > 0.05:
                            thread = "main" if pid == app.pid and int(tid) == app.pid else f"{tid}:{name(pid) if int(tid) == pid else 'thread'}"
                            sample["cpu"][f"{label}/{thread}"] = round(used, 2)
                            if thread == "main" and pid == app.pid and used > 0.9:
                                main_busy.append(second)
                except (OSError, ValueError):
                    pass
            print(json.dumps(sample), flush=True)
    finally:
        app.terminate()
        try:
            app.wait(10)
        except subprocess.TimeoutExpired:
            app.kill()
            app.wait()
        shutil.rmtree(data, ignore_errors=True)
    print(json.dumps({"peak_rss_mb": peak, "main_thread_busy_seconds": main_busy}))


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "pair":
        make_pair(sys.argv[2])
    elif len(sys.argv) == 5 and sys.argv[1] == "pair":
        make_pair(sys.argv[2], int(sys.argv[3]), int(sys.argv[4]))
    elif len(sys.argv) >= 4 and sys.argv[1] == "run":
        run(int(sys.argv[2]), sys.argv[3], sys.argv[4:])
    else:
        print(__doc__)
        sys.exit(2)
