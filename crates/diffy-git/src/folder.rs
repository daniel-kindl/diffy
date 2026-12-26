//! Read-only access to a plain folder, with or without Git (FD-01, #539).
//!
//! Nothing here writes. A symbolic link is an entry of its own: it is never
//! followed, so no read leaves the folder that the person chose (spec section
//! 13). Only a link that is the folder itself is resolved, once, by the caller
//! or by the start of the scan.

use std::fs::File;
use std::io::{Error, Read};
use std::path::{Component, Path, PathBuf};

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

/// The path that an error of the walk names.
fn path_of(e: &ignore::Error) -> Option<&Path> {
    match e {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } | ignore::Error::WithLineNumber { err, .. } => {
            path_of(err)
        }
        _ => None,
    }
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
    let walk = ignore::WalkBuilder::new(&root)
        .standard_filters(false)
        .follow_links(false)
        .git_ignore(gitignore)
        .require_git(false)
        .filter_entry(move |e| !(gitignore && e.file_name() == ".git"))
        .build();
    let mut found = Scan::default();
    for item in walk {
        let entry = match item {
            Ok(e) => e,
            Err(e) => {
                let path = path_of(&e)
                    .and_then(|p| p.strip_prefix(&root).ok())
                    .unwrap_or(Path::new(""))
                    .to_path_buf();
                // The folder itself, or no known place: nothing can be said
                // about what is in it.
                if path.as_os_str().is_empty() {
                    return Err(ScanError::Io(e.to_string()));
                }
                found.unreadable.push((path, e.to_string()));
                continue;
            }
        };
        let path = match entry.path().strip_prefix(&root) {
            Ok(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            // The folder itself.
            _ => continue,
        };
        if found.entries.len() == limit {
            return Err(ScanError::TooMany(limit));
        }
        let kind = entry.file_type().map_or(Kind::Other, Kind::from);
        found.entries.push(Entry { path, kind });
        if !step(found.entries.len()) {
            return Err(ScanError::Cancelled);
        }
    }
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
    use rustix::fs::{Mode, OFlags, open as open_path, openat, readlinkat};
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    /// The folder that holds `rel`. Each step starts at the folder that is open,
    /// so a folder that becomes a link in between leads nowhere.
    fn parent(root: &Path, rel: &Path) -> Result<OwnedFd> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let mut folder = open_path(root, flags, Mode::empty())?;
        for part in rel.parent().into_iter().flat_map(Path::components) {
            folder = openat(
                &folder,
                part.as_os_str(),
                flags | OFlags::NOFOLLOW,
                Mode::empty(),
            )?;
        }
        Ok(folder)
    }

    fn name(rel: &Path) -> Result<&std::ffi::OsStr> {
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
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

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

    /// What another program can put in place after `probe` looked: the open alone
    /// must refuse it.
    #[test]
    fn the_open_itself_refuses_a_link_and_does_not_wait_for_a_pipe() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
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
    }

    /// `/proc/self/status` reports the size 0 and has more bytes.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_read_stops_at_the_limit_also_when_the_size_says_less() {
        let read = |limit| read_inside(Path::new("/proc/self"), Path::new("status"), limit);
        assert!(read(10).unwrap_err().to_string().contains("larger than 10"));
        assert!(read(100_000).unwrap().len() > 10);
    }
}
