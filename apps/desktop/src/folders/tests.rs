use super::*;
use diffy_comparison::profile::Whitespace;
use std::cell::{Cell, RefCell};
use std::fs;

/// Two folders, `base` and `head`, in one temporary folder.
struct Trees {
    dir: tempfile::TempDir,
}

impl Trees {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("base")).unwrap();
        fs::create_dir(dir.path().join("head")).unwrap();
        Self { dir }
    }

    fn root(&self, side: &str) -> PathBuf {
        self.dir.path().join(side).canonicalize().unwrap()
    }

    fn write(&self, path: &str, text: &str) -> &Self {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }

    fn compare(&self, options: Options) -> Outcome {
        compare_folders(
            (&self.root("base"), &self.root("head")),
            options,
            1000,
            None,
            &|| true,
            &mut |_| {},
        )
        .unwrap()
        .unwrap()
    }

    fn open(&self) -> Arc<FolderComparison> {
        FolderComparison::new(&self.root("base"), &self.root("head")).unwrap()
    }
}

fn statuses(outcome: &Outcome) -> Vec<(&str, Status)> {
    outcome
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.status))
        .collect()
}

fn view(whitespace: Whitespace) -> Options {
    Options {
        view: whitespace.into(),
        ..Options::default()
    }
}

fn all() -> ListInput {
    ListInput {
        search: String::new(),
        show_generated: true,
        generated_globs: Vec::new(),
        status: None,
        reviewed: None,
    }
}

#[test]
fn two_new_folders_have_the_options_of_the_settings() {
    let (before, after) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    crate::ipc::set_start_view(ViewOptions {
        whitespace: diffy_comparison::profile::Whitespace::Trailing,
        ignore_cr: true,
        ignore_blank_lines: false,
    });
    let folder = FolderComparison::new(before.path(), after.path()).unwrap();
    let shown = nothing_of(&folder);
    assert_eq!((shown.whitespace, shown.ignore_cr), ("trailing", true));
}

#[test]
fn the_union_has_a_status_for_each_file_and_the_folders_do_not_change() {
    let t = Trees::new();
    t.write("base/same.txt", "1\n")
        .write("head/same.txt", "1\n")
        .write("base/sub/changed.txt", "1\n")
        .write("head/sub/changed.txt", "2\n")
        .write("base/old.txt", "")
        .write("head/žluť/new.txt", "");
    fs::create_dir(t.root("base").join("void")).unwrap();
    let before = fs::metadata(t.root("base").join("same.txt")).unwrap();
    let outcome = t.compare(Options::default());
    assert_eq!(
        statuses(&outcome),
        [
            ("old.txt", Status::Deleted),
            ("same.txt", Status::Identical),
            ("sub/changed.txt", Status::Modified),
            ("žluť/new.txt", Status::Added),
        ]
    );
    assert_eq!(
        outcome.folders,
        [EmptyFolder {
            path: "void".into(),
            status: Status::Deleted
        }]
    );
    assert!(outcome.problems.is_empty());
    let after = fs::metadata(t.root("base").join("same.txt")).unwrap();
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
}

#[test]
fn two_empty_folders_have_no_files() {
    let outcome = Trees::new().compare(Options::default());
    assert!(outcome.files.is_empty() && outcome.folders.is_empty());
}

#[test]
fn a_file_on_one_side_that_is_a_folder_on_the_other_shows_both() {
    let t = Trees::new();
    t.write("base/x", "file").write("head/x/inner", "");
    for gitignore in [false, true] {
        let outcome = t.compare(Options {
            gitignore,
            ..Options::default()
        });
        assert_eq!(
            statuses(&outcome),
            [("x", Status::Deleted), ("x/inner", Status::Added)]
        );
        assert!(outcome.folders.is_empty());
    }
}

/// C-04: the options may hide a difference, and the list still says that the
/// bytes differ.
#[test]
fn a_file_that_the_view_options_make_equal_is_not_identical() {
    let t = Trees::new();
    t.write("base/space", "a b\n")
        .write("head/space", "a  b\n")
        .write("base/real", "a\n")
        .write("head/real", "b\n")
        .write("base/binary", "a\0 b\n")
        .write("head/binary", "a\0  b\n")
        .write("base/same", "a\n")
        .write("head/same", "a\n");
    let exact = t.compare(Options::default());
    assert!(
        exact
            .files
            .iter()
            .all(|f| f.path == "same" || f.status == Status::Modified)
    );
    let amount = t.compare(view(Whitespace::Amount));
    assert_eq!(
        statuses(&amount),
        [
            ("binary", Status::Modified),
            ("real", Status::Modified),
            ("same", Status::Identical),
            ("space", Status::Equivalent),
        ]
    );
    assert!(amount.notes["space"].contains("The bytes differ"));
}

/// The list and the diff view must agree: a file is equal here only when the view
/// marks no change in it.
#[test]
fn the_list_and_the_view_agree_on_what_is_equal() {
    let texts = [
        "a\n\n",
        "\na\n",
        "a\n",
        "a",
        "a\r\n",
        " a\n\n\n",
        "x\n\ny\n",
        "\nx\ny\n",
        "a\n\u{a0}\n",
        "a\n\u{a0}",
        "a\n ",
    ];
    for whitespace in [
        Whitespace::Exact,
        Whitespace::Trailing,
        Whitespace::Amount,
        Whitespace::All,
    ] {
        for flags in 0..4 {
            let view = ViewOptions {
                whitespace,
                ignore_cr: flags & 1 != 0,
                ignore_blank_lines: flags & 2 != 0,
            };
            for (base, head) in texts.iter().flat_map(|b| texts.map(|h| (*b, h))) {
                let input = crate::ipc::CompareInput {
                    base: base.into(),
                    head: head.into(),
                };
                let shown = crate::ipc::compare_view(input, view).unwrap();
                assert_eq!(
                    equal_in_view(base.as_bytes(), head.as_bytes(), view),
                    shown.hunks.iter().all(|h| h.ignored),
                    "{base:?} {head:?} {view:?}"
                );
            }
        }
    }
}

