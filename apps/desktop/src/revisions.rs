//! Choose the two versions that an open repository compares: a commit with another
//! commit (R-01), or a worktree with a commit or with another worktree. The commits are
//! chosen by name; Rust resolves them to full ids and lists the changed files. It reads
//! Git only: nothing in the repository is written.

use crate::ipc::{Base, Open, RepoState, Repository, Revisions};
use diffy_git::{Change, ChangeKind, Head, Repo};
use diffy_review::explorer::Status;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::Manager;

/// The commits that the list of versions has. An older one is chosen by its id.
const LISTED_COMMITS: usize = 200;

/// The id of a commit as the page shows it.
pub(crate) fn short(id: &str) -> String {
    id.chars().take(7).collect()
}

/// The branch that `HEAD` is on, or the id of its commit without one.
pub(crate) fn head_name(head: Head) -> String {
    match head {
        Head::Branch(name) | Head::Unborn(name) => name,
        Head::Detached(id) => short(&id),
    }
}

/// The same for a folder. `None` when Git cannot read it: the page then shows no branch.
pub(crate) fn branch_of(root: &Path) -> Option<String> {
    let head = Repo::discover(root).and_then(|repo| repo.head());
    Some(head_name(head.ok()?)).filter(|name| !name.is_empty())
}

/// How the page names and orders the two versions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    /// The newer version is on the left.
    pub flipped: bool,
    /// The names that the person chose. Empty when only the id is known.
    pub base_name: String,
    pub head_name: String,
}

/// One of the two versions. A commit without an id is the one of `HEAD`, also after the
/// next commit.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Version {
    Worktree(PathBuf),
    Commit { name: String, id: Option<String> },
}

impl Version {
    /// The name or the id that Git resolves.
    fn revision(&self) -> &str {
        match self {
            Self::Commit { name, id } => id.as_deref().unwrap_or(name),
            Self::Worktree(_) => "HEAD",
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Commit { name, .. } => name.clone(),
            Self::Worktree(_) => String::new(),
        }
    }
}

/// The versions of the state, in the order of the page.
fn versions_of(r: &RepoState) -> [Version; 2] {
    let (base, head) = match &r.revisions {
        None => (
            Version::Commit {
                name: "HEAD".to_owned(),
                id: None,
            },
            Version::Worktree(r.root.clone()),
        ),
        Some(v) => (
            match &v.base {
                Base::Commit(id) => Version::Commit {
                    name: r.sides.base_name.clone(),
                    id: Some(id.clone()),
                },
                Base::Folder { before, .. } => Version::Worktree(before.clone()),
            },
            match &v.head {
                Some(id) => Version::Commit {
                    name: r.sides.head_name.clone(),
                    id: Some(id.clone()),
                },
                None => Version::Worktree(r.root.clone()),
            },
        ),
    };
    if r.sides.flipped {
        [head, base]
    } else {
        [base, head]
    }
}

/// The versions after the person chose one for a side. A worktree is never compared with
/// itself: when the other side has it, the two sides change places.
fn chosen(mut sides: [Version; 2], side: usize, version: Version) -> [Version; 2] {
    let replaced = std::mem::replace(&mut sides[side], version);
    if matches!(&sides, [Version::Worktree(a), Version::Worktree(b)] if a == b) {
        sides[1 - side] = replaced;
    }
    sides
}

/// Is the worktree that is newer in the comparison on the left? With two of them it is
/// the one on the right, unless these two are compared already and only change places, or
/// have a saved review for the other order: the pair keeps its review.
fn is_flipped(r: &RepoState, sides: &[Version; 2]) -> bool {
    match sides {
        [Version::Worktree(left), Version::Worktree(right)] => {
            if let Some(before) = r.before_folder() {
                if [before, &r.root] == [left, right] {
                    return false;
                }
                if [before, &r.root] == [right, left] {
                    return true;
                }
            }
            let [left, right] = [left, right].map(|folder| worktree_path(r, folder));
            is_saved_reversed(r, &left, &right)
        }
        [left, _] => matches!(left, Version::Worktree(_)),
    }
}

/// Does only the reversed comparison of the two worktrees have a saved review?
pub(crate) fn is_saved_reversed(r: &RepoState, before: &Path, after: &Path) -> bool {
    use crate::review::has_pair;
    !has_pair(r, before, after) && has_pair(r, after, before)
}

