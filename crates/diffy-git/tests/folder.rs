//! The scan of a plain folder, and the comparison of two files (FD-01, #539).

use diffy_git::folder::{Kind, ScanError, probe, read_inside, same_content, scan};
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Every entry with `/` between its parts, in path order.
fn names(root: &Path, gitignore: bool) -> Vec<(String, Kind)> {
    let mut all: Vec<(String, Kind)> = scan(root, gitignore, 1000, &mut |_| true)
        .unwrap()
        .entries
        .into_iter()
        .map(|e| {
            let parts: Vec<String> = e
                .path
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            (parts.join("/"), e.kind)
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn files(root: &Path, gitignore: bool) -> Vec<String> {
    names(root, gitignore)
        .into_iter()
        .filter(|(_, kind)| *kind != Kind::Folder)
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn an_empty_folder_has_no_entries() {
    let d = tempfile::tempdir().unwrap();
    assert!(names(d.path(), false).is_empty());
}

#[test]
fn the_scan_lists_hidden_unicode_and_nested_files_and_empty_folders() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), ".hidden", b"");
    write(d.path(), "dir ü/žluť.txt", b"x");
    fs::create_dir_all(d.path().join("empty/inner")).unwrap();
    assert_eq!(
        names(d.path(), false),
        [
            (".hidden".to_owned(), Kind::File),
            ("dir ü".to_owned(), Kind::Folder),
            ("dir ü/žluť.txt".to_owned(), Kind::File),
            ("empty".to_owned(), Kind::Folder),
            ("empty/inner".to_owned(), Kind::Folder),
        ]
    );
}

#[test]
fn gitignore_rules_are_used_only_when_they_are_on() {
    let parent = tempfile::tempdir().unwrap();
    // A rule above the folder never counts: only the folder itself is read.
    write(parent.path(), ".gitignore", b"kept.txt\n");
    let root = parent.path().join("folder");
    write(&root, ".gitignore", b"*.log\nbuild/\n");
    write(&root, ".git/HEAD", b"ref\n");
    write(&root, "a.log", b"");
    write(&root, "build/out", b"");
    write(&root, "kept.txt", b"");
    write(&root, "sub/.gitignore", b"local\n");
    write(&root, "sub/local", b"");
    // Another tool's ignore file is not a .gitignore rule.
    write(&root, ".ignore", b"kept.txt\n");
    assert_eq!(
        files(&root, false),
        [
            ".git/HEAD",
            ".gitignore",
            ".ignore",
            "a.log",
            "build/out",
            "kept.txt",
            "sub/.gitignore",
            "sub/local"
        ]
    );
    assert_eq!(
        files(&root, true),
        [".gitignore", ".ignore", "kept.txt", "sub/.gitignore"]
    );
}

#[test]
fn the_scan_stops_at_the_limit_and_on_a_cancel() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..5 {
        write(d.path(), &format!("f{i}"), b"");
    }
    assert!(matches!(
        scan(d.path(), false, 4, &mut |_| true),
        Err(ScanError::TooMany(4))
    ));
    assert_eq!(
        scan(d.path(), false, 5, &mut |_| true)
            .unwrap()
            .entries
            .len(),
        5
    );
    let mut seen = 0;
    let stopped = scan(d.path(), false, 100, &mut |n| {
        seen = n;
        n < 2
    });
    assert!(matches!(stopped, Err(ScanError::Cancelled)));
    assert_eq!(seen, 2);
}

/// A scan that lists nothing, because the rules hide it all, can be stopped too.
#[test]
fn a_cancel_works_in_a_folder_of_ignored_files() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), ".gitignore", b"*\n");
    for i in 0..5 {
        write(d.path(), &format!("{i}.o"), b"");
    }
    let mut asked = 0;
    let result = scan(d.path(), true, 100, &mut |_| {
        asked += 1;
        asked < 4
    });
    assert!(matches!(result, Err(ScanError::Cancelled)));
    assert_eq!(asked, 4);
}

#[test]
fn a_missing_root_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    assert!(matches!(
        scan(&d.path().join("missing"), false, 10, &mut |_| true),
        Err(ScanError::Io(_))
    ));
}

#[test]
fn equal_bytes_are_the_same_and_a_late_difference_is_found() {
    let d = tempfile::tempdir().unwrap();
    let big = vec![b'x'; 300_000];
    let mut late = big.clone();
    late[299_999] = b'y';
    write(d.path(), "a", &big);
    write(d.path(), "b", &big);
    write(d.path(), "late", &late);
    write(d.path(), "short", b"x");
    let same = |l: &str, r: &str| {
        same_content(d.path(), Path::new(l), d.path(), Path::new(r), &|| true).unwrap()
    };
    assert_eq!(same("a", "b"), Some(true));
    assert_eq!(same("a", "late"), Some(false));
    assert_eq!(same("a", "short"), Some(false));
    // A cancel gives no answer, not a wrong one.
    assert_eq!(
        same_content(d.path(), Path::new("a"), d.path(), Path::new("b"), &|| {
            false
        })
        .unwrap(),
        None
    );
}