/// The view shows the same text for both, so "modified" alone would send the
/// person to a diff with nothing in it.
#[test]
fn a_file_that_differs_only_in_its_encoding_is_equal_with_other_bytes() {
    let t = Trees::new();
    t.write("base/bom", "a\n").write("head/bom", "\u{feff}a\n");
    assert_eq!(
        statuses(&t.compare(Options::default())),
        [("bom", Status::Equivalent)]
    );
}

#[test]
fn line_ends_and_blank_lines_follow_their_options() {
    let t = Trees::new();
    t.write("base/cr", "a\r\nb\r\n")
        .write("head/cr", "a\nb\n")
        .write("base/blank", "a\n\n\nb\n")
        .write("head/blank", "a\nb\n");
    let with = |ignore_cr, ignore_blank_lines| {
        let outcome = t.compare(Options {
            view: ViewOptions {
                ignore_cr,
                ignore_blank_lines,
                ..ViewOptions::default()
            },
            ..Options::default()
        });
        (outcome.files[0].status, outcome.files[1].status)
    };
    assert_eq!(with(false, false), (Status::Modified, Status::Modified));
    assert_eq!(with(true, false), (Status::Modified, Status::Equivalent));
    assert_eq!(with(false, true), (Status::Equivalent, Status::Modified));
}

#[test]
fn a_file_that_one_side_ignores_is_not_called_added() {
    let t = Trees::new();
    // Only the base folder has rules. Both sides have the log and the build.
    t.write("base/.gitignore", "*.log\nbuild/\n")
        .write("base/a.log", "1")
        .write("head/a.log", "1")
        .write("base/build/out", "1")
        .write("head/build/out", "2")
        .write("base/only.log", "");
    let on = Options {
        gitignore: true,
        ..Options::default()
    };
    assert_eq!(
        statuses(&t.compare(on)),
        [
            (".gitignore", Status::Deleted),
            ("a.log", Status::Identical),
            ("build/out", Status::Modified),
        ]
    );
    // With the rules off every file is there.
    assert_eq!(t.compare(Options::default()).files.len(), 4);
    // With the same rules on both sides the files are left out.
    t.write("head/.gitignore", "*.log\nbuild/\n");
    let both = t.compare(on);
    assert_eq!(statuses(&both), [(".gitignore", Status::Identical)]);
}

#[test]
fn a_cancel_gives_no_result_and_a_large_folder_is_an_error() {
    let t = Trees::new();
    for i in 0..4 {
        t.write(&format!("base/{i}"), "")
            .write(&format!("head/{i}"), "");
    }
    let roots = (t.root("base"), t.root("head"));
    let roots = (roots.0.as_path(), roots.1.as_path());
    let seen = RefCell::new(Vec::new());
    // Stop at each step: in the first scan, in the second and in the comparison.
    for stop_after in [1, 5, 12] {
        let asked = Cell::new(0);
        let result = compare_folders(
            roots,
            Options::default(),
            10,
            None,
            &|| {
                asked.set(asked.get() + 1);
                asked.get() < stop_after
            },
            &mut |s| seen.borrow_mut().push(s),
        );
        assert!(result.unwrap().is_none(), "{stop_after}");
    }
    assert!(seen.borrow().contains(&State::Listing(5)));
    assert!(seen.borrow().contains(&State::Comparing(0, 4)));
    let err =
        compare_folders(roots, Options::default(), 3, None, &|| true, &mut |_| {}).unwrap_err();
    assert!(err.contains("more than 3 entries"), "{err}");
}

/// The look for ignored files reads the disk for each one, so it can be long.
#[test]
fn a_stop_ends_the_look_for_ignored_files() {
    let t = Trees::new();
    t.write("base/x", "").write("base/y", "");
    let look = |limit| {
        let one = |name: &str| {
            let file = SideFile {
                path: name.into(),
                kind: Kind::File,
            };
            (name.to_owned(), file)
        };
        let asked = Cell::new(0);
        find_ignored(
            &mut pair([one("x"), one("y")], [], false),
            (&t.root("base"), &t.root("head")),
            &mut Default::default(),
            &mut Vec::new(),
            &|| {
                asked.set(asked.get() + 1);
                asked.get() <= limit
            },
        )
    };
    assert!(!look(1));
    assert!(look(2));
}

#[test]
fn a_missing_folder_is_an_error_that_names_it() {
    let t = Trees::new();
    let missing = t.dir.path().join("missing");
    let err = FolderComparison::new(&t.root("base"), &missing)
        .err()
        .unwrap();
    assert!(err.contains("missing"), "{err}");
    // A folder that goes away after the open fails the run, with the reason.
    let folder = t.open();
    fs::remove_dir(t.root("head")).unwrap();
    folder.run(folder.begin(), &|| {});
    let dto = listing_of(&folder, &all()).unwrap();
    assert_eq!(dto.state.kind, "failed");
    crate::shown::assert_shown(&dto);
    assert!(dto.state.message.unwrap().contains("head"));
}

#[test]
fn the_listing_filters_files_and_empty_folders_and_counts_the_hidden() {
    let t = Trees::new();
    t.write("base/a.txt", "1")
        .write("head/a.txt", "2")
        .write("base/Cargo.lock", "")
        .write("head/Cargo.lock", "");
    fs::create_dir(t.root("head").join("void")).unwrap();
    let folder = t.open();
    folder.run(folder.begin(), &|| {});
    let list = |change: &dyn Fn(&mut ListInput)| {
        let mut input = all();
        change(&mut input);
        let dto = listing_of(&folder, &input).unwrap();
        let mut names: Vec<String> = dto.listing.files.into_iter().map(|f| f.path).collect();
        names.extend(dto.folders.into_iter().map(|f| f.path + "/"));
        (names.join(" "), dto.listing.hidden, dto.listing.total)
    };
    assert_eq!(list(&|_| {}), ("Cargo.lock a.txt void/".into(), 0, 2));
    assert_eq!(
        list(&|i| i.show_generated = false),
        ("a.txt void/".into(), 1, 2)
    );
    assert_eq!(list(&|i| i.search = "VO".into()), ("void/".into(), 2, 2));
    assert_eq!(
        list(&|i| i.status = Some("identical".into())),
        ("Cargo.lock".into(), 1, 2)
    );
    assert_eq!(
        list(&|i| i.status = Some("added".into())),
        ("void/".into(), 2, 2)
    );
    let bad = ListInput {
        status: Some("nonsense".into()),
        ..all()
    };
    assert!(listing_of(&folder, &bad).is_err());
}

