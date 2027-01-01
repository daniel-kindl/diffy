//! The projects of the person: the folders with a Git repository, and their worktrees
//! (#715). The search looks at names only, and it opens what has a `.git`.

use crate::{Head, Repo, guard};
use std::collections::{HashSet, VecDeque};
use std::fs::DirEntry;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How deep a project can be below the home folder, such as `~/work/clients/2026/shop`.
const MAX_DEPTH: usize = 4;
/// A search ends then, with what it found: the folders near the top come first.
const MAX_TIME: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Project {
    pub folder: PathBuf,
    pub head: Head,
    /// It is a worktree of the project before it.
    pub linked: bool,
}

/// The projects below `home` and directly in each folder of `beside`, by name. A project
/// has its worktrees after it, also those outside these folders. Left out are hidden
/// folders, links, mounted folders and the network, and a folder inside a project.
pub fn find(home: Option<&Path>, beside: &[PathBuf]) -> Vec<Project> {
    let end = Instant::now() + MAX_TIME;
    let mut waiting: VecDeque<(PathBuf, usize)> = beside
        .iter()
        .map(|folder| (folder.clone(), MAX_DEPTH - 1))
        .chain(home.map(|home| (home.to_owned(), 0)))
        .filter(|(folder, _)| !guard::opened_from_network(folder))
        .filter_map(|(folder, depth)| Some((folder.canonicalize().ok()?, depth)))
        .collect();
    let mounts = mounts();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    'search: while let Some((folder, depth)) = waiting.pop_front() {
        for child in folders_in(&folder, &mounts) {
            if Instant::now() > end {
                break 'search;
            }
            if child.join(".git").symlink_metadata().is_ok() {
                add(&child, &mut seen, &mut found);
            } else if depth + 1 < MAX_DEPTH {
                waiting.push_back((child, depth + 1));
            }
        }
    }
    found.sort_by_cached_key(|family| {
        let first = family.first().map(|project| project.folder.as_path());
        let name = first
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_lowercase());
        (name, first.map(Path::to_owned))
    });
    found.into_iter().flatten().collect()
}

/// The folders in a folder. One that cannot be read has none.
fn folders_in(folder: &Path, mounts: &HashSet<PathBuf>) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        // The type of a link is a link, so it is not followed.
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| !is_hidden(entry))
        .map(|entry| entry.path())
        .filter(|path| !mounts.contains(path))
        .collect()
}

fn is_hidden(entry: &DirEntry) -> bool {
    // Windows hides a folder with an attribute, such as `AppData`.
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const HIDDEN: u32 = 0x2;
        if entry
            .metadata()
            .is_ok_and(|meta| meta.file_attributes() & HIDDEN != 0)
        {
            return true;
        }
    }
    entry.file_name().to_string_lossy().starts_with('.')
}

/// The folders where something is mounted. That can be a server that does not answer, so
/// nothing looks at them.
fn mounts() -> HashSet<PathBuf> {
    if cfg!(target_os = "linux") {
        // One name that is not UTF-8 does not hide the others.
        let info = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
        mounts_of(&String::from_utf8_lossy(&info))
    } else {
        HashSet::new()
    }
}

/// The fifth field of each line, where the kernel writes a space as `\040`.
fn mounts_of(info: &str) -> HashSet<PathBuf> {
    info.lines()
        .filter_map(|line| line.split(' ').nth(4))
        .map(|field| {
            let field = field
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\012", "\n")
                .replace("\\134", "\\");
            PathBuf::from(field)
        })
        .collect()
}

