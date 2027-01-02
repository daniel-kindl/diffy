use diffy_git::{ChangeKind, GitError, Head, Repo};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn git(dir: &Path, args: &[&str]) -> String {
    git_with_input(dir, args, Stdio::null())
}

fn git_with_input(dir: &Path, args: &[&str], input: Stdio) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(input)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn fixture() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    fs::write(d.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(d.path().join("old.txt"), "same content\nfor a rename\n").unwrap();
    fs::write(d.path().join("gone.txt"), "bye\n").unwrap();
    fs::write(d.path().join("bin.dat"), [0u8, 159, 146, 150]).unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "first"]);
    fs::write(d.path().join("a.txt"), "one\nTWO\nthree\n").unwrap();
    git(d.path(), &["mv", "old.txt", "new.txt"]);
    git(d.path(), &["rm", "-q", "gone.txt"]);
    fs::write(d.path().join("added.txt"), "new\n").unwrap();
    fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "second"]);
    d
}

#[test]
fn lists_changes_with_exact_renames() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    let c = repo.changes("HEAD~1", "HEAD").unwrap();
    let got: Vec<(String, &ChangeKind)> = c.iter().map(|c| (c.path.clone(), &c.kind)).collect();
    assert_eq!(
        got,
        vec![
            ("a.txt".into(), &ChangeKind::Modified),
            ("added.txt".into(), &ChangeKind::Added),
            ("bin.dat".into(), &ChangeKind::Modified),
            ("gone.txt".into(), &ChangeKind::Deleted),
            (
                "new.txt".into(),
                &ChangeKind::Renamed {
                    from: "old.txt".into()
                }
            ),
        ]
    );
    // The same answer as the git CLI.
    let names = git(
        d.path(),
        &["diff", "--name-only", "--no-renames", "HEAD~1", "HEAD"],
    );
    assert_eq!(
        names.lines().count(),
        6,
        "git lists old.txt and new.txt apart"
    );
}

/// The object is cut off after its header, so a read of its content fails. The size
/// limit must answer from the header alone.
#[test]
fn a_committed_file_over_the_limit_is_not_read() {
    let d = fixture();
    // Numbers that do not compress to a few bytes, so the header is not all there is.
    let mut n = 1u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            n.to_be_bytes()[0]
        })
        .collect();
    fs::write(d.path().join("large.dat"), noise).unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "large"]);
    let id = git(d.path(), &["rev-parse", "HEAD:large.dat"]);
    let object = d.path().join(".git/objects").join(&id[..2]).join(&id[2..]);
    let bytes = fs::read(&object).unwrap();
    // Git makes the object read-only: replace it.
    let cut = object.with_extension("cut");
    fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    fs::remove_file(&object).unwrap();
    fs::rename(&cut, &object).unwrap();

    let repo = Repo::discover(d.path()).unwrap();
    let read = |limit| repo.read_file_up_to("HEAD", "large.dat", limit);
    assert!(matches!(read(199_999), Err(GitError::TooLarge(_))));
    assert!(matches!(read(200_000), Err(GitError::Other(_))));
}

#[test]
fn reads_files_at_a_revision() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    assert_eq!(
        repo.read_file("HEAD~1", "a.txt").unwrap().unwrap(),
        b"one\ntwo\nthree\n"
    );
    assert_eq!(
        repo.read_file("HEAD", "bin.dat").unwrap().unwrap(),
        [0, 1, 2, 3]
    );
    assert!(repo.read_file("HEAD", "gone.txt").unwrap().is_none());
}

#[test]
fn reports_branch_and_detached_head() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    assert_eq!(repo.head().unwrap(), Head::Branch("main".into()));
    let id = git(d.path(), &["rev-parse", "HEAD"]);
    git(d.path(), &["checkout", "-q", "--detach"]);
    let repo = Repo::discover(d.path()).unwrap();
    assert_eq!(repo.head().unwrap(), Head::Detached(id));
}

#[test]
fn reports_an_unborn_branch() {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    let repo = Repo::discover(d.path()).unwrap();
    assert_eq!(repo.head().unwrap(), Head::Unborn("main".into()));
}

/// Add a filter named `evil` to the repository config. Its commands create the
/// returned marker file, so a test can see that a filter ran.
fn add_evil_filter(dir: &Path) -> std::path::PathBuf {
    let marker = dir.join("filter-ran");
    let cfg = dir.join(".git/config");
    let mut text = fs::read_to_string(&cfg).unwrap();
    text.push_str(&format!(
        "[filter \"evil\"]\n\tclean = touch {0}\n\tsmudge = touch {0}\n",
        // A backslash starts an escape in a Git config value.
        marker.display().to_string().replace('\\', "/")
    ));
    fs::write(&cfg, text).unwrap();
    marker
}

// A submodule has a configuration of its own, which the outer repository does not
// show. The filter command is `touch`, so this test runs on Unix only.
#[cfg(unix)]
#[test]
fn reading_the_status_runs_no_filter_of_a_submodule() {
    let inner = tempfile::tempdir().unwrap();
    git(inner.path(), &["init", "-q", "-b", "main"]);
    fs::write(inner.path().join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    fs::write(inner.path().join("a.txt"), "one\n").unwrap();
    git(inner.path(), &["add", "."]);
    git(inner.path(), &["commit", "-q", "-m", "first"]);
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    git(
        d.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            inner.path().to_str().unwrap(),
            "sub",
        ],
    );
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "a submodule"]);
    let marker = d.path().join("filter-ran");
    let config = d.path().join(".git/modules/sub/config");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[filter \"evil\"]\n\tclean = touch {0}\n\tprocess = touch {0}\n",
        marker.display()
    ));
    fs::write(&config, text).unwrap();
    // The same size and another time, so the content must be compared.
    let inside = d.path().join("sub/a.txt");
    fs::write(&inside, "two\n").unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = fs::File::options().write(true).open(&inside).unwrap();
    file.set_modified(old).unwrap();
    let listed = || -> Vec<String> {
        let repo = Repo::discover(d.path()).unwrap();
        let entries = repo.worktree_status().unwrap();
        entries.into_iter().map(|e| e.path).collect()
    };
    let before = listed();
    assert!(!marker.exists(), "a filter command ran");
    // Only another commit changes a submodule, not a change of its files.
    assert!(!before.contains(&"sub".to_owned()), "{before:?}");
    git(
        &d.path().join("sub"),
        &["commit", "-q", "--allow-empty", "-m", "second"],
    );
    // The git CLI runs the filter itself, so clear its marker first.
    let _ = fs::remove_file(&marker);
    assert!(listed().contains(&"sub".to_owned()));
    git(
        d.path(),
        &["config", "-f", ".gitmodules", "submodule.sub.ignore", "all"],
    );
    assert!(!listed().contains(&"sub".to_owned()));
    let for_all = |value| git(d.path(), &["config", "diff.ignoreSubmodules", value]);
    // The setting for all submodules also counts for one that `.gitmodules` does not
    // name. Without the file, its committed copy would count.
    fs::write(d.path().join(".gitmodules"), "").unwrap();
    for_all("none");
    assert!(listed().contains(&"sub".to_owned()));
    for_all("not-a-value");
    assert!(listed().contains(&"sub".to_owned()));
    for_all("all");
    assert!(!listed().contains(&"sub".to_owned()));
    assert!(!marker.exists(), "a filter command ran");
}

