//! Read-only access to a plain folder, with or without Git (FD-01, #539).
//!
//! Nothing here writes. A symbolic link is an entry of its own: it is never
//! followed, so no read leaves the folder that the person chose (spec section
//! 13). Only a link in the path of the folder itself is resolved, once, by the
//! start of the scan. The functions that read take that resolved path, and refuse
//! a link in it: another program put it there later.

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::fs::File;
use std::io::{Error, Read};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A symbolic link, or a junction on Windows.
    Link,
    /// A pipe, a socket or a device. A read of one can wait for ever.
    Other,
}

impl From<std::fs::FileType> for Kind {
    fn from(t: std::fs::FileType) -> Self {
        if t.is_symlink() {
            Self::Link
        } else if t.is_dir() {
            Self::Folder
        } else if t.is_file() {
            Self::File
        } else {
            Self::Other
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The path from the folder that was scanned.
    pub path: PathBuf,
    pub kind: Kind,
}

#[derive(Debug, Default)]
pub struct Scan {
    /// The folder that was scanned, with every link in its own path resolved.
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    /// The paths that could not be listed, with the reason.
    pub unreadable: Vec<(PathBuf, String)>,
}

#[derive(Debug)]
pub enum ScanError {
    Cancelled,
    /// The folder has more entries than this limit.
    TooMany(usize),
    Io(String),
}

/// The largest `.gitignore` that is read.
const MAX_RULES: u64 = 1024 * 1024;

/// The rules of the `.gitignore` files of a folder and of those above it, up to
/// the folder that was scanned.
struct Rules {
    here: Gitignore,
    above: Option<Rc<Rules>>,
}

/// Do the rules hide this entry? The nearest file that says something decides.
fn is_hidden(mut rules: Option<&Rc<Rules>>, path: &Path, is_folder: bool) -> bool {
    while let Some(r) = rules {
        match r.here.matched(path, is_folder) {
            Match::Ignore(_) => return true,
            Match::Whitelist(_) => return false,
            Match::None => rules = r.above.as_ref(),
        }
    }
    false
}

/// Read the `.gitignore` in `folder`. It is read like each other file: a link is
/// not followed, as in Git, and a pipe is not opened.
fn rules_in(root: &Path, folder: &Path) -> std::io::Result<Option<Gitignore>> {
    let rel = folder.join(".gitignore");
    if probe(root, &rel)? != Some(Kind::File) {
        return Ok(None);
    }
    let mut builder = GitignoreBuilder::new(root.join(folder));
    add_rules(&mut builder, root, &rel)?;
    builder.build().map(Some).map_err(Error::other)
}

/// Add the rules of one file in the folder `root`, which is a resolved path. A link,
/// a pipe and a file that is too large are an error.
pub(crate) fn add_rules(
    builder: &mut GitignoreBuilder,
    root: &Path,
    rel: &Path,
) -> std::io::Result<()> {
    let bytes = read_inside(root, rel, MAX_RULES)?;
    let text = String::from_utf8_lossy(&bytes);
    for line in text.trim_start_matches('\u{feff}').lines() {
        // A pattern that is not valid hides nothing, as in Git.
        let _ = builder.add_line(None, line);
    }
    Ok(())
}

/// List every entry below `root`. With `gitignore`, the `.gitignore` files in
/// the folder apply and `.git` is left out, also when the folder is not a
/// repository. A file above the folder, a global one and `.git/info/exclude`
/// never apply. `step` gets the count of the entries so far, and stops the scan
/// when it returns false.
pub fn scan(
    root: &Path,
    gitignore: bool,
    limit: usize,
    step: &mut dyn FnMut(usize) -> bool,
) -> Result<Scan, ScanError> {
    let root = root
        .canonicalize()
        .map_err(|e| ScanError::Io(format!("{}: {e}", root.display())))?;
    let mut found = Scan::default();
    let mut waiting: Vec<(PathBuf, Option<Rc<Rules>>)> = vec![(PathBuf::new(), None)];
    while let Some((folder, mut rules)) = waiting.pop() {
        // Also for an empty folder and for a hidden entry below: a scan that
        // finds nothing must stop too.
        if !step(found.entries.len()) {
            return Err(ScanError::Cancelled);
        }
        if gitignore {
            match rules_in(&root, &folder) {
                Ok(None) => {}
                Ok(Some(here)) => rules = Some(Rc::new(Rules { here, above: rules })),
                Err(e) => {
                    let path = folder.join(".gitignore");
                    let reason = format!("{}: {e}", root.join(&path).display());
                    found.unreadable.push((path, reason));
                }
            }
        }
        let mut stopped = None;
        let listed = system::list(&root, &folder, &mut |name, kind| {
            let path = folder.join(name);
            let is_folder = kind == Kind::Folder;
            if gitignore
                && (name == ".git" || is_hidden(rules.as_ref(), &root.join(&path), is_folder))
            {
                if !step(found.entries.len()) {
                    stopped = Some(ScanError::Cancelled);
                }
                return stopped.is_none();
            }
            if found.entries.len() == limit {
                stopped = Some(ScanError::TooMany(limit));
                return false;
            }
            if is_folder {
                waiting.push((path.clone(), rules.clone()));
            }
            found.entries.push(Entry { path, kind });
            if !step(found.entries.len()) {
                stopped = Some(ScanError::Cancelled);
            }
            stopped.is_none()
        });
        if let Some(stopped) = stopped {
            return Err(stopped);
        }
        if let Err(e) = listed {
            let reason = format!("{}: {e}", root.join(&folder).display());
            // Nothing can be said about a folder that cannot be listed at all.
            if folder.as_os_str().is_empty() {
                return Err(ScanError::Io(reason));
            }
            found.unreadable.push((folder, reason));
        }
    }
    found.root = root;
    Ok(found)
}

/// What is at `rel` in the folder, or `None` when nothing is there. A path that
/// passes through a link is not in the folder, so it is `None` too. A path with
/// `..`, or an absolute one, is an error.
pub fn probe(root: &Path, rel: &Path) -> std::io::Result<Option<Kind>> {
    let safe = rel.components().all(|c| matches!(c, Component::Normal(_)));
    if !safe || rel.as_os_str().is_empty() {
        return Err(Error::other(format!(
            "{} is not a path inside the folder",
            rel.display()
        )));
    }
    let mut path = root.to_path_buf();
    let mut kind = Kind::Folder;
    for part in rel.components() {
        if kind != Kind::Folder {
            return Ok(None);
        }
        path.push(part);
        kind = match std::fs::symlink_metadata(&path) {
            Ok(m) => Kind::from(m.file_type()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
    }
    Ok(Some(kind))
}

/// Open a regular file in the folder. Anything else is an error: a link is not
/// followed, and an open of a pipe does not wait.
fn open_inside(root: &Path, rel: &Path) -> std::io::Result<File> {
    let refuse = |why: &str| Error::other(format!("{} {why}", rel.display()));
    match probe(root, rel)? {
        Some(Kind::File) => {}
        Some(_) => return Err(refuse("is not a regular file")),
        None => {
            return Err(Error::new(
                std::io::ErrorKind::NotFound,
                format!("{} is not in the folder", rel.display()),
            ));
        }
    }
    // Another program can replace the path after that look. So the open itself
    // refuses a link, and the look at the open file is the one that counts.
    let file = system::open(root, rel)?;
    if !file.metadata()?.is_file() {
        return Err(refuse("is not a regular file"));
    }
    Ok(file)
}

/// Where a link in the folder points to. The link itself is not followed.
pub fn link_target(root: &Path, rel: &Path) -> std::io::Result<PathBuf> {
    match probe(root, rel)? {
        Some(Kind::Link) => system::read_link(root, rel),
        _ => Err(Error::other(format!("{} is not a link", rel.display()))),
    }
}

#[cfg(unix)]
mod system {
    use super::Kind;
    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
    use rustix::fs::{open as open_path, openat, readlinkat, statat};
    use std::ffi::OsStr;
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Path, PathBuf};

    const FOLDER: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);

    /// Open the folder `rel` below `root`. Each step starts at the folder that is
    /// open, from the root of the file system on, so a folder that becomes a link
    /// in between leads nowhere.
    fn open_folder(root: &Path, rel: &Path) -> Result<OwnedFd> {
        let mut folder = open_path("/", FOLDER, Mode::empty())?;
        for part in root.components().chain(rel.components()) {
            match part {
                Component::RootDir => {}
                Component::Normal(name) => {
                    folder = openat(&folder, name, FOLDER, Mode::empty())?;
                }
                _ => return Err(Error::other("the path is not a resolved path")),
            }
        }
        Ok(folder)
    }

    fn parent(root: &Path, rel: &Path) -> Result<OwnedFd> {
        open_folder(root, rel.parent().unwrap_or(Path::new("")))
    }

    fn kind(t: FileType) -> Kind {
        match t {
            FileType::RegularFile => Kind::File,
            FileType::Directory => Kind::Folder,
            FileType::Symlink => Kind::Link,
            _ => Kind::Other,
        }
    }

    /// Give each entry of a folder to `each`, until it returns false.
    pub fn list(root: &Path, rel: &Path, each: &mut dyn FnMut(&OsStr, Kind) -> bool) -> Result<()> {
        let folder = open_folder(root, rel)?;
        for entry in Dir::read_from(&folder)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name == "." || name == ".." {
                continue;
            }
            // Some file systems do not say the kind in the list.
            let known = match entry.file_type() {
                FileType::Unknown => {
                    let m = statat(&folder, entry.file_name(), AtFlags::SYMLINK_NOFOLLOW)?;
                    FileType::from_raw_mode(m.st_mode)
                }
                known => known,
            };
            if !each(name, kind(known)) {
                break;
            }
        }
        Ok(())
    }

    fn name(rel: &Path) -> Result<&OsStr> {
        rel.file_name()
            .ok_or_else(|| Error::other("the path has no name"))
    }

    pub fn open(root: &Path, rel: &Path) -> Result<File> {
        // NONBLOCK: a pipe that took the place of the file must not hold the open.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = openat(parent(root, rel)?, name(rel)?, flags, Mode::empty())?;
        Ok(file.into())
    }

    pub fn read_link(root: &Path, rel: &Path) -> Result<PathBuf> {
        let target = readlinkat(parent(root, rel)?, name(rel)?, Vec::new())?;
        Ok(std::ffi::OsString::from_vec(target.into_bytes()).into())
    }
}

/// Windows has no safe call that opens a name below an open folder. The file is
/// opened as it is when it became a link, so the check of the open file refuses
/// it. A folder above it that another program replaces between the look and the
/// open is not seen.
#[cfg(windows)]
mod system {
    use super::Kind;
    use std::ffi::OsStr;
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    /// Give each entry of a folder to `each`, until it returns false.
    pub fn list(
        root: &Path,
        rel: &Path,
        each: &mut dyn FnMut(&OsStr, Kind) -> bool,
    ) -> std::io::Result<()> {
        for entry in std::fs::read_dir(root.join(rel))? {
            let entry = entry?;
            if !each(&entry.file_name(), Kind::from(entry.file_type()?)) {
                break;
            }
        }
        Ok(())
    }

