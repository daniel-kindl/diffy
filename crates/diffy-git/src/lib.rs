//! Read-only Git access with gix (ADR 0005).
//!
//! Each repository opens isolated, so no system, global or environment
//! configuration applies. The `filter` sections are removed in memory, so no
//! filter driver command runs. Nothing here writes to the repository.

pub mod watch;

use gix::bstr::{BString, ByteSlice};
use gix::object::tree::diff::Change as TreeChange;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug)]
pub struct GitError(pub String);

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

fn err(e: impl std::fmt::Display) -> GitError {
    GitError(e.to_string())
}

/// Where HEAD points.
#[derive(Debug, PartialEq, Eq)]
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
    /// Discover the repository at or above `path` and open it isolated.
    pub fn discover(path: &Path) -> Result<Self, GitError> {
        let opts = gix::open::Options::isolated();
        let mut inner = gix::ThreadSafeRepository::discover_with_environment_overrides_opts(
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
        }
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
        let (a, b) = (self.tree(base)?, self.tree(head)?);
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
            .for_each_to_obtain_tree(&b, |change| -> gix::Result<_> {
                let entry = |m: gix::object::tree::EntryMode| m.is_blob() || m.is_link();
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

    /// The staged, unstaged and untracked files. It only reads. It runs no
    /// filter, because the `filter` sections are removed when the repository
    /// opens. A bare repository has no worktree and returns an error.
    pub fn worktree_status(&self) -> Result<Vec<WorktreeEntry>, GitError> {
        use gix::status::{Item, UntrackedFiles, index_worktree::iter::Summary};
        let iter = self
            .inner
            .status(gix::progress::Discard)
            .map_err(err)?
            .untracked_files(UntrackedFiles::Files)
            .into_iter(Vec::<BString>::new())
            .map_err(err)?;
        let mut map: BTreeMap<String, WorktreeEntry> = BTreeMap::new();
        for item in iter {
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
                        C::Rewrite { location, .. } => {
                            (location.to_string(), WorktreeKind::Renamed)
                        }
                    };
                    entry(&mut map, path).staged = Some(kind);
                }
                Item::IndexWorktree(item) => {
                    let path = item.rela_path().to_str_lossy().into_owned();
                    match item.summary() {
                        Some(Summary::Added) => entry(&mut map, path).untracked = true,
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
        Ok(map.into_values().collect())
    }

    /// The worktree folder, or `None` for a bare repository.
    pub fn workdir(&self) -> Option<&Path> {
        self.inner.workdir()
    }

    /// The raw bytes of a worktree file, or `None` when it does not exist. The
    /// path must be relative and stay inside the worktree: a `..` component,
    /// an absolute path, or a symbolic link that leaves the worktree is an
    /// error. A file is read as it is, with no filter.
    pub fn read_worktree_file(&self, rel: &str) -> Result<Option<Vec<u8>>, GitError> {
        let root = self
            .workdir()
            .ok_or_else(|| GitError("a bare repository has no worktree".into()))?
            .canonicalize()
            .map_err(err)?;
        let rel_path = Path::new(rel);
        let safe = rel_path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if rel.is_empty() || !safe {
            return Err(GitError(format!("not a path inside the worktree: {rel}")));
        }
        let full = root.join(rel_path);
        match full.canonicalize() {
            Ok(real) if real.starts_with(&root) => {
                if real.is_file() {
                    std::fs::read(real).map(Some).map_err(err)
                } else {
                    Ok(None)
                }
            }
            Ok(_) => Err(GitError(format!("{rel} leaves the worktree"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(err(e)),
        }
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
                return Err(GitError(format!(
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
        outcome.initialize_with_selection(&Default::default(), ["linguist-generated"]);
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
                .and_then(|m| match m.assignment.state {
                    StateRef::Set => Some(true),
                    StateRef::Unset => Some(false),
                    StateRef::Value(v) => match v.as_bstr().as_bytes() {
                        b"true" => Some(true),
                        b"false" => Some(false),
                        _ => None,
                    },
                    StateRef::Unspecified => None,
                });
            out.insert(path.clone(), value);
        }
        Ok(out)
    }

    /// The raw bytes of a file at a revision, or `None` when it is absent.
    pub fn read_file(&self, rev: &str, path: &str) -> Result<Option<Vec<u8>>, GitError> {
        let tree = self.tree(rev)?;
        let Some(entry) = tree.lookup_entry_by_path(path).map_err(err)? else {
            return Ok(None);
        };
        let obj = entry.object().map_err(err)?;
        Ok(Some(obj.data.clone()))
    }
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
}

fn entry(map: &mut BTreeMap<String, WorktreeEntry>, path: String) -> &mut WorktreeEntry {
    map.entry(path.clone()).or_insert(WorktreeEntry {
        path,
        staged: None,
        unstaged: None,
        untracked: false,
    })
}
