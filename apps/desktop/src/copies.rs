//! Compare two worktrees of one repository. Both are live: the files are read as they
//! are in the two folders, whether they are committed or not.

use crate::ipc::{MAX_SIDE_BYTES, Scan, generated_attributes, is_lfs, lfs_file_is_unchanged};
use diffy_git::folder::{Stamp, same_content, settled_stamp};
use diffy_git::{GitError, Repo, WorktreeEntry, WorktreeKind, lfs_unchanged};
use diffy_review::explorer::{ChangedFile, Status};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The repository of the worktree in `folder`. When the worktree is gone, a repository
/// around the folder is not taken for it.
pub(crate) fn open(folder: &Path) -> Result<Repo, String> {
    Repo::discover(folder)
        .ok()
        .filter(|repo| root_of(repo).is_some_and(|root| root == folder))
        .ok_or_else(|| {
            let folder = crate::shown::shown(&folder.display().to_string());
            format!("{folder} is not a worktree any more")
        })
}

/// The Git folder that all worktrees of a repository share.
pub(crate) fn common_dir(repo: &Repo) -> Option<PathBuf> {
    let [_, common] = repo.git_dirs();
    common.canonicalize().ok()
}

/// The same as `open` for a worktree of the repository with this common Git folder.
pub(crate) fn open_in(folder: &Path, common: &Path) -> Result<Repo, String> {
    let repo = open(folder)?;
    if common_dir(&repo).as_deref() == Some(common) {
        return Ok(repo);
    }
    let folder = crate::shown::shown(&folder.display().to_string());
    Err(format!("{folder} is not a worktree of this repository"))
}

/// The repositories of two worktrees that are compared. Another repository can be in the
/// folder of a worktree that is gone: it is not compared.
pub(crate) fn open_pair(before: &Path, after: &Path) -> Result<[Repo; 2], String> {
    let after = open(after)?;
    let common = common_dir(&after).ok_or("the Git folder cannot be read")?;
    Ok([open_in(before, &common)?, after])
}

/// The canonical folder of a worktree.
pub(crate) fn root_of(repo: &Repo) -> Option<PathBuf> {
    repo.workdir()?.canonicalize().ok()
}

/// A worktree with what Git says about its files.
struct Copy {
    repo: Repo,
    head: Option<String>,
    /// The paths that are not as in `HEAD`.
    entries: BTreeMap<String, WorktreeEntry>,
}

impl Copy {
    fn of(repo: Repo) -> Result<Self, String> {
        let entries = repo.worktree_status_by_path().map_err(|e| e.to_string())?;
        let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
        let filters = repo.filter_attribute(&paths).unwrap_or_else(|e| {
            tracing::warn!("the filter attributes are not used: {e}");
            HashMap::new()
        });
        Ok(Self {
            head: repo.head_commit().map_err(|e| e.to_string())?,
            entries: entries
                .into_iter()
                .filter(|e| !lfs_file_is_unchanged(&repo, &filters, e))
                .map(|e| (e.path.clone(), e))
                .collect(),
            repo,
        })
    }

    /// Does this worktree have the file? An ignored file is no part of it.
    fn has(&self, path: &str) -> bool {
        let Some(entry) = self.entries.get(path) else {
            return self
                .head
                .as_ref()
                .is_some_and(|head| self.repo.has_entry(head, path).unwrap_or(false));
        };
        let deleted = Some(WorktreeKind::Deleted);
        if !entry.untracked && (entry.staged == deleted || entry.unstaged == deleted) {
            return false;
        }
        // A folder can be in the place of the file, and a conflict can have no file. The
        // limit keeps the content unread.
        self.repo
            .submodule_commit_now(path)
            .is_ok_and(|id| id.is_some())
            || !matches!(self.repo.read_worktree_file_up_to(path, 0), Ok(None))
    }

    fn is_conflict(&self, path: &str) -> bool {
        let entry = self.entries.get(path);
        entry.is_some_and(|e| e.unstaged == Some(WorktreeKind::Conflict))
    }
}

/// The files that differ between the worktree `before` and the worktree `after`. A path
/// that is as in `HEAD` on both sides differs when the two commits do. Each other one is
/// read on both sides. A rename is found only when it is exact and committed.
pub(crate) fn scan([before, after]: [Repo; 2]) -> Result<Scan, String> {
    let (before, after) = (Copy::of(before)?, Copy::of(after)?);
    let Scan {
        files: committed,
        mut renamed_from,
    } = between_heads(&before, &after)?;
    let dirty: BTreeSet<&String> = before.entries.keys().chain(after.entries.keys()).collect();
    let mut all: BTreeMap<String, ChangedFile> = BTreeMap::new();
    for file in committed {
        if let Some(from) = renamed_from.get(&file.path).cloned()
            && (dirty.contains(&from) || dirty.contains(&file.path))
        {
            renamed_from.remove(&file.path);
            // The attribute of the old path is not known: the built-in list decides.
            let old = changed(&from, Status::Deleted, None);
            let new = changed(&file.path, Status::Added, file.generated_attribute);
            all.extend([old, new].map(|f| (f.path.clone(), f)));
        } else {
            all.insert(file.path.clone(), file);
        }
    }
    let paths: Vec<String> = dirty.into_iter().cloned().collect();
    let attributes = generated_attributes(&after.repo, &paths);
    for path in paths {
        match status(&before, &after, &path) {
            Some(status) => {
                let attribute = attributes.get(&path).copied().flatten();
                all.insert(path.clone(), changed(&path, status, attribute));
            }
            None => {
                all.remove(&path);
            }
        }
    }
    Ok(Scan {
        files: all.into_values().collect(),
        renamed_from,
    })
}