#[test]
fn a_path_that_leaves_the_folder_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("root");
    write(&root, "in", b"in");
    write(d.path(), "out", b"out");
    let absolute = d.path().join("out");
    for bad in [Path::new("../out"), Path::new(""), absolute.as_path()] {
        assert!(probe(&root, bad).is_err(), "{}", bad.display());
        assert!(read_inside(&root, bad, 10).is_err(), "{}", bad.display());
    }
    assert_eq!(read_inside(&root, Path::new("in"), 10).unwrap(), b"in");
    // A file over the limit is refused, not cut.
    assert!(read_inside(&root, Path::new("in"), 1).is_err());
    assert_eq!(probe(&root, Path::new("in")).unwrap(), Some(Kind::File));
    assert_eq!(probe(&root, Path::new("missing/x")).unwrap(), None);
    // A path below a file does not exist.
    assert_eq!(probe(&root, Path::new("in/x")).unwrap(), None);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn a_symbolic_link_is_an_entry_and_is_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        write(&root, "real/f", b"in");
        write(d.path(), "outside/secret", b"secret");
        symlink(d.path().join("outside"), root.join("folder-link")).unwrap();
        symlink(d.path().join("outside/secret"), root.join("file-link")).unwrap();
        // A loop must not make the scan run for ever.
        symlink(&root, root.join("real/loop")).unwrap();
        assert_eq!(
            names(&root, false),
            [
                ("file-link".to_owned(), Kind::Link),
                ("folder-link".to_owned(), Kind::Link),
                ("real".to_owned(), Kind::Folder),
                ("real/f".to_owned(), Kind::File),
                ("real/loop".to_owned(), Kind::Link),
            ]
        );
        // No read goes through a link, at the end or on the way.
        for rel in ["file-link", "folder-link/secret"] {
            let err = read_inside(&root, Path::new(rel), 100).unwrap_err();
            assert!(!err.to_string().contains("secret\n"), "{err}");
            assert!(same_content(&root, Path::new(rel), &root, Path::new(rel), &|| true).is_err());
        }
        assert_eq!(probe(&root, Path::new("folder-link/secret")).unwrap(), None);
    }

    #[test]
    fn a_root_that_is_a_link_is_the_folder_it_points_to() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("real"), "f", b"");
        symlink(d.path().join("real"), d.path().join("link")).unwrap();
        assert_eq!(files(&d.path().join("link"), false), ["f"]);
    }

    #[test]
    fn a_pipe_is_listed_and_not_read() {
        let d = tempfile::tempdir().unwrap();
        let pipe = d.path().join("pipe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(names(d.path(), false), [("pipe".to_owned(), Kind::Other)]);
        // A read would wait for a writer for ever.
        let rel = Path::new("pipe");
        assert!(same_content(d.path(), rel, d.path(), rel, &|| true).is_err());
    }

    /// The rules of a file outside the folder must not apply, and a pipe must not
    /// hold the scan for ever.
    #[test]
    fn a_gitignore_that_is_a_link_or_a_pipe_is_not_read() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "outside", b"*.log\n");
        write(d.path(), "root/a.log", b"");
        write(d.path(), "root/sub/b.log", b"");
        let root = d.path().join("root");
        symlink(d.path().join("outside"), root.join(".gitignore")).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(root.join("sub/.gitignore"))
            .status();
        assert!(made.unwrap().success());
        let (send, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(files(&root, true)));
        let listed = done
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the scan waits for the pipe");
        assert!(listed.contains(&"a.log".to_owned()), "{listed:?}");
        assert!(listed.contains(&"sub/b.log".to_owned()), "{listed:?}");
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_reported_and_the_rest_is_listed() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "locked/f", b"");
        write(d.path(), "open/f", b"");
        let locked = d.path().join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads every folder: there is nothing to test then.
        let is_root = fs::read_dir(&locked).is_ok();
        let found = scan(d.path(), false, 100, &mut |_| true).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if is_root {
            return;
        }
        assert_eq!(found.unreadable.len(), 1);
        assert_eq!(found.unreadable[0].0, Path::new("locked"));
        assert!(
            found
                .entries
                .iter()
                .any(|e| e.path == Path::new("open").join("f"))
        );
    }
}

/// Windows: a junction is a link, although it is no symbolic link.
#[cfg(windows)]
#[test]
fn a_junction_is_a_link_and_is_never_followed() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "outside/secret", b"secret");
    std::fs::create_dir(d.path().join("root")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(d.path().join("root").join("junction"))
        .arg(d.path().join("outside"))
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let root = d.path().join("root");
    assert_eq!(names(&root, false), [("junction".to_owned(), Kind::Link)]);
    let secret = Path::new("junction").join("secret");
    assert_eq!(probe(&root, &secret).unwrap(), None);
    assert!(read_inside(&root, &secret, 100).is_err());
}