/// Each state of a submodule folder with each setting gives the list that Git gives.
/// Git does not look into the files of a submodule with `ignore = dirty`, and Diffy
/// never does.
#[test]
fn a_submodule_is_listed_when_git_lists_it() {
    let inner = fixture();
    let d = fixture();
    let sub = d.path().join("sub");
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    let url = inner.path().to_str().unwrap();
    git(d.path(), &[&add[..], &[url, "sub"]].concat());
    git(d.path(), &["commit", "-q", "-m", "a submodule"]);
    fs::write(d.path().join("a.txt"), "another text\n").unwrap();
    let config = |key: &str, value: Option<&str>| match value {
        Some(value) => git(d.path(), &["config", key, value]),
        None => git(d.path(), &["config", "--unset-all", key]),
    };
    let check = |state: &str, changed: bool| {
        for (own, all, ignored) in [
            (Some("dirty"), None, false),
            (Some("dirty"), Some("all"), false),
            (Some("all"), None, true),
            (Some("all"), Some("none"), true),
            (None, Some("all"), true),
        ] {
            let settings = [
                ("submodule.sub.ignore", own),
                ("diff.ignoreSubmodules", all),
            ];
            for (key, value) in settings.iter().filter(|s| s.1.is_some()) {
                config(key, *value);
            }
            let from_git = git(d.path(), &["diff", "--name-only"]);
            let repo = Repo::discover(d.path()).unwrap();
            let entries = repo.worktree_status().unwrap();
            let unstaged = entries.into_iter().filter(|e| e.unstaged.is_some());
            let paths: Vec<_> = unstaged.map(|e| e.path).collect();
            assert_eq!(paths.join("\n"), from_git, "{state}: {own:?} {all:?}");
            let listed = paths.contains(&"sub".to_owned());
            assert_eq!(listed, changed && !ignored, "{state}: {own:?} {all:?}");
            for (key, _) in settings.iter().filter(|s| s.1.is_some()) {
                config(key, None);
            }
        }
    };
    check("clean", false);
    git(&sub, &["commit", "-q", "--allow-empty", "-m", "another"]);
    check("another commit", true);
    #[cfg(unix)]
    {
        let pointer = fs::read(sub.join(".git")).unwrap();
        fs::remove_file(sub.join(".git")).unwrap();
        std::os::unix::fs::symlink("../.git/modules/sub", sub.join(".git")).unwrap();
        check("a linked .git", true);
        fs::remove_file(sub.join(".git")).unwrap();
        fs::write(sub.join(".git"), pointer).unwrap();
    }
    // The configuration of the submodule can say that it has no worktree.
    git(&sub, &["config", "core.bare", "true"]);
    check("bare", true);
    git(&sub, &["config", "core.bare", "false"]);
    let head = d.path().join(".git/modules/sub/HEAD");
    fs::write(head, format!("{}\n", "1".repeat(40))).unwrap();
    check("a commit that is not there", true);
    git(&sub, &["symbolic-ref", "HEAD", "refs/heads/unborn"]);
    check("no commit", false);
    fs::write(sub.join(".git"), "gitdir: ../nowhere\n").unwrap();
    check("a broken pointer", false);
    // The folder itself looks like a bare repository with another commit.
    git(d.path(), &["clone", "-q", "--bare", url, "bare"]);
    for item in fs::read_dir(d.path().join("bare")).unwrap() {
        let item = item.unwrap();
        fs::rename(item.path(), sub.join(item.file_name())).unwrap();
    }
    fs::write(sub.join("HEAD"), format!("{}\n", "1".repeat(40))).unwrap();
    fs::remove_dir(d.path().join("bare")).unwrap();
    check("a broken pointer in a bare layout", false);
    fs::remove_dir_all(&sub).unwrap();
    check("missing", true);
    fs::write(&sub, "a file\n").unwrap();
    check("a file", true);
    #[cfg(unix)]
    {
        fs::remove_file(&sub).unwrap();
        std::os::unix::fs::symlink(inner.path(), &sub).unwrap();
        check("a link", true);
        // Git does not follow a link in place of the folder, also not to a folder in
        // the worktree. A linked `.git` in a folder is followed.
        let moved = d.path().join("moved");
        fs::create_dir(&moved).unwrap();
        std::os::unix::fs::symlink(inner.path().join(".git"), moved.join(".git")).unwrap();
        fs::remove_file(&sub).unwrap();
        std::os::unix::fs::symlink("moved", &sub).unwrap();
        std::os::unix::fs::symlink(".", d.path().join("here")).unwrap();
        check("a link in the worktree", true);
        let repo = Repo::discover(d.path()).unwrap();
        let commit = |path: &str| repo.submodule_worktree_commit(path).unwrap();
        assert!(commit("moved").is_some());
        assert_eq!((commit("sub"), commit("here/moved")), (None, None));
    }
}

/// An old entry of `.gitmodules` can name a path that is an ordinary file now.
#[test]
fn an_ignored_submodule_that_is_a_file_now_is_still_listed() {
    let d = fixture();
    fs::write(
        d.path().join(".gitmodules"),
        "[submodule \"old\"]\n\tpath = a.txt\n\turl = ./old\n\tignore = all\n",
    )
    .unwrap();
    fs::write(d.path().join("a.txt"), "another text\n").unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    let entries = repo.worktree_status().unwrap();
    assert!(entries.iter().any(|e| e.path == "a.txt"), "{entries:?}");
}

