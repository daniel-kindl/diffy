//! Parity with `git diff --histogram --indent-heuristic` on real file pairs.
//!
//! The pairs come from the history of the repository that holds this crate:
//! each file that a recent commit changed, before and after. A checkout with
//! no history (a shallow CI clone) has no pair, and the test says so and
//! passes.
//!
//! To use other pairs, set `DIFFY_PARITY_REPO` to a Git directory (a bare
//! clone works) and `DIFFY_PARITY_COMMITS` to the number of commits. The default
//! is this repository and 60 commits. A clone of git/git gives the kind of pairs
//! that Q43 used.
//!
//! These variables make the pair set of Q43 (3,732 pairs): the last 500 non-merge
//! commits of each of three repositories, and every modified file of each commit,
//! with no size limit.
//!
//! - `DIFFY_PARITY_REV`: the commit to count back from. The default is `HEAD`.
//! - `DIFFY_PARITY_NO_MERGES`: set it to skip the merge commits.
//! - `DIFFY_PARITY_FILES`: the files of each commit that are compared. The default
//!   is 8, and `all` is every file.
//! - `DIFFY_PARITY_MAX_BYTES`: the largest side that is compared. The default is
//!   1 MiB, and `none` has no limit. A binary pair is skipped.
//!
//! ```sh
//! # git/git at 77904e546de3, tokio-rs/tokio at 854013a8cb7d, BurntSushi/ripgrep
//! # at 3e85c6c148fd (bare clones that hold the 500 commits and their files):
//! DIFFY_PARITY_REPO=<clone> DIFFY_PARITY_REV=<commit> DIFFY_PARITY_COMMITS=500 \
//!   DIFFY_PARITY_NO_MERGES=1 DIFFY_PARITY_FILES=all DIFFY_PARITY_MAX_BYTES=none \
//!   cargo test -p diffy-comparison --test real_pairs -- --nocapture
//! ```

mod common;

use common::{git, oracle};
use diffy_comparison::canonical::canonical_hunks;
use std::{fs, path::Path};

#[test]
fn matches_git_on_the_files_of_recent_commits() {
    let repo_var = std::env::var_os("DIFFY_PARITY_REPO");
    let repo = repo_var
        .as_deref()
        .map_or(Path::new(env!("CARGO_MANIFEST_DIR")), Path::new);
    let count = std::env::var("DIFFY_PARITY_COMMITS").unwrap_or_else(|_| "60".into());
    let start = std::env::var("DIFFY_PARITY_REV").unwrap_or_else(|_| "HEAD".into());
    let mut log_args = vec!["log", "-n", &count, "--format=%H"];
    if std::env::var_os("DIFFY_PARITY_NO_MERGES").is_some() {
        log_args.push("--no-merges");
    }
    log_args.push(&start);
    let files_each: usize = match std::env::var("DIFFY_PARITY_FILES").as_deref() {
        Ok("all") => usize::MAX,
        Ok(n) => n.parse().expect("DIFFY_PARITY_FILES is a number or all"),
        Err(_) => 8,
    };
    let max_bytes: usize = match std::env::var("DIFFY_PARITY_MAX_BYTES").as_deref() {
        Ok("none") => usize::MAX,
        Ok(n) => n
            .parse()
            .expect("DIFFY_PARITY_MAX_BYTES is a number or none"),
        Err(_) => 1 << 20,
    };
    let Some(log) = git(repo, &log_args) else {
        eprintln!("no Git history: the real pair test is skipped");
        return;
    };
    let commits: Vec<String> = String::from_utf8_lossy(&log)
        .lines()
        .map(str::to_owned)
        .collect();
    let tmp = std::env::temp_dir().join(format!("diffy-real-{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let mut pairs = 0;
    let mut mismatches: Vec<String> = Vec::new();
    for c in &commits {
        let Some(names) = git(
            repo,
            &["diff", "--name-only", "--no-renames", &format!("{c}~1"), c],
        ) else {
            continue; // the root commit, or a shallow boundary
        };
        for name in String::from_utf8_lossy(&names).lines().take(files_each) {
            let (Some(a), Some(b)) = (
                git(repo, &["show", &format!("{c}~1:{name}")]),
                git(repo, &["show", &format!("{c}:{name}")]),
            ) else {
                continue; // added or deleted
            };
            if a.len() > max_bytes || b.len() > max_bytes || a.contains(&0) || b.contains(&0) {
                continue; // large or binary
            }
            if canonical_hunks(&a, &b) != oracle(&tmp, &a, &b) {
                mismatches.push(format!("{name} at {c}"));
            }
            pairs += 1;
        }
    }
    fs::remove_dir_all(&tmp).ok();
    eprintln!(
        "compared {pairs} real pairs, {} differ from Git",
        mismatches.len()
    );
    for m in &mismatches {
        eprintln!("  differs: {m}");
    }
    // DIFFY_PARITY_REPORT=1 reports the differences and does not fail, to count them.
    if std::env::var_os("DIFFY_PARITY_REPORT").is_none() {
        assert!(
            mismatches.is_empty(),
            "{} pairs differ from Git",
            mismatches.len()
        );
    }
    if commits.len() > 5 {
        assert!(pairs > 0, "the history has commits but no comparable pair");
    }
}
