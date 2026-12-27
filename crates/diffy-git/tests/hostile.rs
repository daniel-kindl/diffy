//! Repositories that somebody made to harm the person who opens them.

use diffy_git::Repo;
use std::{fs, path::Path, process::Command, sync::mpsc, time::Duration};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repository with one commit and one changed file.
fn repository(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "first"]);
    fs::write(dir.join("a.txt"), "changed\n").unwrap();
}

/// Run `work` on a thread, so that a read that never ends fails the test.
fn in_time<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    wait.recv_timeout(Duration::from_secs(20))
        .unwrap_or_else(|_| panic!("{what}: no answer"))
}

/// The paths in the status, or the error of the open or of the status.
fn status(dir: &Path) -> Result<Vec<String>, String> {
    let dir = dir.to_path_buf();
    in_time(&dir.display().to_string(), move || {
        let entries = Repo::discover(&dir)
            .and_then(|repo| repo.worktree_status())
            .map_err(|e| e.to_string())?;
        Ok(entries.into_iter().map(|e| e.path).collect())
    })
}

#[test]
fn a_worktree_setting_that_leads_outside_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let (repo, outside) = (d.path().join("in/repo"), d.path().join("outside"));
    repository(&repo);
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "secret\n").unwrap();
    let outside = outside.to_str().unwrap().replace('\\', "/");
    // Another folder, and a folder above that has no repository of its own.
    for target in [outside.as_str(), "../../.."] {
        git(&repo, &["config", "core.worktree", target]);
        let e = status(&repo).unwrap_err();
        assert!(e.contains("core.worktree"), "{e}");
    }
    git(&repo, &["config", "core.worktree", ".."]);
    assert_eq!(status(&repo).unwrap(), ["a.txt"], "its own folder");
}

#[test]
fn a_worktree_that_belongs_to_the_repository_stays_open() {
    let d = tempfile::tempdir().unwrap();
    let (inner, outer) = (d.path().join("inner"), d.path().join("outer"));
    repository(&inner);
    repository(&outer);
    // Git writes `core.worktree` in the repository of a submodule.
    git(
        &outer,
        &["submodule", "add", "-q", inner.to_str().unwrap(), "sub"],
    );
    fs::create_dir(outer.join("sub/deep")).unwrap();
    fs::write(outer.join("sub/deep/new.txt"), "new\n").unwrap();
    assert_eq!(status(&outer.join("sub")).unwrap(), ["deep/new.txt"]);
    assert_eq!(status(&outer.join("sub/deep")).unwrap(), ["deep/new.txt"]);
    git(&inner, &["worktree", "add", "-q", "../linked"]);
    fs::write(d.path().join("linked/a.txt"), "other\n").unwrap();
    assert_eq!(status(&d.path().join("linked")).unwrap(), ["a.txt"]);
    git(
        d.path(),
        &["init", "-q", "--separate-git-dir", "store", "apart"],
    );
    fs::write(d.path().join("apart/new.txt"), "new\n").unwrap();
    assert_eq!(status(&d.path().join("apart")).unwrap(), ["new.txt"]);
    git(d.path(), &["clone", "-q", "--bare", "inner", "bare.git"]);
    assert!(
        Repo::discover(&d.path().join("bare.git"))
            .unwrap()
            .is_bare()
    );
    // A clone that uses the objects of the other one.
    git(d.path(), &["clone", "-q", "--shared", "inner", "shared"]);
    fs::write(d.path().join("shared/a.txt"), "other\n").unwrap();
    assert_eq!(status(&d.path().join("shared")).unwrap(), ["a.txt"]);
}

