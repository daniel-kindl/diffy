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

## Not checked

See [Not checked](release-notes.md#not-checked) in the release notes.