#[test]
fn an_older_run_changes_nothing_after_a_stop_or_a_newer_run() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "1");
    let folder = t.open();
    let (old, ..) = folder.begin();
    let (new, ..) = folder.begin();
    assert!(!folder.store(old, State::Done, Some(Outcome::default())));
    assert!(folder.store(new, State::Comparing(1, 2), None));
    folder.stop();
    assert!(!folder.store(new, State::Done, None));
    assert_eq!(listing_of(&folder, &all()).unwrap().state.kind, "stopped");
    // Compare again gives the result, and a stop then changes nothing.
    folder.run(folder.begin(), &|| {});
    folder.stop();
    let dto = listing_of(&folder, &all()).unwrap();
    assert_eq!((dto.state.kind, dto.listing.total), ("done", 1));
}

#[test]
fn a_change_of_the_options_or_the_sides_is_used_by_the_next_run() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/b", "1");
    let folder = t.open();
    assert!(!folder.change(|_| {}));
    assert!(folder.change(|o| o.view.whitespace = Whitespace::All));
    assert!(folder.change(|o| o.gitignore = true));
    folder.swap();
    assert_eq!(folder.roots(), (t.root("head"), t.root("base")));
    folder.run(folder.begin(), &|| {});
    let dto = listing_of(&folder, &all()).unwrap();
    assert_eq!((dto.whitespace, dto.gitignore), ("all", true));
    assert_eq!(dto.listing.files[0].status, "added");
    assert_eq!(dto.listing.files[1].status, "deleted");
}

/// The whole path on the mock runtime: open, the thread, the event and the list.
#[test]
fn an_open_compares_on_a_thread_and_tells_the_page_and_a_closed_tab_stops() {
    use tauri::Listener;
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let app = tauri::test::mock_app();
    app.manage(Open::default());
    app.manage(crate::ipc::Repository::default());
    app.manage(Tabs::default());
    let (send, told) = std::sync::mpsc::channel();
    app.listen("diffy-folder-changed", move |_| {
        let _ = send.send(());
    });
    assert_eq!(open(app.handle(), t.open()), Ok(true));
    let folder = app.state::<Tabs>().active_folder().unwrap();
    let kind = || listing_of(&folder, &all()).unwrap().state.kind;
    while kind() != "done" {
        told.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    assert_eq!(
        listing_of(&folder, &all()).unwrap().listing.files[0].status,
        "modified"
    );
    // The same folders select the tab, and are compared again.
    assert_eq!(open(app.handle(), t.open()), Ok(false));
    let (mine, ..) = folder.begin();
    let tabs = app.state::<Tabs>();
    let repository = app.state::<crate::ipc::Repository>();
    let id = tabs.shape().unwrap().0;
    let list = tabs.close(&repository.0, &app.state::<Open>(), id).unwrap();
    assert_eq!(list.tabs[0].title, "New tab");
    assert!(tabs.active_folder().is_none() && !folder.is_current(mine));
    // What replaces the folders in the active tab ends their comparison too.
    assert_eq!(open(app.handle(), t.open()), Ok(true));
    let folder = tabs.active_folder().unwrap();
    let (mine_too, ..) = folder.begin();
    tabs.close_active_folder();
    assert!(tabs.active_folder().is_none());
    assert!(!folder.is_current(mine_too));
}

/// A restored session had one file open, with its encodings (#541). The list names it
/// until a file is open. After that the person chooses.
#[test]
fn the_file_of_a_restored_session_waits_until_a_file_is_open() {
    let t = Trees::new();
    for name in ["a", "b"] {
        fs::write(t.root("base").join(name), b"caf\xE9\n").unwrap();
        t.write(&format!("head/{name}"), "cafe\n");
    }
    let restored = || {
        let file = RestoredFile {
            path: "a".into(),
            line: 7,
            encodings: ["windows-1252".into(), String::new()],
        };
        let (base, head) = (t.root("base"), t.root("head"));
        let folder = FolderComparison::with(&base, &head, Options::default(), Some(file));
        let folder = folder.unwrap();
        folder.run(folder.begin(), &|| {});
        folder
    };
    let (open, opens) = (Open::default(), FileOpens::default());
    let show = |folder: &FolderComparison, path| {
        open_file_in(folder, &open, &opens, opens.start(), path, || false).unwrap()
    };
    let waiting = |folder: &FolderComparison| {
        let file = listing_of(folder, &all()).unwrap().restored;
        file.map(|f| (f.path, f.line))
    };
    let folder = restored();
    assert_eq!(waiting(&folder), Some(("a".to_owned(), 7)));
    assert_eq!(show(&folder, "a").base, "caf\u{e9}\n");
    assert_eq!(waiting(&folder), None);
    assert_ne!(show(&folder, "a").base, "caf\u{e9}\n");
    // The person opened another file first, or the file cannot be opened.
    let folder = restored();
    show(&folder, "b");
    assert_eq!(waiting(&folder), None);
    let folder = restored();
    assert!(open_file_in(&folder, &open, &opens, opens.start(), "gone", || false).is_err());
    assert_eq!(waiting(&folder), None);
    // An open that a newer one replaced did not use them.
    let folder = restored();
    assert!(open_file_in(&folder, &open, &opens, opens.start(), "a", || true).is_err());
    assert_eq!(waiting(&folder), Some(("a".to_owned(), 7)));
    swap_with_open(&folder, &open).unwrap();
    folder.run(folder.begin(), &|| {});
    assert_eq!(show(&folder, "a").head, "caf\u{e9}\n");
}

/// On Windows, a swap gives a pair the name of the other side. The open file keeps
/// the name that it was opened with.
#[test]
fn a_file_is_found_by_both_names_of_a_pair_that_differ_in_case() {
    let t = Trees::new();
    t.write("base/a.txt", "1").write("head/a.txt", "2");
    let folder = t.open();
    folder.run(folder.begin(), &|| {});
    {
        let mut inner = folder.lock();
        let outcome = Arc::get_mut(&mut inner.outcome).unwrap();
        outcome.pairs[0].renamed_from = Some("A.txt".into());
        inner.restored = Some(RestoredFile {
            path: "A.txt".into(),
            line: 1,
            encodings: Default::default(),
        });
    }
    // The page marks the row of the file of a restored session by this path.
    let restored = listing_of(&folder, &all()).unwrap().restored.unwrap();
    assert_eq!(restored.path, "a.txt");
    assert_eq!(folder.listed_path("A.txt").as_deref(), Some("a.txt"));
    assert_eq!(folder.listed_path("a.txt").as_deref(), Some("a.txt"));
    assert_eq!(folder.listed_path("gone.txt"), None);
    assert_eq!(folder.listed("A.txt").unwrap().pair.path, "a.txt");
    assert!(folder.listed("gone.txt").is_err());
}

/// Pasted text can end after another tab became the active one. It then closes the
/// folders that it replaced, and not those of the new tab.
#[test]
fn the_replaced_folders_are_closed_in_their_own_tab() {
    let (one, two) = (Trees::new(), Trees::new());
    let tabs = Tabs::default();
    let (repository, session) = (Mutex::new(None), Open::default());
    let (replaced, newer) = (one.open(), two.open());
    for folder in [&replaced, &newer] {
        let opened = tabs.open_folder_in_tab(&repository, &session, folder.clone());
        assert_eq!(opened, Ok(true));
    }
    let (old_run, ..) = replaced.begin();
    let (new_run, ..) = newer.begin();
    assert!(!tabs.close_folder(&replaced), "its tab is not active");
    assert!(!replaced.is_current(old_run));
    assert!(newer.is_current(new_run));
    assert!(Arc::ptr_eq(&tabs.active_folder().unwrap(), &newer));
    let titles: Vec<String> = tabs
        .list(&repository, &session)
        .unwrap()
        .tabs
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, ["New tab", "base \u{2194} head"]);
    assert!(tabs.close_folder(&newer));
}