// The filter command is `touch`, so this test runs on Unix only.
#[cfg(unix)]
#[test]
fn reading_does_not_change_the_repository_or_run_a_filter() {
    let d = fixture();
    let marker = add_evil_filter(d.path());
    fs::write(d.path().join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    let before = git(d.path(), &["status", "--porcelain=v1", "--ignored"]);
    // The git CLI runs the filter itself, so clear its marker first.
    fs::remove_file(&marker).ok();
    let snapshot = fs::read(d.path().join(".git/index")).unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    repo.changes("HEAD~1", "HEAD").unwrap();
    repo.read_file("HEAD", "a.txt").unwrap();
    assert!(!marker.exists(), "a filter command ran");
    assert_eq!(fs::read(d.path().join(".git/index")).unwrap(), snapshot);
    assert_eq!(
        git(d.path(), &["status", "--porcelain=v1", "--ignored"]),
        before
    );
}

#[test]
fn worktree_status_lists_staged_unstaged_and_untracked_like_git() {
    use diffy_git::WorktreeKind::*;
    let d = fixture();
    // staged: a new file and an edit; unstaged: a second edit; untracked; deleted.
    fs::write(d.path().join("staged_new.txt"), "n\n").unwrap();
    fs::write(d.path().join("a.txt"), "staged edit\n").unwrap();
    git(d.path(), &["add", "staged_new.txt", "a.txt"]);
    fs::write(d.path().join("a.txt"), "staged edit\nunstaged edit\n").unwrap();
    fs::write(d.path().join("untracked.txt"), "u\n").unwrap();
    fs::remove_file(d.path().join("new.txt")).unwrap();
    let before = git(d.path(), &["status", "--porcelain=v1", "--ignored"]);
    let index_before = fs::read(d.path().join(".git/index")).unwrap();

    let repo = Repo::discover(d.path()).unwrap();
    let got = repo.worktree_status().unwrap();
    let by = |p: &str| {
        got.iter()
            .find(|e| e.path == p)
            .unwrap_or_else(|| panic!("{p}: {got:?}"))
    };
    assert_eq!(
        (by("a.txt").staged, by("a.txt").unstaged),
        (Some(Modified), Some(Modified))
    );
    assert_eq!(by("staged_new.txt").staged, Some(Added));
    assert!(by("untracked.txt").untracked);
    assert_eq!(by("new.txt").unstaged, Some(Deleted));
    assert_eq!(got.len(), 4, "{got:?}");

    // The same paths as the git CLI.
    let porcelain = git(d.path(), &["status", "--porcelain=v1"]);
    for e in &got {
        assert!(
            porcelain.lines().any(|l| l[3..] == e.path),
            "git does not list {}",
            e.path
        );
    }
    // Reading changed nothing.
    assert_eq!(fs::read(d.path().join(".git/index")).unwrap(), index_before);
    assert_eq!(
        git(d.path(), &["status", "--porcelain=v1", "--ignored"]),
        before
    );
}

#[test]
fn a_worktree_in_the_folder_of_another_one_is_no_change() {
    let d = fixture();
    let p = d.path();
    git(p, &["worktree", "add", "-q", "--detach", "trees/one"]);
    fs::create_dir(p.join("other")).unwrap();
    git(&p.join("other"), &["init", "-q"]);
    let status = Repo::discover(p).unwrap().worktree_status().unwrap();
    let paths: Vec<&str> = status
        .iter()
        .map(|e| e.path.trim_end_matches('/'))
        .collect();
    assert_eq!(paths, ["other"], "another repository is still one");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("trees/one", p.join("link")).unwrap();
        let status = Repo::discover(p).unwrap().worktree_status().unwrap();
        assert!(status.iter().any(|e| e.path == "link"), "a link is a file");
    }
}

#[test]
fn reads_a_worktree_file_and_refuses_paths_that_leave_the_worktree() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    assert_eq!(
        repo.read_worktree_file("a.txt").unwrap().unwrap(),
        b"one\nTWO\nthree\n"
    );
    assert!(repo.read_worktree_file("missing.txt").unwrap().is_none());
    assert!(repo.read_worktree_file("../outside").is_err());
    assert!(repo.read_worktree_file("a/../../outside").is_err());
    assert!(repo.read_worktree_file("/etc/passwd").is_err());
    assert!(repo.read_worktree_file("").is_err());
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_out_of_the_worktree_is_not_followed() {
    let d = fixture();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret");
    fs::write(&secret, "s").unwrap();
    std::os::unix::fs::symlink(&secret, d.path().join("link")).unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join("folder")).unwrap();
    std::os::unix::fs::symlink(&secret, outside.path().join("second")).unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    // The text of the link, and nothing of the file.
    assert_eq!(
        repo.read_worktree_file("link").unwrap().unwrap(),
        secret.to_str().unwrap().as_bytes()
    );
    let length = secret.to_str().unwrap().len() as u64;
    assert!(repo.read_worktree_file_up_to("link", length).is_ok());
    assert!(matches!(
        repo.read_worktree_file_up_to("link", length - 1),
        Err(diffy_git::GitError::TooLarge(_))
    ));
    assert!(repo.is_link(None, "link").unwrap());
    assert!(!repo.is_link(None, "a.txt").unwrap());
    // A link to itself cannot be followed: to try is an error.
    std::os::unix::fs::symlink("loop", d.path().join("loop")).unwrap();
    for path in ["loop", "loop/sub", "folder/secret"] {
        assert_eq!(repo.submodule_worktree_commit(path).unwrap(), None);
        assert_eq!(repo.submodule_commit_now(path).unwrap(), None);
    }
    for behind in ["folder/secret", "folder/second"] {
        assert!(!repo.is_link(None, behind).unwrap());
        assert_eq!(repo.read_worktree_file(behind).unwrap(), None);
    }
}

#[test]
fn a_folder_with_no_repository_is_an_error_with_a_message() {
    let d = tempfile::tempdir().unwrap();
    // `tempdir` may sit inside a repository on some hosts: use a fresh root.
    let err = match Repo::discover(&d.path().join("missing")) {
        Err(e) => e,
        Ok(_) => return, // a repository above the temp folder: nothing to check
    };
    assert!(!err.to_string().is_empty());
}

#[test]
fn a_bare_repository_has_no_worktree() {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "--bare", "-b", "main"]);
    let repo = Repo::discover(d.path()).unwrap();
    assert!(repo.is_bare());
    assert!(repo.workdir().is_none());
    assert!(repo.read_worktree_file("a.txt").is_err());
    assert_eq!(repo.head().unwrap(), Head::Unborn("main".into()));
}

#[test]
fn a_directory_path_in_the_worktree_is_not_a_file() {
    let d = fixture();
    fs::create_dir(d.path().join("sub")).unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    assert!(repo.read_worktree_file("sub").unwrap().is_none());
}

#[test]
fn staged_deletes_and_renames_show_in_the_worktree_status() {
    use diffy_git::WorktreeKind::*;
    let d = fixture();
    git(d.path(), &["rm", "-q", "a.txt"]);
    git(d.path(), &["mv", "new.txt", "moved.txt"]);
    let repo = Repo::discover(d.path()).unwrap();
    let got = repo.worktree_status().unwrap();
    let a = got.iter().find(|e| e.path == "a.txt").expect("a.txt");
    assert_eq!(a.staged, Some(Deleted));
    // Git may show a rename as a rename, or as a delete and an add.
    let moved = got
        .iter()
        .find(|e| e.path == "moved.txt")
        .expect("moved.txt");
    assert!(matches!(moved.staged, Some(Renamed | Added)));
    // The old path is known, so the file is compared with it.
    let from = (moved.staged == Some(Renamed)).then_some("new.txt");
    assert_eq!(moved.renamed_from.as_deref(), from);
}

