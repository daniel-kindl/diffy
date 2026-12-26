//! Read-only access to a plain folder, with or without Git (FD-01, #539).
//!
//! Nothing here writes. A symbolic link is an entry of its own: it is never
//! followed, so no read leaves the folder that the person chose (spec section
//! 13). Only a link that is the folder itself is resolved, once, by the caller
//! or by the start of the scan.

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

/// The path of a regular file in the folder. Anything else is an error, so a
/// pipe is not opened and a link is not followed.
fn file_inside(root: &Path, rel: &Path) -> std::io::Result<PathBuf> {
    match probe(root, rel)? {
        Some(Kind::File) => Ok(root.join(rel)),
        Some(_) => Err(Error::other(format!(
            "{} is not a regular file",
            rel.display()
        ))),
        None => Err(Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} is not in the folder", rel.display()),
        )),
    }
}

/// The bytes of a regular file in the folder, as one consistent snapshot. A file
/// of more than `limit` bytes is an error.
pub fn read_inside(root: &Path, rel: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let path = file_inside(root, rel)?;
    if std::fs::metadata(&path)?.len() > limit {
        return Err(Error::other(format!(
            "{} is larger than {limit} bytes",
            rel.display()
        )));
    }
    crate::read_stable(&path)
}

/// Fill the buffer as far as the file goes.
fn fill(file: &mut std::fs::File, buffer: &mut [u8]) -> std::io::Result<usize> {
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
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let paths = (
            file_inside(left_root, left)?,
            file_inside(right_root, right)?,
        );
        let before = (crate::stamp(&paths.0)?, crate::stamp(&paths.1)?);
        let same = if before.0.0 == before.1.0 {
            let mut files = (
                std::fs::File::open(&paths.0)?,
                std::fs::File::open(&paths.1)?,
            );
            loop {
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
            }
        } else {
            false
        };
        if before == (crate::stamp(&paths.0)?, crate::stamp(&paths.1)?) {
            return Ok(Some(same));
        }
    }
    Err(Error::other(format!(
        "{} changed while it was read",
        left.display()
    )))
}
