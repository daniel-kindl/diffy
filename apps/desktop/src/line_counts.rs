//! The added and removed lines of the changed files (#688). A repository can have
//! tens of thousands of them, so the page asks only for the rows that it draws.

use crate::ipc::{RepoState, Repository};
use diffy_comparison::profile::Whitespace;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

/// The most files of one request.
const MAX_FILES: usize = 200;
/// A larger file has no counts: they must not make the list wait.
const MAX_BYTES: u64 = 1024 * 1024;

/// The size and the time of a file. `None` for a file that is not there.
type Stamp = Option<(u64, Option<SystemTime>)>;

/// What the counts of the page are from, for the live refresh. Each file has a stamp for
/// each worktree that is compared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    head: Option<String>,
    files: HashMap<String, [Stamp; 2]>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LineCount {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

fn stamp(root: &Path, path: &str) -> Stamp {
    // Git does not look behind a linked folder.
    // From the root, so that nothing behind a link is looked at.
    let mut folder = root.to_owned();
    let mut parts = Path::new(path).parent()?.components();
    if parts.any(|part| {
        folder.push(part);
        folder.is_symlink()
    }) {
        return None;
    }
    let meta = std::fs::symlink_metadata(root.join(path)).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// The commit and the stamps of the files now. Two commits do not change.
fn stamps<'a>(r: &RepoState, paths: impl Iterator<Item = &'a String>) -> Counted {
    if r.frozen_head().is_some() {
        return Counted::default();
    }
    let Ok(repos) = r.repos() else {
        return Counted::default();
    };
    let repo = repos.after;
    let root = repo.workdir().unwrap_or(&r.root);
    Counted {
        head: repo.head_commit().ok().flatten(),
        files: paths
            .map(|p| {
                let before = r.before_folder().and_then(|b| stamp(b, r.path_before(p)));
                (p.clone(), [before, stamp(root, p)])
            })
            .collect(),
    }
}

/// The counts as `git diff --numstat` gives them: no whitespace option applies. A
/// file with no text, a large file and one that cannot be read have none.
fn count(r: &RepoState, path: &str) -> Option<LineCount> {
    let mut session = r.session_up_to(path, MAX_BYTES).ok()?;
    session.set_whitespace(Whitespace::Exact);
    session.set_ignore_cr(false);
    session.set_ignore_blank_lines(false);
    let comparison = session.comparison().ok()?;
    if comparison.notice.is_some() {
        return None;
    }
    let lines = |range: &crate::ipc::Range| range.end - range.start;
    Some(LineCount {
        path: path.to_owned(),
        added: comparison.hunks.iter().map(|h| lines(&h.head)).sum(),
        removed: comparison.hunks.iter().map(|h| lines(&h.base)).sum(),
    })
}

fn counts_in(state: &Repository, paths: &[String]) -> Result<Vec<LineCount>, String> {
    if paths.len() > MAX_FILES {
        return Err(format!("at most {MAX_FILES} files are counted at once"));
    }
    let Some(copy) = crate::review::copy_open(state)? else {
        return Ok(Vec::new());
    };
    // The list of the page can be older than the changed files.
    let changed: HashSet<&str> = copy.files.iter().map(|f| f.path.as_str()).collect();
    let paths: Vec<&String> = paths
        .iter()
        .filter(|path| changed.contains(path.as_str()))
        .collect();
    // Before the read: a file that changes meanwhile is counted again.
    let counted = stamps(&copy, paths.iter().copied());
    let counts = paths.iter().filter_map(|path| count(&copy, path)).collect();
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    // Another repository may have been opened meanwhile.
    if let Some(r) = guard.as_mut().filter(|r| r.review_key == copy.review_key) {
        // Counts from an earlier commit stay out of date until the list is read again.
        if r.counted.files.is_empty() {
            r.counted.head = counted.head;
        }
        r.counted.files.extend(counted.files);
    }
    Ok(counts)
}

/// Whether a file that the page shows counts of has changed since. A file that was
/// modified before and after has the same entry in the list.
pub fn differs(repo: &Mutex<Option<RepoState>>) -> Result<bool, String> {
    let copy = repo
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?
        .as_ref()
        .filter(|r| !r.counted.files.is_empty())
        .map(crate::review::copy_of);
    Ok(copy.is_some_and(|r| stamps(&r, r.counted.files.keys()) != r.counted))
}

/// The page asks for the counts of the rows that it draws. It reads the files, so it
/// runs on a worker thread.
#[tauri::command(async)]
pub fn line_counts(
    state: tauri::State<'_, Repository>,
    paths: Vec<String>,
) -> Result<Vec<LineCount>, String> {
    counts_in(&state, &paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{git, init_with_a_txt};

    fn repository(dir: &Path) -> Repository {
        Repository(Mutex::new(Some(RepoState::open(dir).unwrap())))
    }

    fn asked(state: &Repository, paths: &[&str]) -> Vec<(String, u32, u32)> {
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        counts_in(state, &paths)
            .unwrap()
            .into_iter()
            .map(|c| (c.path, c.added, c.removed))
            .collect()
    }

    #[test]
    fn the_counts_are_the_changed_lines_of_each_text_file() {
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n2\n3\n", "first");
        std::fs::write(d.path().join("a.txt"), "1\ntwo\n3\n4\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "x\ny\n").unwrap();
        std::fs::write(d.path().join("data.bin"), b"\0\x01\n").unwrap();
        std::fs::write(d.path().join("large.txt"), "line\n".repeat(300_000)).unwrap();
        let state = repository(d.path());
        assert_eq!(
            asked(
                &state,
                &["a.txt", "new.txt", "data.bin", "large.txt", "../a.txt"]
            ),
            [("a.txt".into(), 2, 1), ("new.txt".into(), 2, 0)]
        );
        std::fs::remove_file(d.path().join("a.txt")).unwrap();
        assert_eq!(
            asked(&repository(d.path()), &["a.txt"]),
            [("a.txt".into(), 0, 3)]
        );
        counts_in(&state, &vec![String::new(); MAX_FILES + 1]).unwrap_err();
    }

    #[test]
    fn a_crlf_file_of_autocrlf_has_only_its_edited_lines() {
        let d = tempfile::tempdir().unwrap();
        let (main, topic) = (d.path().join("main"), d.path().join("topic"));
        std::fs::create_dir(&main).unwrap();
        init_with_a_txt(&main, "1\n2\n3\n", "first");
        // Git for Windows has it on.
        git(&main, &["config", "core.autocrlf", "false"]);
        let at = crate::shown::shown(&topic.display().to_string());
        git(&main, &["worktree", "add", "-q", "--detach", &at]);
        std::fs::write(main.join("a.txt"), "1\r\ntwo\r\n3\r\n").unwrap();
        // Without the setting, Git changes each line.
        assert_eq!(
            asked(&repository(&main), &["a.txt"]),
            [("a.txt".into(), 3, 3)]
        );
        git(&main, &["config", "core.autocrlf", "true"]);
        let one_line = [("a.txt".to_owned(), 1, 1)];
        assert_eq!(asked(&repository(&main), &["a.txt"]), one_line);
        // The other worktree has LF.
        let open = RepoState::open(&main).unwrap();
        let compared = open.compare_folder(&topic).unwrap();
        let state = Repository(Mutex::new(Some(compared)));
        assert_eq!(asked(&state, &["a.txt"]), one_line);
        let open = RepoState::open(&topic).unwrap();
        let compared = open.compare_folder(&main).unwrap();
        let state = Repository(Mutex::new(Some(compared)));
        assert_eq!(asked(&state, &["a.txt"]), one_line);
    }

    #[test]
    fn a_staged_rename_is_compared_with_the_old_path() {
        use diffy_review::explorer::Status;
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n2\n3\n4\n", "first");
        git(d.path(), &["mv", "a.txt", "moved.txt"]);
        let state = repository(d.path());
        let files = || {
            let guard = state.0.lock().unwrap();
            let files = guard.as_ref().unwrap().files.clone();
            files
                .into_iter()
                .map(|f| (f.path, f.status))
                .collect::<Vec<_>>()
        };
        let renamed = [("moved.txt".to_owned(), Status::Renamed)];
        assert_eq!(files(), renamed);
        assert_eq!(asked(&state, &["moved.txt"]), [("moved.txt".into(), 0, 0)]);
        // An edit that is not staged, and the live refresh.
        std::fs::write(d.path().join("moved.txt"), "1\ntwo\n3\n4\n").unwrap();
        crate::live::refresh_in(&state.0, &Default::default(), &|| false).unwrap();
        assert_eq!(files(), renamed);
        assert_eq!(asked(&state, &["moved.txt"]), [("moved.txt".into(), 1, 1)]);
        // The next commit has the new path, so nothing is renamed any more.
        let open = crate::ipc::Open::default();
        let label = || open.0.lock().unwrap().as_ref().unwrap().labels().0;
        let session = state
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session_for("moved.txt");
        *open.0.lock().unwrap() = Some(session.unwrap());
        assert_eq!(label(), "HEAD:a.txt");
        git(d.path(), &["commit", "-q", "-m", "second"]);
        crate::live::refresh_in(&state.0, &open, &|| false).unwrap();
        assert_eq!(label(), "HEAD:moved.txt");
        assert_eq!(files(), [("moved.txt".to_owned(), Status::Modified)]);
        assert_eq!(asked(&state, &["moved.txt"]), [("moved.txt".into(), 1, 1)]);
    }

    #[test]
    fn a_text_that_is_renamed_into_a_folder_of_lfs_shows_its_changes() {
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n2\n3\n4\n", "first");
        std::fs::create_dir(d.path().join("big")).unwrap();
        git(d.path(), &["mv", "a.txt", "big/a.txt"]);
        std::fs::write(d.path().join("big/a.txt"), "1\ntwo\n3\n4\n").unwrap();
        std::fs::write(d.path().join(".gitattributes"), "big/* filter=lfs\n").unwrap();
        let state = repository(d.path());
        assert_eq!(asked(&state, &["big/a.txt"]), [("big/a.txt".into(), 1, 1)]);
    }

    #[test]
    fn a_staged_new_file_stays_new_with_an_edit_that_is_not_staged() {
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n", "first");
        std::fs::write(d.path().join("b.txt"), "1\n").unwrap();
        git(d.path(), &["add", "b.txt"]);
        std::fs::write(d.path().join("b.txt"), "1\n2\n").unwrap();
        let state = repository(d.path());
        let status = state.0.lock().unwrap().as_ref().unwrap().files[0].status;
        assert_eq!(status, diffy_review::explorer::Status::Added);
        assert_eq!(asked(&state, &["b.txt"]), [("b.txt".into(), 2, 0)]);
    }

    #[test]
    fn no_option_of_the_view_changes_the_counts() {
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n2\n", "first");
        git(d.path(), &["config", "core.autocrlf", "false"]);
        std::fs::write(d.path().join("a.txt"), "1 \r\n2\r\n").unwrap();
        crate::ipc::set_start_view(crate::ipc::ViewOptions {
            ignore_cr: true,
            ignore_blank_lines: true,
            ..Whitespace::All.into()
        });
        let counts = asked(&repository(d.path()), &["a.txt"]);
        crate::ipc::set_start_view(crate::ipc::ViewOptions::default());
        assert_eq!(counts, [("a.txt".into(), 2, 2)]);
    }

    #[test]
    fn a_change_of_a_counted_file_or_of_the_commit_is_seen_and_no_other() {
        let d = tempfile::tempdir().unwrap();
        init_with_a_txt(d.path(), "1\n", "first");
        std::fs::write(d.path().join("b.txt"), "b\n").unwrap();
        std::fs::write(d.path().join("a.txt"), "1\n2\n").unwrap();
        let state = repository(d.path());
        assert!(!differs(&state.0).unwrap(), "nothing is counted yet");
        asked(&state, &["../a.txt"]);
        let counted = |state: &Repository| {
            let guard = state.0.lock().unwrap();
            guard.as_ref().unwrap().counted.files.len()
        };
        assert_eq!(counted(&state), 0, "only a changed file is watched");
        asked(&state, &["a.txt"]);
        std::fs::write(d.path().join("b.txt"), "b\nb\n").unwrap();
        assert!(!differs(&state.0).unwrap());
        std::fs::write(d.path().join("a.txt"), "1\n2\n3\n").unwrap();
        assert!(differs(&state.0).unwrap());
        // The list of files is equal, and the page is told all the same.
        let refreshed = crate::live::refresh_in(&state.0, &Default::default(), &|| false);
        assert_eq!(refreshed, Ok(Some(true)));
        asked(&state, &["a.txt"]);
        assert!(!differs(&state.0).unwrap());
        git(d.path(), &["commit", "-q", "--allow-empty", "-m", "second"]);
        assert!(differs(&state.0).unwrap());
        // The counts of another file after the commit do not hide it.
        asked(&state, &["b.txt"]);
        assert!(differs(&state.0).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_behind_a_linked_folder_has_no_stamp() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("real/deep")).unwrap();
        std::fs::write(root.join("real/deep/file"), "x").unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        assert!(stamp(&root, "real/deep/file").is_some());
        assert!(stamp(&root, "link").is_some());
        assert!(stamp(&root, "link/deep/file").is_none());
    }

    #[test]
    fn a_counted_file_can_change_in_each_of_two_worktrees() {
        let d = tempfile::tempdir().unwrap();
        let (main, topic) = (d.path().join("main"), d.path().join("topic"));
        std::fs::create_dir(&main).unwrap();
        init_with_a_txt(&main, "1\n", "first");
        let at = crate::shown::shown(&topic.display().to_string());
        git(&main, &["worktree", "add", "-q", "--detach", &at]);
        std::fs::write(topic.join("a.txt"), "1\n2\n").unwrap();
        let compared = RepoState::open(&main)
            .unwrap()
            .compare_folder(&topic)
            .unwrap();
        let state = Repository(Mutex::new(Some(compared)));
        assert_eq!(asked(&state, &["a.txt"]), [("a.txt".into(), 0, 1)]);
        for folder in [&topic, &main] {
            assert!(!differs(&state.0).unwrap());
            std::fs::write(folder.join("a.txt"), "1\n2\n3\n4\n").unwrap();
            assert!(differs(&state.0).unwrap());
            asked(&state, &["a.txt"]);
        }
    }
}