#[test]
fn a_missing_revision_is_an_error_with_a_message() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    let err = repo.changes("nope", "HEAD").unwrap_err();
    assert!(!err.to_string().is_empty());
    assert!(repo.read_file("nope", "a.txt").is_err());
}

/// What `git check-attr` says for `linguist-generated`: set, unset, a value or
/// unspecified, as `Some(true)`, `Some(false)` or `None`.
fn oracle_generated(dir: &Path, path: &str) -> Option<bool> {
    let out = git(dir, &["check-attr", "linguist-generated", "--", path]);
    let value = out.rsplit(": ").next().unwrap().to_owned();
    match value.as_str() {
        "set" | "true" => Some(true),
        "unset" | "false" => Some(false),
        _ => None,
    }
}

#[test]
fn linguist_generated_matches_git_check_attr() {
    let d = fixture();
    fs::create_dir(d.path().join("sub")).unwrap();
    fs::write(
        d.path().join(".gitattributes"),
        "*.dat linguist-generated\n\
         a.txt -linguist-generated\n\
         new.txt linguist-generated=false\n\
         added.txt linguist-generated=true\n\
         *.lock linguist-generated=maybe\n",
    )
    .unwrap();
    // A nested file overrides the root file for its own folder.
    fs::write(
        d.path().join("sub/.gitattributes"),
        "*.dat -linguist-generated\n",
    )
    .unwrap();
    fs::write(d.path().join("sub/x.dat"), "x").unwrap();
    fs::write(d.path().join("Cargo.lock"), "x").unwrap();
    let paths: Vec<String> = [
        "bin.dat",
        "a.txt",
        "new.txt",
        "added.txt",
        "sub/x.dat",
        "Cargo.lock",
        "other.rs",
    ]
    .map(String::from)
    .to_vec();
    let repo = Repo::discover(d.path()).unwrap();
    let got = repo.linguist_generated(&paths).unwrap();
    for p in &paths {
        assert_eq!(got[p], oracle_generated(d.path(), p), "{p}");
    }
}

#[test]
fn reading_the_attributes_runs_no_filter_and_changes_nothing() {
    let d = fixture();
    let marker = add_evil_filter(d.path());
    fs::write(
        d.path().join(".gitattributes"),
        "*.txt filter=evil linguist-generated\n",
    )
    .unwrap();
    let snapshot = fs::read(d.path().join(".git/index")).unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    let got = repo.linguist_generated(&["a.txt".to_owned()]).unwrap();
    assert_eq!(got["a.txt"], Some(true));
    assert!(!marker.exists(), "a filter command ran");
    assert_eq!(fs::read(d.path().join(".git/index")).unwrap(), snapshot);
}

#[test]
fn a_symlinked_or_oversized_attribute_file_is_refused() {
    let d = fixture();
    let repo = Repo::discover(d.path()).unwrap();
    let attrs = d.path().join(".gitattributes");
    // Too large: more than 4 MiB of lines.
    fs::write(&attrs, "x linguist-generated\n".repeat(250_000)).unwrap();
    assert!(repo.linguist_generated(&["a.txt".into()]).is_err());
    // A nested file is checked too, for a path in that folder.
    fs::remove_file(&attrs).unwrap();
    fs::create_dir(d.path().join("sub")).unwrap();
    fs::write(d.path().join("secret"), "*.txt linguist-generated\n").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.path().join("secret"), d.path().join("sub/.gitattributes"))
            .unwrap();
        assert!(repo.linguist_generated(&["sub/a.txt".into()]).is_err());
        // A path elsewhere is not affected by the nested file.
        assert!(repo.linguist_generated(&["a.txt".into()]).is_ok());
    }
}

#[test]
fn filter_attribute_matches_git_check_attr() {
    let d = fixture();
    fs::create_dir(d.path().join("sub")).unwrap();
    fs::write(
        d.path().join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n\
         *.crypt filter=secret\n\
         plain.bin -filter\n",
    )
    .unwrap();
    fs::write(d.path().join("sub/.gitattributes"), "*.bin filter=other\n").unwrap();
    let paths: Vec<String> = ["big.bin", "x.crypt", "plain.bin", "sub/y.bin", "a.txt"]
        .map(String::from)
        .to_vec();
    let repo = Repo::discover(d.path()).unwrap();
    let got = repo.filter_attribute(&paths).unwrap();
    for p in &paths {
        let out = git(d.path(), &["check-attr", "filter", "--", p]);
        let value = out.rsplit(": ").next().unwrap();
        let expected = match value {
            "unspecified" | "unset" | "set" => None,
            v => Some(v.to_owned()),
        };
        assert_eq!(got[p], expected, "{p}: {out}");
    }
    assert_eq!(got["big.bin"].as_deref(), Some("lfs"));
}

#[test]
fn the_lfs_pointer_is_built_in_process_and_compared_with_the_stored_one() {
    // The SHA-256 of "hello\n" is a known value.
    let pointer = diffy_git::lfs_pointer(b"hello\n");
    assert_eq!(
        String::from_utf8(pointer.clone()).unwrap(),
        "version https://git-lfs.github.com/spec/v1\n\
         oid sha256:5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03\n\
         size 6\n"
    );
    // The worktree has the content: its pointer equals the stored one.
    assert!(diffy_git::lfs_unchanged(&pointer, b"hello\n"));
    // The worktree has another content, or the same size and other bytes.
    assert!(!diffy_git::lfs_unchanged(&pointer, b"hello!\n"));
    assert!(!diffy_git::lfs_unchanged(&pointer, b"jello\n"));
    // The file was not smudged: the worktree holds the pointer itself.
    assert!(diffy_git::lfs_unchanged(&pointer, &pointer));
    assert!(!diffy_git::lfs_unchanged(
        &pointer,
        &diffy_git::lfs_pointer(b"other")
    ));
    // The stored blob is not a pointer: nothing is unchanged.
    assert!(!diffy_git::lfs_unchanged(b"hello\n", b"hello\n"));
    // A large file is hashed and sized, not parsed as a pointer.
    let big = vec![b'x'; 5000];
    assert!(diffy_git::lfs_unchanged(
        &diffy_git::lfs_pointer(&big),
        &big
    ));
}

