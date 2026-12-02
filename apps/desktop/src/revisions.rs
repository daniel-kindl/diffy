//! Compare two revisions of the open repository, and go back to the worktree
//! (R-01). The two commits are chosen by name; Rust resolves them to full ids,
//! lists the changed files from the two trees and opens a file from the two
//! commits. It reads Git only: nothing in the repository is written.

use crate::ipc::{Open, RepoState, Repository};
use std::sync::Mutex;

/// A state with only the folder and the database of the open repository, so the
/// Git reads that build the new state run with no lock held.
fn probe(repository: &Mutex<Option<RepoState>>) -> Result<RepoState, String> {
    let guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let r = guard.as_ref().ok_or("no repository is open")?;
    Ok(RepoState {
        review_key: r.review_key,
        root: r.root.clone(),
        files: Vec::new(),
        db: r.db.clone(),
        revisions: None,
    })
}

/// Replace the repository state, and close the open comparison: it belongs to
/// the state that was replaced. The lock order is the usual one, the repository
/// and then the comparison. A state of another folder that was opened in the
/// meantime is not overwritten.
fn replace(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    new: RepoState,
    before_replace: impl FnOnce(),
) -> Result<(), String> {
    before_replace();
    let mut repo_guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let mut open_guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    match repo_guard.as_ref() {
        Some(current) if current.root == new.root => {}
        _ => return Err("the repository changed while the comparison opened".to_owned()),
    }
    *repo_guard = Some(new);
    *open_guard = None;
    Ok(())
}

pub fn compare_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    base: &str,
    head: &str,
    before_replace: impl FnOnce(),
) -> Result<(), String> {
    if base.trim().is_empty() || head.trim().is_empty() {
        return Err("name two revisions: a branch, a tag or a commit".to_owned());
    }
    let new = probe(repository)?.compare_revisions(base, head)?;
    replace(repository, open, new, before_replace)
}

pub fn worktree_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    before_replace: impl FnOnce(),
) -> Result<(), String> {
    let new = probe(repository)?.back_to_worktree()?;
    replace(repository, open, new, before_replace)
}

/// The folder of the open repository.
fn root_of(repository: &Mutex<Option<RepoState>>) -> Result<std::path::PathBuf, String> {
    repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?
        .as_ref()
        .map(|r| r.root.clone())
        .ok_or_else(|| "no repository is open".to_owned())
}