/// The state that compares the two versions. A worktree is always the newer one of a
/// comparison with a commit, so a review and the marks of the list mean the same on both
/// sides.
fn state_of(r: &RepoState, sides: [Version; 2]) -> Result<RepoState, String> {
    // A repository around the folder of a worktree that is gone is not taken for it.
    if let Some([before, after]) = r.two_folders() {
        for (side, folder) in [(before, before), (&r.root, after)] {
            if sides.contains(&Version::Worktree(side.to_owned())) {
                r.check_worktree(folder)?;
            }
        }
    }
    let flipped = is_flipped(r, &sides);
    let [left, right] = sides.map(|side| match side {
        Version::Worktree(folder) if folder == r.root => Version::Worktree(open_folder(r)),
        other => other,
    });
    let (base, head) = if flipped {
        (right, left)
    } else {
        (left, right)
    };
    let mut state = match &head {
        Version::Worktree(folder) => {
            let of_folder = probe(r, folder);
            if let Version::Worktree(before) = &base {
                of_folder.compare_folder(before)?
            } else if base.name() == "HEAD" {
                of_folder.back_to_worktree()?
            } else {
                of_folder.compare_since(base.revision())?
            }
        }
        Version::Commit { .. } => {
            probe(r, &open_folder(r)).compare_revisions(base.revision(), head.revision())?
        }
    };
    state.sides = Sides {
        flipped,
        base_name: base.name(),
        head_name: head.name(),
    };
    Ok(state)
}

/// A state with only the folder and the database of a repository, so the Git reads
/// that build the new state run with no lock held.
fn probe(r: &RepoState, root: &Path) -> RepoState {
    RepoState {
        review_key: r.review_key,
        root: root.to_owned(),
        branch: branch_of(root),
        files: Vec::new(),
        db: r.db.clone(),
        revisions: None,
        sides: Sides::default(),
        told: crate::review::Told::default(),
        counted: crate::line_counts::Counted::default(),
    }
}

/// Build the next state of the open repository with no lock held, and replace the old
/// one with it. The open comparison is closed: it belongs to the state that was
/// replaced. The lock order is the usual one, the repository and then the comparison. A
/// state that was replaced or swapped in the meantime is not overwritten.
fn replace_with(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    next: impl FnOnce(&RepoState) -> Result<RepoState, String>,
    before_replace: impl FnOnce(),
) -> Result<SidesDto, String> {
    let current = {
        let guard = repository
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        crate::review::copy_of(guard.as_ref().ok_or("no repository is open")?)
    };
    let new = next(&current)?;
    let sides = SidesDto::of(&new);
    let mut repo_guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let mut open_guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    match repo_guard.as_ref() {
        Some(now) if now.review_key == current.review_key && now.sides == current.sides => {}
        _ => return Err("the repository changed while the comparison opened".to_owned()),
    }
    // Only a switch that goes ahead makes the jobs of the open comparison stale.
    // It runs inside the lock, before the state is replaced.
    before_replace();
    *repo_guard = Some(new);
    *open_guard = None;
    Ok(sides)
}

/// What the person chose for one side.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Choice {
    /// A worktree of the repository. Without a folder, it is the one that is open.
    WorkingCopy { folder: Option<String> },
    /// A branch, a tag, a commit id or an expression such as `HEAD~2`.
    Revision { name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideName {
    Before,
    After,
}

/// The worktree of the repository at `root` that has this name in the list. No other folder
/// can be named.
pub(crate) fn worktree_named(root: &Path, folder: &str) -> Result<PathBuf, String> {
    Repo::discover(root)
        .and_then(|repo| repo.worktrees())
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|w| w.folder)
        .find(|f| f.to_str() == Some(folder))
        .ok_or_else(|| {
            format!(
                "{} is not a worktree of this repository",
                crate::shown::shown(folder)
            )
        })
}

/// The folder of the worktree that `folder` is in.
fn worktree_root(folder: &Path) -> PathBuf {
    Repo::discover(folder)
        .ok()
        .and_then(|repo| crate::copies::root_of(&repo))
        .unwrap_or_else(|| folder.to_owned())
}

/// The folder of the worktree that is open. For two worktrees it is known: when it is gone,
/// a search could find a repository around it.
fn open_worktree(r: &RepoState) -> PathBuf {
    match r.two_folders() {
        Some([_, after]) => after.to_owned(),
        None => worktree_root(&r.root),
    }
}

/// The folder of a worktree in a `Version`: Diffy can have a subfolder of one open.
fn worktree_path(r: &RepoState, folder: &Path) -> PathBuf {
    if folder == r.root {
        open_worktree(r)
    } else {
        folder.to_owned()
    }
}

/// The folder that Diffy has open. Another repository can be in it now when it is a subfolder
/// of one of two worktrees: then it is the worktree.
fn open_folder(r: &RepoState) -> PathBuf {
    match r.two_folders() {
        Some([_, after]) if worktree_root(&r.root) != after => after.to_owned(),
        _ => r.root.clone(),
    }
}

/// The folder of the worktree to work with. When the newer one of two worktrees is gone,
/// it is the other one.
fn folder_in_use(r: &RepoState) -> Result<PathBuf, String> {
    match r.two_folders() {
        Some([before, after]) if r.check_worktree(after).is_err() => {
            r.check_worktree(before)?;
            Ok(before.to_owned())
        }
        _ => Ok(open_folder(r)),
    }
}