/// A stop directly after the start: the thread may not have begun yet.
#[test]
fn a_stop_at_once_is_not_lost() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "1");
    let app = tauri::test::mock_app();
    app.manage(Tabs::default());
    let folder = t.open();
    start(app.handle(), folder.clone());
    folder.stop();
    let state = || listing_of(&folder, &all()).unwrap().state.kind;
    let at_stop = state();
    // The thread keeps the comparison as long as it runs.
    while Arc::strong_count(&folder) > 1 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state(), at_stop);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn links_are_compared_by_their_target_and_never_followed() {
        let t = Trees::new();
        t.write("secret", "1")
            .write("base/file", "1")
            .write("outside/f", "1")
            .write("head/dir/f", "1");
        let (base, head) = (t.root("base"), t.root("head"));
        symlink("one", base.join("same")).unwrap();
        symlink("one", head.join("same")).unwrap();
        symlink("one", base.join("moved")).unwrap();
        symlink("two", head.join("moved")).unwrap();
        // The link leads to equal bytes, and it is still not the file.
        symlink(t.dir.path().join("secret"), head.join("file")).unwrap();
        // A folder that is a link on the base side does not lend its files.
        symlink(t.dir.path().join("outside"), base.join("dir")).unwrap();
        for gitignore in [false, true] {
            let outcome = t.compare(Options {
                gitignore,
                ..Options::default()
            });
            assert_eq!(
                statuses(&outcome),
                [
                    ("dir", Status::Deleted),
                    ("dir/f", Status::Added),
                    ("file", Status::Modified),
                    ("moved", Status::Modified),
                    ("same", Status::Identical),
                ]
            );
        }
    }

    #[test]
    fn what_cannot_be_read_is_never_called_added_or_identical() {
        let t = Trees::new();
        t.write("base/locked/f", "1")
            .write("head/locked/f", "1")
            .write("base/shut", "1")
            .write("head/shut", "2");
        for side in ["base", "head"] {
            let pipe = t.root(side).join("pipe");
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(pipe)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let locked = t.root("base").join("locked");
        let shut = t.root("base").join("shut");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads everything, so only the pipe is left to check then.
        let is_root = fs::read_dir(&locked).is_ok();
        let outcome = t.compare(Options::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(statuses(&outcome).contains(&("pipe", Status::Unreadable)));
        if is_root {
            return;
        }
        assert_eq!(
            statuses(&outcome),
            [
                ("locked/f", Status::Unreadable),
                ("pipe", Status::Unreadable),
                // The same size: only a read tells, and it is refused.
                ("shut", Status::Unreadable),
            ]
        );
        assert_eq!(outcome.problems.len(), 3);
    }

    /// The rules of one side hide a folder that cannot be read, so the scan never
    /// looked in it. What the other side has there can still be on both.
    #[test]
    fn an_ignored_folder_that_cannot_be_read_does_not_make_a_file_added() {
        let t = Trees::new();
        t.write("base/.gitignore", "build/\n")
            .write("base/build/app", "1")
            .write("head/build/app", "1");
        fs::create_dir(t.root("head").join("build/empty")).unwrap();
        let build = t.root("base").join("build");
        fs::set_permissions(&build, fs::Permissions::from_mode(0o000)).unwrap();
        let is_root = fs::read_dir(&build).is_ok();
        let outcome = t.compare(Options {
            gitignore: true,
            ..Options::default()
        });
        fs::set_permissions(&build, fs::Permissions::from_mode(0o755)).unwrap();
        if is_root {
            return;
        }
        assert_eq!(
            statuses(&outcome),
            [
                (".gitignore", Status::Deleted),
                ("build/app", Status::Unreadable)
            ]
        );
        assert_eq!(outcome.folders[0].status, Status::Unreadable);
        assert!(!outcome.problems.is_empty());
    }

    #[test]
    fn an_empty_folder_below_one_that_cannot_be_read_is_not_called_added() {
        let t = Trees::new();
        fs::create_dir(t.root("base").join("locked")).unwrap();
        fs::create_dir_all(t.root("head").join("locked/sub/deep")).unwrap();
        let locked = t.root("base").join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let is_root = fs::read_dir(&locked).is_ok();
        let outcome = t.compare(Options::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if is_root {
            return;
        }
        assert_eq!(
            outcome.folders,
            [EmptyFolder {
                path: "locked/sub/deep".into(),
                status: Status::Unreadable
            }]
        );
    }

    #[test]
    fn a_name_that_looks_like_an_escape_is_not_the_name_with_that_byte() {
        let t = Trees::new();
        fs::write(t.root("base").join("n\\xfe"), "").unwrap();
        fs::write(
            t.root("base").join(std::ffi::OsStr::from_bytes(b"n\xfe")),
            "",
        )
        .unwrap();
        assert_eq!(t.compare(Options::default()).files.len(), 2);
    }

    /// #644: the target of a link is not compared with the bytes of a file.
    #[test]
    fn a_binary_file_against_a_link_says_nothing_about_equal_bytes() {
        let t = Trees::new();
        t.write("base/a", "\0").write("head/b", "\0");
        symlink("target", t.root("head").join("a")).unwrap();
        symlink("target", t.root("base").join("b")).unwrap();
        let folder = compared(&t, Options::default());
        for path in ["a", "b"] {
            let c = open_file(&folder, &Open::default(), path).unwrap();
            let notice = "This is a binary file, so it has no text to show.";
            assert_eq!(c.notice.as_deref(), Some(notice), "{path}");
        }
    }

    #[test]
    fn a_chosen_folder_that_becomes_a_link_is_not_compared() {
        let t = Trees::new();
        t.write("other/secret", "1");
        let folder = t.open();
        fs::remove_dir(t.root("head")).unwrap();
        symlink(t.dir.path().join("other"), t.dir.path().join("head")).unwrap();
        folder.run(folder.begin(), &|| {});
        let dto = listing_of(&folder, &all()).unwrap();
        assert_eq!((dto.state.kind, dto.listing.total), ("failed", 0));
    }

    /// A folder name can have the character that a key would use between two paths.
    #[test]
    fn two_pairs_of_folders_never_share_a_tab() {
        let t = Trees::new();
        fs::create_dir(t.dir.path().join("a")).unwrap();
        let top = t.dir.path().canonicalize().unwrap();
        // "<top>/a|<top>/b" is a path too.
        let odd = PathBuf::from(format!("{0}/a|{0}/b", top.display()));
        fs::create_dir_all(&odd).unwrap();
        let pair = |l: &Path, r: &Path| FolderComparison::new(l, r).unwrap();
        let tabs = Tabs::default();
        let open = |f| tabs.open_folder_in_tab(&Mutex::new(None), &Open::default(), f);
        assert_eq!(open(pair(&odd, &top)), Ok(true));
        let other = PathBuf::from(format!("{0}/b|{0}", top.display()));
        fs::create_dir_all(&other).unwrap();
        assert_eq!(open(pair(&top.join("a"), &other)), Ok(true));
    }

    #[test]
    fn names_that_are_not_unicode_stay_apart() {
        let t = Trees::new();
        for (byte, text) in [(0xfe, "1"), (0xff, "2")] {
            let name = [b"n", [byte].as_slice()].concat();
            let name = std::ffi::OsStr::from_bytes(&name);
            fs::write(t.root("base").join(name), text).unwrap();
            fs::write(t.root("head").join(name), "1").unwrap();
        }
        assert_eq!(
            statuses(&t.compare(Options::default())),
            [("n\\xfe", Status::Identical), ("n\\xff", Status::Modified)]
        );
    }
}

/// Open a listed file as the page does.
fn open_file(folder: &FolderComparison, open: &Open, path: &str) -> Result<Comparison, String> {
    let opens = FileOpens::default();
    let mine = opens.start();
    open_file_in(folder, open, &opens, mine, path, || false)
}

fn compared(t: &Trees, options: Options) -> Arc<FolderComparison> {
    let folder = t.open();
    folder.change(|o| *o = options);
    folder.run(folder.begin(), &|| {});
    folder
}

/// #540: a pair opens with its text, also when one side has no file.
#[test]
fn a_listed_file_opens_against_the_other_side_or_an_empty_one() {
    let t = Trees::new();
    t.write("base/sub/a.txt", "1\n")
        .write("head/sub/a.txt", "2\n")
        .write("base/old.txt", "old\n")
        .write("head/new.txt", "new\n");
    let folder = compared(&t, Options::default());
    let open = Open::default();
    let c = open_file(&folder, &open, "sub/a.txt").unwrap();
    assert_eq!((c.base.as_str(), c.head.as_str()), ("1\n", "2\n"));
    assert_eq!((c.hunks.len(), c.notice), (1, None));
    let path = t.root("head").join("sub").join("a.txt");
    assert_eq!(c.sides[1].label, shown(&path.display().to_string()));
    // The encoding of a file can be selected.
    assert_eq!(c.sides[1].encoding_override.as_deref(), Some(""));

    let c = open_file(&folder, &open, "old.txt").unwrap();
    assert_eq!((c.base.as_str(), c.head.as_str()), ("old\n", ""));
    let path = t.root("head").join("old.txt");
    assert_eq!(
        c.sides[1].label,
        shown(&format!("No file: {}", path.display()))
    );
    assert_eq!(c.sides[1].encoding_override, None);
    let c = open_file(&folder, &open, "new.txt").unwrap();
    assert_eq!((c.base.as_str(), c.head.as_str()), ("", "new\n"));
    // Rust holds what the page shows, and it is not saved as two files.
    let kept = open.0.lock().unwrap().clone().unwrap();
    assert_eq!(kept.comparison().unwrap(), c);
    open_file(&folder, &open, "sub/a.txt").unwrap();
    assert!(
        open.0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .file_inputs()
            .is_none()
    );

    let e = open_file(&folder, &open, "other.txt").unwrap_err();
    assert_eq!(e, "other.txt is not in the list of the two folders");
}

#[test]
fn a_file_opens_with_the_view_options_of_the_folders() {
    let t = Trees::new();
    t.write("base/a", "x  y\n").write("head/a", "x y\n");
    let folder = compared(&t, view(Whitespace::Amount));
    let c = open_file(&folder, &Open::default(), "a").unwrap();
    assert_eq!((c.whitespace, c.hunks.len()), ("amount", 0));
    // Before the first select, the tab says what to do.
    let c = nothing_of(&folder);
    assert_eq!(c.whitespace, "amount");
    assert_eq!(c.notice.as_deref(), Some("Select a file in the list."));
}

/// #600: a repository with no open file must not show the sample text of the page.
#[test]
fn a_repository_says_what_to_do_before_the_first_select() {
    let app = tauri::test::mock_app();
    app.manage(Tabs::default());
    app.manage(Repository::default());
    let notice = || nothing_selected(app.handle()).map(|c| c.notice.unwrap());
    assert_eq!(notice(), None, "an empty tab keeps the sample");

    let d = tempfile::tempdir().unwrap();
    crate::testutil::init_with_a_txt(d.path(), "one\n", "first");
    let open = || {
        let state = crate::ipc::RepoState::open(d.path()).unwrap();
        *app.state::<Repository>().0.lock().unwrap() = Some(state);
    };
    open();
    assert_eq!(notice().as_deref(), Some("There are no changed files."));
    fs::write(d.path().join("a.txt"), "two\n").unwrap();
    open();
    assert_eq!(notice().as_deref(), Some("Select a file in the list."));
}

#[test]
fn a_file_opens_after_a_swap_with_its_sides_swapped() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let folder = compared(&t, Options::default());
    folder.swap();
    folder.run(folder.begin(), &|| {});
    let c = open_file(&folder, &Open::default(), "a").unwrap();
    assert_eq!((c.base.as_str(), c.head.as_str()), ("2", "1"));
}

/// #540: a binary file is named as one, and its bytes never show as text.
#[test]
fn a_binary_file_has_a_notice_and_no_text() {
    let t = Trees::new();
    t.write("base/both", "\0 1")
        .write("head/both", "\0 2")
        .write("base/same", "\0")
        .write("head/same", "\0")
        .write("base/one", "text")
        .write("head/one", "\0")
        .write("head/added", "\0");
    let binary = "This is a binary file, so it has no text to show.";
    let folder = compared(&t, Options::default());
    let open = Open::default();
    for (path, more) in [
        ("both", " The bytes of the two files are different."),
        ("same", " The bytes of the two files are equal."),
        ("one", " The bytes of the two files are different."),
        ("added", ""),
    ] {
        let c = open_file(&folder, &open, path).unwrap();
        assert_eq!(c.notice, Some(format!("{binary}{more}")), "{path}");
        assert_eq!((c.base + &c.head, c.hunks.len()), (String::new(), 0));
        // A later read, for example after a tab switch, shows the same.
        let mut kept = open.0.lock().unwrap().clone().unwrap();
        kept.swap();
        assert!(kept.comparison().unwrap().notice.is_some());
    }
}

/// A file in an old encoding, and UTF-16 with its mark, are text.
#[test]
fn text_in_another_encoding_is_not_binary() {
    let t = Trees::new();
    fs::write(t.root("base").join("latin"), b"caf\xe9\n").unwrap();
    fs::write(t.root("head").join("latin"), b"caf\xe8\n").unwrap();
    fs::write(t.root("head").join("wide"), b"\xff\xfea\0\n\0").unwrap();
    let folder = compared(&t, Options::default());
    let c = open_file(&folder, &Open::default(), "latin").unwrap();
    assert_eq!((c.notice, c.sides[0].first_error), (None, Some(3)));
    let c = open_file(&folder, &Open::default(), "wide").unwrap();
    assert_eq!((c.notice, c.head.as_str()), (None, "a\n"));
}

/// The list is older than the select: the file is read again, inside its folder.
#[test]
fn a_file_that_went_away_after_the_list_has_a_notice() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let folder = compared(&t, Options::default());
    fs::remove_file(t.root("head").join("a")).unwrap();
    let c = open_file(&folder, &Open::default(), "a").unwrap();
    let notice = c.notice.unwrap();
    assert!(
        notice.starts_with("This file cannot be shown: "),
        "{notice}"
    );
    assert!(c.base.is_empty());
}

