# Release gate of v1.0.0

This page records the release gate of specification section 20 for v1.0.0 (issue #548), checked on 2026-12-27 against `main` at 92151fd. The gate of v0.1.0 is in [release-gate-v0.1.md](release-gate-v0.1.md). This page has what changed after it.

The manual checks are best effort and do not block a release (map decision Q100). The automated checks in CI are required.

## Scope of v1.0

v1.0.0 is local only (Q96, Q98, ADR 0007). It has the scope of v0.1.0, and:

| Part | Issues | Result | Evidence |
|---|---|---|---|
| Report export as Markdown and HTML | #536, #537 | Pass | Tests in `crates/diffy-review/src/report`. Used in the real window on Linux and Windows |
| Folder comparison, with file pairs, sessions and live refresh | #539, #540, #541 | Pass | Tests in `apps/desktop/src/folders` and `folderPage.test.ts`. Used in the real window on Linux and Windows |
| Schema with no unused tables | #544 | Pass | `migration_9_drops_only_the_unused_tables_and_column` |
| Security review | #546 | Pass | [Advisory GHSA-m868-vfqm-vf87](https://github.com/daniel-kindl/diffy/security/advisories/GHSA-m868-vfqm-vf87), fixed in v0.2.1. `crates/diffy-git/tests/hostile.rs` |
| Line endings of the user's Git settings | #614 | Pass | Tests of `crates/diffy-git/src/user_settings.rs` |
| Defects of the platform check | #620, #621, #624 | Pass | #622, #623, #625 |

These are not in v1.0: remote review, incremental re-review, and the other v0.2 to v0.4 items of the specification (Q98).

## Release gate

| Item of section 20 | Result | Evidence |
|---|---|---|
| All P0 requirements pass | Pass | The requirements of v0.1.0 passed, and C-09 now also passes on Windows (#620). The tests run on Linux and Windows for each pull request. |
| No source writes | Pass | `reading_does_not_change_the_repository_or_run_a_filter` in `crates/diffy-git/tests/fixtures.rs`. Diffy writes its data folder and the report file that you choose, and it refuses a report file in the repository. An update replaces the app only after **Install and restart**. |
| No unprompted uploads | Pass | The only network client is the updater, as in v0.1.0. It reads `latest.json` and downloads an update only after **Install and restart**. |
| No lost drafts or incorrect anchor publication | Pass | Diffy publishes nothing (ADR 0007). `a_failed_save_keeps_the_old_session` and `findings_are_saved_and_survive_a_restart`. |
| Supported provider workflows verified | Not applicable | v1.0 has no provider (ADR 0007). |
| Signed update artifacts and recovery tested | Pass | The release workflow checks each minisign signature. v0.1.0 and v0.2.0 updated to v0.2.1 on Linux, and v0.2.0 to v0.2.1 on Windows, with a saved session. Tests cover a broken download, a wrong signature, a data folder that cannot be written, a failed install, no server and a failed migration (`apps/desktop/src/updates.rs`, `crates/diffy-storage/src/lib.rs`). A failed install and a start with no network were also tried in the real window on Linux. |
| Performance results documented | Pass | [benchmarks.md](benchmarks.md#result-for-v100), measured again for v1.0.0. On Windows, only the start is measured. |
| Accessibility and visual QA completed | Pass, with limits | axe-core in the `ui` job. The keyboard, the names and the read-only state were checked in the real window through the accessibility interfaces of both systems, and two contrast themes on Windows. No check used the speech of a screen reader. |
| Known limitations disclosed | Pass | [Known limitations](release-notes.md#known-limitations) |

## Checked by hand

An AI agent did these checks in the real window on 2026-12-27, with the keyboard and the accessibility interface of the system.

**Linux, the 1.0 candidate.** Ubuntu 22.04 with X11, in a container with a virtual display:

- A repository with live refresh, a reviewed file and a finding, both still there after a restart, and both exports.
- `git difftool` for a modified, a new and a deleted file, with a window open.
- Two folders with live refresh, and a saved session after a restart.
- The focus after the Settings and About dialogs.

KDE Wayland, in a virtual session on Bazzite: a repository, a reviewed file, the live refresh and a second start that opens in the running window.

**Linux, v0.2.1.** The updates from v0.1.0 and v0.2.0 with a saved session, a failed update install, a start with no network, pasted text, two revisions, the folder dialog, a view profile, the settings and the portable mode.

**Windows 11 26H2, the 1.0 candidate:**

- No console window after a start from the Start menu, from Explorer or from the installer. The usage and the errors show in cmd, PowerShell and Git Bash.
- `git difftool` for a modified, a new and a deleted file, with and without a window open.
- The focus after the dialogs, the names and the read-only state in UI Automation, and a black and a white contrast theme.
- Two files, pasted text, a repository with live refresh, a reviewed file and a finding, both exports, two folders, and a session, a profile and the theme after a restart.
- No error in the log after 22 starts.

**Windows 11, v0.2.1.** The updates from v0.1.0 to v0.2.0 and from v0.2.0 to v0.2.1 with a saved session, the settings and the portable mode.

## Not checked

These checks did not run. They are best effort (map decision Q100) and do not block the release.

- The speech of Orca, Narrator and NVDA (Q37).
- Typing with fcitx5 on Fedora (Q57, Q78).
- The focus of the window after a second start in a real KDE Wayland session (#125).
- A clean Windows 11 machine, with WebView2 from the installer.
- A failed update install on Windows. Q77 and its tests cover the retry at the next start.
- The file dialog of **Open files**.
- **Show** and the links of the About page in a real file manager and browser (#565).
- Scrolling in the real app window (Q59, Q79). The scroll was measured in headless Chromium and in WebKitGTK.
- Windows 11 before 24H2.
- The other performance targets on Windows, apart from the start.
