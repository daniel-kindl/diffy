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
    // A second worktree of the submodule.
    git(
        &outer.join("sub"),
        &["worktree", "add", "-q", "../../second"],
    );
    fs::write(d.path().join("second/a.txt"), "other\n").unwrap();
    assert_eq!(status(&d.path().join("second")).unwrap(), ["a.txt"]);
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

/// The test starts itself again with `GIT_DIR`, because a test cannot set it safely.
#[test]
fn the_environment_does_not_choose_the_repository() {
    if let Some(folder) = std::env::var_os("DIFFY_TEST_FOLDER") {
        assert_eq!(status(Path::new(&folder)).unwrap(), ["a.txt"]);
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let (repo, other) = (d.path().join("repo"), d.path().join("other"));
    repository(&repo);
    repository(&other);
    fs::write(other.join("other.txt"), "other\n").unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_environment_does_not_choose_the_repository"])
        .env("DIFFY_TEST_FOLDER", &repo)
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[cfg(unix)]
#[test]
fn a_git_folder_behind_a_link_stays_open() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    repository(&repo);
    fs::rename(repo.join(".git"), d.path().join("store")).unwrap();
    std::os::unix::fs::symlink("../store", repo.join(".git")).unwrap();
    // A large pack behind a link is as good as a large pack.
    let pack = fs::File::create(d.path().join("large")).unwrap();
    pack.set_len(17 * 1024 * 1024).unwrap();
    std::os::unix::fs::symlink("../../../large", d.path().join("store/objects/pack/large"))
        .unwrap();
    assert_eq!(status(&repo).unwrap(), ["a.txt"]);
}

/// The paths of each `alternates` file start at the objects of the repository.
#[cfg(unix)]
#[test]
fn a_pipe_behind_two_steps_of_alternates_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    repository(&repo);
    fs::create_dir_all(repo.join("x/a/objects/info")).unwrap();
    fs::create_dir_all(repo.join("b/objects/info")).unwrap();
    // The walk comes to the folder through this link first.
    std::os::unix::fs::symlink("../x/a/objects", repo.join(".git/aaa")).unwrap();
    fs::write(
        repo.join(".git/objects/info/alternates"),
        "../../x/a/objects\n",
    )
    .unwrap();
    fs::write(
        repo.join("x/a/objects/info/alternates"),
        "../../b/objects\n",
    )
    .unwrap();
    pipe(&repo.join("b/objects/info/alternates"));
    let e = status(&repo).unwrap_err();
    assert!(e.contains("is a pipe or a device"), "{e}");
}

#[cfg(unix)]
#[test]
fn a_folder_that_only_hides_its_list_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    for (i, (folder, place)) in [
        (".git/refs/heads", "main"),
        (".git", "index"),
        ("sub", ".gitattributes"),
        ("tracked", "new-pipe"),
    ]
    .iter()
    .enumerate()
    {
        let repo = d.path().join(i.to_string());
        repository(&repo);
        fs::create_dir(repo.join("sub")).unwrap();
        fs::create_dir(repo.join("tracked")).unwrap();
        fs::write(repo.join("tracked/b.txt"), "b\n").unwrap();
        git(&repo, &["add", "tracked"]);
        pipe(&repo.join(folder).join(place));
        mode(&repo.join(folder), 0o111);
        let answer = status(&repo);
        mode(&repo.join(folder), 0o755);
        assert!(answer.is_err(), "{folder}: {answer:?}");
    }
    // The root itself hides its list, and the pipe is below it.
    let repo = d.path().join("root");
    repository(&repo);
    fs::create_dir(repo.join("sub")).unwrap();
    pipe(&repo.join("sub/.gitattributes"));
    mode(&repo, 0o111);
    let answer = status(&repo);
    mode(&repo, 0o755);
    assert!(answer.unwrap_err().contains("cannot be listed"));
    // Git ignores this one and knows no file in it, such as the data of a container.
    let repo = d.path().join("data");
    repository(&repo);
    fs::write(repo.join(".gitignore"), "store/\n").unwrap();
    fs::create_dir(repo.join("store")).unwrap();
    mode(&repo.join("store"), 0o111);
    let answer = status(&repo);
    mode(&repo.join("store"), 0o755);
    assert_eq!(answer.unwrap(), [".gitignore", "a.txt"]);
}

