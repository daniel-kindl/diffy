//! Read-only Git access with gix (ADR 0005).
//!
//! Each repository opens isolated, so no system, global or environment
//! configuration applies, except `core.autocrlf` (`user_settings`). The `filter`
//! sections are removed in memory, so no filter driver command runs. `guard` looks
//! at the files of the repository before gix opens them. Nothing here writes to the
//! repository.

pub mod folder;
mod guard;
pub mod projects;
mod user_settings;
pub mod versions;
pub mod watch;

use gix::bstr::{BStr, BString, ByteSlice};
use gix::object::tree::diff::Change as TreeChange;
use std::collections::BTreeMap;
use std::path::Path;

/// How often a read of a file that keeps changing is tried before it fails.
const STABLE_READ_ATTEMPTS: u32 = 3;

/// The part of the metadata that a write changes, and whether the path is a
/// regular file.
fn stamp(path: &Path) -> std::io::Result<(u64, Option<std::time::SystemTime>, bool)> {
    let m = std::fs::metadata(path)?;
    Ok((m.len(), m.modified().ok(), m.is_file()))
}

/// Read a file as one consistent snapshot (L-03), as far as the metadata can
/// tell. The size and the modification time are the same before and after the
/// read, and the bytes have that size. A file that changed during the read is
/// read again, a few times, and then the read fails with a message, so a
/// half-written file does not become a snapshot. A change that keeps the size and
/// the time (a coarse clock) is not seen.
///
/// A path that is not a regular file (a pipe from `<(command)`, a device), and a
/// file that reports the size 0 (`/proc` files), have no size to check against.
/// They are read once, as before, because a second read of a pipe gives nothing.
///
/// A file of more than `limit` bytes is an error. At most one byte more than that
/// is ever read, also from a pipe or a file that grows.
pub fn read_stable(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let name = path.display().to_string();
    read_stable_with(path, &name, STABLE_READ_ATTEMPTS, |p| read_up_to(p, limit))
}

fn read_up_to(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    read_limited(file, len, limit).and_then(|bytes| {
        bytes.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::FileTooLarge,
                too_large(&path.display().to_string(), limit),
            )
        })
    })
}

/// The bytes of a file that reports the length `len`, or `None` when they are more
/// than `limit`. A length over the limit reads nothing. A pipe reports no length, so
/// the read stops one byte after the limit.
fn read_limited(
    file: impl std::io::Read,
    len: u64,
    limit: u64,
) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read;
    if len > limit {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

fn too_large(name: &str, limit: u64) -> String {
    format!("{name} is larger than {limit} bytes")
}

fn read_stable_with(
    path: &Path,
    name: &str,
    attempts: u32,
    mut read: impl FnMut(&Path) -> std::io::Result<Vec<u8>>,
) -> std::io::Result<Vec<u8>> {
    for attempt in 0..attempts {
        let before = stamp(path)?;
        if !before.2 || before.0 == 0 {
            return read(path);
        }
        let bytes = read(path)?;
        let after = stamp(path)?;
        if before == after && bytes.len() as u64 == before.0 {
            return Ok(bytes);
        }
        if attempt + 1 < attempts {
            // A writer is at work: give it a moment.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    Err(std::io::Error::other(format!(
        "{name} changed while it was read"
    )))
}

