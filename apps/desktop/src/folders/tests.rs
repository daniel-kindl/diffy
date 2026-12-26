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
    let err = compare_folders(roots, Options::default(), 3, &|| true, &mut |_| {}).unwrap_err();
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
    tabs.close_folder(&replaced);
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