#[test]
fn an_lfs_file_in_the_worktree_is_compared_by_its_pointer() {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    let content = vec![b'x'; 5000];
    let pointer = diffy_git::lfs_pointer(&content);
    fs::write(d.path().join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    fs::write(d.path().join("big.bin"), &pointer).unwrap();
    git(d.path(), &["add", "."]);
    git(d.path(), &["commit", "-q", "-m", "lfs"]);
    let repo = Repo::discover(d.path()).unwrap();
    // Smudged: the worktree has the content that the pointer describes.
    fs::write(d.path().join("big.bin"), &content).unwrap();
    assert!(repo.lfs_worktree_unchanged("big.bin", &pointer).unwrap());
    // The same size and other bytes.
    let mut other = content.clone();
    other[2500] = b'y';
    fs::write(d.path().join("big.bin"), &other).unwrap();
    assert!(!repo.lfs_worktree_unchanged("big.bin", &pointer).unwrap());
    // Another size is changed without hashing the file.
    fs::write(d.path().join("big.bin"), vec![b'x'; 6000]).unwrap();
    assert!(!repo.lfs_worktree_unchanged("big.bin", &pointer).unwrap());
    // Not smudged: the worktree holds the pointer.
    fs::write(d.path().join("big.bin"), &pointer).unwrap();
    assert!(repo.lfs_worktree_unchanged("big.bin", &pointer).unwrap());
    // A missing file, a path outside the worktree and a stored blob that is no pointer.
    fs::remove_file(d.path().join("big.bin")).unwrap();
    assert!(!repo.lfs_worktree_unchanged("big.bin", &pointer).unwrap());
    assert!(repo.lfs_worktree_unchanged("../x", &pointer).is_err());
    assert!(!repo.lfs_worktree_unchanged("big.bin", b"text\n").unwrap());
}

#[test]
fn a_smudged_lfs_file_is_hashed_once_while_it_does_not_change() {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    let content = vec![b'z'; 3000];
    let pointer = diffy_git::lfs_pointer(&content);
    fs::write(d.path().join("f.bin"), &content).unwrap();
    let repo = Repo::discover(d.path()).unwrap();
    assert!(repo.lfs_worktree_unchanged("f.bin", &pointer).unwrap());
    // The same answer again, from the cache, and a change is seen: the size
    // is part of the key, and a file that grew is not equal.
    assert!(repo.lfs_worktree_unchanged("f.bin", &pointer).unwrap());
    let mut longer = content.clone();
    longer.push(b'!');
    fs::write(d.path().join("f.bin"), &longer).unwrap();
    assert!(!repo.lfs_worktree_unchanged("f.bin", &pointer).unwrap());
}

#[test]
fn a_submodule_has_a_recorded_commit_and_a_checked_out_commit() {
    let d = tempfile::tempdir().unwrap();
    let (inner, outer) = (d.path().join("inner"), d.path().join("outer"));
    fs::create_dir(&inner).unwrap();
    fs::create_dir(&outer).unwrap();
    git(&inner, &["init", "-q", "-b", "main"]);
    fs::write(inner.join("f"), "a\n").unwrap();
    git(&inner, &["add", "."]);
    git(&inner, &["commit", "-q", "-m", "i1"]);
    let first = git(&inner, &["rev-parse", "HEAD"]);
    git(&outer, &["init", "-q", "-b", "main"]);
    git(
        &outer,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            inner.to_str().unwrap(),
            "sub",
        ],
    );
    fs::write(outer.join("plain.txt"), "x\n").unwrap();
    git(&outer, &["add", "."]);
    git(&outer, &["commit", "-q", "-m", "s1"]);
    fs::write(outer.join("sub/f"), "b\n").unwrap();
    git(&outer.join("sub"), &["commit", "-q", "-am", "i2"]);
    let second = git(&outer.join("sub"), &["rev-parse", "HEAD"]);
    let repo = Repo::discover(&outer).unwrap();
    assert_eq!(repo.submodule_commit("HEAD", "sub").unwrap(), Some(first));
    assert_eq!(repo.submodule_commit("HEAD", "plain.txt").unwrap(), None);
    assert_eq!(repo.submodule_commit("HEAD", "missing").unwrap(), None);
    assert_eq!(repo.submodule_worktree_commit("sub").unwrap(), Some(second));
    // A plain file and a missing path are no submodule, and a path that leaves
    // the worktree is an error.
    assert_eq!(repo.submodule_worktree_commit("plain.txt").unwrap(), None);
    assert_eq!(repo.submodule_worktree_commit("missing").unwrap(), None);
    assert!(repo.submodule_worktree_commit("../inner").is_err());
    // A submodule folder that is not initialised holds no repository of its
    // own: the commit of the outer repository must not be returned.
    fs::remove_dir_all(outer.join("sub")).unwrap();
    fs::create_dir(outer.join("sub")).unwrap();
    assert_eq!(repo.submodule_worktree_commit("sub").unwrap(), None);
}

fn numbered(n: usize, edit: Option<usize>) -> String {
    (0..n)
        .map(|i| match edit {
            Some(e) if i == e => format!("line {i} edited\n"),
            _ => format!("line {i}\n"),
        })
        .collect()
}

#[test]
fn the_similarity_search_pairs_an_added_and_a_deleted_file_like_git() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    fs::write(p.join("old.txt"), numbered(20, None)).unwrap();
    fs::write(p.join("other.txt"), "completely\ndifferent\ntext\nhere\n").unwrap();
    fs::write(
        p.join("gone.txt"),
        numbered(30, None).replace("line", "gone"),
    )
    .unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    // old.txt is renamed with one edited line, so it is not an exact rename;
    // gone.txt is deleted; fresh.txt is new and unlike any deleted file.
    fs::remove_file(p.join("old.txt")).unwrap();
    fs::remove_file(p.join("gone.txt")).unwrap();
    fs::write(p.join("new.txt"), numbered(20, Some(5))).unwrap();
    fs::write(p.join("fresh.txt"), "brand\nnew\ncontent\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "c2"]);
    let repo = Repo::discover(p).unwrap();
    let changes = repo.changes("HEAD~1", "HEAD").unwrap();
    // The exact search finds no rename: the edit makes the blobs differ.
    assert!(
        changes
            .iter()
            .all(|c| !matches!(c.kind, ChangeKind::Renamed { .. }))
    );
    let found = repo
        .find_renames("HEAD~1", "HEAD", &changes, &|| false)
        .unwrap()
        .unwrap();
    assert!(found.complete);
    assert_eq!(
        found.renames,
        [("old.txt".to_owned(), "new.txt".to_owned())]
    );
    // Git agrees on the pair.
    let git_out = git(p, &["diff", "--name-status", "-M50%", "HEAD~1", "HEAD"]);
    assert!(
        git_out
            .lines()
            .any(|l| l.starts_with('R') && l.ends_with("old.txt\tnew.txt")),
        "{git_out}"
    );
}

