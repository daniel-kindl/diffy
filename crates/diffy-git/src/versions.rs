//! The versions of a repository that a person can choose by name: the branches, the
//! tags, the newest commits and the worktrees.

use crate::{GitError, Head, Repo, err};
use gix::bstr::ByteSlice;
use std::path::PathBuf;

/// A branch or a tag, with the commit that it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    /// The full name, such as `refs/heads/main`: a branch and a tag can share the short one.
    pub reference: String,
    pub id: String,
    /// The time of the commit, in seconds since 1970.
    pub time: i64,
}

/// A commit, with the first line of its message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    pub id: String,
    pub subject: String,
    pub time: i64,
}

/// A folder in which a branch of the repository is checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// The canonical folder.
    pub folder: PathBuf,
    pub head: Head,
}

/// Each list has the newest commit first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Versions {
    /// The local branches and the ones of the remotes.
    pub branches: Vec<Named>,
    pub tags: Vec<Named>,
    /// The history of `HEAD`.
    pub commits: Vec<Logged>,
}

impl Repo {
    /// The versions to choose from, with `commits` commits at most. A name that does not
    /// lead to a commit is left out, so one broken name does not hide the others.
    pub fn versions(&self, commits: usize) -> Result<Versions, GitError> {
        let platform = self.inner.references().map_err(err)?;
        let mut branches = Vec::new();
        for list in [
            platform.local_branches().map_err(err)?,
            platform.remote_branches().map_err(err)?,
        ] {
            branches.extend(list.flatten().filter_map(named));
        }
        let mut tags: Vec<Named> = platform
            .tags()
            .map_err(err)?
            .flatten()
            .filter_map(named)
            .collect();
        for list in [&mut branches, &mut tags] {
            list.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.name.cmp(&b.name)));
        }
        Ok(Versions {
            branches,
            tags,
            commits: self.history(commits)?,
        })
    }

    /// The worktrees of the repository, as `git worktree list` has them: the main one
    /// first. A folder that is gone, or that belongs to another repository now, is left
    /// out. So is one on the network, which is not looked at. A linked one does not know
    /// the folder of a main one that `--separate-git-dir` made.
    pub fn worktrees(&self) -> Result<Vec<Worktree>, GitError> {
        let common = self.inner.common_dir().canonicalize().map_err(err)?;
        // A bare repository has no main worktree.
        let beside = (common.file_name() == Some(".git".as_ref()))
            .then(|| common.parent().map(ToOwned::to_owned))
            .flatten();
        // The one of a submodule is in its configuration.
        let configured = self
            .inner
            .config_snapshot()
            .trusted_path("core.worktree")
            .ok()
            .flatten()
            .map(|folder| common.join(folder))
            .filter(|folder| crate::guard::linked_worktree(&common, folder).is_ok());
        let is_main = self.inner.git_dir().canonicalize().map_err(err)? == common;
        let this = self.workdir().map(ToOwned::to_owned);
        let (main, this) = if is_main { (this, None) } else { (None, this) };
        let linked = self.inner.worktrees().map_err(err)?;
        let linked = linked
            .iter()
            .filter_map(|proxy| proxy.base().ok())
            .filter(|folder| crate::guard::linked_worktree(&common, folder).is_ok());
        let mut seen = std::collections::HashSet::new();
        Ok(main
            .into_iter()
            .chain(beside)
            .chain(configured)
            .chain(linked)
            .chain(this)
            .filter_map(|folder| {
                let folder = folder.canonicalize().ok()?;
                let repo = Self::discover(&folder).ok()?;
                let own = repo.workdir()?.canonicalize().ok()? == folder
                    && repo.inner.common_dir().canonicalize().ok()? == common;
                (own && seen.insert(folder.clone())).then_some(())?;
                Some(Worktree {
                    head: repo.head().ok()?,
                    folder,
                })
            })
            .collect())
    }

    fn history(&self, most: usize) -> Result<Vec<Logged>, GitError> {
        // An unborn branch has no history.
        let Ok(head) = self.inner.head_id() else {
            return Ok(Vec::new());
        };
        let newest = gix::revision::walk::Sorting::ByCommitTime(Default::default());
        let walk = self
            .inner
            .rev_walk([head.detach()])
            .sorting(newest)
            .all()
            .map_err(err)?;
        // A shallow clone ends where its history ends: what was read stays.
        Ok(walk
            .take(most)
            .map_while(Result::ok)
            .filter_map(|info| {
                let commit = info.object().ok()?;
                let message = commit.message_raw().ok()?;
                let subject = message.lines().next().unwrap_or_default();
                Some(Logged {
                    id: commit.id().to_string(),
                    subject: subject.to_str_lossy().trim().to_owned(),
                    time: commit.time().ok()?.seconds,
                })
            })
            .collect())
    }
}

fn named(mut reference: gix::Reference<'_>) -> Option<Named> {
    // `origin/HEAD` is another name of a branch that the list has.
    if matches!(reference.target(), gix::refs::TargetRef::Symbolic(_)) {
        return None;
    }
    let name = reference.name().shorten().to_str().ok()?.to_owned();
    let full = reference.name().as_bstr().to_str().ok()?.to_owned();
    let commit = reference.peel_to_commit().ok()?;
    Some(Named {
        name,
        reference: full,
        id: commit.id().to_string(),
        time: commit.time().ok()?.seconds,
    })
}