#[derive(Debug)]
pub enum GitError {
    /// The file has more bytes than the caller accepts. It was not read.
    TooLarge(String),
    /// No commit has the name, or more than one object has the short id.
    UnknownRevision(String),
    Other(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::TooLarge(text) | Self::UnknownRevision(text) | Self::Other(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for GitError {}

fn err(e: impl std::fmt::Display) -> GitError {
    GitError::Other(e.to_string())
}

/// A name that Git does not know is not a repository that cannot be read.
fn revision_err(e: gix::Error) -> GitError {
    if e.iter_errors()
        .any(|cause| cause.is::<gix::revision::spec::parse::Error>())
    {
        GitError::UnknownRevision(e.to_string())
    } else {
        err(e)
    }
}

/// Where HEAD points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    Detached(String),
    /// A branch with no commit yet.
    Unborn(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
    /// An exact rename: the content is identical.
    Renamed {
        from: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
}

/// The largest `.gitattributes` file that is read. Git ignores one over 100 MiB;
/// the parse of a file this size takes seconds, so the limit is lower.
const MAX_ATTRIBUTE_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub struct Repo {
    inner: gix::Repository,
}

impl Repo {
    /// Discover the repository at or above `path` and open it isolated. `GIT_DIR` and
    /// the other variables have no effect: the repository is the one of the folder.
    pub fn discover(path: &Path) -> Result<Self, GitError> {
        Self::discover_with(path, &gix::path::env::var)
    }

    /// The same, with the environment that names the Git settings of the user.
    fn discover_with(path: &Path, env: user_settings::Env<'_>) -> Result<Self, GitError> {
        guard::before_open(path)?;
        let opts = gix::open::Options::isolated();
        let mut inner = gix::ThreadSafeRepository::discover_opts(
            path,
            gix::discover::upwards::Options::default(),
            move |_, _| opts,
        )
        .map_err(err)?
        .to_thread_local();
        {
            let mut config = inner.config_snapshot_mut();
            // Remove each `filter` section, with or without a name.
            let names: Vec<_> = config
                .sections_by_name("filter")
                .into_iter()
                .flatten()
                .map(|s| s.header().subsection_name().map(ToOwned::to_owned))
                .collect();
            for n in names {
                config.remove_section("filter", n.as_ref().map(|n| n.as_bstr()));
            }
            // These two name a file outside the repository, which gix would read.
            let core: Vec<_> = config
                .sections_and_ids_by_name("core")
                .into_iter()
                .flatten()
                .map(|(_, id)| id)
                .collect();
            for id in core {
                if let Some(mut section) = config.section_mut_by_id(id) {
                    for key in ["attributesFile", "excludesFile"] {
                        while section.remove(key).is_some() {}
                    }
                }
            }
        }
        guard::own_worktree(path, &inner)?;
        user_settings::apply(&mut inner, env);
        Ok(Self { inner })
    }

    pub fn is_bare(&self) -> bool {
        self.inner.is_bare()
    }

    pub fn head(&self) -> Result<Head, GitError> {
        let head = self.inner.head().map_err(err)?;
        let name = head
            .referent_name()
            .map(|n| n.shorten().to_str_lossy().into_owned());
        Ok(match (name, head.id()) {
            (Some(n), Some(_)) => Head::Branch(n),
            (Some(n), None) => Head::Unborn(n),
            (None, Some(id)) => Head::Detached(id.to_string()),
            (None, None) => Head::Unborn(String::new()),
        })
    }

    /// The commit id that `HEAD` points to, or `None` for an unborn branch.
    pub fn head_commit(&self) -> Result<Option<String>, GitError> {
        Ok(self.inner.head_id().ok().map(|id| id.to_string()))
    }

    /// The full id of the commit that a revision names (a branch, a tag, an
    /// abbreviated id or an expression such as `HEAD~2`). A name that is not a
    /// commit, or that does not exist, is an error.
    pub fn resolve_commit(&self, rev: &str) -> Result<String, GitError> {
        let id = self.inner.rev_parse_single(rev).map_err(revision_err)?;
        let commit = id.object().map_err(err)?.peel_to_commit().map_err(err)?;
        Ok(commit.id().to_string())
    }

    fn tree(&self, rev: &str) -> Result<gix::Tree<'_>, GitError> {
        self.inner
            .rev_parse_single(rev)
            .map_err(err)?
            .object()
            .map_err(err)?
            .peel_to_tree()
            .map_err(err)
    }

    /// The changed files between two revisions, with exact renames only.
    pub fn changes(&self, base: &str, head: &str) -> Result<Vec<Change>, GitError> {
        Self::changes_of_trees(&self.tree(base)?, &self.tree(head)?)
    }

    /// The changed files between a revision and a branch with no commit: each one is
    /// deleted.
    pub fn changes_to_unborn(&self, base: &str) -> Result<Vec<Change>, GitError> {
        Self::changes_of_trees(&self.tree(base)?, &self.inner.empty_tree())
    }

    fn changes_of_trees(a: &gix::Tree<'_>, b: &gix::Tree<'_>) -> Result<Vec<Change>, GitError> {
        let mut platform = a.changes().map_err(err)?;
        platform.options(|o| {
            o.track_rewrites(Some(gix::diff::Rewrites {
                copies: None,
                percentage: None,
                limit: 0,
                track_empty: false,
            }));
        });
        let mut out = Vec::new();
        platform
            .for_each_to_obtain_tree(b, |change| -> gix::Result<_> {
                // A commit is the entry of a submodule.
                let entry = |m: gix::object::tree::EntryMode| !m.is_tree();
                match change {
                    TreeChange::Addition {
                        location,
                        entry_mode,
                        ..
                    } if entry(entry_mode) => {
                        out.push(Change {
                            path: location.to_string(),
                            kind: ChangeKind::Added,
                        });
                    }
                    TreeChange::Deletion {
                        location,
                        entry_mode,
                        ..
                    } if entry(entry_mode) => {
                        out.push(Change {
                            path: location.to_string(),
                            kind: ChangeKind::Deleted,
                        });
                    }
                    TreeChange::Modification {
                        location,
                        entry_mode,
                        ..
                    } if entry(entry_mode) => {
                        out.push(Change {
                            path: location.to_string(),
                            kind: ChangeKind::Modified,
                        });
                    }
                    TreeChange::Rewrite {
                        source_location,
                        location,
                        ..
                    } => out.push(Change {
                        path: location.to_string(),
                        kind: ChangeKind::Renamed {
                            from: source_location.to_string(),
                        },
                    }),
                    _ => {}
                }
                Ok(std::ops::ControlFlow::Continue(()))
            })
            .map_err(err)?;
        out.sort_by(|x, y| x.path.cmp(&y.path));
        Ok(out)
    }

    /// The similarity rename detection of Q67, for the added and the deleted
    /// files of `changes` between two revisions. The change list shows first with
    /// exact renames only; this pass can take long, so it asks `cancelled` between
    /// the files and the pairs, and returns `None` when it was cancelled.
    ///
    /// A deleted and an added file are a rename when at least half of the bytes
    /// of the larger one are in lines that both have (Git's default similarity
    /// of 50 percent). Each file is used once, the most similar pairs first. The
    /// search reads at most `RENAME_BYTE_BUDGET` bytes. It leaves out a file that
    /// does not fit in the rest of them, and says it is incomplete.
    pub fn find_renames(
        &self,
        base: &str,
        head: &str,
        changes: &[Change],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<RenameSearch>, GitError> {
        self.find_renames_within(base, head, changes, cancelled, RENAME_BYTE_BUDGET)
    }

    fn find_renames_within(
        &self,
        base: &str,
        head: &str,
        changes: &[Change],
        cancelled: &dyn Fn() -> bool,
        mut budget: u64,
    ) -> Result<Option<RenameSearch>, GitError> {
        if cancelled() {
            return Ok(None);
        }
        // Git's rename limit (1000 files each way, so 1,000,000 pairs): a larger
        // change is not searched, and the result says so. No file is read for it.
        let count = |kind| changes.iter().filter(|c| c.kind == kind).count();
        if count(ChangeKind::Added).saturating_mul(count(ChangeKind::Deleted)) > RENAME_PAIR_LIMIT {
            return Ok(Some(RenameSearch {
                renames: Vec::new(),
                complete: false,
            }));
        }
        let (base, head) = (self.tree(base)?, self.tree(head)?);
        let mut complete = true;
        let mut signature =
            |tree: &gix::Tree<'_>, path: &str| -> Result<Option<LineSignature>, GitError> {
                if cancelled() {
                    return Ok(None);
                }
                let entry = tree.lookup_entry_by_path(path).map_err(err)?;
                // A submodule has no content here, so it is never like a file.
                let Some(entry) = entry.filter(|e| !e.mode().is_commit()) else {
                    return Ok(Some(LineSignature::default()));
                };
                let bytes = match read_entry(&entry, path, budget) {
                    Ok(bytes) => bytes.unwrap_or_default(),
                    Err(GitError::TooLarge(_)) => {
                        complete = false;
                        return Ok(Some(LineSignature::default()));
                    }
                    Err(e) => return Err(e),
                };
                budget = budget.saturating_sub(bytes.len() as u64);
                Ok(Some(LineSignature::of(&bytes)))
            };
        let mut deleted = Vec::new();
        let mut added = Vec::new();
        for change in changes {
            match change.kind {
                ChangeKind::Deleted => {
                    let Some(sig) = signature(&base, &change.path)? else {
                        return Ok(None);
                    };
                    deleted.push((change.path.as_str(), sig));
                }
                ChangeKind::Added => {
                    let Some(sig) = signature(&head, &change.path)? else {
                        return Ok(None);
                    };
                    added.push((change.path.as_str(), sig));
                }
                _ => {}
            }
        }
        let mut pairs = Vec::new();
        for (to, new) in &added {
            for (from, old) in &deleted {
                if cancelled() {
                    return Ok(None);
                }
                let score = old.similarity(new);
                if score >= RENAME_MIN_SCORE {
                    pairs.push((score, *from, *to));
                }
            }
        }
        // The most similar pairs first; the paths decide a tie, so the result
        // does not depend on the order of the changes.
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(b.2)));
        let mut used_from = std::collections::HashSet::new();
        let mut used_to = std::collections::HashSet::new();
        let mut renames = Vec::new();
        for (_, from, to) in pairs {
            if !used_from.contains(from) && !used_to.contains(to) {
                used_from.insert(from);
                used_to.insert(to);
                renames.push((from.to_owned(), to.to_owned()));
            }
        }
        renames.sort();
        Ok(Some(RenameSearch { renames, complete }))
    }

    /// The staged, unstaged and untracked files. It only reads. It runs no
    /// filter, because the `filter` sections are removed when the repository
    /// opens. A bare repository has no worktree and returns an error.
    ///
    /// A submodule is changed when its checked-out commit is not the one in the
    /// index. Its files are not read: gix opens it with its own configuration, so
    /// a filter of the submodule would run. So gix gets no submodule at all. A
    /// submodule that the settings ignore is not listed, whatever is in its place.
    pub fn worktree_status(&self) -> Result<Vec<WorktreeEntry>, GitError> {
        self.status_with(gix::status::tree_index::TrackRenames::AsConfigured)
    }

    /// The same, but a staged rename is a deleted and an added file. Each path that
    /// differs is then in the list, so it can be joined with the changes of commits.
    pub fn worktree_status_by_path(&self) -> Result<Vec<WorktreeEntry>, GitError> {
        self.status_with(gix::status::tree_index::TrackRenames::Disabled)
    }

    fn status_with(
        &self,
        renames: gix::status::tree_index::TrackRenames,
    ) -> Result<Vec<WorktreeEntry>, GitError> {
        use gix::index::entry::Mode;
        use gix::status::index_worktree::Item as Changed;
        use gix::status::plumbing::index_as_worktree::EntryStatus;
        use gix::status::{Item, Submodule, UntrackedFiles, index_worktree::iter::Summary};
        use gix::submodule::config::Ignore;
        if let Some(root) = self.workdir() {
            guard::worktree(root, &|rel| {
                let index = self.inner.index_or_empty();
                let Ok(rel) = gix::path::into_bstr(rel) else {
                    return false;
                };
                let rel = gix::path::to_unix_separators_on_windows(rel);
                index.is_ok_and(|index| {
                    let mut folder = rel.to_vec();
                    folder.push(b'/');
                    index.entry_by_path(rel.as_ref()).is_some()
                        || index.prefixed_entries(folder.as_bstr()).is_some()
                })
            })?;
        }
        let ignored = self.ignored_submodules();
        let mut iter = self
            .inner
            .status(gix::progress::Discard)
            .map_err(err)?
            .untracked_files(UntrackedFiles::Files)
            .tree_index_track_renames(renames)
            .index_worktree_submodules(Submodule::Given {
                ignore: Ignore::All,
                check_dirty: false,
            })
            .into_iter(Vec::<BString>::new())
            .map_err(err)?;
        let mut map: BTreeMap<String, WorktreeEntry> = BTreeMap::new();
        let mut worktrees = None;
        for item in iter.by_ref() {
            match item.map_err(err)? {
                Item::TreeIndex(change) => {
                    use gix::diff::index::ChangeRef as C;
                    let (path, kind) = match change {
                        C::Addition { location, .. } => (location.to_string(), WorktreeKind::Added),
                        C::Deletion { location, .. } => {
                            (location.to_string(), WorktreeKind::Deleted)
                        }
                        C::Modification { location, .. } => {
                            (location.to_string(), WorktreeKind::Modified)
                        }
                        // The source of a copy is still there: the copy is a new file.
                        C::Rewrite {
                            location,
                            copy: true,
                            ..
                        } => (location.to_string(), WorktreeKind::Added),
                        C::Rewrite {
                            location,
                            source_location,
                            ..
                        } => {
                            let path = location.to_string();
                            entry(&mut map, path.clone()).renamed_from =
                                Some(source_location.to_string());
                            (path, WorktreeKind::Renamed)
                        }
                    };
                    entry(&mut map, path).staged = Some(kind);
                }
                Item::IndexWorktree(Changed::Modification {
                    entry,
                    rela_path,
                    status: EntryStatus::Change(_),
                    ..
                }) if entry.mode == Mode::COMMIT && ignored(rela_path.as_ref()) => {}
                Item::IndexWorktree(item) => {
                    let path = item.rela_path().to_str_lossy().into_owned();
                    match item.summary() {
                        Some(Summary::Added) => {
                            // Git lists each other worktree in this one, and it is no change.
                            let folder = self.workdir().map(|root| root.join(&path));
                            if let Some(folder) =
                                folder.filter(|f| !f.is_symlink() && f.join(".git").is_file())
                                && let Ok(folder) = folder.canonicalize()
                                && worktrees
                                    .get_or_insert_with(|| self.worktrees().unwrap_or_default())
                                    .iter()
                                    .any(|worktree| worktree.folder == folder)
                            {
                                continue;
                            }
                            entry(&mut map, path).untracked = true;
                        }
                        Some(Summary::IntentToAdd) => {
                            entry(&mut map, path).staged = Some(WorktreeKind::Added)
                        }
                        Some(Summary::Removed) => {
                            entry(&mut map, path).unstaged = Some(WorktreeKind::Deleted)
                        }
                        Some(Summary::Modified | Summary::TypeChange) => {
                            entry(&mut map, path).unstaged = Some(WorktreeKind::Modified);
                        }
                        Some(Summary::Renamed | Summary::Copied) => {
                            entry(&mut map, path).unstaged = Some(WorktreeKind::Renamed);
                        }
                        Some(Summary::Conflict) => {
                            entry(&mut map, path).unstaged = Some(WorktreeKind::Conflict)
                        }
                        None => {}
                    }
                }
            }
        }
        // The same index, so an update that comes meanwhile mixes nothing.
        let index = iter
            .into_outcome()
            .ok_or_else(|| GitError::Other("the status did not complete".into()))?
            .worktree_index;
        for path in self.moved_submodules(&index, &ignored)? {
            let e = entry(&mut map, path);
            // A submodule that is gone, or replaced by a file, is listed so.
            e.unstaged.get_or_insert(WorktreeKind::Modified);
        }
        Ok(map.into_values().collect())
    }

    /// The submodules with another commit checked out than the one in the index. As
    /// in Git, one whose commit cannot be read is not one of them.
    fn moved_submodules(
        &self,
        index: &gix::index::State,
        ignored: &dyn Fn(&BStr) -> bool,
    ) -> Result<Vec<String>, GitError> {
        use gix::index::entry::{Flags, Mode, Stage};
        // Git does not look at the worktree for an entry with one of these.
        let skipped = Flags::SKIP_WORKTREE | Flags::ASSUME_VALID;
        let mut moved = Vec::new();
        for e in index.entries() {
            let path = e.path(index);
            if e.mode != Mode::COMMIT
                || e.stage() != Stage::Unconflicted
                || e.flags.intersects(skipped)
                || ignored(path)
            {
                continue;
            }
            let rel = gix::path::from_bstr(path).map_err(err)?;
            let recorded = e.id.to_string();
            if matches!(self.submodule_worktree_commit(&rel), Ok(Some(now)) if now != recorded) {
                moved.push(path.to_str_lossy().into_owned());
            }
        }
        Ok(moved)
    }

    /// Tells which submodules Git does not list, by path. As in Git, the `ignore`
    /// setting of one submodule wins over `diff.ignoreSubmodules`, which a
    /// repository of another user does not decide, as in gix.
    fn ignored_submodules(&self) -> impl Fn(&BStr) -> bool {
        use gix::submodule::config::Ignore;
        let for_all = self
            .inner
            .config_snapshot()
            .plumbing()
            .string_filter("diff.ignoreSubmodules", gix::config::section::is_trusted)
            .and_then(|value| Ignore::try_from(value.as_bstr()).ok());
        let own: BTreeMap<BString, Ignore> = self
            .inner
            .submodules()
            .ok()
            .flatten()
            .into_iter()
            .flatten()
            .filter_map(|s| Some((s.path().ok()?, s.ignore().ok()??)))
            .collect();
        move |path| own.get(path).copied().or(for_all) == Some(Ignore::All)
    }

    /// The worktree folder, or `None` for a bare repository.
    pub fn workdir(&self) -> Option<&Path> {
        self.inner.workdir()
    }

    /// The folders that hold the repository's own files: the `.git` folder of
    /// this worktree and the common one that linked worktrees share.
    pub fn git_dirs(&self) -> [&Path; 2] {
        [self.inner.git_dir(), self.inner.common_dir()]
    }

    /// Does the commit `rev` have a file, a link or a submodule at `path`?
    pub fn has_entry(&self, rev: &str, path: &str) -> Result<bool, GitError> {
        let entry = self.tree(rev)?.lookup_entry_by_path(path).map_err(err)?;
        Ok(entry.is_some_and(|entry| !entry.mode().is_tree()))
    }

    /// The raw bytes of a worktree file, or `None` when it does not exist. The
    /// path must be relative and stay inside the worktree: a `..` component or
    /// an absolute path is an error. A file is read as it is, with no filter. A
    /// symbolic link has its text, as in Git: what is behind it is not read.
    pub fn read_worktree_file(&self, rel: &str) -> Result<Option<Vec<u8>>, GitError> {
        self.read_worktree_file_up_to(rel, u64::MAX)
    }

    /// The same, and a file of more than `limit` bytes is an error. It is not read.
    pub fn read_worktree_file_up_to(
        &self,
        rel: &str,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, GitError> {
        if let Some(text) = self.link_text(rel)? {
            if text.len() as u64 > limit {
                return Err(GitError::TooLarge(too_large(rel, limit)));
            }
            return Ok(Some(text));
        }
        // Git does not look behind a linked folder. On Windows this is also a junction,
        // which Git can follow.
        if cfg!(unix) && self.has_link(Path::new(rel)) {
            return Ok(None);
        }
        match self.worktree_file_path(rel)? {
            // The errors name `rel`: the real path has a `\\?\` prefix on Windows.
            Some(real) => {
                read_stable_with(&real, rel, STABLE_READ_ATTEMPTS, |p| read_up_to(p, limit))
                    .map(Some)
                    .map_err(|e| match e.kind() {
                        std::io::ErrorKind::FileTooLarge => {
                            GitError::TooLarge(too_large(rel, limit))
                        }
                        _ => err(e),
                    })
            }
            None => {
                let Some((id, _)) = self.not_checked_out(rel)? else {
                    return Ok(None);
                };
                if self.inner.find_header(id).map_err(err)?.size() > limit {
                    return Err(GitError::TooLarge(too_large(rel, limit)));
                }
                let object = self.inner.find_object(id).map_err(err)?;
                Ok(Some(object.data.clone()))
            }
        }
    }

    /// The object and the mode in the index of a file that a sparse checkout leaves out.
    /// For Git it is unchanged, and not deleted.
    fn not_checked_out(
        &self,
        path: &str,
    ) -> Result<Option<(gix::ObjectId, gix::index::entry::Mode)>, GitError> {
        use gix::index::entry::{Flags, Mode, Stage};
        // An index can have any path. Nothing looks at one out of the worktree.
        inside(Path::new(path))?;
        let index = self.inner.index_or_empty().map_err(err)?;
        let Some(entry) = index
            .entry_by_path_and_stage(path.into(), Stage::Unconflicted)
            .filter(|entry| entry.flags.contains(Flags::SKIP_WORKTREE))
            .filter(|entry| entry.mode != Mode::COMMIT)
        else {
            return Ok(None);
        };
        let there = self.has_link(Path::new(path)) || self.worktree_real_path(path)?.is_some();
        Ok((!there).then_some((entry.id, entry.mode)))
    }

    /// Is the path a symbolic link, in the commit `rev` or else in the worktree?
    pub fn is_link(&self, rev: Option<&str>, path: &str) -> Result<bool, GitError> {
        let Some(rev) = rev else {
            let left_out = self.not_checked_out(path)?;
            return Ok(self.link_text(path)?.is_some()
                || left_out.is_some_and(|(_, mode)| mode == gix::index::entry::Mode::SYMLINK));
        };
        let entry = self.tree(rev)?.lookup_entry_by_path(path).map_err(err)?;
        Ok(entry.is_some_and(|entry| entry.mode().is_link()))
    }

    /// The text of the symbolic link at `rel`, or `None` when it is no link or is behind
    /// one.
    fn link_text(&self, rel: &str) -> Result<Option<Vec<u8>>, GitError> {
        let path = Path::new(rel);
        // Before anything looks at the path.
        inside(path)?;
        let (Some(root), Some(folder), Some(name)) =
            (self.workdir(), path.parent(), path.file_name())
        else {
            return Ok(None);
        };
        let folder = if folder.as_os_str().is_empty() {
            root.to_path_buf()
        } else if self.has_link(folder) {
            return Ok(None);
        } else {
            match self.worktree_real_path(folder)? {
                Some(folder) => folder,
                None => return Ok(None),
            }
        };
        let link = folder.join(name);
        if !link.is_symlink() {
            return Ok(None);
        }
        let text = std::fs::read_link(&link).map_err(err)?;
        // Git has `/` in a link on every system.
        let text =
            gix::path::to_unix_separators_on_windows(gix::path::into_bstr(text).map_err(err)?);
        Ok(Some(text.into_owned().into()))
    }

    /// The real path of a regular worktree file, or `None` when it does not exist
    /// or is not a file. The same checks as `read_worktree_file`.
    fn worktree_file_path(&self, rel: &str) -> Result<Option<std::path::PathBuf>, GitError> {
        Ok(self.worktree_real_path(rel)?.filter(|p| p.is_file()))
    }

    /// The real path of a worktree entry, or `None` when it does not exist. The
    /// path must be relative and stay inside the worktree.
    fn worktree_real_path(
        &self,
        rel: impl AsRef<Path>,
    ) -> Result<Option<std::path::PathBuf>, GitError> {
        let root = self
            .workdir()
            .ok_or_else(|| GitError::Other("a bare repository has no worktree".into()))?
            .canonicalize()
            .map_err(err)?;
        let rel_path = rel.as_ref();
        let rel = rel_path.display();
        inside(rel_path)?;
        guard::no_network_link(&root, rel_path)?;
        match root.join(rel_path).canonicalize() {
            Ok(real) if real.starts_with(&root) => Ok(Some(real)),
            Ok(_) => Err(GitError::Other(format!("{rel} leaves the worktree"))),
            // A file can be in the place of a folder.
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(err(e)),
        }
    }

    /// Is the worktree entry or one of its folders a symbolic link? Git does not
    /// follow one to a submodule.
    fn has_link(&self, rel: &Path) -> bool {
        let Some(root) = self.workdir() else {
            return false;
        };
        // From the root, so that nothing behind a link is looked at.
        let mut path = root.to_path_buf();
        rel.components().any(|part| {
            path.push(part);
            path.is_symlink()
        })
    }

    /// The commit id that a revision records for a submodule at `path`, or `None`
    /// when the path is not a submodule there.
    pub fn submodule_commit(&self, rev: &str, path: &str) -> Result<Option<String>, GitError> {
        let tree = self.tree(rev)?;
        let Some(entry) = tree.lookup_entry_by_path(path).map_err(err)? else {
            return Ok(None);
        };
        Ok(entry.mode().is_commit().then(|| entry.id().to_string()))
    }

    /// The commit that `HEAD` of the checked-out submodule at `rel` points to, or
    /// `None` when the folder is missing, a link, or holds no repository of its own. A
    /// folder without its own `.git` is not opened: the search would find the
    /// outer repository.
    pub fn submodule_worktree_commit(
        &self,
        rel: impl AsRef<Path>,
    ) -> Result<Option<String>, GitError> {
        let rel = rel.as_ref();
        inside(rel)?;
        if self.has_link(rel) {
            return Ok(None);
        }
        let Some(dir) = self.worktree_real_path(rel)?.filter(|p| p.is_dir()) else {
            return Ok(None);
        };
        // Only a regular `.git` file or a `.git` folder, or a link to one, as in Git:
        // not a FIFO or a device that could block the read.
        let own_git = std::fs::metadata(dir.join(".git"))
            .map(|m| m.is_dir() || m.is_file())
            .unwrap_or(false);
        if !own_git {
            return Ok(None);
        }
        // This `.git` and nothing else: a search or `GIT_DIR` can lead to the outer
        // repository, and the folder itself can look like a bare one.
        let options = gix::open::Options::isolated().open_path_as_is(true);
        guard::git_dir_of(&dir.join(".git"))?;
        let inner = gix::open_opts(dir.join(".git"), options).map_err(err)?;
        // The recorded id, also when the repository does not have the commit.
        let head = inner.head().map_err(err)?;
        Ok(head.id().map(|id| id.to_string()))
    }

    /// The commit of the submodule at `path` in the worktree. A submodule that is not
    /// checked out has the commit that the index records, as in Git.
    pub fn submodule_commit_now(&self, path: &str) -> Result<Option<String>, GitError> {
        if let Some(id) = self.submodule_worktree_commit(path)? {
            return Ok(Some(id));
        }
        if self.has_link(Path::new(path)) {
            return Ok(None);
        }
        let there = self.worktree_real_path(path)?;
        if there.as_ref().is_some_and(|p| !p.is_dir()) {
            return Ok(None);
        }
        // Without a folder, it is deleted or a sparse checkout leaves it out.
        let left_out = gix::index::entry::Flags::SKIP_WORKTREE;
        let index = self.inner.index_or_empty().map_err(err)?;
        Ok(index
            .entry_by_path_and_stage(path.into(), gix::index::entry::Stage::Unconflicted)
            .filter(|entry| entry.mode == gix::index::entry::Mode::COMMIT)
            .filter(|entry| there.is_some() || entry.flags.contains(left_out))
            .map(|entry| entry.id.to_string()))
    }

    /// Is the file at `path` of another kind than in `rev`: executable, plain or a link?
    /// Without such modes in the file system, the index has them.
    pub fn mode_changed_since(&self, rev: &str, path: &str) -> Result<bool, GitError> {
        let tree = self.tree(rev)?;
        let Some(old) = tree.lookup_entry_by_path(path).map_err(err)? else {
            return Ok(false);
        };
        let old = old.mode().kind();
        Ok(self.kind_now(path, old)? != old)
    }

    /// Is the file at `path` of the same kind in the worktree of `other`?
    pub fn same_mode_in(&self, other: &Self, path: &str) -> Result<bool, GitError> {
        let plain = gix::object::tree::EntryKind::Blob;
        Ok(self.kind_now(path, plain)? == other.kind_now(path, plain)?)
    }

    /// Is the file at `path` in the worktree executable?
    pub fn is_executable(&self, path: &str) -> Result<bool, GitError> {
        use gix::object::tree::EntryKind;
        Ok(self.kind_now(path, EntryKind::Blob)? == EntryKind::BlobExecutable)
    }

    /// Does Git look at `path` in the worktree? It is in the index, or nothing ignores it.
    pub fn lists(&self, path: &str) -> Result<bool, GitError> {
        let index = self.inner.index_or_empty().map_err(err)?;
        if index.entry_by_path(path.into()).is_some() {
            return Ok(true);
        }
        let mut stack = self
            .inner
            .excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .map_err(err)?;
        let found = stack.at_entry(path, Some(gix::index::entry::Mode::FILE));
        Ok(!found.map_err(err)?.is_excluded())
    }

    /// The kind of the file in the worktree. `unknown` is the one of a file that is not in
    /// the index, where the file system cannot tell.
    fn kind_now(
        &self,
        path: &str,
        unknown: gix::object::tree::EntryKind,
    ) -> Result<gix::object::tree::EntryKind, GitError> {
        inside(Path::new(path))?;
        let index = self.inner.index_or_empty().map_err(err)?;
        let indexed = index
            .entry_by_path(path.into())
            .and_then(|entry| entry.mode.to_tree_entry_mode())
            .map_or(unknown, |mode| mode.kind());
        #[cfg(unix)]
        if let Some(root) = self.workdir()
            // Git does not look behind a linked folder.
            && !Path::new(path).parent().is_some_and(|folder| self.has_link(folder))
            && let Ok(meta) = std::fs::symlink_metadata(root.join(path))
        {
            use gix::object::tree::EntryKind;
            use std::os::unix::fs::PermissionsExt;
            let options = self.inner.filesystem_options().map_err(err)?;
            return Ok(if meta.is_symlink() {
                EntryKind::Link
            } else if indexed == EntryKind::Link && !options.symlink {
                indexed
            } else if !options.executable_bit {
                match indexed {
                    EntryKind::BlobExecutable => indexed,
                    _ => EntryKind::Blob,
                }
            } else if meta.permissions().mode() & 0o100 != 0 {
                EntryKind::BlobExecutable
            } else {
                EntryKind::Blob
            });
        }
        Ok(indexed)
    }

    /// Is the worktree file of a path that Git stores with LFS unchanged (Q63)?
    /// `stored` is the blob in Git. The size is compared first, so a file of a
    /// different size is never read. Only a file of the same size is hashed, in a
    /// stream, so a large file does not fill the memory. A missing file is changed.
    pub fn lfs_worktree_unchanged(&self, rel: &str, stored: &[u8]) -> Result<bool, GitError> {
        use std::io::Read;
        let Some((oid, size)) = parse_lfs_pointer(stored) else {
            return Ok(false);
        };
        let Some(real) = self.worktree_file_path(rel)? else {
            return Ok(false);
        };
        let file = std::fs::File::open(&real).map_err(err)?;
        let len = file.metadata().map_err(err)?.len();
        // The file was not smudged: it holds the pointer itself.
        if len <= MAX_LFS_POINTER_BYTES {
            let mut bytes = Vec::new();
            // The file can grow during the read. A longer one has changed.
            file.take(MAX_LFS_POINTER_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(err)?;
            let whole = bytes.len() as u64 <= MAX_LFS_POINTER_BYTES;
            return Ok(whole && lfs_unchanged(stored, &bytes));
        }
        if len != size {
            return Ok(false);
        }
        // The result of a file that did not change is kept, so a refresh does not
        // hash it again (a repeated scan would read each large file each time).
        let modified = file.metadata().map_err(err)?.modified().map_err(err)?;
        let key = (real.clone(), modified, len, oid.clone());
        if let Some(known) = lfs_cache().lock().ok().and_then(|c| c.get(&key).copied()) {
            return Ok(known);
        }
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 1 << 20];
        // Read at most one byte more than the stored size: a file that another
        // process keeps appending to ends the loop and is changed.
        let mut limited = file.take(size + 1);
        let mut read_total = 0u64;
        loop {
            let n = limited.read(&mut buffer).map_err(err)?;
            if n == 0 {
                break;
            }
            read_total += n as u64;
            hasher.update(&buffer[..n]);
        }
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let same = read_total == size && hex == oid;
        // A file that changed in the last two seconds is not kept: a second
        // write of the same size can have the same modification time (the racy
        // timestamp problem of Git). An older file gets a new time when it changes.
        let settled = modified
            .elapsed()
            .is_ok_and(|age| age >= std::time::Duration::from_secs(2));
        if settled && let Ok(mut cache) = lfs_cache().lock() {
            if cache.len() >= 4096 {
                cache.clear();
            }
            cache.insert(key, same);
        }
        Ok(same)
    }

    /// Refuse an attribute file that a hostile repository could use to stall the
    /// app: a symlink (it can point outside the worktree) or a file over
    /// `MAX_ATTRIBUTE_FILE_BYTES`. Only the files that apply to `paths` are checked.
    fn check_attribute_files(&self, paths: &[String]) -> Result<(), GitError> {
        let Some(root) = self.workdir() else {
            return Ok(());
        };
        let mut dirs = std::collections::BTreeSet::from([String::new()]);
        for p in paths {
            let mut dir = p.as_str();
            while let Some((parent, _)) = dir.rsplit_once('/') {
                dirs.insert(parent.to_owned());
                dir = parent;
            }
        }
        for dir in dirs {
            let file = root.join(&dir).join(".gitattributes");
            let Ok(meta) = std::fs::symlink_metadata(&file) else {
                continue;
            };
            if meta.file_type().is_symlink() || meta.len() > MAX_ATTRIBUTE_FILE_BYTES {
                return Err(GitError::Other(format!(
                    "{} is a symlink or larger than {MAX_ATTRIBUTE_FILE_BYTES} bytes",
                    file.display()
                )));
            }
        }
        Ok(())
    }

    /// The `linguist-generated` attribute of each path (Q81): `Some(true)` for set
    /// or `true`, `Some(false)` for unset or `false`, and `None` when it is
    /// unspecified or has another value. It reads the attribute files only. No
    /// filter runs, and no file content is read.
    pub fn linguist_generated(
        &self,
        paths: &[String],
    ) -> Result<std::collections::HashMap<String, Option<bool>>, GitError> {
        use gix::attrs::StateRef;
        self.attribute_values(paths, "linguist-generated", |state| match state {
            StateRef::Set => Some(true),
            StateRef::Unset => Some(false),
            StateRef::Value(v) => match v.as_bstr().as_bytes() {
                b"true" => Some(true),
                b"false" => Some(false),
                _ => None,
            },
            StateRef::Unspecified => None,
        })
    }

    /// The `filter` attribute of each path (Q63): the name of the filter driver,
    /// or `None` when the path has no filter. It reads the attribute files only.
    /// No filter runs, and no file content is read.
    pub fn filter_attribute(
        &self,
        paths: &[String],
    ) -> Result<std::collections::HashMap<String, Option<String>>, GitError> {
        use gix::attrs::StateRef;
        self.attribute_values(paths, "filter", |state| match state {
            StateRef::Value(v) => Some(v.as_bstr().to_string()),
            _ => None,
        })
    }

    /// A worktree file with the line endings that Git stores, as `git diff` compares it: with
    /// `core.autocrlf`, each line of a file on Windows ends with a CR that is no change. Only
    /// the line endings are converted, so a file in another encoding stays as it is. A
    /// binary file does too, so that it still opens.
    pub fn stored_line_endings(&self, path: &str, bytes: Vec<u8>, limit: u64) -> Vec<u8> {
        if !bytes.contains(&b'\r') {
            return bytes;
        }
        // UTF-16 with its mark is a text that the page decodes.
        let (cr, lf): (&[u8], &[u8]) = match bytes.as_slice() {
            [0xff, 0xfe, ..] => (b"\r\0", b"\n\0"),
            [0xfe, 0xff, ..] => (b"\0\r", b"\0\n"),
            _ => (b"\r", b"\n"),
        };
        let is_wide = cr.len() > 1;
        if !is_wide && bytes.contains(&0) {
            return bytes;
        }
        let mut converted = Vec::with_capacity(bytes.len());
        let mut units = bytes.chunks(cr.len()).peekable();
        let mut ends = 0;
        while let Some(unit) = units.next() {
            if unit == cr && units.peek() == Some(&lf) {
                ends += 1;
            } else {
                converted.extend(unit);
            }
        }
        if ends == 0 {
            return bytes;
        }
        // Git converts the line endings when it stores fewer of them with a CR. The `ident`
        // attribute and the encoding can change the stored form too. UTF-16 that Git does
        // not decode has no lines for it.
        match self.stored_form(path, &bytes, limit) {
            Ok(stored)
                if !(is_wide && stored.starts_with(&bytes[..2]))
                    && stored.windows(2).filter(|w| w == b"\r\n").count() < ends =>
            {
                converted
            }
            _ => bytes,
        }
    }

    /// The bytes of a worktree file as Git stores them: with its line endings and its
    /// encoding. The target of a link is stored as it is. No filter driver runs. A file of more than `limit` bytes in the index is
    /// not read, and an error when the line endings depend on it.
    pub fn stored_form(&self, path: &str, bytes: &[u8], limit: u64) -> Result<Vec<u8>, GitError> {
        use gix::filter::{Pipeline, plumbing};
        use std::io::Read;
        // Without support for links, or when it is not checked out, only the index tells it.
        let kind = self.kind_now(path, gix::object::tree::EntryKind::Blob)?;
        if kind == gix::object::tree::EntryKind::Link || self.has_link(Path::new(path)) {
            return Ok(bytes.to_vec());
        }
        self.check_attribute_files(&[path.to_owned()])?;
        let index = self.inner.index_or_empty().map_err(err)?;
        let mut stack = self
            .inner
            .attributes_only(
                &index,
                gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
            )
            .map_err(err)?;
        let options = plumbing::pipeline::Options {
            drivers: Vec::new(),
            crlf_roundtrip_check: plumbing::pipeline::CrlfRoundTripCheck::Skip,
            ..Pipeline::options(&self.inner).map_err(err)?
        };
        let mut pipeline =
            plumbing::Pipeline::new(Default::default(), self.inner.object_hash(), options);
        let platform = stack
            .at_entry(path, Some(gix::index::entry::Mode::FILE))
            .map_err(err)?;
        // A file that is stored with CRLF keeps it, so Git looks at the index.
        let indexed = index.entry_by_path(path.into()).map(|entry| entry.id);
        let refused = std::cell::Cell::new(false);
        let mut converted = Vec::new();
        pipeline
            .convert_to_git(
                bytes,
                Path::new(path),
                &mut |_, attributes| {
                    platform.matching_attributes(attributes);
                },
                &mut |buffer| {
                    let header = indexed.and_then(|id| self.inner.find_header(id).ok());
                    if header.is_some_and(|header| header.size() > limit) {
                        refused.set(true);
                        return Ok(None);
                    }
                    let object = indexed.and_then(|id| self.inner.find_object(id).ok());
                    Ok(object.map(|object| {
                        buffer.clear();
                        buffer.extend_from_slice(&object.data);
                    }))
                },
            )
            .map_err(err)?
            .read_to_end(&mut converted)
            .map_err(err)?;
        if refused.get() {
            return Err(GitError::TooLarge(too_large(path, limit)));
        }
        Ok(converted)
    }

    /// One attribute of each path, read from the attribute files only.
    fn attribute_values<T>(
        &self,
        paths: &[String],
        name: &'static str,
        value_of: impl Fn(gix::attrs::StateRef<'_>) -> Option<T>,
    ) -> Result<std::collections::HashMap<String, Option<T>>, GitError> {
        self.check_attribute_files(paths)?;
        let index = self.inner.index_or_empty().map_err(err)?;
        let mut stack = self
            .inner
            .attributes_only(
                &index,
                gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
            )
            .map_err(err)?;
        let mut outcome = gix::attrs::search::Outcome::default();
        outcome.initialize_with_selection(&Default::default(), [name]);
        let mut out = std::collections::HashMap::new();
        for path in paths {
            outcome.reset();
            let platform = stack
                .at_entry(path.as_str(), Some(gix::index::entry::Mode::FILE))
                .map_err(err)?;
            platform.matching_attributes(&mut outcome);
            let value = outcome
                .iter_selected()
                .next()
                .and_then(|m| value_of(m.assignment.state));
            out.insert(path.clone(), value);
        }
        Ok(out)
    }

    /// The raw bytes of a file at a revision, or `None` when it is absent or a folder.
    pub fn read_file(&self, rev: &str, path: &str) -> Result<Option<Vec<u8>>, GitError> {
        self.read_file_up_to(rev, path, u64::MAX)
    }

    /// The same, and a file of more than `limit` bytes is an error. It is not read.
    pub fn read_file_up_to(
        &self,
        rev: &str,
        path: &str,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, GitError> {
        let tree = self.tree(rev)?;
        let Some(entry) = tree.lookup_entry_by_path(path).map_err(err)? else {
            return Ok(None);
        };
        read_entry(&entry, path, limit)
    }
}

/// The raw bytes of a file in a tree, or `None` for a folder. A file of more than `limit`
/// bytes is an error, and it is not read.
fn read_entry(
    entry: &gix::object::tree::Entry<'_>,
    path: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>, GitError> {
    if entry.mode().is_tree() {
        return Ok(None);
    }
    if entry.id().header().map_err(err)?.size() > limit {
        return Err(GitError::TooLarge(too_large(path, limit)));
    }
    let obj = entry.object().map_err(err)?;
    Ok(Some(obj.data.clone()))
}

/// Refuse a path that is absolute, empty or has a `..`.
fn inside(rel: &Path) -> Result<(), GitError> {
    let safe = rel
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if safe && !rel.as_os_str().is_empty() {
        return Ok(());
    }
    Err(GitError::Other(format!(
        "not a path inside the worktree: {}",
        rel.display()
    )))
}

/// What happened to a path between two states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeKind {
    Added,
    Deleted,
    Modified,
    Renamed,
    Conflict,
}

/// One path in the worktree state.
#[derive(Debug, PartialEq, Eq)]
pub struct WorktreeEntry {
    pub path: String,
    /// The change between `HEAD` and the index (staged).
    pub staged: Option<WorktreeKind>,
    /// The change between the index and the worktree (unstaged).
    pub unstaged: Option<WorktreeKind>,
    /// The path is not tracked.
    pub untracked: bool,
    /// The path in `HEAD` of a file whose rename is staged.
    pub renamed_from: Option<String>,
}

fn entry(map: &mut BTreeMap<String, WorktreeEntry>, path: String) -> &mut WorktreeEntry {
    map.entry(path.clone()).or_insert(WorktreeEntry {
        path,
        staged: None,
        unstaged: None,
        untracked: false,
        renamed_from: None,
    })
}

type LfsKey = (std::path::PathBuf, std::time::SystemTime, u64, String);

fn lfs_cache() -> &'static std::sync::Mutex<std::collections::HashMap<LfsKey, bool>> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<LfsKey, bool>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Are these bytes a Git LFS pointer of version 1?
pub fn is_lfs_pointer(bytes: &[u8]) -> bool {
    parse_lfs_pointer(bytes).is_some()
}

/// A Git LFS pointer is never larger than this. Anything larger is content.
pub const MAX_LFS_POINTER_BYTES: u64 = 1024;

const LFS_VERSION: &str = "https://git-lfs.github.com/spec/v1";

/// The Git LFS pointer of some content, built in this process from its SHA-256
/// and its size (Q63). No `git-lfs` program runs.
pub fn lfs_pointer(content: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(content);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "version {LFS_VERSION}\noid sha256:{hex}\nsize {}\n",
        content.len()
    )
    .into_bytes()
}

/// The object id and the size of a Git LFS pointer, or `None` when the bytes
/// are not a pointer of version 1.
fn parse_lfs_pointer(bytes: &[u8]) -> Option<(String, u64)> {
    // A pointer is small. Anything larger is content.
    if bytes.len() as u64 > MAX_LFS_POINTER_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if lines.next()? != format!("version {LFS_VERSION}") {
        return None;
    }
    let (mut oid, mut size) = (None, None);
    for line in lines {
        if let Some(v) = line.strip_prefix("oid sha256:") {
            oid = Some(v.to_owned());
        } else if let Some(v) = line.strip_prefix("size ") {
            size = v.parse().ok();
        }
    }
    Some((oid?, size?))
}

/// Is a file that Git stores with LFS unchanged? `stored` is the blob in Git (a
/// pointer) and `worktree` is the file on disk: its content, or a pointer when
/// the file was not smudged. The pointer of the worktree is compared with the
/// stored one (Q63).
pub fn lfs_unchanged(stored: &[u8], worktree: &[u8]) -> bool {
    let Some(stored) = parse_lfs_pointer(stored) else {
        return false;
    };
    let current = parse_lfs_pointer(worktree).or_else(|| parse_lfs_pointer(&lfs_pointer(worktree)));
    current == Some(stored)
}

/// The bytes that the similarity rename search reads at most (Q67). A larger
/// change list is searched in part, and the result says so.
const RENAME_BYTE_BUDGET: u64 = 256 * 1024 * 1024;

/// The most pairs of an added and a deleted file that are compared (Q67): the
/// rename limit of Git, 1000 files each way. A larger change is not searched.
const RENAME_PAIR_LIMIT: usize = 1_000_000;

/// The least similarity of two files that makes a rename: half (Git's default).
const RENAME_MIN_SCORE: f64 = 0.5;

/// The result of the similarity rename search.
#[derive(Debug, PartialEq, Eq)]
pub struct RenameSearch {
    /// The old path and the new path of each rename found, by old path.
    pub renames: Vec<(String, String)>,
    /// `false` when a file did not fit in the byte budget, or when there were too
    /// many pairs to search.
    pub complete: bool,
}

/// A file as the bytes of each of its lines (the line is hashed, a line end
/// counts), for the similarity of two files.
#[derive(Default)]
struct LineSignature {
    lines: std::collections::HashMap<u64, usize>,
    len: usize,
}

impl LineSignature {
    fn of(bytes: &[u8]) -> Self {
        use std::hash::{Hash, Hasher};
        let mut lines: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            line.hash(&mut hasher);
            *lines.entry(hasher.finish()).or_default() += line.len();
        }
        Self {
            lines,
            len: bytes.len(),
        }
    }

    /// The share of the larger file that is in lines both have: 0 to 1. An empty
    /// file is no rename.
    fn similarity(&self, other: &Self) -> f64 {
        let larger = self.len.max(other.len);
        let smaller = self.len.min(other.len);
        // The shared bytes cannot be more than the smaller file.
        if smaller == 0 || (smaller as f64) / (larger as f64) < RENAME_MIN_SCORE {
            return 0.0;
        }
        let (few, many) = if self.lines.len() <= other.lines.len() {
            (&self.lines, &other.lines)
        } else {
            (&other.lines, &self.lines)
        };
        let shared: usize = few
            .iter()
            .filter_map(|(k, a)| many.get(k).map(|b| *a.min(b)))
            .sum();
        shared as f64 / larger as f64
    }
}

#[cfg(test)]
mod stable_read_tests {
    use super::*;

    #[test]
    fn a_quiet_file_is_read_once() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.txt");
        std::fs::write(&p, "hello\n").unwrap();
        let mut reads = 0;
        let bytes = read_stable_with(&p, "f", 3, |p| {
            reads += 1;
            std::fs::read(p)
        })
        .unwrap();
        assert_eq!((bytes.as_slice(), reads), (&b"hello\n"[..], 1));
        assert!(read_stable(&p, 5).is_err());
        assert_eq!(read_stable(&p, 6).unwrap(), b"hello\n");
    }

    #[test]
    fn a_file_that_changes_during_a_read_is_read_again() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.txt");
        std::fs::write(&p, "one\n").unwrap();
        let mut reads = 0;
        let bytes = read_stable_with(&p, "f", 3, |p| {
            reads += 1;
            let bytes = std::fs::read(p)?;
            if reads == 1 {
                // A writer changes the file after the first read, to a new size.
                std::fs::write(p, "two lines\nmore\n")?;
            }
            Ok(bytes)
        })
        .unwrap();
        assert_eq!(reads, 2);
        assert_eq!(bytes, b"two lines\nmore\n");
    }