#[test]
fn the_similarity_search_uses_each_file_once_and_can_be_cancelled() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    // Two deleted files that are alike, and two added files that are alike.
    fs::write(p.join("a.txt"), numbered(40, None)).unwrap();
    fs::write(p.join("b.txt"), numbered(40, Some(1))).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    fs::remove_file(p.join("a.txt")).unwrap();
    fs::remove_file(p.join("b.txt")).unwrap();
    fs::write(p.join("c.txt"), numbered(40, Some(2))).unwrap();
    fs::write(p.join("d.txt"), numbered(40, Some(3))).unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "c2"]);
    let repo = Repo::discover(p).unwrap();
    let changes = repo.changes("HEAD~1", "HEAD").unwrap();
    let found = repo
        .find_renames("HEAD~1", "HEAD", &changes, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(found.renames.len(), 2);
    let froms: std::collections::HashSet<_> = found.renames.iter().map(|r| &r.0).collect();
    let tos: std::collections::HashSet<_> = found.renames.iter().map(|r| &r.1).collect();
    assert_eq!((froms.len(), tos.len()), (2, 2), "{:?}", found.renames);
    // The same input gives the same result.
    let again = repo
        .find_renames("HEAD~1", "HEAD", &changes, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(again, found);
    // A cancel before the search ends gives no result, and a cancel after a few
    // checks gives none either.
    assert!(
        repo.find_renames("HEAD~1", "HEAD", &changes, &|| true)
            .unwrap()
            .is_none()
    );
    let calls = std::cell::Cell::new(0);
    let late = || {
        calls.set(calls.get() + 1);
        calls.get() > 5
    };
    assert!(
        repo.find_renames("HEAD~1", "HEAD", &changes, &late)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_change_with_too_many_pairs_is_not_searched_and_says_so() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    // 2002 files in a worktree take Git on Windows half a minute. As one stream they take
    // a moment, and the search reads only the two commits.
    let mut stream = String::new();
    for (message, name, text) in [("c1", "old", "same"), ("c2", "new", "other")] {
        stream += "commit refs/heads/main\ncommitter t <t@example.com> 0 +0000\n";
        stream += &format!("data {}\n{message}\ndeleteall\n", message.len());
        for i in 0..1001 {
            let content = format!("{text}\nlines\n{i}\n");
            stream += &format!("M 100644 inline {name}{i}.txt\n");
            stream += &format!("data {}\n{content}", content.len());
        }
    }
    let input = p.join("stream");
    fs::write(&input, stream).unwrap();
    let input = fs::File::open(&input).unwrap();
    git_with_input(p, &["fast-import", "--quiet"], input.into());
    let repo = Repo::discover(p).unwrap();
    let changes = repo.changes("HEAD~1", "HEAD").unwrap();
    assert_eq!(changes.len(), 2002);
    // The search asks before each file that it reads, and it must read none here.
    let asked = std::cell::Cell::new(0);
    let go_on = || {
        asked.set(asked.get() + 1);
        false
    };
    let found = repo
        .find_renames("HEAD~1", "HEAD", &changes, &go_on)
        .unwrap()
        .unwrap();
    assert!(!found.complete);
    assert!(found.renames.is_empty());
    assert_eq!(asked.get(), 1);
}

#[test]
fn a_file_without_a_final_newline_is_paired_with_the_file_that_has_one_more_line() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    let text: String = (0..20).map(|i| format!("line {i}\n")).collect();
    // No final newline, and then the same text with one extra line.
    fs::write(p.join("a.txt"), text.trim_end()).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    fs::remove_file(p.join("a.txt")).unwrap();
    fs::write(p.join("b.txt"), format!("{text}extra\n")).unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "c2"]);
    let repo = Repo::discover(p).unwrap();
    let changes = repo.changes("HEAD~1", "HEAD").unwrap();
    let found = repo
        .find_renames("HEAD~1", "HEAD", &changes, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(found.renames, [("a.txt".to_owned(), "b.txt".to_owned())]);
}

/// The paths that `git status --porcelain=v1 -z` lists, with the new path of a
/// rename, sorted.
fn porcelain_paths(dir: &Path) -> Vec<String> {
    let out = Command::new("git")
        .args(["status", "--porcelain=v1", "-z", "--untracked-files=all"])
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success());
    let mut entries = out.stdout.split(|b| *b == 0).filter(|e| !e.is_empty());
    let mut paths = Vec::new();
    while let Some(entry) = entries.next() {
        let text = String::from_utf8_lossy(entry).into_owned();
        let (code, path) = text.split_at(3);
        paths.push(path.to_owned());
        // A rename or a copy has the old path as the next entry.
        if code.contains('R') || code.contains('C') {
            entries.next();
        }
    }
    paths.sort();
    paths
}

/// The file names that a platform accepts and that are hard for a parser: a
/// space, non-ASCII text, a leading dash, a quote, a backslash, a tab, a hash.
fn unusual_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "with space.txt",
        "ünï-çødé.txt",
        "日本語.txt",
        "-leading-dash.txt",
        "#hash.txt",
        "a,b;c.txt",
        "emoji-😀.txt",
        "dir with space/inner file.txt",
        "ünï dir/ünï.txt",
        ".hidden",
    ]
    .map(String::from)
    .to_vec();
    if cfg!(unix) {
        // Characters that Windows does not allow in a name.
        names.extend(
            [
                "quote\"d.txt",
                "back\\slash.txt",
                "tab\there.txt",
                "star*and?.txt",
                "new\nline.txt",
            ]
            .map(String::from),
        );
    }
    names
}

fn write_names(dir: &Path, names: &[String], content: &str) {
    for name in names {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

#[test]
fn unusual_file_names_are_listed_read_and_compared_like_git() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    let names = unusual_names();
    write_names(p, &names, "one\n");
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    write_names(p, &names, "two\n");
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c2"]);
    let repo = Repo::discover(p).unwrap();
    // Between the two commits: the same files as Git lists.
    let mut got: Vec<String> = repo
        .changes("HEAD~1", "HEAD")
        .unwrap()
        .into_iter()
        .map(|c| c.path)
        .collect();
    got.sort();
    let mut expected = names.clone();
    expected.sort();
    assert_eq!(got, expected);
    // The bytes at a revision and in the worktree, for each name.
    for name in &names {
        assert_eq!(
            repo.read_file("HEAD~1", name).unwrap().as_deref(),
            Some(&b"one\n"[..]),
            "{name:?} at HEAD~1"
        );
        assert_eq!(
            repo.read_worktree_file(name).unwrap().as_deref(),
            Some(&b"two\n"[..]),
            "{name:?} in the worktree"
        );
    }
    // The worktree state: a modified, a new and a deleted file with such names.
    write_names(p, &names[..3], "three\n");
    fs::write(p.join("new name ü.txt"), "new\n").unwrap();
    fs::remove_file(p.join(&names[3])).unwrap();
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
    assert_eq!(status.len(), 5);
}

#[test]
fn a_binary_file_is_listed_and_read_as_it_is() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    let first: Vec<u8> = (0..=255u8).collect();
    let mut second = first.clone();
    second[100] = 0;
    fs::write(p.join("blob.bin"), &first).unwrap();
    fs::write(p.join("empty.bin"), b"").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    fs::write(p.join("blob.bin"), &second).unwrap();
    fs::write(p.join("empty.bin"), [0u8]).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c2"]);
    fs::write(p.join("blob.bin"), &first).unwrap();
    let repo = Repo::discover(p).unwrap();
    let changes = repo.changes("HEAD~1", "HEAD").unwrap();
    assert_eq!(
        changes.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(),
        ["blob.bin", "empty.bin"]
    );
    assert_eq!(repo.read_file("HEAD", "blob.bin").unwrap().unwrap(), second);
    assert_eq!(repo.read_worktree_file("blob.bin").unwrap().unwrap(), first);
    assert_eq!(repo.read_file("HEAD~1", "empty.bin").unwrap().unwrap(), b"");
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
}

