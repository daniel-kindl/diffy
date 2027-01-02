use diffy_git::watch::{CoalescingQueue, LiveWatcher};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

#[test]
fn the_queue_coalesces_a_burst() {
    let q = CoalescingQueue::new(10);
    for _ in 0..1000 {
        q.push(PathBuf::from("a"));
    }
    let b = q.take(Duration::from_millis(10));
    assert_eq!(b.paths, vec![PathBuf::from("a")]);
    assert!(!b.overflow);
}

#[test]
fn a_full_queue_asks_for_a_rescan() {
    let q = CoalescingQueue::new(2);
    for i in 0..5 {
        q.push(PathBuf::from(format!("f{i}")));
    }
    let b = q.take(Duration::from_millis(10));
    assert!(b.overflow);
    assert!(b.paths.is_empty());
    // The flag resets after it is taken.
    assert!(!q.take(Duration::from_millis(10)).overflow);
}

fn wait_for(w: &LiveWatcher, name: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        let b = w.queue.take(Duration::from_millis(200));
        if b.overflow || b.paths.iter().any(|p| p.ends_with(name)) {
            return true;
        }
    }
    false
}

#[test]
fn sees_a_change_atomic_replace_and_rename_and_skips_ignored_files() {
    let d = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(d.path())
            .status()
            .unwrap()
            .success()
    );
    fs::write(d.path().join(".gitignore"), "ignored.txt\n").unwrap();
    let w = LiveWatcher::repository(d.path(), 1000).unwrap();
    fs::write(d.path().join("a.txt"), "1").unwrap();
    assert!(wait_for(&w, "a.txt"), "a new file");
    fs::write(d.path().join("tmp"), "2").unwrap();
    fs::rename(d.path().join("tmp"), d.path().join("a.txt")).unwrap();
    assert!(wait_for(&w, "a.txt"), "an atomic replace");
    fs::rename(d.path().join("a.txt"), d.path().join("b.txt")).unwrap();
    assert!(wait_for(&w, "b.txt"), "a rename");
    fs::remove_file(d.path().join("b.txt")).unwrap();
    assert!(wait_for(&w, "b.txt"), "a delete");
    // Drain, then an ignored file must not show, and the index must.
    while !w.queue.take(Duration::from_millis(300)).paths.is_empty() {}
    fs::write(d.path().join("ignored.txt"), "x").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let b = w.queue.take(Duration::from_millis(100));
    assert!(!b.paths.iter().any(|p| p.ends_with("ignored.txt")), "{b:?}");
    fs::write(d.path().join("c.txt"), "c").unwrap();
    assert!(
        Command::new("git")
            .args(["add", "c.txt"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(d.path())
            .status()
            .unwrap()
            .success()
    );
    assert!(wait_for(&w, "index"), "the Git index");
}

#[test]
fn a_burst_gives_one_settled_batch() {
    let q = CoalescingQueue::new(100);
    let q2 = q.clone();
    let t = std::thread::spawn(move || {
        for i in 0..20 {
            q2.push(PathBuf::from(format!("f{}", i % 5)));
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let start = Instant::now();
    let b = q.take_settled(
        Duration::from_millis(200),
        Duration::from_secs(5),
        Duration::from_secs(5),
    );
    t.join().unwrap();
    assert_eq!(b.paths.len(), 5, "the whole burst in one batch");
    assert!(
        start.elapsed() >= Duration::from_millis(400),
        "it waited for the burst to settle"
    );
    assert!(q.take(Duration::from_millis(10)).paths.is_empty());
}

#[test]
fn a_steady_stream_still_refreshes_after_max_wait() {
    let q = CoalescingQueue::new(100);
    let q2 = q.clone();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let t = std::thread::spawn(move || {
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            q2.push(PathBuf::from("x"));
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let start = Instant::now();
    let b = q.take_settled(
        Duration::from_millis(200),
        Duration::from_millis(500),
        Duration::from_secs(5),
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t.join().unwrap();
    assert_eq!(b.paths, vec![PathBuf::from("x")]);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn an_idle_queue_asks_for_a_periodic_reconcile() {
    let q = CoalescingQueue::new(10);
    let b = q.take_settled(
        Duration::from_millis(50),
        Duration::from_secs(1),
        Duration::from_millis(100),
    );
    assert!(b.overflow && b.paths.is_empty());
    assert!(
        b.idle,
        "an idle reconcile says so, to tell it from a lost event"
    );
}

#[test]
fn a_full_queue_is_an_overflow_that_is_not_idle() {
    let q = CoalescingQueue::new(2);
    for i in 0..5 {
        q.push(PathBuf::from(format!("f{i}")));
    }
    let b = q.take_settled(
        Duration::from_millis(20),
        Duration::from_secs(1),
        Duration::from_secs(5),
    );
    assert!(b.overflow, "events were dropped");
    assert!(
        !b.idle,
        "a lost event must not look like the calm reconcile"
    );
}

#[test]
fn reading_the_files_and_the_index_is_not_a_change() {
    use std::io::Read;
    let d = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(d.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .status()
                .unwrap()
                .success()
        );
    };
    run(&["init", "-q"]);
    fs::write(d.path().join("a.txt"), "one\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "first"]);
    let w = LiveWatcher::repository(d.path(), 1000).unwrap();
    // The watcher is installed, and what the commit left is taken away.
    std::thread::sleep(Duration::from_millis(400));
    let _ = w.queue.take(Duration::from_millis(100));
    // A refresh reads the worktree files and the index, as the scan of the app does.
    for _ in 0..5 {
        let mut text = String::new();
        fs::File::open(d.path().join("a.txt"))
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        let mut index = Vec::new();
        fs::File::open(d.path().join(".git/index"))
            .unwrap()
            .read_to_end(&mut index)
            .unwrap();
    }
    let b = w.queue.take(Duration::from_millis(500));
    assert!(
        b.paths.is_empty() && !b.overflow,
        "a read must not queue a path: {:?}",
        b.paths
    );
    // A write is still a change.
    fs::write(d.path().join("a.txt"), "two\n").unwrap();
    assert!(wait_for(&w, "a.txt"), "a write is still seen");
}

/// #541: two folders are watched with everything in them, ignored or not.
#[test]
fn two_folders_are_watched_on_both_sides() {
    let d = tempfile::tempdir().unwrap();
    let top = d.path().canonicalize().unwrap();
    let (base, head) = (top.join("base"), top.join("head"));
    fs::create_dir_all(base.join("sub")).unwrap();
    fs::create_dir(&head).unwrap();
    fs::write(base.join(".gitignore"), "ignored.txt\n").unwrap();
    let w = LiveWatcher::folders(&base, &head, 1000).unwrap();
    fs::write(base.join("sub/ignored.txt"), "1").unwrap();
    assert!(wait_for(&w, "ignored.txt"));
    fs::write(head.join("new.txt"), "1").unwrap();
    assert!(wait_for(&w, "new.txt"));
    // A folder in the other one, and a folder with itself.
    for (l, r) in [(&top, &head), (&head, &top), (&head, &head)] {
        let w = LiveWatcher::folders(l, r, 1000).unwrap();
        fs::write(head.join("again.txt"), "1").unwrap();
        assert!(wait_for(&w, "again.txt"));
    }
}

/// Make a link to a folder: a junction on Windows, which needs no right.
fn link_folder(to: &std::path::Path, at: &std::path::Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    assert!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([at, to])
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn a_change_behind_a_link_in_a_folder_is_not_seen() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = (d.path().join("base"), d.path().join("head"));
    let outside = d.path().join("outside");
    for folder in [&base, &head, &outside] {
        fs::create_dir(folder).unwrap();
    }
    link_folder(&outside, &base.join("link"));
    let w = LiveWatcher::folders(&base, &head, 1000).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let _ = w.queue.take(Duration::from_millis(100));
    fs::write(outside.join("secret.txt"), "1").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let b = w.queue.take(Duration::from_millis(100));
    assert!(b.paths.is_empty() && !b.overflow, "{b:?}");
    fs::write(base.join("seen.txt"), "1").unwrap();
    assert!(wait_for(&w, "seen.txt"));
}

#[test]
fn a_change_behind_a_link_in_a_repository_is_not_seen() {
    let d = tempfile::tempdir().unwrap();
    let (repo, outside) = (d.path().join("repo"), d.path().join("outside"));
    for folder in [&repo, &outside] {
        fs::create_dir(folder).unwrap();
    }
    link_folder(&outside, &repo.join("link"));
    let w = LiveWatcher::repository(&repo, 1000).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let _ = w.queue.take(Duration::from_millis(100));
    fs::write(outside.join("secret.txt"), "1").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let b = w.queue.take(Duration::from_millis(100));
    assert!(b.paths.is_empty() && !b.overflow, "{b:?}");
    fs::write(repo.join("seen.txt"), "1").unwrap();
    assert!(wait_for(&w, "seen.txt"));
}

#[test]
fn two_worktrees_are_watched_with_the_rules_of_each() {
    let d = tempfile::tempdir().unwrap();
    let top = d.path().canonicalize().unwrap();
    let (main, beside) = (top.join("main"), top.join("beside"));
    // A worktree in an ignored folder of the main one is seen all the same.
    let inside = main.join("trees/topic");
    for folder in [&beside, &inside] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(main.join(".gitignore"), "trees\n").unwrap();
    fs::write(beside.join(".gitignore"), "skipped.txt\n").unwrap();
    let w = LiveWatcher::worktrees(&[&main, &beside], 1000).unwrap();
    fs::write(beside.join("skipped.txt"), "x").unwrap();
    fs::write(inside.join("skipped.txt"), "x").unwrap();
    fs::write(beside.join("seen.txt"), "x").unwrap();
    let mut seen = Vec::new();
    while !seen.iter().any(|p: &PathBuf| p.ends_with("seen.txt")) {
        let batch = w.queue.take(Duration::from_secs(5));
        assert!(!batch.paths.is_empty(), "no event came");
        seen.extend(batch.paths);
    }
    assert!(!seen.iter().any(|p| p.ends_with("skipped.txt")), "{seen:?}");
    let w = LiveWatcher::worktrees(&[&main, &inside], 1000).unwrap();
    fs::write(inside.join("topic.txt"), "x").unwrap();
    assert!(wait_for(&w, "topic.txt"));
}