fn version_of(r: &RepoState, choice: &Choice) -> Result<Version, String> {
    match choice {
        Choice::WorkingCopy { folder: None } => {
            let folder = folder_in_use(r)?;
            let own = folder == open_folder(r);
            Ok(Version::Worktree(if own { r.root.clone() } else { folder }))
        }
        Choice::WorkingCopy {
            folder: Some(folder),
        } => {
            let found = worktree_named(&folder_in_use(r)?, folder)?;
            // Diffy can have a subfolder of the worktree open.
            let own = found == open_worktree(r);
            Ok(Version::Worktree(if own { r.root.clone() } else { found }))
        }
        Choice::Revision { name } if name.trim().is_empty() => {
            Err("name a branch, a tag or a commit".to_owned())
        }
        Choice::Revision { name } => Ok(Version::Commit {
            name: name.trim().to_owned(),
            id: None,
        }),
    }
}

pub fn choose_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    side: SideName,
    choice: &Choice,
    before_replace: impl FnOnce(),
) -> Result<SidesDto, String> {
    replace_with(
        repository,
        open,
        |r| {
            let side = usize::from(side == SideName::After);
            let was = versions_of(r);
            let mut sides = chosen(was.clone(), side, version_of(r, choice)?);
            // The one that had to move can be gone: the last commit takes its place.
            if sides[1 - side] != was[1 - side]
                && let Version::Worktree(moved) = &sides[1 - side]
                && r.two_folders().is_some()
                && r.check_worktree(&worktree_path(r, moved)).is_err()
            {
                sides[1 - side] = Version::Commit {
                    name: "HEAD".to_owned(),
                    id: None,
                };
            }
            state_of(r, sides)
        },
        before_replace,
    )
}

/// The worktree that is open against `HEAD`: the work that is not committed.
pub fn worktree_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    before_replace: impl FnOnce(),
) -> Result<SidesDto, String> {
    replace_with(
        repository,
        open,
        |r| probe(r, &folder_in_use(r)?).back_to_worktree(),
        before_replace,
    )
}

/// Swap the sides of the open repository, also of the files that open later. `false`
/// without a repository.
pub fn swap(app: &tauri::AppHandle) -> Result<bool, String> {
    swap_in(&app.state::<Repository>().0, &app.state::<Open>())
}

fn swap_in(repository: &Mutex<Option<RepoState>>, open: &Open) -> Result<bool, String> {
    let mut repo_guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let Some(state) = repo_guard.as_mut() else {
        return Ok(false);
    };
    let mut open_guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    state.sides.flipped = !state.sides.flipped;
    if let Some(session) = open_guard.as_mut() {
        session.swap();
    }
    Ok(true)
}

/// Two commits, as a person chooses them one after the other.
#[cfg(test)]
pub fn compare_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    base: &str,
    head: &str,
    before_replace: impl FnOnce(),
) -> Result<SidesDto, String> {
    let commit = |name: &str| Choice::Revision { name: name.into() };
    replace_with(
        repository,
        open,
        |r| {
            state_of(
                r,
                [version_of(r, &commit(base))?, version_of(r, &commit(head))?],
            )
        },
        before_replace,
    )
}

/// One side, for the page.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SideDto {
    /// `folder` has the name of a linked worktree, or of each one when two are compared.
    /// `path` is the folder as `WorktreeDto` has it.
    WorkingCopy {
        folder: Option<String>,
        path: String,
    },
    /// The commit of `HEAD`, also after the next commit.
    LastCommit,
    /// `name` is empty when only the id is known.
    Commit { name: String, id: String },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct SidesDto {
    /// The name of the folder.
    pub project: String,
    pub branch: Option<String>,
    pub before: SideDto,
    pub after: SideDto,
}

impl SidesDto {
    pub fn of(r: &RepoState) -> Self {
        let two = r.before_folder().is_some();
        let [before, after] = versions_of(r).map(|version| match version {
            Version::Worktree(root) => {
                // Without two of them, the only worktree is the one that is open.
                let path = worktree_path(r, &root);
                // A linked worktree has a `.git` file in place of the folder.
                let named = two || root.join(".git").is_file();
                SideDto::WorkingCopy {
                    folder: named.then(|| folder_name(&path)),
                    path: path.display().to_string(),
                }
            }
            Version::Commit { id: None, .. } => SideDto::LastCommit,
            Version::Commit { name, id: Some(id) } => SideDto::Commit {
                name,
                id: short(&id),
            },
        });
        Self {
            project: folder_name(r.review_root()),
            branch: r.branch.clone(),
            before,
            after,
        }
    }
}

pub(crate) fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || crate::shown::shown(&folder.display().to_string()),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// A branch or a tag that can be chosen.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct NamedDto {
    pub name: String,
    /// The full name, as `Choice` takes it.
    pub reference: String,
    /// The time of its commit, in seconds since 1970.
    pub time: i64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CommitDto {
    pub id: String,
    pub subject: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WorktreeDto {
    /// The folder as `Choice` takes it.
    pub folder: String,
    pub name: String,
    /// The branch, or the id of the commit without one.
    pub branch: String,
}

/// What a side can be.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct VersionsDto {
    pub worktrees: Vec<WorktreeDto>,
    pub branches: Vec<NamedDto>,
    pub commits: Vec<CommitDto>,
    pub tags: Vec<NamedDto>,
}

