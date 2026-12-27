//! A look at the files of a repository before gix opens them.
//!
//! gix opens the files that it expects in a repository and reads them to their end. A
//! repository from an archive can have a pipe or a link to a device in such a place,
//! and that read never ends. On Windows, an open of a network path sends the
//! credentials of the person to that server. So a repository with one of these is
//! refused before gix sees it.
//!
//! The repository is data that somebody else made, not a program that runs now: a file
//! that changes after the look is not seen again.

use crate::{GitError, err};
use gix::bstr::ByteSlice;
use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fs::FileType;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The largest file that is accepted where Git has a small text file.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// The largest file with only a path in it, as in gix.
const MAX_PATH_FILE: u64 = 64 * 1024;

/// How many entries of one folder tree are looked at, about a second of work. The
/// entries near the top come first. A larger tree is accepted as it is.
const MAX_ENTRIES: usize = 1_000_000;

/// The files with rules that gix reads in each folder of the worktree.
const RULES: [&str; 3] = [".gitignore", ".gitattributes", ".gitmodules"];

/// Look at the repository that a search from `path` finds.
pub(crate) fn before_open(path: &Path) -> Result<(), GitError> {
    // gix has the message for a path that is missing or not a folder.
    let Ok(start) = path.canonicalize() else {
        return Ok(());
    };
    if !start.is_dir() {
        return Ok(());
    }
    for folder in start.ancestors() {
        for candidate in [folder.join(".git"), folder.to_path_buf()] {
            if git_dir_of(&candidate)? {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Look at the Git folder that `entry` is or names: a `.git` folder, a `.git` file or
/// a bare repository. The answer is false when gix finds no repository there.
pub(crate) fn git_dir_of(entry: &Path) -> Result<bool, GitError> {
    let Some((git_dir, common)) = short_look(entry)? else {
        return Ok(false);
    };
    if gix::discover::is_git(entry).is_err() {
        return Ok(false);
    }
    once("git", &git_dir, git_files)?;
    if common != git_dir {
        once("git", &common, git_files)?;
    }
    Ok(true)
}

/// Look at the files that gix reads to find out whether `entry` is a repository, and
/// at the configuration. It gives the Git folder and the common one, or `None` when
/// this is no repository.
fn short_look(entry: &Path) -> Result<Option<(PathBuf, PathBuf)>, GitError> {
    let network = opened_from_network(entry);
    let git_dir = match kind_at(entry, network)? {
        None => return Ok(None),
        Some(kind) if kind.is_file() => {
            let Some(target) = path_in(entry, "gitdir: ")? else {
                return Ok(None);
            };
            refuse_network(entry, &target, network)?;
            beside(entry, &target)
        }
        Some(_) => entry.to_path_buf(),
    };
    if kind_at(&git_dir.join("HEAD"), network)?.is_none() {
        return Ok(None);
    }
    let mut common = git_dir.clone();
    for name in ["commondir", "gitdir"] {
        let file = git_dir.join(name);
        if kind_at(&file, network)?.is_some_and(|kind| kind.is_file())
            && let Some(target) = path_in(&file, "")?
        {
            refuse_network(&file, &target, network)?;
            if name == "commondir" {
                common = beside(&file, &target);
            }
        }
    }
    for folder in [&git_dir, &common] {
        for name in ["objects", "refs"] {
            kind_at(&folder.join(name), network)?;
        }
        for name in ["config", "config.worktree"] {
            let file = folder.join(name);
            if kind_at(&file, network)?.is_some_and(|kind| kind.is_file()) {
                worktree_setting(&file, network)?;
            }
        }
    }
    Ok(Some((git_dir, common)))
}

/// gix goes to the folder of `core.worktree` while it opens the repository.
fn worktree_setting(file: &Path, network: bool) -> Result<(), GitError> {
    let bytes = crate::read_stable(file, MAX_TEXT).map_err(err)?;
    let meta = gix::config::file::Metadata::from(gix::config::Source::Local);
    // gix has the message for a file that it cannot read either.
    let Ok(config) = gix::config::File::from_bytes_no_includes(&bytes, meta, Default::default())
    else {
        return Ok(());
    };
    for section in config.sections_by_name("core").into_iter().flatten() {
        for value in section.values("worktree") {
            refuse_network(file, &to_path(&value)?, network)?;
        }
    }
    Ok(())
}

/// Look at each entry of a Git folder. A link to a folder is followed, because gix
/// follows it.
fn git_files(root: &Path) -> Result<(), GitError> {
    let network = opened_from_network(root);
    let mut seen = HashSet::new();
    // Each folder with its place in the Git folder.
    let mut waiting = VecDeque::from([(root.to_path_buf(), PathBuf::new())]);
    let mut left = MAX_ENTRIES;
    while let Some((folder, place)) = waiting.pop_front() {
        // gix has the message for a folder that it cannot list.
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            left -= 1;
            if left == 0 {
                return Ok(());
            }
            let (path, place) = (entry.path(), place.join(entry.file_name()));
            let Ok(own) = entry.file_type() else { continue };
            let kind = if own.is_symlink() {
                kind_at(&path, network)?
            } else {
                refuse_blocking(&path, own)?;
                Some(own)
            };
            let Some(kind) = kind else { continue };
            if kind.is_dir() {
                let new = !own.is_symlink() || path.canonicalize().is_ok_and(|p| seen.insert(p));
                if new {
                    waiting.push_back((path, place));
                }
                continue;
            }
            let alternates = place.ends_with("objects/info/alternates");
            if alternates || place.starts_with("refs") || place.starts_with("info") {
                refuse_large(&path)?;
            }
            if alternates {
                for other in other_objects(&path, network)? {
                    if other.canonicalize().is_ok_and(|p| seen.insert(p)) {
                        waiting.push_back((other, PathBuf::from("objects")));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The object folders that an `alternates` file names.
fn other_objects(file: &Path, network: bool) -> Result<Vec<PathBuf>, GitError> {
    let bytes = crate::read_stable(file, MAX_TEXT).map_err(err)?;
    let mut found = Vec::new();
    for line in bytes.split(|b| *b == b'\n') {
        match line.first() {
            None | Some(b'#') => continue,
            // Git reads a quoted line with escapes. Git itself never writes one.
            Some(b'"') => return Err(refused(file, "has a quoted path")),
            Some(_) => {}
        }
        let other = to_path(line)?;
        refuse_network(file, &other, network)?;
        // The path starts at the object folder, two steps above this file.
        let objects = file.parent().and_then(Path::parent).unwrap_or(file);
        found.push(objects.join(other));
    }
    Ok(found)
}

/// Refuse a link on the way to `rel` that leads to the network, before the system
/// follows it.
pub(crate) fn no_network_link(root: &Path, rel: &Path) -> Result<(), GitError> {
    if !cfg!(windows) || opened_from_network(root) {
        return Ok(());
    }
    for part in rel.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(target) = std::fs::read_link(root.join(part))
            && is_network(&target.to_string_lossy())
        {
            return Err(GitError::Other(format!(
                "{} is a link to a network path",
                part.display()
            )));
        }
    }
    Ok(())
}

/// Look at the files that gix reads in the folders of a worktree: the files with rules,
/// and each nested `.git`, which gix reads to find out whether it is a repository. gix
/// does not follow a link here.
pub(crate) fn worktree(root: &Path) -> Result<(), GitError> {
    once("worktree", root, |root| {
        let mut waiting = VecDeque::from([root.to_path_buf()]);
        let mut left = MAX_ENTRIES;
        while let Some(folder) = waiting.pop_front() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                left -= 1;
                if left == 0 {
                    return Ok(());
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let name = entry.file_name();
                if name == ".git" {
                    short_look(&entry.path())?;
                } else if kind.is_dir() {
                    waiting.push_back(entry.path());
                } else if !kind.is_symlink() && RULES.iter().any(|rules| name == *rules) {
                    refuse_blocking(&entry.path(), kind)?;
                    refuse_large(&entry.path())?;
                }
            }
        }
        Ok(())
    })
}

/// The worktree of an open repository must be the one around `path`. The setting
/// `core.worktree` can name any folder, and Diffy would show the files of that folder.
/// It stays allowed for a worktree whose own `.git` leads back to this repository, as
/// in a submodule.
pub(crate) fn own_worktree(path: &Path, repo: &gix::Repository) -> Result<(), GitError> {
    let Some(workdir) = repo.workdir() else {
        return Ok(());
    };
    let real = |p: &Path| p.canonicalize().ok();
    let root = real(workdir);
    let around = match (&root, real(path)) {
        (Some(root), Some(path)) => path.starts_with(root),
        _ => false,
    };
    let entry = workdir.join(".git");
    let git_dir = if entry.is_file() {
        path_in(&entry, "gitdir: ")?.map(|target| beside(&entry, &target))
    } else {
        Some(entry)
    };
    let leads_back = git_dir
        .and_then(|p| real(&p))
        .is_some_and(|p| Some(p) == real(repo.git_dir()));
    if around && leads_back {
        return Ok(());
    }
    Err(GitError::Other(format!(
        "the repository has its files in another folder (core.worktree), so it is not opened: {}",
        workdir.display()
    )))
}

/// Run a look that takes time only once for each folder, until it accepts the folder.
fn once(
    name: &'static str,
    folder: &Path,
    look: impl FnOnce(&Path) -> Result<(), GitError>,
) -> Result<(), GitError> {
    static ACCEPTED: Mutex<BTreeSet<(&str, PathBuf)>> = Mutex::new(BTreeSet::new());
    let Ok(real) = folder.canonicalize() else {
        return Ok(());
    };
    let key = (name, real);
    if ACCEPTED.lock().is_ok_and(|a| a.contains(&key)) {
        return Ok(());
    }
    look(&key.1)?;
    if let Ok(mut accepted) = ACCEPTED.lock() {
        accepted.insert(key);
    }
    Ok(())
}

/// The kind of what is at `path`, through a link, or `None` when nothing is there. What
/// blocks a read, a link to the network and a text file that is too large are refused.
fn kind_at(path: &Path, network: bool) -> Result<Option<FileType>, GitError> {
    if cfg!(windows) && !network {
        // Look at each link before the system follows it.
        let mut at = path.to_path_buf();
        for _ in 0..40 {
            let Ok(target) = std::fs::read_link(&at) else {
                break;
            };
            refuse_network(path, &target, network)?;
            at = beside(&at, &target);
        }
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(None);
    };
    refuse_blocking(path, meta.file_type())?;
    if meta.is_file() {
        refuse_large(path)?;
    }
    Ok(Some(meta.file_type()))
}

fn refuse_large(path: &Path) -> Result<(), GitError> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() > MAX_TEXT => Err(refused(path, "is too large")),
        _ => Ok(()),
    }
}

/// A read of a pipe waits for a writer, and a read of a device can go on for ever. An
/// open of a socket fails at once, and Git has one for its file watcher.
#[cfg(unix)]
fn refuse_blocking(path: &Path, kind: FileType) -> Result<(), GitError> {
    use std::os::unix::fs::FileTypeExt;
    if kind.is_fifo() || kind.is_char_device() || kind.is_block_device() {
        return Err(refused(path, "is a pipe or a device"));
    }
    Ok(())
}

#[cfg(not(unix))]
fn refuse_blocking(_: &Path, _: FileType) -> Result<(), GitError> {
    Ok(())
}

fn refuse_network(file: &Path, target: &Path, network: bool) -> Result<(), GitError> {
    if cfg!(windows) && !network && is_network(&target.to_string_lossy()) {
        return Err(refused(file, "names a network path"));
    }
    Ok(())
}

/// The person chose a repository on the network, so its server is known already.
fn opened_from_network(path: &Path) -> bool {
    cfg!(windows) && is_network(&path.to_string_lossy())
}

/// Does Windows go to the network for this path? It works on the text, so that each
/// system can test it. A path with two separators at its start is one, except a drive
/// in the long form `\\?\C:\`. `\??\` is another spelling of `\\?\`.
fn is_network(path: &str) -> bool {
    let path = path.trim_start().replace('/', "\\");
    if !path.starts_with(r"\\") && !path.starts_with(r"\??\") {
        return false;
    }
    let is_drive = |rest: &str| matches!(rest.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic());
    ![r"\\?\", r"\??\", r"\\.\"]
        .iter()
        .any(|prefix| path.strip_prefix(prefix).is_some_and(is_drive))
}

/// The path that a file has as its content, after `prefix`.
fn path_in(file: &Path, prefix: &str) -> Result<Option<PathBuf>, GitError> {
    let bytes = crate::read_stable(file, MAX_PATH_FILE).map_err(err)?;
    match bytes
        .strip_prefix(prefix.as_bytes())
        .map(ByteSlice::trim_end)
    {
        None | Some([]) => Ok(None),
        Some(target) => to_path(target).map(Some),
    }
}

fn to_path(bytes: &[u8]) -> Result<PathBuf, GitError> {
    let path = gix::path::from_bstr(bytes.as_bstr()).map_err(err)?;
    Ok(path.into_owned())
}

fn beside(file: &Path, target: &Path) -> PathBuf {
    file.parent().unwrap_or(file).join(target)
}

fn refused(path: &Path, why: &str) -> GitError {
    GitError::Other(format!(
        "{} {why}, so the repository is not opened",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_path_is_known_in_each_spelling() {
        for path in [
            r"\\server\share",
            "//server/share",
            r"\/server\share",
            r"\\?\UNC\server\share",
            "//?/unc/server/share",
            r"\\.\UNC\server\share",
            r"\??\UNC\server\share",
            r" \\server\share",
            r"\\server@80\share",
            r"\\?\GLOBALROOT\Device\Mup\server\share",
        ] {
            assert!(is_network(path), "{path}");
        }
        for path in [
            r"C:\work",
            r"\\?\C:\work",
            "//?/c:/work",
            r"\??\C:\work",
            r"..\..\work",
            "../.git/modules/sub",
            "/home/me",
            r"\work",
            "",
        ] {
            assert!(!is_network(path), "{path}");
        }
    }
}
