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
use std::ffi::OsString;
use std::fs::{DirEntry, FileType};
use std::path::{Component, Path, PathBuf};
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
            refuse_network(entry, folder_of(entry), &target, network)?;
            folder_of(entry).join(target)
        }
        Some(_) => entry.to_path_buf(),
    };
    if !small_file(&git_dir.join("HEAD"), network)? {
        return Ok(None);
    }
    let mut common = git_dir.clone();
    for name in ["commondir", "gitdir"] {
        let file = git_dir.join(name);
        if small_file(&file, network)?
            && let Some(target) = path_in(&file, "")?
        {
            refuse_network(&file, &git_dir, &target, network)?;
            if name == "commondir" {
                common = git_dir.join(target);
            }
        }
    }
    for folder in [&git_dir, &common] {
        for name in ["objects", "refs"] {
            kind_at(&folder.join(name), network)?;
        }
        for name in ["config", "config.worktree"] {
            let file = folder.join(name);
            if small_file(&file, network)? {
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
            refuse_network(file, folder_of(file), &to_path(&value)?, network)?;
        }
    }
    Ok(())
}

/// Look at each entry of a Git folder and of the object folders that it borrows. A link
/// to a folder is followed, because gix follows it.
fn git_files(root: &Path) -> Result<(), GitError> {
    let network = opened_from_network(root);
    // The files with a fixed name first, so that no number of other files hides them.
    for name in ["index", "packed-refs"] {
        kind_at(&root.join(name), network)?;
    }
    for name in ["shallow", "info/exclude", "info/attributes"] {
        small_file(&root.join(name), network)?;
    }
    // The refs are small files. They have their own look, so that no other folder hides
    // them.
    look_below(vec![root.join("refs")], true, network)?;
    let mut others = borrowed_objects(&root.join("objects"), network)?;
    others.insert(0, root.to_path_buf());
    look_below(others, false, network)
}

/// Look at each entry in the folders. With `small`, a large file is refused too.
fn look_below(folders: Vec<PathBuf>, small: bool, network: bool) -> Result<(), GitError> {
    let mut waiting = VecDeque::from(folders);
    let mut seen = HashSet::new();
    let mut left = MAX_ENTRIES;
    while let Some(folder) = waiting.pop_front() {
        for entry in entries(&folder)? {
            left -= 1;
            if left == 0 {
                return Ok(());
            }
            let path = entry.path();
            let Ok(own) = entry.file_type() else { continue };
            let kind = if own.is_symlink() {
                kind_at(&path, network)?
            } else {
                refuse_blocking(&path, own)?;
                Some(own)
            };
            if kind.is_some_and(|kind| kind.is_dir()) {
                if !own.is_symlink() || path.canonicalize().is_ok_and(|p| seen.insert(p)) {
                    waiting.push_back(path);
                }
            } else if small && kind.is_some() {
                refuse_large(&path)?;
            }
        }
    }
    Ok(())
}

/// The object folders that `objects` borrows from, through each `info/alternates`. gix
/// starts every relative path at `objects`, also a path in the file of another folder.
fn borrowed_objects(objects: &Path, network: bool) -> Result<Vec<PathBuf>, GitError> {
    let mut folders = vec![objects.to_path_buf()];
    let mut seen = HashSet::new();
    let mut next = 0;
    while let Some(folder) = folders.get(next) {
        next += 1;
        let file = folder.join("info/alternates");
        if !folder.canonicalize().is_ok_and(|p| seen.insert(p)) || !small_file(&file, network)? {
            continue;
        }
        let bytes = crate::read_stable(&file, MAX_TEXT).map_err(err)?;
        for line in bytes.split(|b| *b == b'\n') {
            match line.first() {
                None | Some(b'#') => continue,
                // Git reads a quoted line with escapes. Git itself never writes one.
                Some(b'"') => return Err(refused(&file, "has a quoted path")),
                Some(_) => {}
            }
            let other = to_path(line)?;
            refuse_network(&file, objects, &other, network)?;
            folders.push(objects.join(other));
        }
    }
    folders.remove(0);
    Ok(folders)
}

/// The entries of a folder. gix has the message for a folder that it cannot list. But
/// gix can open a file by its name in a folder that only denies the list, so such a
/// folder is refused.
fn entries(folder: &Path) -> Result<impl Iterator<Item = DirEntry>, GitError> {
    let list = std::fs::read_dir(folder);
    if let Err(e) = &list
        && cfg!(unix)
        && e.kind() == std::io::ErrorKind::PermissionDenied
        && std::fs::symlink_metadata(folder.join(".")).is_ok()
    {
        return Err(refused(folder, "cannot be listed"));
    }
    Ok(list.into_iter().flatten().flatten())
}