/// Run a switch on a blocking thread (it reads Git). The refresh jobs are made
/// stale before the state is replaced, and that also ends the watcher, so the
/// watcher starts again after the switch, whether it worked or not.
async fn switch(
    app: tauri::AppHandle,
    run: impl FnOnce(
        &Mutex<Option<RepoState>>,
        &Open,
        &mut bool,
        &tauri::AppHandle,
    ) -> Result<(), String>
    + Send
    + 'static,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let repository = app.state::<Repository>();
        let open = app.state::<Open>();
        let root = root_of(&repository.0)?;
        let mut stale = false;
        let result = run(&repository.0, &open, &mut stale, &app);
        if stale {
            crate::live::start(&app, root);
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn compare_revisions(
    app: tauri::AppHandle,
    base: String,
    head: String,
) -> Result<(), String> {
    switch(app, move |repository, open, stale, app| {
        compare_in(repository, open, &base, &head, || {
            *stale = true;
            crate::live::invalidate(app);
        })
    })
    .await
}

#[tauri::command]
pub async fn compare_worktree(app: tauri::AppHandle) -> Result<(), String> {
    switch(app, move |repository, open, stale, app| {
        worktree_in(repository, open, || {
            *stale = true;
            crate::live::invalidate(app);
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Session;
    use diffy_comparison::{Snapshot, Source};
    use std::fs;
    use std::path::Path;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// Three commits: the second changes a file, adds one and renames one; the
    /// worktree then has an uncommitted change.
    fn fixture() -> (tempfile::TempDir, Mutex<Option<RepoState>>, Open) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        fs::write(p.join("a.txt"), "one\ntwo\n").unwrap();
        fs::write(p.join("old.txt"), "same\ncontent\nfor a rename\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c1"]);
        fs::write(p.join("a.txt"), "one\nTWO\n").unwrap();
        fs::write(p.join("b.txt"), "new\n").unwrap();
        git(p, &["mv", "old.txt", "new.txt"]);
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c2"]);
        fs::write(p.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c3"]);
        fs::write(p.join("a.txt"), "worktree change\n").unwrap();
        let mut state = RepoState::open(p).unwrap();
        state.db = Some(p.join("review.db"));
        (d, Mutex::new(Some(state)), Open::default())
    }

    fn paths(repository: &Mutex<Option<RepoState>>) -> Vec<(String, String)> {
        repository
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .files
            .iter()
            .map(|f| (f.path.clone(), format!("{:?}", f.status)))
            .collect()
    }

    #[test]
    fn two_revisions_list_their_changed_files_and_open_a_file_from_the_commits() {
        let (_d, repository, open) = fixture();
        // An open comparison of the worktree is closed by the switch.
        *open.0.lock().unwrap() = Some(Session::new(
            Snapshot::new(Source::File("l".into()), b"x".to_vec()),
            Snapshot::new(Source::File("r".into()), b"y".to_vec()),
        ));
        let mut stale = false;
        compare_in(&repository, &open, "HEAD~2", "HEAD~1", || stale = true).unwrap();
        assert!(
            stale,
            "the refresh jobs are made stale before the replacement"
        );
        assert!(open.0.lock().unwrap().is_none());
        assert_eq!(
            paths(&repository),
            [
                ("a.txt".into(), "Modified".into()),
                ("b.txt".into(), "Added".into()),
                ("new.txt".into(), "Renamed".into()),
            ]
        );
        let guard = repository.lock().unwrap();
        let state = guard.as_ref().unwrap();
        // The worktree change of a.txt is not part of the comparison.
        let c = state.session_for("a.txt").unwrap().comparison().unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("one\ntwo\n", "one\nTWO\n")
        );
        // A renamed file has its old path on the base side.
        let c = state.session_for("new.txt").unwrap().comparison().unwrap();
        assert_eq!(c.base, c.head);
        assert_eq!(c.base, "same\ncontent\nfor a rename\n");
        // An added file has an empty base.
        let c = state.session_for("b.txt").unwrap().comparison().unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("", "new\n"));
        assert!(state.session_for("c.txt").is_err());
    }

    #[test]
    fn a_branch_a_tag_and_an_abbreviated_id_name_a_commit_and_a_bad_name_is_an_error() {
        let (d, repository, open) = fixture();
        git(d.path(), &["branch", "topic", "HEAD~1"]);
        git(d.path(), &["tag", "v1", "HEAD~2"]);
        let short = git(d.path(), &["rev-parse", "--short", "HEAD"]);
        compare_in(&repository, &open, "v1", "topic", || {}).unwrap();
        assert_eq!(paths(&repository).len(), 3);
        compare_in(&repository, &open, " topic ", &short, || {}).unwrap();
        assert_eq!(paths(&repository), [("a.txt".into(), "Modified".into())]);
        let before = paths(&repository);
        for bad in ["", "  ", "no-such-branch", "HEAD:a.txt"] {
            assert!(
                compare_in(&repository, &open, bad, "HEAD", || {}).is_err(),
                "{bad:?}"
            );
        }
        // A refused comparison leaves the state as it was.
        assert_eq!(paths(&repository), before);
    }

    #[test]
    fn the_live_refresh_leaves_a_revision_comparison_alone_and_the_worktree_comes_back() {
        let (_d, repository, open) = fixture();
        compare_in(&repository, &open, "HEAD~2", "HEAD", || {}).unwrap();
        let before = paths(&repository);
        let refreshed = crate::live::refresh_in(&repository, &open, &|| false).unwrap();
        assert_eq!(refreshed, Some(false));
        assert_eq!(paths(&repository), before);
        worktree_in(&repository, &open, || {}).unwrap();
        // The worktree has the uncommitted change of a.txt only.
        assert_eq!(paths(&repository), [("a.txt".into(), "Modified".into())]);
        assert!(
            repository
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .revisions
                .is_none()
        );
    }

    #[test]
    fn the_same_revision_twice_has_no_changed_file() {
        let (_d, repository, open) = fixture();
        compare_in(&repository, &open, "HEAD", "main", || {}).unwrap();
        assert!(paths(&repository).is_empty());
    }

    #[test]
    fn no_open_repository_is_an_error() {
        let none = Mutex::new(None);
        assert!(compare_in(&none, &Open::default(), "a", "b", || {}).is_err());
        assert!(worktree_in(&none, &Open::default(), || {}).is_err());
    }
}
