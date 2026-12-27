# Benchmarks

This page documents the benchmark method of requirement F-07 (issue 116).

## Method

- Run `cargo bench -p diffy-comparison --bench canonical`. Set `DIFFY_BENCH_RUNS` to change the number of runs. The default is 5.
- The inputs are synthetic and deterministic. Each line has 80 bytes of hexadecimal digits. The changed lines are spread evenly.
- Each case prints one JSON line.
- The line has the median, the 95th percentile and the maximum time of the canonical diff.
- The percentile uses the nearest rank. With 5 runs it is the maximum.
- It also has the number of hunks.
- It ends with the peak resident memory (`VmHWM`, Linux only).
- The change list of 1,000 files has its own timing: `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_`.
- It builds a repository with 1,000 files in 50 folders and changes each file.
- It runs 10 times and times three steps.
- The steps are the open of the repository (the Git status and the attributes), the listing with the reviewed marks, and the review overview.
- It prints one JSON line with the 95th percentile of each step.
- The comparison of two large folders (issue 542) has its own timing: `TMPDIR=<folder on a disk> cargo test --release -p diffy-desktop -- --ignored --nocapture perf_two_folders`.
- It writes files of about 4 KB to both sides, 100 in each folder. One file in ten differs in its last line and keeps its size. It times the comparison, the listing and a live refresh in which nothing changed. It runs 10 times with 10,000 files on each side and 3 times with 90,000, which is near the limit of 100,000 entries. It writes about 750 MB to the temporary folder. The command with `perf_` alone runs this test too.
- The reference hardware is the Fedora host (Q38, Q56). A run on other hardware shows relative changes only.
- The cancel of a refresh has its own timing: `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_cancel`.
- It builds a repository with 1,000 changed files and one changed file of 50 MB that is open. It runs the refresh job 40 times and cancels it at 40 points of its run.
- It prints the time from the cancel to the end of the job (median, 95th percentile, maximum). It also prints how many runs ended before the cancel.
- The smoothness of scrolling has its own tool: `node apps/desktop/ui/tools/scroll_check.mjs`. Run `npm run build` first. It needs the headless Chromium that the tool folder describes.
- It shows a comparison of 20,000 lines with a change in every 20th line. It scrolls it with real wheel input (a notch every 16 ms) for 4 s, and prints the frames per second and the longest frames.
- The browser draws with the CPU, so this is a lower bound for the drawing. It is not the app window.
- The same scroll in WebKitGTK, the engine of the Linux app, has its own tool: `python3 apps/desktop/ui/tools/scroll_webkit.py http://127.0.0.1:8765/`. Run `npm run build` first and serve `dist` on that address. It needs PyGObject with GTK 3 and WebKit2 4.1 and a desktop session.
- It opens a GTK window on the desktop with the page and the stub backend, and sends the head editor one GDK wheel notch every 16 ms for 4 s. It prints the same JSON line as `scroll_check.mjs`. WebKitGTK gives the frame times in whole milliseconds. It is the engine and the window of the app, but not the app: the stub stands in for Rust.
- The 50 MB stress pair comes from `python3 apps/desktop/ui/tools/proc_sample.py pair <folder>`: two files of 715,000 unique lines (about 50 MB each), with one changed line in every 20 lines (35,750 hunks), from a fixed seed.
- The comparison of that pair has its own timing: `DIFFY_PAIR=<folder> cargo test --release -p diffy-desktop -- --ignored --nocapture perf_comparison_of_a_pair`. It prints the time to read the pair, to compute the comparison and to make its JSON.
- The start of the app with that pair has its own tool: `python3 apps/desktop/ui/tools/proc_sample.py run <seconds> <binary> <folder>/left.txt <folder>/right.txt`, with a release binary. It starts the app with its own data folder and prints, each second, the CPU of each busy thread and the RSS of each process, then the peak RSS and the seconds in which the main thread of the app was busy. It needs Linux and a desktop session.
- The settled live refresh has its own timing: `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_settled`.
- It starts the real watcher thread of the app on a temporary repository. The mock runtime of Tauri stands in for the window.
- It writes a file and waits for the list to show it. It runs 10 times and prints one JSON line with the median, the 95th percentile and the maximum. With 10 runs the 95th percentile is the maximum.
- The cold start has its own tool: `python3 apps/desktop/ui/tools/launch_time.py <binary> <runs> <tab text> <diffy arguments>`. Build the page and a release binary first (`cargo build --release -p diffy-desktop --features tauri/custom-protocol`). It needs a desktop session with AT-SPI. The tool runs in the `rust-dev` container, and the Diffy window shows in the KDE Wayland session of the host.
- Each run starts a new Diffy process in the real window. All runs of a series share one data folder of the tool, never the user's own Diffy data, so without `FRESH=1` a later run finds what the earlier runs wrote. It polls the accessibility tree (AT-SPI) every 10 ms and records two times from the exec: the app is in the AT-SPI tree (its window can show a little later), and the page shows the tab of the comparison. The tab shows after Rust has read the inputs and the page has drawn its tabs. Monaco hides its lines from AT-SPI, so the paint of the diff is not in the time. A run that finds no tab within 30 s is a failure: the tool then gives no p95 and exits with 1.
- The poll asks the app, so it costs the app a little time, and the times are an upper bound. The operating system keeps the binary and the inputs in its file cache, because the tool cannot drop that cache. So "cold" means a new process, not a cold disk.
- With `FRESH=1`, the tool deletes the `data`, `config` and `cache` folders that it makes in its data folder before each run, so each run is the first start of Diffy (it creates the database).
- The live refresh and a file switch in the real window have their own tool: `python3 apps/desktop/ui/tools/window_time.py live|switch <binary> <repository> <runs>`, with the same release binary and desktop session as `launch_time.py`. The repository has two changed files, `big.txt` and `small.txt`.
- `live` opens `small.txt`, then writes a new line 5 to it in each run and records the time until the Head editor shows that line. `switch` clicks `big.txt`, waits 2 s, clicks `small.txt` and records the time until the page shows `small.txt`, at most 120 s. Each poll reads the accessibility tree again, about 70 ms, so a time is an upper bound. The `live` time ends when the accessible text of the Head editor has the new line, not when Monaco paints it. Close other Diffy windows first. A control run with a `big.txt` of 1,000 lines shows `small.txt` after 81 ms to 89 ms.
- A very long file list has its own tool: `node apps/desktop/ui/tools/list_check.mjs`. Run `npm run build` first. It needs the headless Chromium that the tool folder describes.
- The "Comparing…" state of a long comparison (issue 475) has its own tool: `node apps/desktop/ui/tools/comparing_check.mjs [screenshot-folder]`. Run `npm run build` first. It holds the state with the stub and compares it with the page before the change: the status text, no layout shift, the page width, and axe-core with the WCAG 2.2 A and AA tags, in light, dark and forced colors, at 1280, 1024 and 320 px, and with 200 percent text. `BREAK=shift` is a control run that must fail.
- It shows a list of 24,000 files in 240 folders with the stub backend. It counts the page nodes of the list and checks the height of the list, the row in view after a scroll, the longest task of a refresh, 150 Tab presses with one focus event each, the focus after a refresh, and a mouse wheel scroll after a click on a row. A second list has a name in Arabic script in every 7th row: the rows keep one height, no row cuts off the focus outline, each button fits its row, and a scroll has no long task. It prints PASS or FAIL for each check.