#[test]
fn a_detached_head_has_a_worktree_status_and_a_comparison() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    fs::write(p.join("a.txt"), "one\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    fs::write(p.join("a.txt"), "two\n").unwrap();
    git(p, &["commit", "-q", "-am", "c2"]);
    git(p, &["checkout", "-q", "--detach", "HEAD~1"]);
    fs::write(p.join("a.txt"), "dirty\n").unwrap();
    fs::write(p.join("untracked.txt"), "u\n").unwrap();
    let repo = Repo::discover(p).unwrap();
    assert!(matches!(repo.head().unwrap(), Head::Detached(_)));
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
    // The commit of the detached head, and a comparison with the branch.
    assert_eq!(
        repo.head_commit().unwrap().unwrap(),
        git(p, &["rev-parse", "HEAD"])
    );
    let changes = repo.changes("HEAD", "main").unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "a.txt");
}

#[cfg(unix)]
#[test]
fn a_mode_change_and_a_type_change_are_changes_like_in_git() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    fs::write(p.join("run.sh"), "echo hi\n").unwrap();
    fs::write(p.join("file.txt"), "text\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    // The executable bit changes, and a file becomes a symbolic link.
    fs::set_permissions(p.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(p.join("file.txt")).unwrap();
    symlink("run.sh", p.join("file.txt")).unwrap();
    let repo = Repo::discover(p).unwrap();
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
    // Committed, the two are changes between the revisions too.
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c2"]);
    let mut changed: Vec<String> = repo
        .changes("HEAD~1", "HEAD")
        .unwrap()
        .into_iter()
        .map(|c| c.path)
        .collect();
    changed.sort();
    let git_names = git(p, &["diff", "--name-only", "HEAD~1", "HEAD"]);
    let mut expected: Vec<String> = git_names.lines().map(String::from).collect();
    expected.sort();
    assert_eq!(changed, expected);
}

#[test]
fn a_staged_rename_with_edits_is_one_rename_and_an_unstaged_one_is_not_like_git() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    let text: String = (0..30).map(|i| format!("line {i}\n")).collect();
    fs::write(p.join("old.txt"), &text).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-q", "-m", "c1"]);
    // Renamed and edited, and staged: Git shows one rename (similarity 50 percent).
    git(p, &["mv", "old.txt", "new.txt"]);
    fs::write(p.join("new.txt"), text.replace("line 7", "line seven")).unwrap();
    git(p, &["add", "new.txt"]);
    let repo = Repo::discover(p).unwrap();
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
    assert_eq!(status, ["new.txt"], "one renamed file, as Git shows it");
    // Not staged, Git detects no rename: a deleted file and an untracked one.
    git(p, &["reset", "-q", "--hard", "HEAD"]);
    fs::remove_file(p.join("old.txt")).unwrap();
    fs::write(p.join("new.txt"), text.replace("line 7", "line seven")).unwrap();
    let mut status: Vec<String> = repo
        .worktree_status()
        .unwrap()
        .into_iter()
        .map(|e| e.path)
        .collect();
    status.sort();
    assert_eq!(status, porcelain_paths(p));
    assert_eq!(
        status,
        ["new.txt", "old.txt"],
        "no rename without the index, as for Git"
    );
}