/// Add the project in a folder with its worktrees. One that Diffy cannot open is left out.
fn add(folder: &Path, seen: &mut HashSet<PathBuf>, found: &mut Vec<Vec<Project>>) {
    if seen.contains(folder) {
        return;
    }
    let Ok(worktrees) = Repo::discover(folder).and_then(|repo| repo.worktrees()) else {
        return;
    };
    let family: Vec<Project> = worktrees
        .into_iter()
        .filter(|worktree| seen.insert(worktree.folder.clone()))
        .enumerate()
        .map(|(i, worktree)| Project {
            folder: worktree.folder,
            head: worktree.head,
            linked: i > 0,
        })
        .collect();
    if !family.is_empty() {
        found.push(family);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(folder: &Path, args: &[&str]) {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(folder)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn repository(folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        git(folder, &["init", "-q", "-b", "main"]);
        git(folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
    }

    fn names(root: &Path, found: &[Project]) -> Vec<(String, String, bool)> {
        found
            .iter()
            .map(|project| {
                let folder = project.folder.strip_prefix(root).unwrap();
                let Head::Branch(branch) = &project.head else {
                    panic!("{project:?}");
                };
                let folder = folder.to_string_lossy().replace('\\', "/");
                (folder, branch.clone(), project.linked)
            })
            .collect()
    }

    fn row(folder: &str, branch: &str, linked: bool) -> (String, String, bool) {
        (folder.to_owned(), branch.to_owned(), linked)
    }

    #[test]
    fn projects_are_found_by_name_with_their_worktrees() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let home = root.join("home");
        for folder in [
            "work/shop",
            "Blog",
            "a/b/c/deep",
            "a/b/c/d/deeper",
            ".hidden/secret",
        ] {
            repository(&home.join(folder));
        }
        repository(&home.join("work/shop/vendor/inside"));
        std::fs::create_dir(home.join("notes")).unwrap();
        // A worktree is found wherever it is. Git for Windows refuses a canonical path.
        let fix = d.path().join("elsewhere");
        git(
            &home.join("work/shop"),
            &["worktree", "add", "-q", "-b", "fix", fix.to_str().unwrap()],
        );
        let found = find(Some(&home), &[]);
        assert_eq!(
            names(&root, &found),
            [
                row("home/Blog", "main", false),
                row("home/a/b/c/deep", "main", false),
                row("home/work/shop", "main", false),
                row("elsewhere", "fix", true),
            ]
        );
    }

    #[test]
    fn the_folders_beside_a_known_project_are_looked_at_and_each_project_is_there_once() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        repository(&root.join("drive/known"));
        repository(&root.join("drive/next"));
        repository(&root.join("drive/group/below"));
        let beside = [root.join("drive"), root.join("drive"), root.join("gone")];
        let found = find(None, &beside);
        assert_eq!(
            names(&root, &found),
            [
                row("drive/known", "main", false),
                row("drive/next", "main", false)
            ]
        );
    }

    #[test]
    fn a_mounted_folder_is_not_looked_at() {
        let info = "29 1 0:26 /home /home rw - btrfs /dev/a rw\n\
                    40 29 0:50 / /home/a/my\\040server rw - nfs4 host:/ rw\n";
        let mounts = mounts_of(info);
        assert!(
            mounts.contains(Path::new("/home/a/my server")),
            "{mounts:?}"
        );
        let d = tempfile::tempdir().unwrap();
        for name in ["here", "server"] {
            std::fs::create_dir(d.path().join(name)).unwrap();
        }
        let mounts = HashSet::from([d.path().join("server")]);
        assert_eq!(folders_in(d.path(), &mounts), [d.path().join("here")]);
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_with_the_hidden_attribute_is_left_out() {
        let d = tempfile::tempdir().unwrap();
        repository(&d.path().join("AppData/tool"));
        assert_eq!(find(Some(d.path()), &[]).len(), 1);
        let hide = Command::new("attrib")
            .arg("+h")
            .arg(d.path().join("AppData"))
            .status();
        assert!(hide.unwrap().success());
        assert!(find(Some(d.path()), &[]).is_empty());
    }

    #[test]
    fn a_folder_that_is_no_repository_and_a_link_are_left_out() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("home/broken/.git")).unwrap();
        repository(&root.join("real"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("real"), root.join("home/link")).unwrap();
        assert!(find(Some(&root.join("home")), &[]).is_empty());
    }
}