    pub fn open(root: &Path, rel: &Path) -> std::io::Result<File> {
        File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root.join(rel))
    }

    pub fn read_link(root: &Path, rel: &Path) -> std::io::Result<PathBuf> {
        std::fs::read_link(root.join(rel))
    }
}

/// What a write to an open file changes, as in `crate::stamp`.
fn stamp(file: &File) -> std::io::Result<(u64, Option<std::time::SystemTime>)> {
    let m = file.metadata()?;
    Ok((m.len(), m.modified().ok()))
}

/// How old a change must be before the stamp of a file is trusted. A second write
/// at once can keep the time, because some file systems count in steps of 2 s.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(3);

/// What changes when a file is written or replaced, also when its size stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: std::time::SystemTime,
    /// The inode and the time of its last change: a program can set the
    /// modification time, but not this one.
    #[cfg(unix)]
    node: (u64, i64, i64),
}

/// The time that the system gives in two parts. Without the nanoseconds, a change
/// would look up to 1 s older than it is.
#[cfg(unix)]
fn since_epoch(seconds: i64, nanoseconds: i64) -> Option<std::time::SystemTime> {
    let seconds = u64::try_from(seconds).ok()?;
    let nanoseconds = u32::try_from(nanoseconds).ok()?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::new(seconds, nanoseconds))
}

