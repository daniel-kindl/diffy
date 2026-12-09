# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

The UI is a web page in a Tauri desktop window: WebKitGTK on Linux, WebView2 on Windows.

## Users

Developers who supervise changes from humans and from AI coding agents. They compare files and pasted text without opening an IDE, inspect the changes of a local Git repository, watch an agent edit files live, and review the result with findings that survive a restart.

## Product Purpose

Diffy is a local-first diff viewer and code review workbench for Linux and Windows. It works without Git, an account, internet access or an AI service. Success: a person opens a repository, chooses a baseline, inspects the changed files, adds findings, watches an agent fix them, sees which reviewed files the fix affected, verifies the corrections, and finds the same progress after a restart.

## Positioning

Continuity: compare, inspect, record and revisit without losing context while the changes evolve, for example while an AI agent keeps editing the files under review.

## Operating Context

- A desktop window next to an editor, a terminal or an agent session. The person switches to Diffy often and for short reviews.
- Inputs: two files, pasted text, a local Git repository (worktree, index, commits, branches), and later GitHub and OneDev pull requests.
- Live mode refreshes the open comparison while files change, and keeps the last coherent comparison.

## Capabilities and Constraints

- v0.1 is local only (map decision Q96). The GitHub and OneDev review is behind the Cargo feature `remote` and is not in v0.1.
- Read only: no source editing, merging, staging, checkout, reset, commit, push, pull request closing or automatic approval.
- No mandatory cloud account, no telemetry, no AI inference and no public plugin API.
- A reviewed mark never claims that a file is correct.
- Linux is the reference platform. Each release has the Linux AppImage and the Windows installer, from the same release run (map decision Q11).
- The diff renderer is two read-only Monaco editors (ADR 0004).

## Brand Commitments

- The approved logo: a blue open-book and code comparison symbol, red and green change indicators, a white review checkmark, a bold white Diffy wordmark on a dark graphite background (spec section 14). Its silhouette stays.
- Brand primitives: Graphite `#18181B`, Azure `#2563EB`, Silver `#A1A1AA`, Porcelain `#FAFAFA` (spec section 14).
- Voice: plain, short sentences that name the action and the recovery.

## Evidence on Hand

- The logo artwork (`image1.png`, kept by the owner). Production vector and small-size assets are not prepared yet.
- No users, testimonials or benchmarks to quote. The measured performance is in `docs/benchmarks.md`.

## Product Principles

- The code area comes first: everything else is compact and secondary to the diff.
- Never show stale data as current, and never hide a change.
- Meaning never relies on color alone.
- Keyboard first: every task works without a pointer.
- Read only, always: no control mutates the source.

## Accessibility & Inclusion

WCAG 2.2 AA (spec section 15): text 4.5:1, large text 3:1, essential boundaries and focus 3:1. The system theme by default with a manual override, Windows forced colors, keyboard navigation with visible focus and no traps, scaling and narrow windows (spec section 16).
