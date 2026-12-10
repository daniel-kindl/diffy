# ADR 0007: Remove the remote review code

Status: Accepted
Affects: crates/diffy-providers, crates/diffy-remote, apps/desktop, apps/desktop/ui, crates/diffy-review, crates/diffy-storage, docs/maps/diffy-v0.1.md

The owner decided this on 2026-12-10. This ADR supersedes ADR 0003 and ADR 0006.

## Context

v0.1 is local only (map decision Q96). The GitHub and OneDev review code was merged, but a default build did not contain it. It was behind the Cargo feature `remote`, which is off by default. No release has shipped it.

The code was about a third of the repository. It cost build time, test time and maintenance time. CI had to check it with extra Clippy and test steps, and the coverage run had to build it.

## Decision

Delete the remote review code. This covers the crates `diffy-providers` and `diffy-remote`, the remote modules of the desktop app, the `features` endpoint, the carry of findings, the storage modules for accounts, instances, publications and pull request links, and the UI for them. The Cargo feature `remote` no longer exists.

The last commit that has the code is `9f6e247`. If a later release needs remote review, restore the code from that commit.

## Consequences

- Migrations 5 to 8 of the SQLite schema stay unchanged. Their tables stay in the database and no code uses them.
  - Update 2026-12-10 (#544): migration 9 drops these tables and the column `findings.carried_from`. The copy that Diffy writes before the migration keeps them.
- The app no longer reads or writes the column `findings.carried_from`. A finding that an earlier remote build carried loads as a plain finding. The next save of its review clears the column.
- An earlier remote build can write entries in the OS keyring. The app does not remove them. The owner can remove them by hand.
- A future remote feature starts from the history or from a new design. ADR 0003 and ADR 0006 stay as a record of the old design.
- CI no longer runs the steps with `--features remote`. The coverage gates keep their numbers.