/// #514: an open that a newer one or a swap replaced stores nothing.
#[test]
fn a_replaced_open_stores_nothing() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let folder = compared(&t, Options::default());
    let (open, opens) = (Open::default(), FileOpens::default());
    let older = opens.start();
    let newer = opens.start();
    let e = open_file_in(&folder, &open, &opens, older, "a", || false).unwrap_err();
    assert_eq!(e, SUPERSEDED);
    // The swap comes after the open looked the file up.
    let looks = Cell::new(0);
    let swapped = || {
        looks.set(looks.get() + 1);
        if looks.get() == 2 {
            folder.swap();
        }
        false
    };
    let e = open_file_in(&folder, &open, &opens, newer, "a", swapped).unwrap_err();
    assert_eq!(e, SUPERSEDED);
    assert!(open.0.lock().unwrap().is_none());
}

#[cfg(unix)]
mod opened_on_unix {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_link_shows_where_it_points_and_is_not_followed() {
        let t = Trees::new();
        t.write("secret", "secret").write("base/mixed", "text");
        symlink("one", t.root("base").join("link")).unwrap();
        symlink("two", t.root("head").join("link")).unwrap();
        symlink(t.dir.path().join("secret"), t.root("head").join("mixed")).unwrap();
        let folder = compared(&t, Options::default());
        let c = open_file(&folder, &Open::default(), "link").unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("one", "two"));
        assert!(c.sides[0].label.starts_with("Symbolic link: "));
        let c = open_file(&folder, &Open::default(), "mixed").unwrap();
        assert_eq!(c.base, "text");
        assert_eq!(c.head, t.dir.path().join("secret").display().to_string());
        // A file that becomes a link after the list is not followed either.
        t.write("base/late", "1").write("head/late", "2");
        let folder = compared(&t, Options::default());
        let late = t.root("head").join("late");
        fs::remove_file(&late).unwrap();
        symlink(t.dir.path().join("secret"), &late).unwrap();
        let c = open_file(&folder, &Open::default(), "late").unwrap();
        assert!(c.head.is_empty() && c.notice.is_some());
    }

    #[test]
    fn a_pipe_has_the_reason_of_the_list() {
        let t = Trees::new();
        let pipe = t.root("base").join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        t.write("head/pipe", "1");
        let folder = compared(&t, Options::default());
        let c = open_file(&folder, &Open::default(), "pipe").unwrap();
        assert_eq!(
            c.notice.as_deref(),
            Some("Not compared: it is not a regular file, so it is not read")
        );
    }

    #[test]
    fn a_name_opens_by_its_text_in_the_list() {
        let t = Trees::new();
        for (name, text) in [(b"n\xfe".as_slice(), "byte"), (b"n\\xfe", "text")] {
            fs::write(t.root("head").join(std::ffi::OsStr::from_bytes(name)), text).unwrap();
        }
        let folder = compared(&t, Options::default());
        for (path, text) in [("n\\xfe", "byte"), ("n\\\\xfe", "text")] {
            let c = open_file(&folder, &Open::default(), path).unwrap();
            assert_eq!(c.head, text, "{path}");
        }
    }
}