/// The stamp of a regular file in the folder. `None` when it is something else,
/// or when it changed so recently that the stamp proves nothing. Take it before
/// the file is read.
pub fn settled_stamp(root: &Path, rel: &Path) -> Option<Stamp> {
    if probe(root, rel).ok()? != Some(Kind::File) {
        return None;
    }
    let m = std::fs::symlink_metadata(root.join(rel)).ok()?;
    let modified = m.modified().ok()?;
    let old = |t: std::time::SystemTime| t.elapsed().is_ok_and(|age| age >= SETTLED);
    #[cfg(unix)]
    let node = {
        use std::os::unix::fs::MetadataExt;
        if !old(since_epoch(m.ctime(), m.ctime_nsec())?) {
            return None;
        }
        (m.ino(), m.ctime(), m.ctime_nsec())
    };
    old(modified).then_some(Stamp {
        len: m.len(),
        modified,
        #[cfg(unix)]
        node,
    })
}

/// Give a program that writes the file a moment before the next attempt.
fn pause_before(attempt: u32) {
    if attempt > 0 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn kept_changing(rel: &Path) -> Error {
    Error::other(format!("{} changed while it was read", rel.display()))
}

/// The bytes of a regular file in the folder, as one consistent snapshot in the
/// sense of `read_stable`. A file of more than `limit` bytes is an error, and no
/// more than that is ever read, also when the file grows.
pub fn read_inside(root: &Path, rel: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    for attempt in 0..crate::STABLE_READ_ATTEMPTS {
        pause_before(attempt);
        let mut file = open_inside(root, rel)?;
        let before = stamp(&file)?;
        let mut bytes = Vec::new();
        if before.0 <= limit {
            file.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
        }
        if before.0 > limit || bytes.len() as u64 > limit {
            return Err(Error::other(format!(
                "{} is larger than {limit} bytes",
                rel.display()
            )));
        }
        // A file that reports the size 0 can still have bytes (`/proc`).
        let whole = before.0 == 0 || bytes.len() as u64 == before.0;
        if whole && before == stamp(&file)? {
            return Ok(bytes);
        }
    }
    Err(kept_changing(rel))
}

/// Fill the buffer as far as the file goes.
fn fill(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Do two regular files have the same bytes? The files are read in blocks, so a
/// large pair takes no memory. `None` means that `keep_going` stopped it. A file
/// that keeps changing during the read is an error, as in `read_stable`.
pub fn same_content(
    left_root: &Path,
    left: &Path,
    right_root: &Path,
    right: &Path,
    keep_going: &dyn Fn() -> bool,
) -> std::io::Result<Option<bool>> {
    const BLOCK: usize = 128 * 1024;
    let mut buffers = (vec![0; BLOCK], vec![0; BLOCK]);
    for attempt in 0..crate::STABLE_READ_ATTEMPTS {
        pause_before(attempt);
        let mut files = (
            open_inside(left_root, left)?,
            open_inside(right_root, right)?,
        );
        let before = (stamp(&files.0)?, stamp(&files.1)?);
        let same = before.0.0 == before.1.0
            && loop {
                if !keep_going() {
                    return Ok(None);
                }
                let read = (
                    fill(&mut files.0, &mut buffers.0)?,
                    fill(&mut files.1, &mut buffers.1)?,
                );
                if buffers.0[..read.0] != buffers.1[..read.1] {
                    break false;
                }
                if read.0 < BLOCK {
                    break true;
                }
            };
        if before == (stamp(&files.0)?, stamp(&files.1)?) {
            return Ok(Some(same));
        }
    }
    Err(kept_changing(left))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn the_time_of_a_change_keeps_its_nanoseconds() {
        let after = std::time::Duration::from_millis(1_999);
        assert_eq!(
            since_epoch(1, 999_000_000),
            Some(std::time::UNIX_EPOCH + after)
        );
        assert_eq!(since_epoch(-1, 0), None);
    }

    /// What another program can put in place after `probe` looked: the open alone
    /// must refuse it.
    #[test]
    fn the_open_itself_refuses_a_link_and_does_not_wait_for_a_pipe() {
        let d = tempfile::tempdir().unwrap();
        let top = d.path().canonicalize().unwrap();
        let root = top.join("root");
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::fs::create_dir(d.path().join("outside")).unwrap();
        std::fs::write(d.path().join("outside/secret"), "secret").unwrap();
        std::fs::write(root.join("real/file"), "inside").unwrap();
        symlink(d.path().join("outside"), root.join("folder")).unwrap();
        symlink(d.path().join("outside/secret"), root.join("link")).unwrap();
        symlink("x", d.path().join("outside/pointer")).unwrap();
        assert!(system::open(&root, Path::new("real/file")).is_ok());
        assert!(system::open(&root, Path::new("folder/secret")).is_err());
        assert!(system::open(&root, Path::new("link")).is_err());
        assert!(system::read_link(&root, Path::new("folder/pointer")).is_err());
        assert_eq!(
            system::read_link(&root, Path::new("link")).unwrap(),
            d.path().join("outside/secret")
        );
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status();
        assert!(made.unwrap().success());
        let pipe = system::open(&root, Path::new("pipe")).unwrap();
        assert!(!pipe.metadata().unwrap().is_file());
        // The chosen folder itself, or one above it, became a link.
        symlink(&root, top.join("moved")).unwrap();
        assert!(system::open(&top.join("moved"), Path::new("real/file")).is_err());
        assert!(system::open(&top.join("moved/real"), Path::new("file")).is_err());
        assert!(system::list(&top.join("moved"), Path::new(""), &mut |_, _| true).is_err());
    }

    /// `/proc/self/status` reports the size 0 and has more bytes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_stops_at_the_limit_also_when_the_size_says_less() {
        let own = Path::new("/proc/self").canonicalize().unwrap();
        let read = |limit| read_inside(&own, Path::new("status"), limit);
        assert!(read(10).unwrap_err().to_string().contains("larger than 10"));
        assert!(read(100_000).unwrap().len() > 10);
    }
}