/// An index can say that an executable file is empty. gix then opens what is there.
#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_a_tracked_file_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    repository(&repo);
    fs::write(repo.join("tool.sh"), "").unwrap();
    let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(repo.join("tool.sh"), executable).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "tool"]);
    pipe(&repo.join("new-pipe"));
    // A pipe that Git does not know is not opened.
    assert!(!status(&repo).unwrap().contains(&"tool.sh".to_owned()));
    let other = d.path().join("other");
    git(d.path(), &["clone", "-q", "repo", "other"]);
    pipe(&other.join("tool.sh"));
    let e = status(&other).unwrap_err();
    assert!(e.contains("is a pipe or a device"), "{e}");
}

/// The server name is reserved and never exists.
#[cfg(windows)]
#[test]
fn a_repository_that_leads_to_the_network_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let share = "//server.invalid/share/x";
    let refused = |name: &str, change: &dyn Fn(&Path)| {
        let repo = d.path().join(name);
        repository(&repo);
        change(&repo);
        let e = status(&repo).unwrap_err();
        assert!(e.contains("leads to a network path"), "{name}: {e}");
    };
    refused("gitdir", &|repo| {
        fs::rename(repo.join(".git"), repo.join("moved")).unwrap();
        fs::write(repo.join(".git"), format!("gitdir: {share}\n")).unwrap();
    });
    refused("device", &|repo| {
        fs::rename(repo.join(".git"), repo.join("moved")).unwrap();
        let hidden = "gitdir: //./C:/../UNC/server.invalid/share/x\n";
        fs::write(repo.join(".git"), hidden).unwrap();
    });
    refused("commondir", &|repo| {
        fs::write(repo.join(".git/commondir"), share).unwrap();
    });
    refused("worktree", &|repo| {
        git(repo, &["config", "core.worktree", share]);
    });
    refused("alternates", &|repo| {
        fs::write(repo.join(".git/objects/info/alternates"), share).unwrap();
    });
    refused("parent", &|repo| {
        std::os::windows::fs::symlink_dir(r"\\server.invalid\share\x", repo.join("link")).unwrap();
        fs::write(repo.join(".git/objects/info/alternates"), "../../link/..").unwrap();
    });
    refused("nested", &|repo| {
        fs::create_dir(repo.join("nested")).unwrap();
        fs::write(repo.join("nested/.GIT"), format!("gitdir: {share}\n")).unwrap();
    });
    let link = |at: &Path| {
        std::os::windows::fs::symlink_file(r"\\server.invalid\share\x", at).unwrap();
    };
    refused("modules", &|repo| link(&repo.join(".gitmodules")));
    refused("file", &|repo| link(&repo.join("notes.txt")));
    refused("exclude", &|repo| {
        let _ = fs::remove_file(repo.join(".git/info/exclude"));
        link(&repo.join(".git/info/exclude"));
    });
    // A link has its text, and a read of it does not follow it.
    let repo = d.path().join("one");
    repository(&repo);
    let opened = Repo::discover(&repo).unwrap();
    link(&repo.join("notes.txt"));
    let text = opened.read_worktree_file("notes.txt").unwrap();
    assert_eq!(text.unwrap(), share.as_bytes());
    // A file behind a linked folder is on the network.
    std::os::windows::fs::symlink_dir(r"\\server.invalid\share\x", repo.join("folder")).unwrap();
    let e = opened.read_worktree_file("folder/notes.txt").unwrap_err();
    assert!(e.to_string().contains("leads to a network path"), "{e}");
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
        ".GIT/.gitignore",
    ]
    .iter()
    .enumerate()
    {
        let repo = d.path().join(i.to_string());
        repository(&repo);
        fs::write(repo.join(".gitignore"), "ignored/\n").unwrap();
        fs::create_dir_all(repo.join("ignored/deep")).unwrap();
        repository(&repo.join("nested"));
        fs::create_dir_all(repo.join(place).parent().unwrap()).unwrap();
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