    #[test]
    fn a_file_that_never_settles_fails_with_a_message() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.txt");
        std::fs::write(&p, "x").unwrap();
        let mut size = 1;
        let e = read_stable_with(&p, "f", 3, |p| {
            let bytes = std::fs::read(p)?;
            size += 1;
            std::fs::write(p, "x".repeat(size))?;
            Ok(bytes)
        })
        .unwrap_err();
        assert!(e.to_string().contains("changed while it was read"), "{e}");
    }

    #[test]
    fn a_read_that_returns_fewer_bytes_than_the_size_is_not_stable() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f.txt");
        std::fs::write(&p, "abcdef").unwrap();
        // A reader that gets a torn result (3 of 6 bytes) every time must fail.
        let e = read_stable_with(&p, "f", 2, |_| Ok(b"abc".to_vec())).unwrap_err();
        // The name that the caller gives, not the path that was read.
        assert_eq!(e.to_string(), "f changed while it was read");
    }

    #[test]
    fn an_empty_file_is_read_once_and_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("empty");
        std::fs::write(&p, "").unwrap();
        let mut reads = 0;
        let bytes = read_stable_with(&p, "f", 3, |p| {
            reads += 1;
            std::fs::read(p)
        })
        .unwrap();
        assert_eq!((bytes.len(), reads), (0, 1));
    }

    /// `diffy <(git show a:f) <(git show b:f)` gives a pipe. It reports the size
    /// 0 and can be read once: a retry would read nothing and give an empty file.
    #[cfg(unix)]
    #[test]
    fn a_pipe_is_read_once_with_all_its_bytes() {
        let d = tempfile::tempdir().unwrap();
        let fifo = d.path().join("pipe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let writer = {
            let fifo = fifo.clone();
            std::thread::spawn(move || std::fs::write(fifo, "from a pipe\n").unwrap())
        };
        assert_eq!(read_stable(&fifo, 100).unwrap(), b"from a pipe\n");
        writer.join().unwrap();
    }

    /// A `/proc` file reports the size 0 and has a real content: it must not be
    /// refused as "changed while it was read".
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_reports_size_zero_is_read_without_a_stability_error() {
        let bytes = read_stable(Path::new("/proc/self/status"), 100_000).unwrap();
        assert!(!bytes.is_empty());
        // Its size says nothing, so the bytes are counted.
        let e = read_stable(Path::new("/proc/self/status"), 10).unwrap_err();
        assert!(e.to_string().contains("is larger than 10 bytes"), "{e}");
    }

    /// A file without an end that counts the bytes it gives.
    struct Endless(u64);

    impl std::io::Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0 += buffer.len() as u64;
            Ok(buffer.len())
        }
    }

    #[test]
    fn a_file_over_the_limit_is_not_read() {
        let mut file = Endless(0);
        assert_eq!(read_limited(&mut file, 101, 100).unwrap(), None);
        assert_eq!(file.0, 0, "the length alone refuses it");
        // The length can be wrong: the file grew, or it is a pipe.
        for len in [0, 100] {
            let mut file = Endless(0);
            assert_eq!(read_limited(&mut file, len, 100).unwrap(), None);
            assert_eq!(file.0, 101, "it stops one byte after the limit");
        }
    }

    #[test]
    fn a_missing_file_is_an_error_of_the_metadata_not_a_retry() {
        let d = tempfile::tempdir().unwrap();
        let e = read_stable(&d.path().join("none"), 100).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    }
}