fn listed_statuses(folder: &FolderComparison) -> Vec<(String, String)> {
    let files = listing_of(folder, &all()).unwrap().listing.files;
    files.into_iter().map(|f| (f.path, f.status)).collect()
}

fn text_of(open: &Open) -> (String, String) {
    let c = open.0.lock().unwrap().as_ref().unwrap().comparison();
    let c = c.unwrap();
    (c.base, c.head)
}

/// #541: a refresh reads the list and the open pair, and keeps the view.
#[test]
fn a_refresh_shows_what_changed_and_keeps_the_view() {
    let t = Trees::new();
    t.write("base/a", "1")
        .write("head/a", "2")
        .write("base/b", "1");
    let folder = compared(&t, Options::default());
    let open = Open::default();
    open_file(&folder, &open, "a").unwrap();
    let choose = |s: &mut Session| {
        s.set_whitespace(Whitespace::All);
        s.set_encoding(crate::ipc::Side::Right, "windows-1252")
    };
    choose(open.0.lock().unwrap().as_mut().unwrap()).unwrap();
    let refresh = || folder.refresh(&open, &|| false);
    assert_eq!(refresh(), Ok(Some(false)), "nothing changed");

    t.write("head/a", "3").write("head/c", "1");
    fs::remove_file(t.root("base").join("b")).unwrap();
    assert_eq!(refresh(), Ok(Some(true)));
    let list = |l: &[(&str, &str)]| -> Vec<(String, String)> {
        l.iter().map(|(p, s)| ((*p).into(), (*s).into())).collect()
    };
    assert_eq!(
        listed_statuses(&folder),
        list(&[("a", "modified"), ("c", "added")])
    );
    assert_eq!(text_of(&open), ("1".into(), "3".into()));
    let kept = open.0.lock().unwrap().clone().unwrap();
    assert_eq!(kept.whitespace(), Whitespace::All);
    assert_eq!(kept.encoding_labels().1, "windows-1252");
    assert_eq!(refresh(), Ok(Some(false)));

    // Only the open pair changed: the status in the list is the same.
    t.write("head/a", "4");
    assert_eq!(refresh(), Ok(Some(true)));
    // It becomes binary, and then the file goes away on both sides.
    t.write("head/a", "\0");
    assert_eq!(refresh(), Ok(Some(true)));
    assert!(
        open.0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap()
            .notice
            .is_some()
    );
    t.write("head/a", "5");
    assert_eq!(refresh(), Ok(Some(true)));
    fs::remove_file(t.root("base").join("a")).unwrap();
    fs::remove_file(t.root("head").join("a")).unwrap();
    assert_eq!(refresh(), Ok(Some(true)));
    assert_eq!(
        text_of(&open),
        ("1".into(), "5".into()),
        "it stays as it was"
    );
}

