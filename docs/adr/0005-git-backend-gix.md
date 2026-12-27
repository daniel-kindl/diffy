# ADR 0005: Diffy reads Git repositories with gix

Status: Accepted
Affects: crates/diffy-git

The owner decided this on 2026-11-25. The Git backend exists, so the Status is Accepted.

## Context

Diffy reads the index, the worktree, refs, commits, trees and blobs, renames and submodules (specification sections 04 and 12). It must never write to a repository, and it must run with no installed Git. It must also treat the repository configuration as untrusted, with no hooks and no shell commands (section 04). The backend is under each local review feature, so a change after M0 is expensive.

Spike S3 (map question Q44) compared gix 0.91.0 and git2 0.21.0 (libgit2 1.9.7) on 7 fixtures with 58 operations. The oracle was Git 2.55.0. The results are on the tag `prototype/diffy-v0.1-q44`.

## Options considered

- gix: same answer as Git for each operation. It wrote nothing, also on a copy with no write permission. The build compiles no C. The Linux x86-64 binary is 5.8 MB. With its default trust, gix status runs a filter driver command from the repository configuration, as Git does.
- git2: same answer as Git for 57 of 58 operations. libgit2 reports an intent-to-add file (`git add -N`) as `AM`, where Git reports `.A`. It wrote nothing and runs no filter driver. The build compiles libgit2 with a C compiler and links the system zlib. The Linux x86-64 binary is 1.6 MB.

## Decision

Diffy reads Git repositories with gix. It opens each repository with `gix::open::Options::isolated()`, so no system, global or environment configuration applies, with one exception below. After it opens the repository, it removes each `filter` section from the configuration in memory, so no filter driver command runs. It removes `core.attributesFile` and `core.excludesFile` too, which name files outside the repository. See [the v0.1 map](../maps/diffy-v0.1.md), decision Q44.

Changed on 2026-12-27 (#614): Diffy takes `core.autocrlf` from the Git settings of the computer and the user, as Git does, when the repository does not set it. Without it, a CRLF checkout shows unchanged files as modified. `crates/diffy-git/src/user_settings.rs` reads these files, with their includes, and keeps only this value. It names no file and no command. To find the settings of the computer, gix can run the installed Git (`git config`) in a system folder, and `cygpath` for the Git of MSYS2. It does this once for each run of Diffy, and the repository settings are not read. With no installed Git, the settings of the user still apply. Diffy also turns `core.safecrlf` off in memory, because it only protects a file that Git writes, and gix fails the status with it.

Two cases differ from Git: Diffy does not follow an `include` in the settings of the repository, and an `includeIf "hasconfig:..."` of the user never matches.

Before gix opens a repository, `crates/diffy-git/src/guard.rs` looks at its files. gix reads some files to their end, also a pipe or a device, and on Windows it can follow a path to the network. The full look at the Git folder and at the worktree runs once for each repository while Diffy runs. It protects against a repository that somebody else made, for example from an archive. It does not protect against a program that changes the files at the same time. A tree of more than 1,000,000 entries is looked at only in part.

## Consequences

- The Git backend tests compare gix answers with the `git` CLI on the fixtures, with no system or global configuration. Git is necessary only in the test environment.
- Each operation test checks that the fixture repository is unchanged, and that no command from the repository configuration runs.
- A configuration section filter that refuses the repository configuration is not a replacement. gix then probes the file system with a symbolic link in the worktree, which is a write.
- A file with a `filter=` attribute, for example a Git LFS file, compares with no filter. Map decision Q63 says how Diffy shows such files.