#[cfg(test)]
mod git_dirs_tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn the_rename_search_leaves_out_a_file_that_is_over_its_budget() {
        let d = tempfile::tempdir().unwrap();
        let commit = |message: &str| {
            git(d.path(), &["add", "-A"]);
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            git(
                d.path(),
                &[&who[..], &["commit", "-q", "-m", message]].concat(),
            );
        };
        git(d.path(), &["init", "-q", "-b", "main"]);
        // The large file comes first in the list.
        for (folder, end) in [("old", "one\n"), ("new", "two\n")] {
            let _ = std::fs::remove_dir_all(d.path().join("old"));
            std::fs::create_dir(d.path().join(folder)).unwrap();
            for (name, lines) in [("a_large.txt", 100), ("small.txt", 5)] {
                let text = "the same line\n".repeat(lines) + end;
                std::fs::write(d.path().join(folder).join(name), text).unwrap();
            }
            commit(folder);
        }
        let repo = Repo::discover(d.path()).unwrap();
        let changes = repo.changes("HEAD~1", "HEAD").unwrap();
        let search = |budget| {
            let found = repo
                .find_renames_within("HEAD~1", "HEAD", &changes, &|| false, budget)
                .unwrap()
                .unwrap();
            (found.renames, found.complete)
        };
        let pair = |name: &str| (format!("old/{name}"), format!("new/{name}"));
        let small = pair("small.txt");
        assert_eq!(search(1000), (vec![small.clone()], false));
        assert_eq!(search(10_000), (vec![pair("a_large.txt"), small], true));
    }

    #[test]
    fn a_linked_worktree_names_its_own_and_the_common_git_folder() {
        let d = tempfile::tempdir().unwrap();
        let main = d.path().join("main");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        git(
            &main,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "first",
            ],
        );
        let repo = Repo::discover(&main).unwrap();
        let canon = |p: &Path| p.canonicalize().unwrap();
        let [own, common] = repo.git_dirs().map(canon);
        assert_eq!((own.clone(), common), (canon(&main.join(".git")), own));
        git(&main, &["worktree", "add", "-q", "../linked"]);
        let linked = Repo::discover(&d.path().join("linked")).unwrap();
        let [own, common] = linked.git_dirs().map(canon);
        assert_eq!(common, canon(&main.join(".git")));
        assert!(own.starts_with(&common) && own != common, "{own:?}");
    }
}