#[test]
fn a_refresh_after_a_swap_keeps_the_new_order() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let folder = compared(&t, Options::default());
    let open = Open::default();
    open_file(&folder, &open, "a").unwrap();
    swap_with_open(&folder, &open).unwrap();
    assert_eq!(text_of(&open), ("2".into(), "1".into()));
    folder.run(folder.begin(), &|| {});
    assert_eq!(folder.refresh(&open, &|| false), Ok(Some(false)));
    t.write("base/a", "3");
    assert_eq!(folder.refresh(&open, &|| false), Ok(Some(true)));
    assert_eq!(text_of(&open), ("2".into(), "3".into()));
}

#[test]
fn a_refresh_leaves_a_stop_an_error_and_a_cancel_as_they_are() {
    let t = Trees::new();
    t.write("base/a", "1");
    let folder = compared(&t, Options::default());
    let open = Open::default();
    // A cancel stores nothing.
    t.write("base/b", "1");
    let asked = Cell::new(0);
    let cancelled = || {
        asked.set(asked.get() + 1);
        asked.get() > 3
    };
    assert_eq!(folder.refresh(&open, &cancelled), Ok(None));
    assert_eq!(listed_statuses(&folder).len(), 1);
    // A folder that is gone is an error, and the last list stays.
    let away = t.dir.path().join("away");
    fs::rename(t.root("base"), &away).unwrap();
    assert!(folder.refresh(&open, &|| false).is_err());
    assert_eq!(listed_statuses(&folder).len(), 1);
    // A run of the person fails too. The refresh shows the folders when they are back.
    folder.run(folder.begin(), &|| {});
    let kind = || listing_of(&folder, &all()).unwrap().state.kind;
    assert_eq!(kind(), "failed");
    fs::rename(&away, t.dir.path().join("base")).unwrap();
    assert_eq!(folder.refresh(&open, &|| false), Ok(Some(true)));
    assert_eq!((kind(), listed_statuses(&folder).len()), ("done", 2));
    // The person stopped the comparison: a change does not start it again.
    folder.begin();
    folder.stop();
    assert_eq!(folder.refresh(&open, &|| false), Ok(Some(false)));
    assert_eq!(kind(), "stopped");
}

/// A run that the person starts wins, and the refresh reads after it.
#[test]
fn a_refresh_waits_for_the_run_of_the_person() {
    let t = Trees::new();
    t.write("base/a", "1");
    let folder = compared(&t, Options::default());
    let run = folder.begin();
    let open = Open::default();
    std::thread::scope(|scope| {
        let refresh = scope.spawn(|| folder.refresh(&open, &|| false));
        std::thread::sleep(Duration::from_millis(120));
        assert!(!refresh.is_finished());
        t.write("base/b", "1");
        folder.run(run, &|| {});
        assert_eq!(refresh.join().unwrap(), Ok(Some(false)));
    });
    // The wait does not count, or the next refreshes come too seldom.
    assert!(folder.refresh_took() < Duration::from_millis(100));
    assert!(folder.refresh_took() > Duration::ZERO);
    assert_eq!(listed_statuses(&folder).len(), 2);
}