/// Refuse a path in the worktree that a link takes to the network, before the system
/// follows it.
pub(crate) fn no_network_link(root: &Path, rel: &Path) -> Result<(), GitError> {
    refuse_network(rel, root, rel, opened_from_network(root))
}

/// Refuse the folder of a registered worktree that is on the network, before anything
/// looks at it.
pub(crate) fn linked_worktree(common: &Path, folder: &Path) -> Result<(), GitError> {
    refuse_network(common, common, folder, opened_from_network(common))
}

/// Look at the worktree: the files with rules, and each nested `.git`, which gix reads to
/// find out whether it is a repository. A tracked file that is a pipe now is refused,
/// because gix can open it to compare it. `is_tracked` answers for a file and for a
/// folder with a tracked file in it. On Windows, no link may lead to the network,
/// because gix looks at what is behind a link.
pub(crate) fn worktree(root: &Path, is_tracked: &dyn Fn(&Path) -> bool) -> Result<(), GitError> {
    once("worktree", root, |root| {
        let network = opened_from_network(root);
        let mut waiting = VecDeque::from([root.to_path_buf()]);
        let mut left = MAX_ENTRIES;
        while let Some(folder) = waiting.pop_front() {
            let list = match entries(&folder) {
                Ok(list) => list,
                Err(e) if folder == root || folder.strip_prefix(root).is_ok_and(is_tracked) => {
                    return Err(e);
                }
                // Git knows no file in it, so gix can only try these names.
                Err(_) => {
                    for name in RULES {
                        if let Ok(meta) = std::fs::symlink_metadata(folder.join(name)) {
                            refuse_blocking(&folder.join(name), meta.file_type())?;
                        }
                    }
                    short_look(&folder.join(".git"))?;
                    continue;
                }
            };
            for entry in list {
                left -= 1;
                if left == 0 {
                    return Ok(());
                }
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let (name, path) = (entry.file_name(), entry.path());
                // A file system can ignore the case of a name.
                if name.eq_ignore_ascii_case(".git") {
                    short_look(&path)?;
                    // It is an ordinary folder where the case counts.
                    if name != ".git" && kind.is_dir() {
                        waiting.push_back(path);
                    }
                } else if kind.is_symlink() {
                    refuse_network(&path, &folder, Path::new(&name), network)?;
                } else if kind.is_dir() {
                    waiting.push_back(path);
                } else if RULES.iter().any(|rules| name.eq_ignore_ascii_case(rules)) {
                    refuse_blocking(&path, kind)?;
                    refuse_large(&path)?;
                } else if refuse_blocking(&path, kind).is_err()
                    && path.strip_prefix(root).is_ok_and(is_tracked)
                {
                    return Err(refused(&path, "is a pipe or a device"));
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
        path_in(&entry, "gitdir: ")?.map(|target| workdir.join(target))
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
    look(folder)?;
    if let Ok(mut accepted) = ACCEPTED.lock() {
        accepted.insert(key);
    }
    Ok(())
}

/// The kind of what is at `path`, through a link, or `None` when nothing is there. What
/// blocks a read and a link to the network are refused.
fn kind_at(path: &Path, network: bool) -> Result<Option<FileType>, GitError> {
    refuse_network(path, folder_of(path), path, network)?;
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(None);
    };
    refuse_blocking(path, meta.file_type())?;
    Ok(Some(meta.file_type()))
}

/// Is there a file at `path`? A file that is too large is refused too.
fn small_file(path: &Path, network: bool) -> Result<bool, GitError> {
    let is_file = kind_at(path, network)?.is_some_and(|kind| kind.is_file());
    if is_file {
        refuse_large(path)?;
    }
    Ok(is_file)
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

/// Refuse a path that names the network, or that a link takes there. The path starts at
/// the folder `from`, and `file` is the one that has it.
fn refuse_network(file: &Path, from: &Path, path: &Path, network: bool) -> Result<(), GitError> {
    if cfg!(windows) && !network && leads_to_network(from, path) {
        return Err(refused(file, "leads to a network path"));
    }
    Ok(())
}

/// Does the path name the network, itself or through a link in any part of it? Each link
/// is read before the next step, so nothing here goes to the network.
///
/// Windows removes a `..` with the name before it, also when that name is a link. gix
/// follows the link first in some places. So both ways are looked at.
fn leads_to_network(from: &Path, path: &Path) -> bool {
    is_network(&path.to_string_lossy())
        || goes_to_network(steps(from, path))
        || goes_to_network(without_parents(steps(from, path)))
}

fn goes_to_network(mut left: VecDeque<OsString>) -> bool {
    let mut done = PathBuf::new();
    let mut links = 0;
    while let Some(step) = left.pop_front() {
        if step == ".." {
            done.pop();
            continue;
        }
        let next = done.join(step);
        let Ok(target) = std::fs::read_link(&next) else {
            done = next;
            continue;
        };
        links += 1;
        // Windows follows 63 links. Nobody has so many for a good reason.
        if links > 40 || is_network(&target.to_string_lossy()) {
            return true;
        }
        let mut way = steps(&done, &target);
        way.append(&mut left);
        left = way;
        done = PathBuf::new();
    }
    false
}

/// The parts of `path` as seen from the folder `from`. They are not joined to one path
/// first, because that removes a `..` from a long Windows path.
fn steps(from: &Path, path: &Path) -> VecDeque<OsString> {
    let is_prefix = |part: &Component| matches!(part, Component::Prefix(_));
    let before = if path.components().next().as_ref().is_some_and(is_prefix) {
        0
    } else if path.has_root() {
        // A path such as `\work` starts at the drive of `from`.
        from.components().take_while(is_prefix).count()
    } else {
        usize::MAX
    };
    from.components()
        .take(before)
        .chain(path.components())
        .filter(|part| *part != Component::CurDir)
        .map(|part| part.as_os_str().to_owned())
        .collect()
}

fn without_parents(steps: VecDeque<OsString>) -> VecDeque<OsString> {
    let mut left = PathBuf::new();
    for step in steps {
        if step == ".." {
            left.pop();
        } else {
            left.push(step);
        }
    }
    left.components()
        .map(|part| part.as_os_str().to_owned())
        .collect()
}

/// The person chose a repository on the network, so its server is known already.
pub(crate) fn opened_from_network(path: &Path) -> bool {
    cfg!(windows) && is_network(&path.to_string_lossy())
}

/// Does Windows go to the network for this path? It works on the text, so that each
/// system can test it. A path with two separators at its start is one, except a drive or
/// a volume in the long form: `\\?\C:\`, `\\?\Volume{...}\`. `\??\` is another spelling
/// of `\\?\`.
fn is_network(path: &str) -> bool {
    let path = path.trim_start().replace('/', "\\");
    if !path.starts_with(r"\\") && !path.starts_with(r"\??\") {
        return false;
    }
    let is_local = |rest: &str| {
        let volume = rest
            .get(..7)
            .is_some_and(|v| v.eq_ignore_ascii_case("volume{"));
        volume || matches!(rest.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic())
    };
    // Windows can remove the drive with a `..` and go on to the network.
    path.split('\\').any(|part| part == "..")
        || ![r"\\?\", r"\??\", r"\\.\"]
            .iter()
            .any(|prefix| path.strip_prefix(prefix).is_some_and(is_local))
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

fn folder_of(file: &Path) -> &Path {
    file.parent().unwrap_or(file)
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
    fn a_registered_worktree_on_the_network_is_refused_on_windows() {
        let d = tempfile::tempdir().unwrap();
        let share = Path::new(r"\\server\share\tree");
        assert_eq!(linked_worktree(d.path(), share).is_err(), cfg!(windows));
        assert!(linked_worktree(d.path(), &d.path().join("tree")).is_ok());
    }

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
            r"\\.\C:\..\UNC\server\share",
            "//./C:/../UNC/server/share",
            "//?/C:/../UNC/server/share",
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
            r"\\?\Volume{0b1d-4c}\work",
            r"\??\Volume{0b1d-4c}\",
            "",
        ] {
            assert!(!is_network(path), "{path}");
        }
    }

    /// A link target is only text, so a link to the network can be tested on each system.
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_network_is_found_in_each_part_of_a_path() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        std::fs::create_dir_all(p.join("a/b")).unwrap();
        symlink("//server/share", p.join("a/net")).unwrap();
        symlink("a/net", p.join("second")).unwrap();
        symlink(p.join("second"), p.join("third")).unwrap();
        symlink("a", p.join("local")).unwrap();
        symlink("loop", p.join("loop")).unwrap();
        let leads = |path: &str| leads_to_network(p, Path::new(path));
        for path in [
            "a/net",
            "a/net/x/y",
            "second",
            "third/x",
            "local/net",
            "a/b/../net/x",
            // gix follows the link before the `..`, and Windows removes both.
            "a/net/../b",
            "missing/../a/net",
            "loop/x",
            "//server/share/x",
        ] {
            assert!(leads(path), "{path}");
        }
        for path in ["a/b", "local/b", "missing/x", "../x", "local/../a/b"] {
            assert!(!leads(path), "{path}");
        }
    }
}