fn changed(path: &str, status: Status, generated_attribute: Option<bool>) -> ChangedFile {
    ChangedFile {
        path: path.to_owned(),
        status,
        generated_attribute,
        reviewed: false,
    }
}

/// The changes between the two commits. A branch can have none yet.
fn between_heads(before: &Copy, after: &Copy) -> Result<Scan, String> {
    match (before.head.as_deref(), after.head.as_deref()) {
        (Some(old), new) => crate::ipc::scan_commits(&after.repo, old, new),
        (None, Some(new)) => {
            let mut scan = crate::ipc::scan_commits(&after.repo, new, None)?;
            for file in &mut scan.files {
                file.status = Status::Added;
            }
            Ok(scan)
        }
        (None, None) => Ok(Scan::default()),
    }
}

/// What happened to a path that one of the two worktrees changed. `None` when it is the
/// same in both.
fn status(before: &Copy, after: &Copy, path: &str) -> Option<Status> {
    // It stays one until the person resolves it.
    if after.is_conflict(path) {
        return Some(Status::Conflict);
    }
    match (before.has(path), after.has(path)) {
        (false, false) => None,
        (false, true) => Some(Status::Added),
        (true, false) => Some(Status::Deleted),
        (true, true) => (!is_same(&before.repo, &after.repo, path)).then_some(Status::Modified),
    }
}

/// Is the file the same in both worktrees? What cannot be read counts as changed.
fn is_same(before: &Repo, after: &Repo, path: &str) -> bool {
    let modules = [before, after].map(|repo| repo.submodule_commit_now(path).ok().flatten());
    if modules.iter().any(Option::is_some) {
        return modules[0] == modules[1];
    }
    let limit = MAX_SIDE_BYTES as u64;
    let too_large = |e: &GitError| matches!(e, GitError::TooLarge(_));
    let read = |repo: &Repo| repo.read_worktree_file_up_to(path, limit);
    let same = match (read(before), read(after)) {
        (Ok(Some(old)), Ok(Some(new))) => {
            old == new
                || stored_as_same([(before, &old), (after, &new)], path, limit)
                || ((lfs_unchanged(&old, &new) || lfs_unchanged(&new, &old)) && is_lfs(after, path))
        }
        // One worktree can have the pointer and the other one the content.
        (Ok(Some(pointer)), Err(e)) if too_large(&e) => is_content_of(after, path, &pointer),
        (Err(e), Ok(Some(pointer))) if too_large(&e) => is_content_of(before, path, &pointer),
        (Err(old), Err(new)) if too_large(&old) && too_large(&new) => {
            large_is_same(before, after, path)
        }
        _ => false,
    };
    // The same content can have another mode, such as an executable file.
    same && after.same_mode_in(before, path).unwrap_or(false)
}

/// Does Git store both as the same content, such as with other line endings?
fn stored_as_same(sides: [(&Repo, &Vec<u8>); 2], path: &str, limit: u64) -> bool {
    if sides.iter().all(|(_, bytes)| is_stored_as_is(bytes)) {
        return false;
    }
    let [old, new] = sides.map(|(repo, bytes)| repo.stored_form(path, bytes, limit).ok());
    old.is_some() && old == new
}

/// Git changes only line endings, `$Id$` and encodings, and plain ASCII is the same in
/// each encoding but the ones with zero bytes. The attributes need not be read then, for
/// thousands of files at each refresh.
fn is_stored_as_is(bytes: &[u8]) -> bool {
    let special = |b: &u8| !b.is_ascii() || matches!(b, b'\r' | b'\0');
    !bytes.iter().any(special) && !bytes.windows(3).any(|w| w == b"$Id")
}

fn is_content_of(repo: &Repo, path: &str, pointer: &[u8]) -> bool {
    is_lfs(repo, path) && repo.lfs_worktree_unchanged(path, pointer).unwrap_or(false)
}

type LargePair = HashMap<[PathBuf; 2], ([Stamp; 2], bool)>;

