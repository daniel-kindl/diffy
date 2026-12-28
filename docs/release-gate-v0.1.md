# Release gate of v0.1.0

This page records the release gate of specification section 20 for v0.1.0 (issue #156). It was first checked on 2026-12-10 against `main` after #560. It was checked again on 2026-12-10 against `main` after #572, the version 0.1.0, with the work that the owner added to v0.1.0: H-01 and A-01 to A-04 (#108).

The owner decided that the manual QA checks are best effort and do not block a release (map decision Q100). The automated checks in CI are required. The release notes list each manual check that did not run: see [Not checked](#not-checked).

## Scope of v0.1

v0.1.0 is local only (Q96, ADR 0007). Its requirements are:

- C-01 to C-09: compare files and text, and the CLI.
- R-01 to R-04, R-06 and R-08: local review.
- L-01 to L-05: live review. These are P0 in specification section 05. L-06 and L-07 are P1 and are not in v0.1.0 (Q83).
- F-01 to F-07 and D-01 to D-04: the foundation and the release readiness.
- A-01 to A-04 and H-01: the data folder, the settings file, the Settings and About pages, and the log. The owner added them to v0.1.0 on 2026-12-10 (#108).

These requirements of the specification are not in v0.1:

- R-05, checkpoints and re-review: dropped (Q99).
- R-07, the provider-neutral contracts, and the remote review of section 06: removed (ADR 0007).

## Requirements

Each requirement has an issue. Each issue except #156 was closed after its pull requests passed review and CI. The tests run in CI on Linux and Windows (`rust.yml`, `ui.yml`). A test with `#[cfg(unix)]` runs on Linux only.

| Requirement | Issue | Result | Evidence |
|---|---|---|---|
| C-01 Input and comparison contracts | #117 | Pass | Tests in `crates/diffy-comparison` |
| C-02 Open two files or two texts | #118 | Pass | #201, #346, #203, #252 |
| C-03 Deterministic line comparison | #119 | Pass | `crates/diffy-comparison/tests/real_pairs.rs` |
| C-04 Intraline refinement and profiles | #120 | Pass | #262, #282, #286, #302, #318, #368 |
| C-05 Side-by-side and unified views | #121 | Pass | #193, #240, #242, #250, #256, #258, #294 |
| C-06 Navigation and keyboard | #122 | Pass | #197, #270, #336 |
| C-07 Syntax highlighting | #123 | Pass | #195, #248 |
| C-08 Sessions | #124 | Pass | #260, #266, #268, #278, #296, #300, #304, #370 |
| C-09 CLI and `git difftool` | #125 | Pass on Linux | #232, #298, #360. Windows is not checked. |
| R-01 Repositories and worktrees | #128 | Pass | `crates/diffy-git/tests/fixtures.rs` (#329, #342) |
| R-02 Changed-file explorer | #129 | Pass | #264, #272, #274, #276 |
| R-03 Local review sessions | #130 | Pass | #207 |
| R-04 Inline findings | #131 | Pass | #236, #340 |
| R-06 Review overview | #133 | Pass | #288, #344 |
| R-08 Copy findings as Markdown | #135 | Pass | `findingCopy.test.ts` |
| L-01 Watch files, index and refs | #136 | Pass | `apps/desktop/src/live.rs` tests |
| L-02 Debounce and reconcile | #137 | Pass | #351 |
| L-03 Complete snapshots only | #138 | Pass | #292, #308 |
| L-04 View state on refresh | #139 | Pass | #228, #244, #280, #334 |
| L-05 Pause, resume and status | #140 | Pass | #284 |
| F-01 to F-05, F-07 | #109, #110, #112, #113, #114, #116 | Pass | The CI gates of `rust.yml` and `ui.yml`, and the benchmark of `bench.yml` |
| F-06 Structured logging | #115, #543 | Pass | Added by H-01 (#543), after this page was first checked. `apps/desktop/src/logging.rs` writes `diffy.log` in the data folder, with a size limit, and masks tokens and sensitive headers. Tests: `the_log_file_holds_no_token_and_no_sensitive_header`, `a_failed_comparison_is_logged_without_file_content`, `a_full_log_file_moves_to_the_older_copy`. |
| D-01 Performance | #153 | Pass on Linux | `docs/benchmarks.md`. Windows is not checked. |
| D-02 Accessibility and visual QA | #154 | Pass in CI | axe-core in both themes in the `ui` job. Contrast in `tokens.test.ts`. The manual checks are not checked. |
| D-03 Signed packages and updates | #155 | Pass | v0.0.1 to v0.0.3, #141, #560 |
| D-04 Docs and release gate | #156 | Pass | This page |
| A-01 Data folder and portable mode | #562 | Pass | `apps/desktop/src/data.rs` tests, for example `a_portable_folder_next_to_the_app_is_used` and `a_portable_folder_that_cannot_be_written_keeps_no_data_and_says_why`. |
| A-02 Settings in `diffy.toml` | #563 | Pass | `apps/desktop/src/settings.rs` tests, for example `a_file_that_is_not_toml_uses_the_defaults_and_is_kept` and `a_file_that_cannot_be_read_is_never_written`. |
| A-03 Settings page | #564 | Pass in CI | `settingsDialog.test.ts` and the Settings tests of `settingsPage.test.ts`. axe-core checks the dialog in both themes. The real window is not checked. |
| A-04 About page | #565 | Pass in CI | `apps/desktop/src/about.rs` tests (fixed places and links, build kind and date) and `about.test.ts`. axe-core checks the dialog in both themes. Opening a real file manager or browser is not checked. |

## Release gate

| Item of section 20 | Result | Evidence |
|---|---|---|
| All P0 requirements pass | Pass | L-01 to L-05 pass. Each other requirement of v0.1 passes. |
| No source writes | Pass | `reading_does_not_change_the_repository_or_run_a_filter` in `crates/diffy-git/tests/fixtures.rs` (Linux). The window has no file system permission (`apps/desktop/capabilities/main.json`). Diffy writes only to its data folder (A-01, #562): the database, its copy before a migration, the settings (`diffy.toml`, #563), the update file and the log (#543). The one exception is an update after **Install and restart**: the updater replaces the AppImage, or on Windows writes and starts the installer. |
| No unprompted uploads | Pass | The only network client is the updater (`cargo tree -i reqwest`). It reads `latest.json` from GitHub at start and downloads an update only after **Install and restart**. The page can connect only to the app (`connect-src` in `tauri.conf.json`). |
| No lost drafts or incorrect anchor publication | Pass | v0.1 publishes nothing (ADR 0007). Local findings: a failed save keeps the old session (`a_failed_save_keeps_the_old_session`), and saved findings come back after a restart (`findings_are_saved_and_survive_a_restart` in `apps/desktop/src/review.rs`). The live refresh does not write the review storage. |
| Supported provider workflows verified | Not applicable | v0.1 has no provider (Q96, ADR 0007). |
| Signed update artifacts and recovery tested | Pass | Each release has minisign signatures that the release workflow checks. The owner's app updated from v0.0.1 to v0.0.2, then to v0.0.3 with migration 9 (#141). The recovery tests are in #560. |
| Performance results documented | Pass | `docs/benchmarks.md`, #153 |
| Accessibility and visual QA completed | Pass in CI | axe-core in the `ui` job. The manual checks are best effort (Q100) and are listed in the [release notes](release-gate-v1.0.md#not-checked). |
| Known limitations disclosed | Pass | [Known limitations](release-notes.md#known-limitations) in the release notes |

## Not checked

The release notes list the manual checks that did not run, as Q100 requires: see [Not checked](release-gate-v1.0.md#not-checked). They do not block the release.