#[test]
fn the_versions_are_the_branches_the_tags_and_the_history() {
    let d = fixture();
    let p = d.path();
    git(p, &["branch", "topic/one", "HEAD~1"]);
    git(p, &["tag", "light", "HEAD~1"]);
    git(p, &["tag", "-a", "-m", "a tag", "annotated"]);
    git(p, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(
        p,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    // A tag of a file leads to no commit.
    git(p, &["tag", "blob", "HEAD:a.txt"]);
    let versions = Repo::discover(p).unwrap().versions(1).unwrap();
    let names = |list: &[diffy_git::versions::Named]| {
        let mut names: Vec<String> = list.iter().map(|n| n.name.clone()).collect();
        names.sort();
        names
    };
    let branch = git(p, &["branch", "--show-current"]);
    assert_eq!(
        names(&versions.branches),
        [branch.as_str(), "origin/main", "topic/one"]
    );
    assert_eq!(names(&versions.tags), ["annotated", "light"]);
    let head = git(p, &["rev-parse", "HEAD"]);
    assert!(
        versions
            .tags
            .iter()
            .any(|t| t.name == "annotated" && t.id == head)
    );
    assert_eq!(versions.commits.len(), 1, "the limit holds");
    assert_eq!(versions.commits[0].id, head);
    assert_eq!(
        versions.commits[0].subject,
        git(p, &["log", "-1", "--format=%s"])
    );
}

#[test]
fn the_stored_form_has_the_line_endings_of_git_and_runs_no_filter() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    fs::write(p.join("lf.txt"), "one\n").unwrap();
    fs::write(p.join("crlf.txt"), "one\r\n").unwrap();
    git(p, &["add", "."]);
    let ran = p.join("ran").display().to_string();
    git(p, &["config", "core.autocrlf", "true"]);
    git(
        p,
        &["config", "filter.evil.clean", &format!("touch '{ran}'")],
    );
    git(p, &["config", "filter.evil.required", "true"]);
    fs::write(p.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    let repo = Repo::discover(p).unwrap();
    let stored = |path: &str| repo.stored_form(path, b"two\r\n", 5);
    assert_eq!(stored("lf.txt").unwrap(), b"two\n");
    assert_eq!(stored("new.txt").unwrap(), b"two\n");
    // A file that is stored with CRLF keeps it.
    assert_eq!(stored("crlf.txt").unwrap(), b"two\r\n");
    assert!(matches!(
        repo.stored_form("crlf.txt", b"two\r\n", 4),
        Err(diffy_git::GitError::TooLarge(_))
    ));
    // A fixed line ending does not depend on the file in the index.
    fs::write(p.join(".gitattributes"), "*.txt text eol=lf\n").unwrap();
    let fixed = repo.stored_form("crlf.txt", b"two\r\n", 4);
    assert_eq!(fixed.unwrap(), b"two\n");
    assert!(!p.join("ran").exists());
}

#[test]
fn a_staged_copy_is_an_added_file() {
    let d = fixture();
    let p = d.path();
    git(p, &["config", "status.renames", "copies"]);
    let text: String = (0..20).map(|n| format!("line {n}\n")).collect();
    fs::write(p.join("long.txt"), &text).unwrap();
    git(p, &["add", "long.txt"]);
    git(p, &["commit", "-q", "-m", "long"]);
    fs::write(p.join("copy.txt"), &text).unwrap();
    fs::write(p.join("long.txt"), text + "more\n").unwrap();
    git(p, &["add", "copy.txt", "long.txt"]);
    let status = Repo::discover(p).unwrap().worktree_status().unwrap();
    let copy = status.iter().find(|e| e.path == "copy.txt").unwrap();
    assert_eq!(copy.staged, Some(diffy_git::WorktreeKind::Added));
    assert_eq!(copy.renamed_from, None);
}

#[test]
fn only_the_line_endings_of_text_are_converted() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    git(p, &["init", "-q", "-b", "main"]);
    fs::write(
        p.join(".gitattributes"),
        "* text\n*.id text ident\n*.old text eol=crlf working-tree-encoding=WINDOWS-1252\n*.wide text eol=crlf working-tree-encoding=UTF-16\n*.raw -text ident\n",
    )
    .unwrap();
    let repo = Repo::discover(p).unwrap();
    let read = |path: &str, bytes: &[u8]| repo.stored_line_endings(path, bytes.to_vec(), 99);
    assert_eq!(read("a.txt", b"a\r\nb\n\r\n"), b"a\nb\n\n");
    assert_eq!(read("a.id", b"$Id: 12 $\r\nb\r\n"), b"$Id: 12 $\nb\n");
    // The page decodes the encoding.
    assert_eq!(read("a.old", b"\xe9\r\nb\r\n"), b"\xe9\nb\n");
    let wide = |text: &str, to: fn(u16) -> [u8; 2]| {
        let units = std::iter::once(0xfeff).chain(text.encode_utf16());
        units.flat_map(to).collect::<Vec<u8>>()
    };
    for to in [u16::to_le_bytes, u16::to_be_bytes] {
        let crlf = wide("\u{e9}\r\nb\r\n", to);
        assert_eq!(read("a.wide", &crlf), wide("\u{e9}\nb\n", to));
        // Without the encoding, Git stores it as it is.
        assert_eq!(read("a.txt", &crlf), crlf);
    }
    assert_eq!(read("a.raw", b"$Id: a\rb $\r\n"), b"$Id: a\rb $\r\n");
    let image = b"\x89PNG\r\n\x1a\n\0";
    assert_eq!(read("a.png", image), image);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("a\r\nb", p.join("link")).unwrap();
        assert_eq!(read("link", b"a\r\nb"), b"a\r\nb");
        assert_eq!(repo.stored_form("link", b"a\r\nb", 99).unwrap(), b"a\r\nb");
        // A link that is a file here, as on Windows, and one that is not checked out.
        git(p, &["add", "link"]);
        git(p, &["update-index", "--skip-worktree", "link"]);
        fs::remove_file(p.join("link")).unwrap();
        assert_eq!(read("link", b"a\r\nb"), b"a\r\nb");
        git(p, &["update-index", "--no-skip-worktree", "link"]);
        git(p, &["config", "core.symlinks", "false"]);
        fs::write(p.join("link"), "a\r\nb").unwrap();
        let repo = Repo::discover(p).unwrap();
        let text = repo.stored_line_endings("link", b"a\r\nb".to_vec(), 99);
        assert_eq!(text, b"a\r\nb");
    }
}

/// The folder of Git files can be anywhere: with `--separate-git-dir`, and for a submodule.
#[test]
fn a_worktree_with_its_git_files_elsewhere_is_in_the_list() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (main, linked) = (root.join("main"), root.join("linked"));
    let store = root.join("store");
    fs::create_dir(&main).unwrap();
    let store = store.to_str().unwrap();
    git(
        &main,
        &["init", "-q", "-b", "main", "--separate-git-dir", store],
    );
    git(&main, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&main, &["worktree", "add", "-q", "../linked"]);
    let folders = |folder: &Path| -> Vec<std::path::PathBuf> {
        let found = Repo::discover(folder).unwrap().worktrees().unwrap();
        found.into_iter().map(|w| w.folder).collect()
    };
    assert_eq!(folders(&main), [main.clone(), linked.clone()]);
    // Nothing in the repository names the folder of the main one.
    assert_eq!(folders(&linked), [linked]);

    let outer = root.join("outer");
    fs::create_dir(&outer).unwrap();
    git(&outer, &["init", "-q", "-b", "main"]);
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    // Git takes no path of the form `\\?\D:\main`, which `canonicalize` gives on Windows.
    git(&outer, &[&add[..], &["../main", "sub"]].concat());
    let (sub, second) = (outer.join("sub"), root.join("second"));
    git(&sub, &["worktree", "add", "-q", "../../second"]);
    assert_eq!(folders(&sub), [sub.clone(), second.clone()]);
    assert_eq!(folders(&second), [sub, second]);
}

#[test]
fn the_worktrees_are_the_ones_of_git_that_are_still_there() {
    let d = fixture();
    let others = tempfile::tempdir().unwrap();
    for name in ["kept", "gone"] {
        let folder = others.path().join(name).display().to_string();
        git(d.path(), &["worktree", "add", "-q", "--detach", &folder]);
    }
    fs::remove_dir_all(others.path().join("gone")).unwrap();
    let kept = others.path().join("kept").canonicalize().unwrap();
    for folder in [d.path(), &kept] {
        let found = Repo::discover(folder).unwrap().worktrees().unwrap();
        let folders: Vec<_> = found.iter().map(|w| w.folder.clone()).collect();
        assert_eq!(folders, [d.path().canonicalize().unwrap(), kept.clone()]);
        assert!(matches!(found[0].head, Head::Branch(_)));
        assert!(matches!(found[1].head, Head::Detached(_)));
    }
}

#[test]
fn an_unknown_or_ambiguous_revision_is_not_a_repository_that_cannot_be_read() {
    let d = fixture();
    let p = d.path();
    let head = git(p, &["rev-parse", "HEAD"]);
    let resolve = |rev: &str| Repo::discover(p).unwrap().resolve_commit(rev);
    for rev in ["no-such-branch", "0000000", "refs/heads/none"] {
        assert!(
            matches!(resolve(rev), Err(GitError::UnknownRevision(_))),
            "{rev}"
        );
    }
    assert_eq!(resolve("main").unwrap(), head);
    // The file of the branch is damaged.
    fs::write(p.join(".git/refs/heads/broken"), "no id").unwrap();
    assert!(matches!(resolve("broken"), Err(GitError::Other(_))));
    // The commit of the branch is missing.
    fs::remove_dir_all(p.join(".git/objects").join(&head[..2])).unwrap();
    assert!(matches!(resolve("main"), Err(GitError::Other(_))));
}