fn list_in(root: &Path) -> Result<VersionsDto, String> {
    let repo = Repo::discover(root).map_err(|e| e.to_string())?;
    let versions = repo.versions(LISTED_COMMITS).map_err(|e| e.to_string())?;
    // A repository whose worktrees cannot be read still has its branches.
    let worktrees = repo.worktrees().unwrap_or_else(|e| {
        tracing::warn!("the worktrees are not listed: {e}");
        Vec::new()
    });
    let named = |list: Vec<diffy_git::versions::Named>| {
        list.into_iter()
            .map(|n| NamedDto {
                name: n.name,
                reference: n.reference,
                time: n.time,
            })
            .collect()
    };
    Ok(VersionsDto {
        worktrees: worktrees
            .into_iter()
            .filter_map(|w| {
                // A name that is not Unicode would reach the page as another one, and two
                // folders could become one. A review could not name it either.
                let Some(folder) = w.folder.to_str() else {
                    tracing::warn!("a worktree is not listed: its path is not valid Unicode");
                    return None;
                };
                Some(WorktreeDto {
                    name: folder_name(&w.folder),
                    folder: folder.to_owned(),
                    branch: head_name(w.head),
                })
            })
            .collect(),
        branches: named(versions.branches),
        commits: versions
            .commits
            .into_iter()
            .map(|c| CommitDto {
                id: c.id,
                subject: c.subject,
            })
            .collect(),
        tags: named(versions.tags),
    })
}

pub(crate) fn versions_in(r: &RepoState) -> Result<VersionsDto, String> {
    list_in(&folder_in_use(r)?)
}

/// The versions that a side of the open repository can have. `None` without one.
#[tauri::command]
pub async fn list_versions(app: tauri::AppHandle) -> Result<Option<VersionsDto>, String> {
    crate::ipc::off_main_thread(app, |app| {
        let state = app
            .state::<Repository>()
            .0
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?
            .as_ref()
            .map(crate::review::copy_of);
        state.map(|r| versions_in(&r)).transpose()
    })
    .await
}

/// The running rename search (Q67). A search is current while its number is the
/// latest: a new search, a cancel and each switch of the comparison make the
/// older ones stale, and a stale search stops at its next check.
#[derive(Default)]
pub struct RenameJob(AtomicU64);