/// The same for two files that are too large to keep in memory. A pair that did not
/// change is not read again by the next refresh.
fn large_is_same(before: &Repo, after: &Repo, path: &str) -> bool {
    static KNOWN: OnceLock<Mutex<LargePair>> = OnceLock::new();
    let (Some(old), Some(new)) = (root_of(before), root_of(after)) else {
        return false;
    };
    let rel = Path::new(path);
    let stamps = settled_stamp(&old, rel).zip(settled_stamp(&new, rel));
    let stamps = stamps.map(<[Stamp; 2]>::from);
    let pair = [old.join(rel), new.join(rel)];
    let known = KNOWN.get_or_init(Mutex::default);
    if let Ok(known) = known.lock()
        && let Some((seen, same)) = known.get(&pair)
        && stamps == Some(*seen)
    {
        return *same;
    }
    let same = matches!(same_content(&old, rel, &new, rel, &|| true), Ok(Some(true)));
    if let Some(stamps) = stamps
        && let Ok(mut known) = known.lock()
    {
        known.insert(pair, (stamps, same));
    }
    same
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(before: &Path, after: &Path) -> Result<Scan, String> {
        super::scan(open_pair(before, after)?)
    }
    use crate::ipc::{Open, RepoState};
    use crate::live::refresh_in;
    use crate::review::{AddFindingInput, add_finding, findings, mark_reviewed, reviewed_paths};
    use crate::revisions::{Choice, SideDto, SideName, SidesDto, choose_in};
    use crate::testutil::git;
    use std::fs;

    struct Copies {
        _folder: tempfile::TempDir,
        /// The main worktree, on `main`.
        main: PathBuf,
        /// A linked one, on `topic`.
        topic: PathBuf,
        state: Mutex<Option<RepoState>>,
        open: Open,
    }

    fn write(folder: &Path, path: &str, text: &str) {
        fs::write(folder.join(path), text).unwrap();
    }

    fn commit(folder: &Path) {
        git(folder, &["add", "-A"]);
        git(folder, &["commit", "-q", "-m", "next"]);
    }

    /// Two worktrees of one commit with these files, and `main` is open.
    fn copies(files: &[&str]) -> Copies {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let (main, topic) = (root.join("shop"), root.join("shop-topic"));
        fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        for path in files {
            write(&main, path, &format!("{path}\none\n"));
        }
        commit(&main);
        let at = crate::shown::shown(&topic.display().to_string());
        git(&main, &["worktree", "add", "-q", "-b", "topic", &at]);
        let mut state = RepoState::open(&main).unwrap();
        state.db = Some(root.join("review.db"));
        Copies {
            _folder: folder,
            main,
            topic,
            state: Mutex::new(Some(state)),
            open: Open::default(),
        }
    }

    fn listed(scan: &Scan) -> Vec<(&str, Status)> {
        let files = scan.files.iter();
        files.map(|f| (f.path.as_str(), f.status)).collect()
    }

    impl Copies {
        fn choose(&self, side: SideName, folder: &Path) -> SidesDto {
            let choice = Choice::WorkingCopy {
                folder: Some(folder.to_str().unwrap().to_owned()),
            };
            choose_in(&self.state, &self.open, side, &choice, || {}).unwrap()
        }

        fn with<T>(&self, f: impl FnOnce(&RepoState) -> T) -> T {
            f(self.state.lock().unwrap().as_ref().unwrap())
        }

        fn files(&self) -> Vec<(String, Status)> {
            self.with(|r| r.files.iter().map(|f| (f.path.clone(), f.status)).collect())
        }

        fn texts(&self, path: &str) -> (String, String) {
            let c = self.with(|r| r.session_for(path).unwrap().comparison().unwrap());
            (c.base, c.head)
        }

        fn refresh(&self) -> Option<bool> {
            refresh_in(&self.state, &self.open, &|| false).unwrap()
        }
    }

    fn finding(path: &str) -> AddFindingInput {
        AddFindingInput {
            path: path.into(),
            start_line: 1,
            end_line: 1,
            severity: "major".into(),
            category: "correctness".into(),
            notes: "why".into(),
        }
    }

    fn names(sides: &SidesDto) -> [&str; 2] {
        [&sides.before, &sides.after].map(|side| match side {
            SideDto::WorkingCopy { folder, .. } => folder.as_deref().unwrap_or("-"),
            _ => "commit",
        })
    }

    /// Each kind of change on each side, committed or not, and the ones that end equal.
    #[test]
    fn two_worktrees_list_the_files_that_differ_on_the_disk() {
        let c = copies(&[
            "same",
            "ahead",
            "here",
            "there",
            "both",
            "equal",
            "gone",
            "dropped",
            "moved",
            "moved-edit",
            "unstaged-gone",
            "untracked-now",
        ]);
        let (main, topic) = (&c.main, &c.topic);
        write(topic, "ahead", "two\n");
        write(topic, "new", "new\n");
        git(topic, &["rm", "-q", "gone"]);
        git(topic, &["mv", "moved", "moved-to"]);
        git(topic, &["mv", "moved-edit", "moved-edit-to"]);
        commit(topic);
        write(topic, "there", "two\n");
        write(topic, "both", "topic\n");
        write(topic, "equal", "two\n");
        write(topic, "moved-edit-to", "an edit\n");
        write(topic, "loose", "loose\n");
        write(topic, "loose-both", "loose\n");
        fs::remove_file(topic.join("unstaged-gone")).unwrap();
        // It is in the folder, but no longer in the index.
        git(topic, &["rm", "-q", "--cached", "untracked-now"]);
        write(main, "here", "two\n");
        write(main, "both", "main\n");
        // One is committed here and the other one is not.
        write(main, "equal", "two\n");
        commit(main);
        write(main, "loose-both", "loose\n");
        write(main, "loose-here", "loose\n");
        git(main, &["rm", "-q", "dropped"]);

        let found = scan(main, topic).unwrap();
        use Status::{Added, Deleted, Modified, Renamed};
        let expected = [
            ("ahead", Modified),
            ("both", Modified),
            ("dropped", Added),
            ("gone", Deleted),
            ("here", Modified),
            ("loose", Added),
            ("loose-here", Deleted),
            ("moved-edit", Deleted),
            ("moved-edit-to", Added),
            ("moved-to", Renamed),
            ("new", Added),
            ("there", Modified),
            ("unstaged-gone", Deleted),
        ];
        assert_eq!(listed(&found), expected);
        let renames: Vec<_> = found.renamed_from.into_iter().collect();
        assert_eq!(renames, [("moved-to".to_owned(), "moved".to_owned())]);

        // The other way around it is the same list with the sides changed.
        let back = scan(topic, main).unwrap();
        let turned = expected.map(|(path, status)| match status {
            Added => (path, Deleted),
            Deleted => (path, Added),
            Renamed => ("moved", Renamed),
            other => (path, other),
        });
        let mut turned = turned.to_vec();
        turned.sort_by_key(|(path, _)| *path);
        assert_eq!(listed(&back), turned);
    }

    #[test]
    fn a_file_shows_as_it_is_in_the_two_folders() {
        let c = copies(&["a", "moved", "gone"]);
        write(&c.topic, "a", "committed there\n");
        git(&c.topic, &["mv", "moved", "moved-to"]);
        git(&c.topic, &["rm", "-q", "gone"]);
        write(&c.topic, "new", "new\n");
        commit(&c.topic);
        write(&c.main, "a", "not committed here\n");
        let sides = c.choose(SideName::After, &c.topic);
        assert_eq!(names(&sides), ["commit", "shop-topic"]);
        let sides = c.choose(SideName::Before, &c.main);
        assert_eq!(names(&sides), ["shop", "shop-topic"]);
        assert_eq!(sides.project, "shop-topic");
        let text = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            c.texts("a"),
            text("not committed here\n", "committed there\n")
        );
        assert_eq!(c.texts("moved-to"), text("moved\none\n", "moved\none\n"));
        assert_eq!(c.texts("gone"), text("gone\none\n", ""));
        assert_eq!(c.texts("new"), text("", "new\n"));
        let labels = c.with(|r| r.session_for("moved-to").unwrap().labels());
        assert_eq!(labels, text("worktree:moved", "moved-to"));
    }

    #[test]
    fn a_file_that_one_side_ignores_is_no_part_of_that_side() {
        let c = copies(&["a"]);
        write(&c.main, ".gitignore", "data\n");
        write(&c.main, "data", "ignored\n");
        write(&c.topic, "data", "here\n");
        c.choose(SideName::Before, &c.topic);
        let here = |path: &str| (path.to_owned(), Status::Added);
        let gone = |path: &str| (path.to_owned(), Status::Deleted);
        assert_eq!(c.files(), [here(".gitignore"), gone("data")]);
        assert_eq!(c.texts("data"), ("here\n".to_owned(), String::new()));
        c.choose(SideName::After, &c.topic);
        c.choose(SideName::Before, &c.main);
        // The two changed places, and the comparison is the same one.
        assert_eq!(c.files(), [here(".gitignore"), gone("data")]);
        assert_eq!(c.texts("data"), (String::new(), "here\n".to_owned()));
    }

    #[test]
    fn choosing_the_other_worktree_changes_the_places_and_keeps_the_review() {
        let c = copies(&["a", "b"]);
        write(&c.topic, "a", "topic\n");
        write(&c.topic, "b", "topic\n");
        let sides = c.choose(SideName::Before, &c.topic);
        assert_eq!(names(&sides), ["shop-topic", "shop"]);
        c.with(|r| mark_reviewed(r, "a").unwrap());
        c.with(|r| add_finding(r, &finding("b")).unwrap());
        let has_review = || {
            c.with(|r| {
                (
                    reviewed_paths(r).unwrap().contains("a"),
                    findings(r).unwrap().len(),
                )
            })
        };
        assert_eq!(has_review(), (true, 1));

        for side in [SideName::Before, SideName::After] {
            let sides = c.choose(side, &c.main);
            let expected = match side {
                SideName::Before => ["shop", "shop-topic"],
                SideName::After => ["shop-topic", "shop"],
            };
            assert_eq!(names(&sides), expected);
            assert_eq!(c.with(|r| r.root.clone()), c.main);
            assert_eq!(has_review(), (true, 1));
        }
        // The work that is not committed has a review of its own.
        crate::revisions::worktree_in(&c.state, &c.open, || {}).unwrap();
        write(&c.main, "a", "main\n");
        c.refresh();
        assert_eq!(has_review(), (false, 0));
    }

    /// The review is for the pair, also after Diffy forgot how it was compared.
    #[test]
    fn a_pair_keeps_its_review_when_it_is_chosen_in_the_other_order() {
        let c = copies(&["a"]);
        write(&c.topic, "a", "topic\n");
        c.choose(SideName::Before, &c.main);
        let sides = c.choose(SideName::After, &c.topic);
        assert_eq!(names(&sides), ["shop", "shop-topic"]);
        c.with(|r| add_finding(r, &finding("a")).unwrap());
        let db = c.with(|r| r.db.clone());
        let reopen = || {
            let mut opened = RepoState::open(&c.main).unwrap();
            opened.db = db.clone();
            *c.state.lock().unwrap() = Some(opened);
        };
        reopen();
        let sides = c.choose(SideName::Before, &c.topic);
        assert_eq!(names(&sides), ["shop-topic", "shop"]);
        assert_eq!(c.with(|r| findings(r).unwrap().len()), 1);
        // Only the view is mirrored: the left text is the one of the left name.
        let c_a = c.texts("a");
        assert_eq!(c_a, ("topic\n".to_owned(), "a\none\n".to_owned()));

        // Each order can have a review of its own from before. The chosen one shows.
        let mut other = RepoState::open(&c.main).unwrap();
        other = other.compare_folder(&c.topic).unwrap();
        other.db = db.clone();
        add_finding(&other, &finding("a")).unwrap();
        add_finding(&other, &finding("a")).unwrap();
        reopen();
        c.choose(SideName::Before, &c.topic);
        assert_eq!(c.with(|r| findings(r).unwrap().len()), 2);
        reopen();
        c.choose(SideName::Before, &c.main);
        let sides = c.choose(SideName::After, &c.topic);
        assert_eq!(names(&sides), ["shop", "shop-topic"]);
        assert_eq!(c.with(|r| findings(r).unwrap().len()), 1);
    }

    #[test]
    fn another_version_can_be_chosen_after_the_newer_worktree_is_gone() {
        let c = copies(&["a"]);
        write(&c.main, "a", "main\n");
        let at = crate::shown::shown(&c.topic.display().to_string());
        for chosen in ["topic", "named", "working copy", "uncommitted"] {
            c.choose(SideName::Before, &c.main);
            c.choose(SideName::After, &c.topic);
            git(&c.main, &["worktree", "remove", "--force", &at]);
            refresh_in(&c.state, &c.open, &|| false).unwrap_err();
            let versions = c.with(crate::revisions::versions_in).unwrap();
            assert!(versions.branches.iter().any(|b| b.name == "topic"));
            let choose = |choice| choose_in(&c.state, &c.open, SideName::After, &choice, || {});
            let sides = match chosen {
                "topic" => choose(Choice::Revision {
                    name: chosen.into(),
                }),
                "named" => choose(Choice::WorkingCopy {
                    folder: Some(c.main.to_str().unwrap().to_owned()),
                }),
                // The list has no names when one working copy is left.
                "working copy" => choose(Choice::WorkingCopy { folder: None }),
                _ => crate::revisions::worktree_in(&c.state, &c.open, || {}),
            }
            .unwrap();
            let expected = match chosen {
                "topic" => ["-", "commit"],
                // It was on the other side, and the last commit takes its place there.
                _ => ["commit", "-"],
            };
            assert_eq!(names(&sides), expected);
            assert_eq!(c.files(), [("a".to_owned(), Status::Modified)]);
            git(&c.main, &["worktree", "add", "-q", &at, "topic"]);
        }
    }

    #[test]
    fn a_repository_around_both_folders_shows_no_versions() {
        let c = copies(&["a"]);
        c.choose(SideName::Before, &c.main);
        c.choose(SideName::After, &c.topic);
        for folder in [&c.topic, &c.main] {
            std::fs::remove_dir_all(folder).unwrap();
            std::fs::create_dir(folder).unwrap();
        }
        git(c.main.parent().unwrap(), &["init", "-q"]);
        c.with(crate::revisions::versions_in).unwrap_err();
        crate::revisions::worktree_in(&c.state, &c.open, || {}).unwrap_err();
    }

    #[test]
    fn a_change_in_either_folder_refreshes_the_list_the_file_and_the_marks() {
        let c = copies(&["a", "b"]);
        write(&c.topic, "a", "topic\n");
        c.choose(SideName::Before, &c.topic);
        *c.open.0.lock().unwrap() = Some(c.with(|r| r.session_for("a").unwrap()));
        c.with(|r| mark_reviewed(r, "a").unwrap());
        let reviewed = || c.with(|r| reviewed_paths(r).unwrap().len());
        assert_eq!((c.refresh(), reviewed()), (Some(false), 1));

        let shown = || {
            let guard = c.open.0.lock().unwrap();
            guard.as_ref().unwrap().comparison().unwrap().base
        };
        write(&c.topic, "a", "topic again\n");
        assert_eq!((c.refresh(), reviewed()), (Some(true), 0));
        assert_eq!(shown(), "topic again\n");
        write(&c.topic, "b", "topic\n");
        assert_eq!(c.refresh(), Some(true));
        assert_eq!(c.files().len(), 2);
        write(&c.main, "a", "main\n");
        assert_eq!(c.refresh(), Some(true));
        // A commit changes no file.
        commit(&c.topic);
        assert_eq!((c.refresh(), c.files().len()), (Some(false), 2));
        write(&c.main, "a", "topic again\n");
        assert_eq!(c.refresh(), Some(true));
        assert_eq!(c.files(), [("b".to_owned(), Status::Modified)]);
        assert_eq!(shown(), "topic again\n");

        // The folder is gone: the page is told, and no other repository is compared.
        let at = crate::shown::shown(&c.topic.display().to_string());
        git(&c.main, &["worktree", "remove", "--force", &at]);
        let gone = refresh_in(&c.state, &c.open, &|| false).unwrap_err();
        assert!(gone.ends_with("is not a worktree any more"), "{gone}");
    }

    #[test]
    fn a_worktree_in_the_other_one_is_not_taken_for_it_when_it_is_gone() {
        let c = copies(&["a"]);
        let inside = c.main.join("trees");
        let at = crate::shown::shown(&inside.display().to_string());
        git(&c.main, &["worktree", "add", "-q", "--detach", &at]);
        write(&inside, "a", "inside\n");
        write(&c.topic, "a", "topic\n");
        for side in [SideName::Before, SideName::After] {
            c.choose(side, &inside);
            let other = match side {
                SideName::Before => SideName::After,
                SideName::After => SideName::Before,
            };
            c.choose(other, &c.topic);
            assert!(c.files().contains(&("a".to_owned(), Status::Modified)));
            fs::rename(&inside, c.main.join("away")).unwrap();
            fs::create_dir(&inside).unwrap();
            refresh_in(&c.state, &c.open, &|| false).unwrap_err();
            assert!(c.with(|r| r.session_for("a").is_err()));
            assert!(c.with(|r| mark_reviewed(r, "a").is_err()));
            assert!(c.with(|r| add_finding(r, &finding("a")).is_err()));
            let main = Choice::WorkingCopy {
                folder: Some(c.main.to_str().unwrap().to_owned()),
            };
            if matches!(side, SideName::After) {
                // `main` is around the folder that is gone.
                choose_in(&c.state, &c.open, other, &main, || {}).unwrap_err();
                let sides = c.with(SidesDto::of);
                assert_eq!(names(&sides), ["shop-topic", "trees"]);
            }
            let head = Choice::Revision {
                name: "HEAD".into(),
            };
            choose_in(&c.state, &c.open, other, &head, || {}).unwrap_err();
            // Another worktree takes the place of the one that is gone.
            let sides = choose_in(&c.state, &c.open, side, &main, || {}).unwrap();
            assert!(names(&sides).contains(&"shop"));
            fs::remove_dir(&inside).unwrap();
            fs::rename(c.main.join("away"), &inside).unwrap();
        }
    }

    #[test]
    fn an_open_file_that_both_sides_ignore_now_is_on_no_side() {
        let c = copies(&["a"]);
        write(&c.main, "data", "main\n");
        write(&c.topic, "data", "topic\n");
        c.choose(SideName::Before, &c.topic);
        *c.open.0.lock().unwrap() = Some(c.with(|r| r.session_for("data").unwrap()));
        for folder in [&c.main, &c.topic] {
            write(folder, ".gitignore", "data\n");
        }
        assert_eq!(c.refresh(), Some(true));
        assert!(c.files().is_empty());
        let shown = c.open.0.lock().unwrap().as_ref().unwrap().comparison();
        let shown = shown.unwrap();
        assert_eq!((shown.base.as_str(), shown.head.as_str()), ("", ""));
        // It is not read, whatever its size is.
        let file = fs::File::create(c.main.join("data")).unwrap();
        file.set_len(MAX_SIDE_BYTES as u64 + 1).unwrap();
        c.with(|r| r.reread_session("data").map(|_| ())).unwrap();
    }

    #[test]
    fn a_file_that_is_ignored_since_the_last_refresh_is_not_read() {
        let c = copies(&["a"]);
        write(&c.main, "data", "main\n");
        write(&c.topic, "data", "topic\n");
        c.choose(SideName::Before, &c.topic);
        c.with(|r| mark_reviewed(r, "data").unwrap());
        write(&c.main, ".gitignore", "data\n");
        assert_eq!(c.texts("data"), ("topic\n".to_owned(), String::new()));
        assert!(c.with(|r| reviewed_paths(r).unwrap().is_empty()));
        write(&c.topic, ".gitignore", "data\n");
        assert_eq!(c.texts("data"), (String::new(), String::new()));
    }

    #[test]
    fn another_repository_in_the_folder_of_a_worktree_is_not_compared() {
        let c = copies(&["a"]);
        write(&c.topic, "a", "topic\n");
        c.choose(SideName::Before, &c.topic);
        fs::remove_dir_all(&c.topic).unwrap();
        fs::create_dir(&c.topic).unwrap();
        git(&c.topic, &["init", "-q", "-b", "main"]);
        write(&c.topic, "a", "another\n");
        commit(&c.topic);
        let error = refresh_in(&c.state, &c.open, &|| false).unwrap_err();
        assert!(error.contains("is not a worktree"), "{error}");
        assert!(c.with(|r| r.session_for("a").is_err()));
        assert!(c.with(|r| mark_reviewed(r, "a").is_err()));
        let head = Choice::Revision {
            name: "HEAD".into(),
        };
        // The clone is not reviewed in place of the worktree.
        choose_in(&c.state, &c.open, SideName::After, &head, || {}).unwrap_err();

        // The same on the newer side: the versions are the ones of the worktree that is left.
        let c = copies(&["a"]);
        c.choose(SideName::Before, &c.main);
        c.choose(SideName::After, &c.topic);
        fs::remove_dir_all(&c.topic).unwrap();
        fs::create_dir(&c.topic).unwrap();
        git(&c.topic, &["init", "-q", "-b", "strange"]);
        commit_empty(&c.topic);
        let versions = c.with(crate::revisions::versions_in).unwrap();
        let branches: Vec<&str> = versions.branches.iter().map(|b| b.name.as_str()).collect();
        assert!(branches.contains(&"main") && !branches.contains(&"strange"));
        choose_in(&c.state, &c.open, SideName::Before, &head, || {}).unwrap_err();
        let sides = c.choose(SideName::After, &c.main);
        assert_eq!(names(&sides), ["commit", "-"]);
        assert_eq!(c.with(|r| r.root.clone()), c.main);
    }

    fn commit_empty(folder: &Path) {
        git(folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    }

    #[test]
    fn a_conflict_has_no_ignored_file_of_the_other_side() {
        let c = copies(&["a"]);
        write(&c.topic, "data", "topic\n");
        commit(&c.topic);
        git(&c.main, &["switch", "-q", "-c", "next"]);
        write(&c.main, "data", "main\n");
        commit(&c.main);
        let merged = crate::testutil::git_output(&c.topic, &["merge", "-q", "next"]);
        assert!(!merged.status.success());
        git(&c.main, &["switch", "-q", "main"]);
        write(&c.main, ".gitignore", "data\n");
        write(&c.main, "data", "ignored\n");
        c.choose(SideName::After, &c.topic);
        c.choose(SideName::Before, &c.main);
        assert!(c.files().contains(&("data".to_owned(), Status::Conflict)));
        assert_eq!(c.texts("data").0, "");
    }

    #[cfg(unix)]
    #[test]
    fn a_reviewed_file_needs_review_when_its_mode_changes_on_a_side() {
        use std::os::unix::fs::PermissionsExt;
        let c = copies(&["a"]);
        write(&c.topic, "a", "topic\n");
        c.choose(SideName::Before, &c.topic);
        for folder in [&c.topic, &c.main] {
            c.with(|r| mark_reviewed(r, "a").unwrap());
            assert!(c.with(|r| reviewed_paths(r).unwrap().contains("a")));
            let executable = fs::Permissions::from_mode(0o755);
            fs::set_permissions(folder.join("a"), executable).unwrap();
            assert!(c.with(|r| reviewed_paths(r).unwrap().is_empty()));
        }
    }

    #[test]
    fn a_subfolder_that_is_open_is_its_worktree() {
        let c = copies(&["a"]);
        let sub = c.main.join("sub");
        fs::create_dir(&sub).unwrap();
        write(&c.topic, "a", "topic\n");
        c.choose(SideName::Before, &c.topic);
        c.with(|r| add_finding(r, &finding("a")).unwrap());
        let db = c.with(|r| r.db.clone());
        let mut opened = RepoState::open(&sub).unwrap();
        opened.db = db;
        *c.state.lock().unwrap() = Some(opened);
        c.choose(SideName::Before, &c.topic);
        // It is the same pair, so it has the same review.
        assert_eq!(c.with(|r| findings(r).unwrap().len()), 1);
        assert_eq!(c.files(), [("a".to_owned(), Status::Modified)]);
        // The whole worktree is watched, as the list has its files.
        assert!(c.with(|r| r.folders().eq([&*c.main, &*c.topic])));
        // The worktree of the open folder is not compared with itself.
        let sides = c.choose(SideName::Before, &c.main);
        assert_eq!(names(&sides), ["shop", "shop-topic"]);
        let SideDto::WorkingCopy { path, .. } = sides.before else {
            panic!("a commit");
        };
        assert_eq!(path, c.main.display().to_string());

        // Another repository in the subfolder is not the one of the pair.
        git(&sub, &["init", "-q"]);
        let versions = c.with(crate::revisions::versions_in).unwrap();
        assert!(versions.branches.iter().any(|b| b.name == "topic"));
        let head = Choice::Revision {
            name: "HEAD".into(),
        };
        choose_in(&c.state, &c.open, SideName::After, &head, || {}).unwrap();
        assert_eq!(c.with(|r| r.root.clone()), c.main);
        assert_eq!(c.files(), [("sub".to_owned(), Status::Added)]);
        *c.state.lock().unwrap() = None;
        fs::remove_dir_all(sub.join(".git")).unwrap();
        let opened = RepoState::open(&sub).unwrap();
        *c.state.lock().unwrap() = Some(opened);
        c.choose(SideName::Before, &c.topic);
        git(&sub, &["init", "-q"]);
        crate::revisions::worktree_in(&c.state, &c.open, || {}).unwrap();
        assert_eq!(c.with(|r| r.root.clone()), c.main);
    }

    #[test]
    fn a_new_worktree_in_the_subfolder_that_is_open_can_be_chosen() {
        let c = copies(&["a"]);
        let sub = c.main.join("sub");
        fs::create_dir(&sub).unwrap();
        *c.state.lock().unwrap() = Some(RepoState::open(&sub).unwrap());
        c.choose(SideName::Before, &c.topic);
        let at = crate::shown::shown(&sub.display().to_string());
        git(&c.main, &["worktree", "add", "-q", "--detach", &at]);
        write(&sub, "a", "sub\n");
        let sides = c.choose(SideName::After, &sub);
        assert_eq!(names(&sides), ["shop-topic", "sub"]);
        assert_eq!(c.texts("a").1, "sub\n");
    }

    #[test]
    fn two_worktrees_of_another_repository_in_the_folders_are_not_compared() {
        let c = copies(&["a"]);
        let third = c.main.with_file_name("third");
        let at = [&c.topic, &third].map(|f| crate::shown::shown(&f.display().to_string()));
        git(&c.main, &["worktree", "add", "-q", "--detach", &at[1]]);
        write(&third, "a", "third\n");
        c.choose(SideName::Before, &c.topic);
        c.choose(SideName::After, &third);
        let other = c.main.with_file_name("other");
        fs::create_dir(&other).unwrap();
        git(&other, &["init", "-q"]);
        write(&other, "a", "other\n");
        commit(&other);
        for folder in &at {
            git(&c.main, &["worktree", "remove", "--force", folder]);
            git(&other, &["worktree", "add", "-q", "--detach", folder]);
        }
        refresh_in(&c.state, &c.open, &|| false).unwrap_err();
        assert!(c.with(|r| r.session_for("a").is_err()));
    }

    #[test]
    fn a_branch_without_a_commit_is_compared_on_each_side() {
        let c = copies(&["a", "b"]);
        git(&c.topic, &["switch", "-q", "--orphan", "fresh"]);
        write(&c.topic, "a", "a\none\n");
        let found = scan(&c.main, &c.topic).unwrap();
        assert_eq!(listed(&found), [("b", Status::Deleted)]);
        let found = scan(&c.topic, &c.main).unwrap();
        assert_eq!(listed(&found), [("b", Status::Added)]);
    }

    #[test]
    fn a_conflict_stays_one_and_another_line_ending_is_no_change() {
        let c = copies(&["a", "b"]);
        write(&c.main, ".gitattributes", "b text\n");
        write(&c.topic, ".gitattributes", "b text\n");
        write(&c.topic, "b", "b\r\none\r\n");
        write(&c.main, "a", "main\n");
        commit(&c.main);
        write(&c.topic, "a", "topic\n");
        commit(&c.topic);
        write(&c.topic, "b", "b\r\none\r\n");
        let merged = crate::testutil::git_output(&c.topic, &["merge", "-q", "main"]);
        assert!(!merged.status.success());
        let found = scan(&c.main, &c.topic).unwrap();
        assert_eq!(listed(&found), [("a", Status::Conflict)]);
        let found = scan(&c.topic, &c.main).unwrap();
        assert_eq!(listed(&found), [("a", Status::Modified)]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_and_an_executable_file_are_other_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let c = copies(&["run", "link"]);
        let run = c.topic.join("run");
        fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
        for (folder, to) in [(&c.main, "run"), (&c.topic, "other")] {
            fs::remove_file(folder.join("link")).unwrap();
            symlink(to, folder.join("link")).unwrap();
        }
        c.choose(SideName::Before, &c.topic);
        let changed = |path: &str| (path.to_owned(), Status::Modified);
        assert_eq!(c.files(), [changed("link"), changed("run")]);
        assert_eq!(c.texts("link"), ("other".to_owned(), "run".to_owned()));
    }

    #[test]
    fn two_large_files_are_compared_without_a_limit() {
        let c = copies(&["a"]);
        for folder in [&c.main, &c.topic] {
            let file = fs::File::create(folder.join("large")).unwrap();
            file.set_len(MAX_SIDE_BYTES as u64 + 1).unwrap();
        }
        assert!(scan(&c.main, &c.topic).unwrap().files.is_empty());
        let file = fs::File::options().write(true).open(c.topic.join("large"));
        file.unwrap().set_len(MAX_SIDE_BYTES as u64 + 2).unwrap();
        let found = scan(&c.main, &c.topic).unwrap();
        assert_eq!(listed(&found), [("large", Status::Modified)]);
    }
}
