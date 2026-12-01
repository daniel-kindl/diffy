# Benchmarks

This page documents the benchmark method of requirement F-07 (issue 116).

## Method

- Run `cargo bench -p diffy-comparison --bench canonical`. Set `DIFFY_BENCH_RUNS` to change the number of runs. The default is 5.
- The inputs are synthetic and deterministic. Each line has 80 bytes of hexadecimal digits. The changed lines are spread evenly.
- Each case prints one JSON line.
- The line has the median, the 95th percentile and the maximum time of the canonical diff.
- The percentile uses the nearest rank. With 5 runs it is the maximum.
- It also has the time of the anchor mapping (one run) and the number of hunks and mapped anchors.
- It ends with the peak resident memory (`VmHWM`, Linux only).
- The change list of 1,000 files has its own timing: `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_`.
- It builds a repository with 1,000 files in 50 folders and changes each file.
- It runs 10 times and times three steps.
- The steps are the open of the repository (the Git status and the attributes), the listing with the reviewed marks, and the review overview.
- It prints one JSON line with the 95th percentile of each step.
- The reference hardware is the Fedora host (Q38, Q56). A run on other hardware shows relative changes only.

## Result on the reference host

The host has an AMD Ryzen 5 3600 and runs in the `rust-dev` container. The build is the release profile.

| Case | Hunks | Canonical diff (median) | Anchor mapping | Peak memory |
|---|---|---|---|---|
| 1 MB, 100 changes | 100 | 2.3 ms | 6.5 ms | 9.6 MB |
| 10 MB, 1,000 changes | 1,000 | 154 ms | 216 ms | 81 MB |
| 100,000 lines, 10,000 changed lines | 10,000 | 1,282 ms to 1,341 ms | 1,320 ms to 1,366 ms | 60 MB to 83 MB |
| 50 MB, 1,000 changes | 1,000 | 791 ms | 1,162 ms | 400 MB |

The 10 MB case and the 1,000 file change list were measured on 2026-12-01, with a release build, on a warm file cache. The 10,000 changed lines case ran again on that day, which is why its row shows a range.

### The targets of spec section 18

| Target | Result on the reference host | Status |
|---|---|---|
| 1 MB diff, p95 under 250 ms | 2.4 ms | Met |
| 10 MB diff, p95 under 3 s | 156 ms | Met |
| 1,000-file change list, p95 under 3 s | open 17.3 ms, listing 1.4 ms, overview 23.3 ms | Met |
| 50 MB stress input and 10,000 changed lines (record memory and time) | 802 ms and 422 MB; 1,342 ms and 83 MB | Recorded |
| Cold launch, p95 under 2 s | Not measured | Needs the app window |
| 60 FPS normal scrolling | Not measured | Needs the app window |
| Cancel acknowledgement under 250 ms | Not measured | See the known limitation |
| Typical settled live refresh under 500 ms | Not measured | The watcher settles after 300 ms of quiet; the refresh time is not measured |

The change list time covers only what Rust does. The page then builds the folder tree and the Monaco editors, and that time is not measured.

The 10,000 changed lines case is slower than the 36 ms that Q65 measured for its own pair. The shapes differ. This input is 100,000 unique lines with a changed line every 10 lines.

The time is in the histogram algorithm, not in the postprocessing: the histogram step takes 1.33 s and `postprocess_lines` takes 0.3 ms.

Git 2.55.0 with `git diff --no-index --histogram -U0` takes 4.0 s on the same two files, and `--patience` takes 0.08 s. So the canonical diff is about three times faster than Git on this shape. The cost comes from the histogram algorithm that ADR 0002 requires, and it is not a defect of the copy.

A target of spec section 18 for this shape needs an owner decision on whether the canonical diff may change the algorithm for such inputs. A change would break the parity with Git.

## Known limitation

The owner accepts a cancel time of up to 450 ms for a file of 50 MB or more as a known limitation (Q66). The canonical diff of such a file takes about 0.8 s (the table above). No timing of a cancel is recorded yet: issue 138 still needs it, and the 250 ms target for smaller files is not measured either.

## Not measured yet

- Memory beyond the peak, CPU use and stalls of the renderer.
- The live refresh of option B on the Windows notebook, the read IPC time, and the settled time against 500 ms (Q79, Q59). Only the owner can run these.
- CI runs of the benchmark. They need a workflow change, so they wait for the owner.