impl RenameJob {
    fn start(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn cancel(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn is_stale(&self, mine: u64) -> bool {
        self.0.load(Ordering::SeqCst) != mine
    }
}

/// What the search did, for the page.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RenameOutcome {
    /// The renames that were applied to the list.
    pub renames: usize,
    /// Their old and new paths, so the page finds the open file again.
    pub paths: Vec<(String, String)>,
    /// `false` when the search reached its limit and may have missed some.
    pub complete: bool,
    /// The search was cancelled or became stale: nothing was changed.
    pub cancelled: bool,
    /// There is no comparison of two revisions, so there was nothing to search.
    pub not_applicable: bool,
}

/// The similarity rename search of the open revision comparison (Q67). The list
/// shows first with exact renames only; this finds the renames that also have
/// edits and turns an added and a deleted file into one renamed file. It reads
/// Git with no lock held, and applies the result only if the comparison is
/// still the one it searched and `cancelled` is false.
pub fn detect_in(
    repository: &Mutex<Option<RepoState>>,
    cancelled: &dyn Fn() -> bool,
) -> Result<RenameOutcome, String> {
    let none = |cancelled, not_applicable| RenameOutcome {
        renames: 0,
        paths: Vec::new(),
        complete: true,
        cancelled,
        not_applicable,
    };
    let (root, key, base, head, changes) = {
        let guard = repository
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        let Some(state) = guard.as_ref() else {
            return Ok(none(false, true));
        };
        let Some(Revisions {
            base: Base::Commit(base),
            head: Some(head),
            ..
        }) = &state.revisions
        else {
            return Ok(none(false, true));
        };
        let changes: Vec<Change> = state
            .files
            .iter()
            .filter_map(|f| {
                match f.status {
                    Status::Added => Some(ChangeKind::Added),
                    Status::Deleted => Some(ChangeKind::Deleted),
                    _ => None,
                }
                .map(|kind| Change {
                    path: f.path.clone(),
                    kind,
                })
            })
            .collect();
        (
            state.root.clone(),
            state.review_key,
            base.clone(),
            head.clone(),
            changes,
        )
    };
    let repo = Repo::discover(&root).map_err(|e| e.to_string())?;
    let Some(found) = repo
        .find_renames(&base, &head, &changes, cancelled)
        .map_err(|e| e.to_string())?
    else {
        return Ok(none(true, false));
    };
    let mut guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    // The check is made inside the lock: a switch holds it while it replaces the
    // state, and it makes this search stale before that.
    let Some(state) = guard.as_mut().filter(|s| s.review_key == key) else {
        return Ok(none(true, false));
    };
    if cancelled() {
        return Ok(none(true, false));
    }
    let applied = state.apply_renames(&found.renames);
    if applied {
        state.files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    Ok(RenameOutcome {
        renames: found.renames.len(),
        paths: found.renames,
        complete: found.complete,
        cancelled: false,
        not_applicable: false,
    })
}

#[tauri::command]
pub async fn detect_renames(app: tauri::AppHandle) -> Result<RenameOutcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let repository = app.state::<Repository>();
        let job = app.state::<RenameJob>();
        let mine = job.start();
        detect_in(&repository.0, &|| job.is_stale(mine))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_renames(job: tauri::State<'_, RenameJob>) {
    job.cancel();
}

/// Run a switch on a blocking thread (it reads Git). The refresh jobs are made
/// stale before the state is replaced, and that also ends the watcher, so the
/// watch of the active tab starts again after the switch, whether it worked or not.
pub(crate) async fn switch<T: Send + 'static>(
    app: tauri::AppHandle,
    run: impl FnOnce(
        &Mutex<Option<RepoState>>,
        &Open,
        &mut bool,
        &tauri::AppHandle,
    ) -> Result<T, String>
    + Send
    + 'static,
) -> Result<T, String> {
    let result = tauri::async_runtime::spawn_blocking(move || {
        let repository = app.state::<Repository>();
        let open = app.state::<Open>();
        let mut stale = false;
        let result = run(&repository.0, &open, &mut stale, &app);
        if stale {
            crate::live::watch_active(&app);
        }
        result
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    crate::ipc::log_failure(&result);
    result
}

/// Choose the version of one side.
#[tauri::command]
pub async fn choose_version(
    app: tauri::AppHandle,
    side: SideName,
    choice: Choice,
) -> Result<SidesDto, String> {
    switch(app, move |repository, open, stale, app| {
        choose_in(repository, open, side, &choice, || {
            *stale = true;
            crate::live::invalidate(app);
            // Only a switch that goes ahead stops the search of the comparison
            // that is replaced: a refused name leaves both as they are.
            app.state::<RenameJob>().cancel();
        })
    })
    .await
}

#[tauri::command]
pub async fn compare_worktree(app: tauri::AppHandle) -> Result<SidesDto, String> {
    switch(app, move |repository, open, stale, app| {
        worktree_in(repository, open, || {
            *stale = true;
            crate::live::invalidate(app);
            app.state::<RenameJob>().cancel();
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Session;
    use crate::testutil::git;
    use diffy_comparison::{Snapshot, Source};
    use std::fs;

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
        // The name that was typed, and no text of the Git library.
        let compare = |base| compare_in(&repository, &open, base, "HEAD", || {}).unwrap_err();
        assert_eq!(
            compare(" no-such-branch "),
            "No single commit matches no-such-branch"
        );
        // A name that Git knows, in a repository that it cannot read, is not unknown.
        let objects = d.path().join(".git/objects");
        fs::rename(&objects, d.path().join("away")).unwrap();
        fs::create_dir(&objects).unwrap();
        let damaged = compare("topic");
        fs::remove_dir_all(&objects).unwrap();
        fs::rename(d.path().join("away"), &objects).unwrap();
        assert!(damaged.contains("could not be found"), "{damaged}");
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
    fn a_refused_switch_does_not_run_the_work_before_the_replacement() {
        let (_d, repository, open) = fixture();
        let mut ran = false;
        let refused = replace_with(
            &repository,
            &open,
            |now| {
                let new = now.compare_revisions("HEAD~1", "HEAD").unwrap();
                // The person swaps the sides while the new state is built.
                repository.lock().unwrap().as_mut().unwrap().sides.flipped = true;
                Ok(new)
            },
            || ran = true,
        );
        assert!(refused.is_err());
        assert!(
            !ran,
            "the rename search of the open comparison is not cancelled"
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

    /// A file that is renamed with an edit, and one that is only deleted.
    fn rename_fixture() -> (tempfile::TempDir, Mutex<Option<RepoState>>, Open) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        let text: String = (0..20).map(|i| format!("line {i}\n")).collect();
        fs::write(p.join("old.txt"), &text).unwrap();
        fs::write(p.join("gone.txt"), "completely\nunrelated\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c1"]);
        fs::remove_file(p.join("old.txt")).unwrap();
        fs::remove_file(p.join("gone.txt")).unwrap();
        fs::write(p.join("new.txt"), text.replace("line 5", "line five")).unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "c2"]);
        let mut state = RepoState::open(p).unwrap();
        state.db = Some(p.join("review.db"));
        (d, Mutex::new(Some(state)), Open::default())
    }

    #[test]
    fn the_similarity_search_turns_an_added_and_a_deleted_file_into_a_rename() {
        let (_d, repository, open) = rename_fixture();
        compare_in(&repository, &open, "HEAD~1", "HEAD", || {}).unwrap();
        // The list shows first with the exact renames only: an edit is no exact rename.
        assert_eq!(
            paths(&repository),
            [
                ("gone.txt".into(), "Deleted".into()),
                ("new.txt".into(), "Added".into()),
                ("old.txt".into(), "Deleted".into()),
            ]
        );
        let outcome = detect_in(&repository, &|| false).unwrap();
        assert_eq!(
            outcome,
            RenameOutcome {
                renames: 1,
                paths: vec![("old.txt".into(), "new.txt".into())],
                complete: true,
                cancelled: false,
                not_applicable: false
            }
        );
        assert_eq!(
            paths(&repository),
            [
                ("gone.txt".into(), "Deleted".into()),
                ("new.txt".into(), "Renamed".into()),
            ]
        );
        // The renamed file compares its old content with the new one.
        let guard = repository.lock().unwrap();
        let c = guard
            .as_ref()
            .unwrap()
            .session_for("new.txt")
            .unwrap()
            .comparison()
            .unwrap();
        assert!(c.base.contains("line 5\n") && c.head.contains("line five\n"));
        assert_eq!(c.hunks.len(), 1);
    }

    #[test]
    fn a_cancelled_or_stale_search_changes_nothing() {
        let (_d, repository, open) = rename_fixture();
        compare_in(&repository, &open, "HEAD~1", "HEAD", || {}).unwrap();
        let before = paths(&repository);
        let cancelled = detect_in(&repository, &|| true).unwrap();
        assert!(cancelled.cancelled && cancelled.renames == 0);
        assert_eq!(paths(&repository), before);
        // The comparison is replaced while the search runs: its result is dropped.
        let (_d2, other, open2) = rename_fixture();
        compare_in(&other, &open2, "HEAD~1", "HEAD", || {}).unwrap();
        let replaced = detect_in(&other, &|| {
            // The first check is made by the search itself: replace the state then.
            let mut guard = other.lock().unwrap();
            if let Some(state) = guard.as_mut() {
                state.review_key += 1;
            }
            false
        })
        .unwrap();
        assert!(replaced.cancelled, "{replaced:?}");
        assert_eq!(paths(&other).len(), 3);
    }

    #[test]
    fn the_worktree_has_no_similarity_search() {
        let (_d, repository, _open) = rename_fixture();
        let outcome = detect_in(&repository, &|| false).unwrap();
        assert!(outcome.not_applicable);
        assert!(
            detect_in(&Mutex::new(None), &|| false)
                .unwrap()
                .not_applicable
        );
    }

    #[test]
    fn a_rename_that_no_longer_matches_the_list_is_skipped() {
        let (_d, repository, open) = rename_fixture();
        compare_in(&repository, &open, "HEAD~1", "HEAD", || {}).unwrap();
        let mut guard = repository.lock().unwrap();
        let state = guard.as_mut().unwrap();
        // A pair whose files are not in the list as an added and a deleted file.
        assert!(!state.apply_renames(&[("missing.txt".into(), "new.txt".into())]));
        assert!(!state.apply_renames(&[("old.txt".into(), "gone.txt".into())]));
        assert_eq!(state.files.len(), 3);
    }

    fn revision(name: &str) -> Choice {
        Choice::Revision { name: name.into() }
    }

    const WORKING_COPY: Choice = Choice::WorkingCopy { folder: None };

    fn commit(name: &str, id: &str) -> SideDto {
        SideDto::Commit {
            name: name.into(),
            id: short(id),
        }
    }

    /// The worktree that is open, with no name.
    fn is_open(side: &SideDto) -> bool {
        matches!(side, SideDto::WorkingCopy { folder: None, .. })
    }

    /// Each kind of path: changed in a commit, in the worktree or in both, back to what
    /// it was, renamed in a commit, and a staged rename.
    #[test]
    fn a_commit_against_the_worktree_lists_what_git_diff_lists() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let write = |name: &str, text: &str| fs::write(p.join(name), text).unwrap();
        git(p, &["init", "-q", "-b", "main"]);
        for name in [
            "same",
            "committed",
            "both",
            "back",
            "gone",
            "gone-back",
            "moved",
            "staged",
            "moved-edit",
            "undone",
            "edited-twice",
        ] {
            write(name, &format!("{name}\none\n"));
        }
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c1"]);
        write("committed", "two\n");
        write("both", "two\n");
        write("back", "two\n");
        write("new", "two\n");
        write("new-gone", "two\n");
        git(p, &["rm", "-q", "gone", "gone-back"]);
        git(p, &["mv", "moved", "moved-to"]);
        git(p, &["mv", "moved-edit", "moved-edit-to"]);
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c2"]);
        write("both", "three\n");
        write("back", "back\none\n");
        write("gone-back", "gone-back\none\n");
        write("moved-edit-to", "an edit\n");
        fs::remove_file(p.join("new-gone")).unwrap();
        git(p, &["mv", "staged", "staged-to"]);
        git(p, &["add", "gone-back"]);
        // The index and the worktree each changed these, and `undone` is as it was.
        write("undone", "staged\n");
        write("edited-twice", "staged\n");
        write("new-undone", "staged\n");
        git(p, &["add", "undone", "edited-twice", "new-undone"]);
        write("undone", "undone\none\n");
        write("edited-twice", "again\n");
        fs::remove_file(p.join("new-undone")).unwrap();

        let state = RepoState::open(p).unwrap().compare_since("HEAD~1").unwrap();
        let got: Vec<String> = state
            .files
            .iter()
            .map(|f| format!("{:.1}\t{}", format!("{:?}", f.status), f.path))
            .filter(|line| !line.starts_with('R'))
            .collect();
        let oracle = git(p, &["diff", "--name-status", "--no-renames", "HEAD~1"]);
        // The exact rename of a commit shows as one file.
        let oracle: Vec<&str> = oracle
            .lines()
            .filter(|line| !["D\tmoved", "A\tmoved-to"].contains(line))
            .collect();
        assert_eq!(got, oracle);
        let c = state.session_for("moved-to").unwrap().comparison().unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("moved\none\n", "moved\none\n")
        );
        let c = state.session_for("both").unwrap().comparison().unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("both\none\n", "three\n")
        );
        let c = state.session_for("gone").unwrap().comparison().unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("gone\none\n", ""));
    }

    #[test]
    fn each_side_is_chosen_alone_and_the_names_stay() {
        let (d, repository, open) = fixture();
        let id = |name: &str| git(d.path(), &["rev-parse", name]);
        let choose = |side, choice: &Choice| choose_in(&repository, &open, side, choice, || {});
        git(d.path(), &["branch", "topic", "HEAD~2"]);
        let sides = choose(SideName::Before, &revision("topic")).unwrap();
        assert_eq!(sides.before, commit("topic", &id("topic")));
        assert!(is_open(&sides.after));
        assert_eq!(paths(&repository).len(), 3, "the commits and the worktree");

        let sides = choose(SideName::After, &revision(" HEAD~1 ")).unwrap();
        assert_eq!(sides.before, commit("topic", &id("topic")));
        assert_eq!(sides.after, commit("HEAD~1", &id("HEAD~1")));

        // A refused name leaves the two versions as they are.
        for bad in ["", "no-such-branch"] {
            assert!(choose(SideName::After, &revision(bad)).is_err());
        }
        let guard = repository.lock().unwrap();
        assert_eq!(SidesDto::of(guard.as_ref().unwrap()), sides);
        drop(guard);

        choose(SideName::After, &WORKING_COPY).unwrap();
        let sides = choose(SideName::Before, &revision("HEAD")).unwrap();
        assert_eq!(sides.before, SideDto::LastCommit);
        let guard = repository.lock().unwrap();
        // The review of the work that is not committed is the one from before.
        assert!(guard.as_ref().unwrap().revisions.is_none());
    }

    #[test]
    fn the_worktree_on_the_left_shows_the_newer_version_there() {
        let (_d, repository, open) = fixture();
        let sides = choose_in(&repository, &open, SideName::Before, &WORKING_COPY, || {}).unwrap();
        assert!(is_open(&sides.before) && sides.after == SideDto::LastCommit);
        let guard = repository.lock().unwrap();
        let c = guard.as_ref().unwrap().session_for("a.txt").unwrap();
        let c = c.comparison().unwrap();
        assert!(c.swapped);
        assert_eq!(c.base, "worktree change\n");
        drop(guard);
        // The worktree moves back to the right, and the commit takes its place.
        let sides = choose_in(&repository, &open, SideName::After, &WORKING_COPY, || {}).unwrap();
        assert!(sides.before == SideDto::LastCommit && is_open(&sides.after));
    }

    #[test]
    fn a_swap_stays_for_the_next_file_and_goes_with_two_new_commits() {
        let (_d, repository, open) = fixture();
        assert!(swap_in(&repository, &open).unwrap());
        let swapped = |path: &str| {
            let guard = repository.lock().unwrap();
            let session = guard.as_ref().unwrap().session_for(path).unwrap();
            session.comparison().unwrap().swapped
        };
        assert!(swapped("a.txt"));
        // Two commits are compared in the order in which the person sees them.
        choose_in(
            &repository,
            &open,
            SideName::Before,
            &revision("HEAD~2"),
            || {},
        )
        .unwrap();
        assert!(!swapped("a.txt"));
        assert!(!swap_in(&Mutex::new(None), &open).unwrap());
    }

    #[test]
    fn a_comparison_with_an_older_commit_follows_the_worktree_and_the_next_commit() {
        let (d, repository, open) = fixture();
        choose_in(
            &repository,
            &open,
            SideName::Before,
            &revision("HEAD~1"),
            || {},
        )
        .unwrap();
        let refresh = || crate::live::refresh_in(&repository, &open, &|| false).unwrap();
        assert_eq!(refresh(), Some(false));
        fs::write(d.path().join("live.txt"), "live\n").unwrap();
        assert_eq!(refresh(), Some(true));
        assert!(paths(&repository).contains(&("live.txt".into(), "Added".into())));
        // The open file gets back the content of the older commit.
        let session = repository
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .session_for("a.txt");
        *open.0.lock().unwrap() = Some(session.unwrap());
        let edited = fs::read(d.path().join("a.txt")).unwrap();
        fs::write(d.path().join("a.txt"), "one\nTWO\n").unwrap();
        assert_eq!(refresh(), Some(true));
        assert!(!paths(&repository).iter().any(|(path, _)| path == "a.txt"));
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("one\nTWO\n", "one\nTWO\n")
        );
        fs::write(d.path().join("a.txt"), edited).unwrap();
        // A commit changes nothing between the older commit and the worktree.
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "c4"]);
        refresh();
        assert!(paths(&repository).contains(&("live.txt".into(), "Added".into())));
    }

    #[test]
    fn another_worktree_is_found_and_keeps_the_chosen_commit() {
        let (d, repository, open) = fixture();
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().join("topic-tree");
        let text = other.display().to_string();
        git(
            d.path(),
            &["worktree", "add", "-q", "-b", "topic", &text, "HEAD~1"],
        );
        fs::write(other.join("b.txt"), "changed there\n").unwrap();
        let root = repository.lock().unwrap().as_ref().unwrap().root.clone();

        let found = list_in(&root).unwrap().worktrees;
        let facts: Vec<&str> = found.iter().map(|w| w.branch.as_str()).collect();
        assert_eq!(facts, ["main", "topic"]);
        let there = Choice::WorkingCopy {
            folder: Some(found[1].folder.clone()),
        };
        let sides = choose_in(&repository, &open, SideName::After, &there, || {}).unwrap();
        assert_eq!(sides.before, SideDto::LastCommit);
        let chosen = SideDto::WorkingCopy {
            folder: Some("topic-tree".to_owned()),
            path: found[1].folder.clone(),
        };
        assert_eq!(sides.after, chosen);
        assert_eq!(paths(&repository), [("b.txt".into(), "Modified".into())]);

        // From there the other ones are still listed, and a folder that is not one is refused.
        let root = repository.lock().unwrap().as_ref().unwrap().root.clone();
        assert_eq!(list_in(&root).unwrap().worktrees.len(), 2);
        let stranger = Choice::WorkingCopy {
            folder: Some(folder.path().display().to_string()),
        };
        let refused = choose_in(&repository, &open, SideName::After, &stranger, || {});
        assert!(refused.unwrap_err().contains("is not a worktree"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_worktree_whose_path_is_not_unicode_is_neither_listed_nor_chosen() {
        use std::os::unix::ffi::OsStrExt;
        let (d, repository, open) = fixture();
        let others = tempfile::tempdir().unwrap();
        for name in [b"tree-\xfe", b"tree-\xff"] {
            let folder = others.path().join(std::ffi::OsStr::from_bytes(name));
            let added = std::process::Command::new("git")
                .args(["worktree", "add", "-q", "--detach"])
                .arg(&folder)
                .current_dir(d.path())
                .status()
                .unwrap();
            assert!(added.success());
            let shown = Choice::WorkingCopy {
                folder: Some(folder.canonicalize().unwrap().display().to_string()),
            };
            assert!(choose_in(&repository, &open, SideName::After, &shown, || {}).is_err());
        }
        let root = d.path().canonicalize().unwrap();
        assert_eq!(list_in(&root).unwrap().worktrees.len(), 1);
    }

    #[test]
    fn a_branch_and_a_tag_with_the_same_name_are_two_choices() {
        let (d, repository, open) = fixture();
        git(d.path(), &["branch", "release", "HEAD~1"]);
        git(d.path(), &["tag", "release", "HEAD~2"]);
        let versions = list_in(d.path()).unwrap();
        for (list, at) in [(versions.branches, "HEAD~1"), (versions.tags, "HEAD~2")] {
            let row = list.iter().find(|n| n.name == "release").unwrap();
            let choice = revision(&row.reference);
            let sides = choose_in(&repository, &open, SideName::Before, &choice, || {}).unwrap();
            let id = git(d.path(), &["rev-parse", at]);
            assert_eq!(sides.before, commit(&row.reference, &id));
        }
    }

    #[test]
    fn a_branch_without_a_commit_is_compared_with_another_one() {
        let (d, _, open) = fixture();
        let p = d.path();
        git(p, &["restore", "a.txt"]);
        git(p, &["switch", "-q", "--orphan", "fresh"]);
        fs::write(p.join("b.txt"), "new\n").unwrap();
        fs::write(p.join("a.txt"), "other\n").unwrap();
        let repository = Mutex::new(Some(RepoState::open(p).unwrap()));
        choose_in(
            &repository,
            &open,
            SideName::Before,
            &revision("main"),
            || {},
        )
        .unwrap();
        // b.txt is as it is in main, and it is not in the list.
        assert_eq!(
            paths(&repository),
            [
                ("a.txt".into(), "Modified".into()),
                ("new.txt".into(), "Deleted".into()),
            ]
        );
    }

    #[test]
    fn a_repository_without_a_commit_has_only_its_worktree_to_choose() {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        let root = d.path().canonicalize().unwrap();
        let versions = list_in(&root).unwrap();
        assert_eq!(versions.worktrees.len(), 1);
        assert!(versions.branches.is_empty() && versions.commits.is_empty());
    }
}