/// The settings can name a file outside the repository. Such a file has no effect.
#[test]
fn a_file_of_rules_outside_the_repository_is_not_read() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    repository(&repo);
    fs::write(repo.join("new.txt"), "new\n").unwrap();
    fs::write(d.path().join("rules"), "new.txt filter=outside\nnew.txt\n").unwrap();
    let rules = d.path().join("rules").to_str().unwrap().replace('\\', "/");
    for key in ["core.excludesFile", "core.attributesFile"] {
        git(&repo, &["config", "--add", key, &rules]);
        git(&repo, &["config", "--add", key, &rules]);
    }
    assert_eq!(status(&repo).unwrap(), ["a.txt", "new.txt"]);
    let values = Repo::discover(&repo)
        .unwrap()
        .filter_attribute(&["new.txt".to_owned()])
        .unwrap();
    assert_eq!(values.get("new.txt").cloned().flatten(), None);
}

#[cfg(unix)]
fn pipe(path: &Path) {
    let _ = fs::remove_file(path);
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_git_file_is_refused() {
    let d = tempfile::tempdir().unwrap();
    for (i, place) in [
        ".git/HEAD",
        ".git/config",
        ".git/commondir",
        ".git/index",
        ".git/packed-refs",
        ".git/refs/heads/main",
        ".git/refs/heads/other",
        ".git/info/exclude",
        ".git/info/attributes",
        ".git/objects/info/alternates",
        ".gitignore",
        ".gitattributes",
        ".gitmodules",
        "ignored/deep/.gitattributes",
        "nested/.git/HEAD",
        "nested/.git/config",
    ]
    .iter()
    .enumerate()
    {
        let repo = d.path().join(i.to_string());
        repository(&repo);
        fs::write(repo.join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(repo.join("ignored/deep")).unwrap();
        repository(&repo.join("nested"));
        pipe(&repo.join(place));
        let e = status(&repo).unwrap_err();
        assert!(e.contains("is a pipe or a device"), "{place}: {e}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_pipe_in_the_git_folder_is_refused() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let evil = d.path().join("evil");
    fs::create_dir_all(evil.join("info")).unwrap();
    pipe(&evil.join("pipe"));
    pipe(&evil.join("info/alternates"));
    let head = d.path().join("head");
    repository(&head);
    fs::remove_file(head.join(".git/HEAD")).unwrap();
    symlink(evil.join("pipe"), head.join(".git/HEAD")).unwrap();
    // A linked folder, and the objects of another repository.
    let linked = d.path().join("linked");
    repository(&linked);
    symlink(&evil, linked.join(".git/refs/heads/dir")).unwrap();
    let borrowed = d.path().join("borrowed");
    repository(&borrowed);
    fs::write(
        borrowed.join(".git/objects/info/alternates"),
        "../../../evil\n",
    )
    .unwrap();
    for repo in [head, linked, borrowed] {
        let e = status(&repo).unwrap_err();
        assert!(e.contains("is a pipe or a device"), "{e}");
    }
}

#[test]
fn a_huge_file_of_rules_is_refused() {
    let d = tempfile::tempdir().unwrap();
    for (i, place) in [".gitignore", ".git/config", ".git/info/exclude"]
        .iter()
        .enumerate()
    {
        let repo = d.path().join(i.to_string());
        repository(&repo);
        // It takes no space on the disk where the file system knows sparse files.
        let file = fs::File::create(repo.join(place)).unwrap();
        file.set_len(17 * 1024 * 1024).unwrap();
        let e = status(&repo).unwrap_err();
        assert!(e.contains("is too large"), "{place}: {e}");
    }
}

/// `git clone` makes this link. The status does not follow it, and the watcher must not
/// either.
#[cfg(unix)]
#[test]
fn a_gitignore_that_is_a_link_to_an_endless_file_is_not_read() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    repository(&repo);
    pipe(&d.path().join("pipe"));
    std::os::unix::fs::symlink("../pipe", repo.join(".gitignore")).unwrap();
    assert_eq!(status(&repo).unwrap(), [".gitignore", "a.txt"]);
    in_time("the watcher", move || {
        diffy_git::watch::LiveWatcher::repository(&repo, 100).map(drop)
    })
    .unwrap();
}