/// The watcher and a resume or a tab switch can refresh at the same time. The one
/// that read the folders first must not store its result last.
#[test]
fn a_refresh_does_not_replace_the_result_of_a_newer_one() {
    let t = Trees::new();
    t.write("base/a", "1").write("head/a", "2");
    let folder = compared(&t, Options::default());
    let open = Open::default();
    let asked = Cell::new(0);
    let count = || {
        asked.set(asked.get() + 1);
        false
    };
    folder.refresh(&open, &count).unwrap();
    // The last question comes with the store, and the one before it with the read.
    let while_reading = asked.replace(0) - 1;
    std::thread::scope(|scope| {
        let newer = Cell::new(None);
        let older = || {
            if asked.replace(asked.get() + 1) + 1 == while_reading {
                t.write("head/b", "1");
                let started = scope.spawn(|| folder.refresh(&open, &|| false));
                let limit = Instant::now() + Duration::from_millis(500);
                while !started.is_finished() && Instant::now() < limit {
                    std::thread::sleep(Duration::from_millis(5));
                }
                newer.set(Some(started));
            }
            false
        };
        folder.refresh(&open, &older).unwrap();
        newer.take().unwrap().join().unwrap().unwrap();
    });
    assert_eq!(listed_statuses(&folder).len(), 2);
}

/// A large tree must not be read whole at each change: a pair whose files kept
/// their stamps keeps its result.
#[test]
fn a_pair_that_did_not_change_is_not_read_again() {
    let t = Trees::new();
    for name in ["kept", "written"] {
        t.write(&format!("base/{name}"), "1")
            .write(&format!("head/{name}"), "1");
    }
    let roots = (t.root("base"), t.root("head"));
    let compare = |before: Option<&Outcome>| {
        let roots = (roots.0.as_path(), roots.1.as_path());
        compare_folders(roots, Options::default(), 10, before, &|| true, &mut |_| {})
            .unwrap()
            .unwrap()
    };
    assert_eq!(compare(None).stamps, [None, None], "too new to trust");
    std::thread::sleep(Duration::from_millis(3_100));
    let mut before = compare(None);
    assert!(before.stamps.iter().all(Option::is_some));
    // A mark that only a reused result has.
    for file in &mut before.files {
        file.status = Status::Renamed;
    }
    t.write("head/written", "2");
    let after = compare(Some(&before));
    assert_eq!(
        statuses(&after),
        [("kept", Status::Renamed), ("written", Status::Modified)]
    );
}

/// The names of the folders that cannot be read follow the same rule as the pairs.
#[test]
fn an_unreadable_folder_is_found_in_another_case_only_when_the_case_folds() {
    let unreadable = HashSet::from(["Locked/Žluť".to_owned()]);
    for (path, exact, folded) in [
        ("Locked/Žluť/a/f", true, true),
        ("locked/ŽLUŤ/f", false, true),
        ("Locked/Žluť", true, true),
        ("Locked/f", false, false),
    ] {
        assert_eq!(is_unreadable(path, &unreadable, false), exact, "{path}");
        assert_eq!(is_unreadable(path, &unreadable, true), folded, "{path}");
    }
}

/// #539: a name that changed only in upper and lower case. Windows has one file
/// for both names, so the pair is a rename and not two files.
#[cfg(windows)]
#[test]
fn a_case_only_rename_is_a_rename_on_windows() {
    let t = Trees::new();
    t.write("base/Src/Readme.md", "1")
        .write("head/src/README.md", "1")
        .write("base/A.txt", "1")
        .write("head/a.txt", "2");
    let outcome = t.compare(Options::default());
    assert_eq!(
        statuses(&outcome),
        [
            ("a.txt", Status::Renamed),
            ("src/README.md", Status::Renamed)
        ]
    );
    assert_eq!(
        outcome.notes["src/README.md"],
        "The name was Src/Readme.md. The content is the same."
    );
    assert_eq!(
        outcome.notes["a.txt"],
        "The name was A.txt. The content is different."
    );
}

/// The timing of a comparison of two large folders (#542: 10,000 files on each side,
/// p95 under 3 s). It is not part of the normal run:
/// `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_two_folders`
#[test]
#[ignore = "a timing, run it in release mode"]
fn perf_two_folders() {
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[(v.len() * 95).div_ceil(100) - 1]
    };
    // The second case is close to the limit of 100,000 entries in a folder.
    for (files, runs) in [(10_000, 10), (90_000, 3)] {
        let t = Trees::new();
        for i in 0..files {
            // 4 KB. One file in ten differs in its last line and keeps its size, so
            // each pair is read to its end.
            let path = format!("dir{}/f{i}.txt", i % (files / 100));
            let text = format!("line of the file {i:06}\n").repeat(170);
            let end = if i % 10 == 0 { "new\n" } else { "old\n" };
            t.write(&format!("base/{path}"), &(text.clone() + "old\n"))
                .write(&format!("head/{path}"), &(text + end));
        }
        // A live refresh trusts the stamps of files that are not new.
        std::thread::sleep(Duration::from_millis(3_100));
        let (mut compare_ms, mut list_ms, mut refresh_ms) = (vec![], vec![], vec![]);
        for _ in 0..runs {
            let folder = t.open();
            let began = Instant::now();
            folder.run_now();
            compare_ms.push(ms(began));
            let began = Instant::now();
            let list = listing_of(&folder, &all()).unwrap();
            list_ms.push(ms(began));
            assert_eq!((list.state.kind, list.listing.total), ("done", files));
            let modified = |f: &&ChangedFile| f.status == Status::Modified;
            let outcome = Arc::clone(&folder.lock().outcome);
            assert_eq!(outcome.files.iter().filter(modified).count(), files / 10);
            let began = Instant::now();
            let changed = folder.refresh(&Open::default(), &|| false).unwrap();
            refresh_ms.push(ms(began));
            assert_eq!(changed, Some(false));
        }
        println!(
            "{{\"case\":\"two_folders_{files}\",\"runs\":{runs},\"compare_ms_p95\":{:.0},\"list_ms_p95\":{:.0},\"refresh_ms_p95\":{:.0}}}",
            p95(&mut compare_ms),
            p95(&mut list_ms),
            p95(&mut refresh_ms)
        );
    }
}