## Result on the reference host

The host has an AMD Ryzen 5 3600 and runs in the `rust-dev` container. The build is the release profile.

All rows come from one run on 2026-12-01. The file cache was not controlled. The 10,000 changed lines case took 1,282 ms in an earlier run. That is 4 percent less than now. Read a figure as correct to a few percent.

| Case | Hunks | Canonical diff (median, p95) | Peak memory | CPU time of the case |
|---|---|---|---|---|
| 1 MB, 100 changes | 100 | 2.3 ms, 2.4 ms | 9 MiB | 18 ms (clock 18 ms) |
| 100,000 lines, 10,000 changed lines | 10,000 | 1,339 ms, 1,358 ms | 59 MiB | 8,064 ms (clock 8,107 ms) |
| 10 MB, 1,000 changes | 1,000 | 152 ms, 154 ms | 95 MiB | 958 ms (clock 962 ms) |
| 50 MB, 1,000 changes | 1,000 | 795 ms, 800 ms | 412 MiB | 5,163 ms (clock 5,192 ms) |

- With 5 runs the p95 is the maximum of the runs.
- The time is the canonical diff only. It does not include the file read or the page.
- The CPU time is that of the thread over the 5 runs, from the schedule statistics (Linux).
- It is the same as the time on the clock within 1 percent. So the diff is single-threaded, bound by the CPU, and waits on nothing.
- The CPU time of the renderer is in [CPU use of the renderer](#cpu-use-of-the-renderer).
- The peak memory is the high-water mark of the process. It never goes down, so a row includes the earlier cases. The cases run from the smallest peak to the largest.

The 1,000-file change list was timed with 10 runs. The p95 is the maximum of them. The three steps add up to about 20 ms (run on 2026-12-07, after issue 471).

| Step | p95 |
|---|---|
| Open the repository (Git status and attributes) | 17.7 ms |
| List the files with the reviewed marks | 1.9 ms |
| Review overview (reads the files with a reviewed mark or a finding) | 0.7 ms |

The listing step and the overview are short because the test marks no file as reviewed and adds no finding. With marks, both read and hash each marked file. Before issue 471, the overview read every changed file: 23.3 ms for this test, and the three steps added up to about 42 ms.

### The targets of spec section 18

| Target | Result on the reference host | Status |
|---|---|---|
| 1 MB diff, p95 under 250 ms | 2.4 ms | Met |
| 10 MB diff, p95 under 3 s | 154 ms | Met |
| 1,000-file change list, p95 under 3 s | 17.7 ms, 1.9 ms and 0.7 ms for the three steps | Met |
| Two folders of 10,000 files each compared, p95 under 3 s (set in issue 542, not in the spec) | 1,345 ms. The listing takes 5 ms, and a refresh with no change 275 ms. With 90,000 files on each side (3 runs, no target): 14.0 s, 40 ms and 2.5 s. Linux release build in a container with 4 cores and a low priority, 2026-12-27, no window. The files were on a disk (btrfs) and in the file cache. The host also had other work, with a load average of 20 just before the run and 5 after it | Met |
| 50 MB stress input and 10,000 changed lines (record memory and time) | 800 ms and 412 MiB; 1,358 ms and 59 MiB. The 50 MB pair with a changed line in every 20 lines (35,750 hunks, `proc_sample.py pair`): the comparison takes 31.3 s (`perf_comparison_of_a_pair`; read 0.2 s, JSON of 104 MB 0.1 s). In the app window (`proc_sample.py run 45`, one run, after issue 475): the main thread of the app is never busy. A worker thread computes the comparison from second 2 to second 35. A read of the page through AT-SPI every 2 s (one run of 90 s) shows "Comparing…" in the status until second 31 and the file labels from second 44, and each read answers in about 0.04 s, 1.3 s once while the page draws the result. Then the page process draws for about 2 s, and a worker thread of the app is busy again until the end of the sample. Peak RSS: the app 412 MB, the WebKit page process 1,021 MB. Before issue 475 (`run 45` and `run 50`), the main thread was busy from second 2 to second 32 or 33, so the window did not answer for about 31 s. `git diff --no-index --histogram` takes 146 s on the same pair | Recorded; the window answers during the comparison (issue 475) |
| Cold launch, p95 under 2 s | Until the comparison tab shows, before Monaco draws the diff: two files 1,112 ms (median 714 ms, 20 runs); the first start with no data folder 1,319 ms (median 928 ms, 10 runs); a clone of this repository with two changed files 681 ms (median 672 ms, 20 runs). The app is in the AT-SPI tree after 98 ms to 177 ms (p95). Linux release build, real window, 2026-12-07. A clone with 24,000 untracked files: 1,039 ms (median 977 ms, 10 runs), after issue 469 (below). Not measured on Windows. | Met on Linux |
| 60 FPS normal scrolling | 60 FPS, a median frame of 16.7 ms and no frame over 33 ms, while real wheel input scrolls a comparison of 20,000 lines for 4 s, in headless Chromium (the engine of WebView2) with CPU drawing and the stub backend. In a WebKitGTK 2.54.2 window on the KDE Wayland session (`scroll_webkit.py`, 3 runs of 4 s, 2026-12-07, host load about 4 from other work): 59.5 to 59.9 FPS, a median frame of 16 ms to 17 ms, a 95th percentile of 18 ms to 19 ms, and a longest frame of 27 ms to 46 ms (one frame over 33 ms in 3 runs). Not measured in the app itself or on Windows. The prototype measured it on Windows and Fedora (Q54, Q59) | Met in Chromium and in WebKitGTK |
| Cancel acknowledgement under 250 ms | The cancel of a live refresh job, on 1,000 changed files and one changed file of 50 MB that is open: median 84 ms, 95th percentile 208 ms and maximum 215 ms over 38 cancels (the job runs 273 ms when it is not cancelled). The open of a file is replaced when the person selects another file (issue 509): with the 50 MB pair of `proc_sample.py pair` as `big.txt`, a click on `small.txt` 2 s into the open ("Comparing…" in the status in 5 of 5 runs) showed `small.txt` after a median of 87 ms, 143 ms and 133 ms in three series of 5 runs, and at most 165 ms (`window_time.py switch`, Linux release builds of issue 509, 2026-12-09, host load average 2 to 7). A build without the limit of two opens gave a median of 132 ms in the same hour as the last two series, so the host, not the limit, explains the spread. Before issue 509 the click did nothing, and the page showed `big.txt` after about 32 s. The canonical diff of the older open is not stopped partway (Q92): it runs to its end, and its result is dropped | Met for the refresh and for the switch away from an open. The canonical diff itself is not stopped |
| Typical settled live refresh under 500 ms | 302 ms median and maximum over 10 runs, on Linux, for one changed file in a small repository, with the real watcher thread and no window. The 300 ms of quiet are most of it; the rest is the event, the refresh and a 10 ms poll. The refresh of a change list of 1,000 files is not measured with the watcher (its open, list and overview steps take about 20 ms in the benchmark above). In the real window (`window_time.py live`, 20 runs, Linux release build of `main` at 575e9da, 2026-12-09, host load under 0.1), for one changed file of 200 lines in a small repository, until the Head editor shows the change: median 410 ms, maximum 420 ms | Met on Linux, also in the window |

The change list time covers only what Rust does. The page then builds the folder tree and the Monaco editors, and that time is not measured.

The 10,000 changed lines case is slower than the 36 ms that Q65 measured for its own pair. The shapes differ. This input is 100,000 unique lines with a changed line every 10 lines.

The time is in the histogram algorithm, not in the postprocessing: the histogram step takes 1.33 s and `postprocess_lines` takes 0.3 ms.

Git 2.55.0 with `git diff --no-index --histogram -U0` takes 4.0 s on the same two files, and `--patience` takes 0.08 s. So the canonical diff is about three times faster than Git on this shape. The cost comes from the histogram algorithm that ADR 0002 requires, and it is not a defect of the copy.

A target of spec section 18 for this shape needs an owner decision on whether the canonical diff may change the algorithm for such inputs. A change would break the parity with Git.

Before issue 469 was fixed, a start was slow in a repository with 24,000 small untracked files: `launch_time.py` saw the tab after 0.6 s to 1.1 s in 11 runs and after 13.6 s to 20.2 s in 6 runs (2026-12-07). Most of that time likely came from the measurement. A later series traced each AT-SPI query: in 4 of 6 starts, one query on a scroll pane of the page waited 10.4 s to 13.0 s, and the other 2 found the tab after 0.6 s, before the file list was full. The first series was not traced per query. A screen reader also queries AT-SPI, so it can maybe wait as long. That was not checked with a screen reader. Two causes are in Diffy. First, the review overview read every changed file on the main thread of Rust, 2.5 s for each of its two calls at start (issue 471). It now reads only the files with a reviewed mark or a finding: 7 ms on the same repository. With no AT-SPI query during the start, the main thread of Rust was busy for about 5.4 s before the fix and for 0.3 s after it. Second, the page process (WebKit) was busy for about 7 s while it drew the list: a page node for each file, 121,680 nodes in all (issue 469). The page now draws only the rows near the visible part of the explorer: 158 nodes for the same list (`list_check.mjs`). With no AT-SPI query, the page process is now busy for about 0.6 s. With `launch_time.py`, the tab shows after 977 ms (median) and 1,039 ms (p95) in 10 runs, and in 6 more starts no AT-SPI query waited longer than 0.5 s. The host had a load of about 3 from other work (2026-12-07). A screen reader was not tried.

## Result for v1.0.0

The Rust code of the 1.0 candidate (c4dd0c5) on the reference host, 2026-12-27. It is a release build in an Ubuntu 22.04 container with 4 cores and a low priority. The host also had other work, with a load average between 5 and 20, so read a time as an upper bound.

| Target of spec section 18 | Result | Status |
|---|---|---|
| 1 MB diff, p95 under 250 ms | 3.3 ms | Met |
| 10 MB diff, p95 under 3 s | 162 ms | Met |
| 1,000-file change list, p95 under 3 s | Open 28.8 ms, list 148.9 ms, review overview 1.5 ms: the highest of 4 series of 10 runs. The first run of a series creates the database on the disk, and that is in the list time | Met |
| Two folders of 10,000 files each compared, p95 under 3 s (issue 542) | 1,323 ms. The listing takes 6 ms, and a refresh with no change 298 ms. With 90,000 files on each side (3 runs, no target): 10.7 s, 38 ms and 2.3 s | Met |
| 50 MB stress input and 10,000 changed lines (record memory and time) | 910 ms and 363 MiB; 1,387 ms and 51 MiB | Recorded |
| Cancel acknowledgement under 250 ms | Median 146 ms, 95th percentile 218 ms, maximum 250 ms over 40 cancels of a live refresh | Met at the 95th percentile |
| Typical settled live refresh under 500 ms | Median 303 ms, maximum 307 ms over 10 runs, with no window | Met |
| 60 FPS normal scrolling | 60 FPS and no frame over 17 ms in headless Chromium, at 9f6ffe7 | Met in Chromium |
| Cold launch, p95 under 2 s | Two small files, until the tab shows: median 933 ms, 95th percentile 1,270 ms (10 runs of `launch_time.py`). The unpacked AppImage of bbe98a7 on a virtual X11 display with software drawing, host load average 30. On Windows 11 (the notebook), until the added line shows on the screen: median 800 ms, maximum 835 ms (10 warm starts of bbe98a7) | Met |

## CI comparison

The workflow `.github/workflows/bench.yml` runs the canonical benchmark on a pull request that changes the diff crates, the root `Cargo.toml`, `Cargo.lock` or the comparison script. It builds the base and the head on the same runner and runs them in turns: base, head, base, head. `scripts/local/bench-compare.mjs` compares the best median of each case. A case that is more than 25 percent and more than 2 ms slower than the base fails the job, and so does a case that the head lost. The job summary has the table. The runner is shared, so the job shows relative changes only (Q38, Q56). Check a regression on the reference host before you act on it. The job is not a required check. Because of the 2 ms floor, a case under 8 ms fails only when it is more than 2 ms slower: the 1 MB case (about 1.4 ms on the runner) fails at about 3.4 ms. The job compares the canonical diff time only.

Two runs of the same code on the reference host differed by 4.3 percent at most (the 1 MB case, 0.1 ms). Each run takes about 15 s.

## CPU use of the renderer

The renderer is the WebKit page process of the window. `python3 apps/desktop/ui/tools/proc_sample.py run <seconds> <binary> <left> <right>` starts the app with two files and its own data folder, and reads the CPU seconds of each thread of the app and of the WebKit processes each second from `/proc`. It lists a thread only when it used more than 0.05 CPU seconds in that second, so each sum is a lower bound. Release build of `main` at d4b76fd, Fedora reference host, KDE Wayland, 2026-12-09, host load average 1 to 9.

| Pair | Runs | CPU seconds of the renderer (at least) | Seconds with renderer work | Peak RSS of the renderer | Peak RSS of the app |
|---|---|---|---|---|---|
| 1 MB, 100 changed lines (`pair <folder> 14000 140`) | 3 | 0.83 to 1.30 | the first 1 or 2 seconds | 308 MB | 174 MB to 176 MB |
| 10 MB, 1,000 changed lines (`pair <folder> 140000 140`) | 3 | 1.07 to 1.74 | the first 2 or 3 seconds | 391 MB to 407 MB | 231 MB to 243 MB |
| 50 MB, a change in every 20 lines (`pair <folder>`) | 1 | 3.92 | second 1, seconds 31 to 33 and second 46 | 953 MB | 402 MB |

- `python3 apps/desktop/ui/tools/proc_sample.py pair <folder> [<lines> <step>]` makes each pair: unique lines from a fixed seed, with one changed line in every `<step>` lines.
- In each other second of the 15 s (1 MB and 10 MB) or 50 s (50 MB) samples, no thread of the renderer used more than 0.05 CPU seconds, so the idle window costs almost no CPU.
- For the 50 MB pair, the renderer is idle while a worker thread of the app computes the comparison (seconds 2 to 30). It draws the result in seconds 31 to 33, with at most 1.79 CPU seconds in one second over its threads. A worker thread of the app is busy again from second 34, and the renderer draws once more in second 46 (0.23 CPU seconds).
- The main thread of the app was never busy for more than 0.9 CPU seconds in a second in any run.
- Not measured: the renderer while a person scrolls, and the renderer on Windows (WebView2).

## Known limitation

The canonical diff of a file is not stopped partway (Q92). A file that the person selects while another file opens replaces that open at once (issue 509), but the older open keeps one CPU core busy until its diff ends. At most two opens compute at once, so at most two cores; a third select waits for a place, and a replaced open that waits computes nothing. The time of one diff: about 0.8 s for the 50 MB file with 1,000 changes (the table above), and about 31 s for a 50 MB pair with a change in every 20 lines (issue 475). Q66 had accepted a cancel time of up to 450 ms for a file of 50 MB or more.

## Not measured yet

- Memory beyond the peak. The stalls of the renderer are measured for scrolling only (above), in Chromium and in WebKitGTK. The CPU use of the renderer is measured for the open of a file and the idle window, not for scrolling.
- The live refresh of option B on the Windows notebook, and the read IPC time (Q79, Q59). Only the owner can run these. The settled time against 500 ms is measured above, on Linux, without the window and in the window.
