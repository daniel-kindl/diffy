mod about;
mod cli;
mod closing;
mod copies;
mod data;
mod files;
mod folders;
mod intraline;
mod ipc;
mod line_counts;
mod live;
mod logging;
mod outside;
mod profiles;
mod projects;
mod review;
mod revisions;
mod sessions;
mod settings;
mod shown;
mod tabs;
mod updates;

#[cfg(test)]
mod testutil;

/// Turn a launch request into the state to show. It reads the inputs into
/// snapshots, so the caller can return at once (Q74).
fn startup_for(launch: cli::Launch) -> Result<Startup, String> {
    match launch {
        cli::Launch::Files { left, right } => {
            let (l, r) = cli::read_snapshots(&left, &right).map_err(|e| e.to_string())?;
            Ok(Startup {
                session: Some(ipc::Session::new(l, r)),
                ..Startup::default()
            })
        }
        cli::Launch::Repository(path) => Ok(Startup {
            repository: Some(ipc::RepoState::open(&path)?),
            ..Startup::default()
        }),
        // The scan starts when the tab is open: it can take longer than a second
        // instance waits (Q74).
        cli::Launch::Folders { left, right } => Ok(Startup {
            folder: Some(folders::FolderComparison::new(&left, &right)?),
            ..Startup::default()
        }),
        cli::Launch::Refused(error) => Err(error),
        _ => Ok(Startup::default()),
    }
}

/// Make each path argument absolute against `cwd`. An option (starting with `-`)
/// and an absolute path stay as they are.
#[cfg_attr(not(unix), allow(dead_code))]
fn absolute_args(args: &[String], cwd: &std::path::Path) -> Vec<String> {
    args.iter()
        .map(|a| {
            if a.starts_with('-') || std::path::Path::new(a).is_absolute() {
                a.clone()
            } else {
                cwd.join(a).to_string_lossy().into_owned()
            }
        })
        .collect()
}

/// Inside an AppImage the process starts in the AppImage folder, and the single
/// instance plugin forwards that folder with the arguments. So a relative path
/// would resolve against the wrong folder in the running instance. Run again
/// with absolute paths, so the forwarded arguments are right.
#[cfg(unix)]
fn reexec_with_absolute_paths(args: &[String], cwd: &std::path::Path) {
    use std::os::unix::process::CommandExt;
    let absolute = absolute_args(args, cwd);
    if absolute == args {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let err = std::process::Command::new(exe).args(&absolute).exec();
        eprintln!("diffy: could not run again with absolute paths: {err}");
    }
}

/// What the start folder depends on, read from the environment.
struct StartEnv {
    /// `OWD`, which the AppImage runtime sets when it mounts the image (FUSE).
    owd: Option<std::ffi::OsString>,
    /// True inside an AppImage (`APPIMAGE` is set).
    appimage: bool,
    /// `PWD`. In an AppImage, the bash `AppRun` sets it to the folder that it
    /// started in, before the binary `AppRun` moves to `usr`.
    pwd: Option<std::ffi::OsString>,
}

impl StartEnv {
    fn read() -> Self {
        StartEnv {
            owd: std::env::var_os("OWD"),
            appimage: std::env::var_os("APPIMAGE").is_some(),
            pwd: std::env::var_os("PWD"),
        }
    }
}

/// The folder that relative paths resolve against, and whether to run again
/// with absolute paths. An AppImage starts in its own `usr` folder (the
/// `AppRun` calls `chdir`), and WebKit finds its helper process by a path
/// relative to that folder, so the process keeps it (Q75). The folder the
/// person started in is `OWD` after a FUSE start. With extract-and-run there
/// is no `OWD` (#521). But the bash `AppRun` sets `PWD` to the folder it
/// started in, and the `chdir` of the binary `AppRun` leaves `PWD` as it was.
fn start_folder(env: StartEnv, current: std::path::PathBuf) -> (std::path::PathBuf, bool) {
    // Only an absolute folder is used: a run again with "." would loop.
    if let Some(owd) = env.owd.map(std::path::PathBuf::from)
        && owd.is_absolute()
    {
        return (owd, true);
    }
    if env.appimage
        && let Some(pwd) = env.pwd.map(std::path::PathBuf::from)
        && pwd.is_absolute()
        && pwd.is_dir()
    {
        return (pwd, true);
    }
    (current, false)
}

fn main() {
    let (cwd, reexec) = start_folder(
        StartEnv::read(),
        std::env::current_dir().unwrap_or_default(),
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(unix)]
    if reexec {
        reexec_with_absolute_paths(&args, &cwd);
    }
    #[cfg(not(unix))]
    let _ = reexec;
    match cli::parse(&args, &cwd) {
        Ok(cli::Launch::Help) => println!("{}", cli::USAGE),
        Ok(cli::Launch::Version) => println!("diffy {}", env!("CARGO_PKG_VERSION")),
        Ok(launch) => run_app(launch),
        Err(e) => {
            eprintln!("diffy: {e}");
            // The app on Windows has no console, so a Diffy that runs must show the error.
            if cfg!(windows) {
                run_app(cli::Launch::Refused(e.to_string()));
            }
            std::process::exit(2);
        }
    }
}

#[derive(Default)]
struct Startup {
    session: Option<ipc::Session>,
    repository: Option<ipc::RepoState>,
    folder: Option<std::sync::Arc<folders::FolderComparison>>,
}

/// Give a repository the review database in the data folder (A-01).
fn attach_db<R: tauri::Runtime>(app: &tauri::AppHandle<R>, repo: &mut ipc::RepoState) {
    repo.db = review_db(app);
}

/// The path of the database in the data folder (A-01), or `None` when this
/// run has no data folder.
fn review_db<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<std::path::PathBuf> {
    data::dir(app).map(|dir| dir.join("diffy.db"))
}

/// Tell the saved sessions where the database is. Without a data folder the
/// session controls report the reason.
fn set_session_db<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    if let Ok(mut db) = app.state::<sessions::Db>().0.lock() {
        *db = review_db(app);
    }
}

/// A second `diffy` forwards its arguments and its working folder here. The
/// inputs are read into snapshots before this returns, because on Windows a
/// second instance loses its input after 10 s (Q74, Q75). The helper cannot
/// report an error, so this instance shows a failure and logs it.
fn forward(app: &tauri::AppHandle, argv: Vec<String>, cwd: String) {
    use tauri::Manager;
    let db = review_db(app);
    forward_in(app, argv, &cwd, db.as_deref());
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_focus();
    }
}

/// The input of a second `diffy` goes into a tab of its own (Q25), or selects the
/// tab that already shows it. It takes the review database as a parameter and
/// works for any Tauri runtime, so a test runs it with the mock runtime.
fn forward_in<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    argv: Vec<String>,
    cwd: &str,
    db: Option<&std::path::Path>,
) {
    let args: Vec<String> = argv.into_iter().skip(1).collect();
    let opened = cli::parse(&args, std::path::Path::new(cwd))
        .map_err(|e| e.to_string())
        .and_then(startup_for)
        .and_then(|start| open_start(app, start, db));
    if let Err(e) = opened {
        use tauri::Emitter;
        tracing::error!("the input of a second diffy did not open: {e}");
        let _ = app.emit("diffy-refused", shown::shown(&e));
    }
}

/// Show an input that was read into snapshots: in a tab of its own (Q25), or
/// in the tab that already shows it. Then tell the page. It returns whether
/// a tab was opened (true) or selected (false). With no input it only tells
/// the page to look again.
fn open_start<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    start: Startup,
    db: Option<&std::path::Path>,
) -> Result<bool, String> {
    use tauri::{Emitter, Manager};
    let mut was_new = Ok(false);
    if let Some(folder) = start.folder {
        live::invalidate(app);
        was_new = folders::open(app, folder);
        live::watch_active(app);
        let _ = app.emit("diffy-tabs-changed", ());
    }
    // The running refresh jobs of the tab that was active are made stale
    // before anything moves.
    else if start.session.is_some() || start.repository.is_some() {
        live::invalidate(app);
        let mut repository = start.repository;
        if let Some(r) = repository.as_mut() {
            r.db = db.map(std::path::Path::to_path_buf);
        }
        let root = repository.as_ref().map(|r| r.root.clone());
        was_new = app.state::<tabs::Tabs>().open_in_tab(
            &app.state::<ipc::Repository>().0,
            &app.state::<ipc::Open>(),
            start.session,
            repository,
        );
        if let (Ok(_), Some(root)) = (&was_new, root) {
            projects::remember(db, &root);
        }
        // The repository of the active tab is watched, and the old one is not.
        // A tab that was selected, not opened, was not watched in the background:
        // it is read again. A tab with no repository watches nothing.
        if live::watch_active(app) && matches!(was_new, Ok(false)) {
            let app = app.clone();
            std::thread::spawn(move || live::refresh_now(&app));
        }
        let _ = app.emit("diffy-tabs-changed", ());
    }
    let _ = app.emit("diffy-changed", ());
    was_new
}

fn run_app(launch: cli::Launch) {
    let builder = tauri::Builder::default();
    builder
        // The single instance plugin comes first (Tauri documentation). A
        // second instance forwards its arguments and exits here, before `setup`,
        // so it never reads its inputs a second time.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            forward(app, argv, cwd);
        }))
        // Rust opens the file dialog (Q87). The window has no dialog
        // permission, so the page cannot call the plugin itself. The plugin
        // also replaces `window.alert` and `window.confirm` in the page with
        // calls that the window may not make: `confirm` then gives a Promise,
        // which is true. So the page must not use them.
        .plugin(tauri_plugin_dialog::init())
        // The page cannot call the opener: the capability does not allow it.
        // Rust opens only the fixed targets of the About page (A-04).
        .plugin(tauri_plugin_opener::init())
        // Rust checks and installs the updates (Q50). The window has no
        // updater permission.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .manage(ipc::Open::default())
        .manage(ipc::FileOpens::default())
        .manage(files::Waiting::default())
        .manage(files::Dropped::default())
        .manage(projects::Found::default())
        .manage(ipc::Repository::default())
        .manage(revisions::RenameJob::default())
        .manage(tabs::Tabs::default())
        .manage(sessions::Db::default())
        .manage(live::Live::default())
        .manage(closing::Closing::default())
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::DragDrop(event) => files::dragged(window, event),
            tauri::WindowEvent::CloseRequested { api, .. } => {
                closing::requested(tauri::Manager::app_handle(window), api);
            }
            _ => {}
        })
        .setup(move |app| {
            use tauri::Manager;
            // Select the data folder first, before anything in `setup` stores a
            // file. The single instance plugin starts before `setup`, so input
            // that a second instance forwards before this line gets no database:
            // its tab works, but its review state is not saved.
            let data = data::init(app.handle());
            // The log starts as soon as its folder is known (H-01).
            let dir = data.0.as_ref().ok().map(|f| f.path.as_path());
            // The settings come before the log, which takes its level (A-02).
            let store = settings::Store::load(dir);
            logging::init(dir, settings::log_level(&store.settings().log_level));
            match &data.0 {
                Ok(folder) => tracing::info!(
                    version = %app.package_info().version,
                    os = std::env::consts::OS,
                    data_mode = ?folder.mode,
                    "Diffy started"
                ),
                Err(e) => {
                    tracing::info!(version = %app.package_info().version, "Diffy started");
                    tracing::error!("{e}");
                }
            }
            for warning in store.warnings() {
                tracing::warn!("{warning}");
            }
            settings::apply_theme(app.handle(), store.settings());
            ipc::set_start_view(store.settings().view_options());
            app.manage(settings::State(std::sync::Mutex::new(store)));
            app.manage(data);
            // Read the inputs into snapshots now (Q74). A bad input is an error.
            let start = match startup_for(launch) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("{e}");
                    std::process::exit(1);
                }
            };
            if let Ok(mut open) = app.state::<ipc::Open>().0.lock() {
                *open = start.session;
            }
            set_session_db(app.handle());
            updates::note_last_update(app.handle());
            updates::clean_up(app.handle());
            if let Ok(mut repo) = app.state::<ipc::Repository>().0.lock() {
                *repo = start.repository.map(|mut r| {
                    attach_db(app.handle(), &mut r);
                    projects::remember(r.db.as_deref(), &r.root);
                    r
                });
            }
            if let Some(folder) = start.folder {
                folders::open(app.handle(), folder)?;
            }
            live::watch_active(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            data::data_folder,
            about::about,
            about::open_place,
            about::open_link,
            closing::hold_close,
            closing::answer_close,
            settings::get_settings,
            settings::change_settings,
            settings::import_browser_settings,
            updates::check_for_update,
            updates::install_update,
            updates::update_not_installed,
            updates::update_installed,
            intraline::intraline_marks,
            live::live_status,
            live::set_live_paused,
            sessions::save_session,
            sessions::list_sessions,
            profiles::list_profiles,
            profiles::save_profile,
            profiles::delete_profile,
            profiles::apply_profile,
            sessions::rename_session,
            sessions::delete_session,
            sessions::restore_session,
            files::choose_side,
            files::drop_side,
            files::swap_waiting,
            files::clear_waiting,
            files::open_project,
            projects::recent_projects,
            projects::find_projects,
            projects::open_listed_project,
            folders::folder_files,
            folders::open_folder_file,
            folders::set_folder_gitignore,
            folders::stop_folder_comparison,
            folders::compare_folders_again,
            ipc::open_text,
            ipc::report_ui_error,
            ipc::current_comparison,
            ipc::read_again,
            ipc::select_encoding,
            ipc::select_whitespace,
            ipc::select_ignore_cr,
            ipc::select_ignore_blank_lines,
            ipc::swap_sides,
            ipc::repository_files,
            ipc::repository_sides,
            ipc::open_repository_file,
            line_counts::line_counts,
            revisions::choose_version,
            revisions::list_versions,
            revisions::compare_worktree,
            revisions::detect_renames,
            revisions::cancel_renames,
            tabs::list_tabs,
            tabs::new_tab,
            tabs::select_tab,
            tabs::close_tab,
            review::mark_file_reviewed,
            review::unmark_file_reviewed,
            review::add_review_finding,
            review::review_findings,
            review::review_overview,
            review::resolve_finding,
            review::edit_review_finding,
            review::delete_review_finding,
            review::findings_markdown,
            review::export_review
        ])
        .build(tauri::generate_context!())
        .expect("the Diffy window failed to start")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                tracing::info!("Diffy stopped");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;

    /// A-01: the database of the sessions and of the reviews is in the
    /// selected data folder, here a portable folder, and there is none when
    /// the run has no data folder.
    #[test]
    fn the_database_is_in_the_selected_data_folder() {
        use tauri::Manager;
        let folder = tempfile::tempdir().unwrap();
        let portable = folder.path().join(data::PORTABLE_DIR);
        let app = tauri::test::mock_app();
        app.manage(sessions::Db::default());
        app.manage(data::Data(Ok(data::Folder {
            mode: data::Mode::Portable,
            path: portable.clone(),
        })));
        set_session_db(app.handle());
        let db = portable.join("diffy.db");
        assert_eq!(
            *app.state::<sessions::Db>().0.lock().unwrap(),
            Some(db.clone())
        );
        let mut repo = ipc::RepoState {
            review_key: 0,
            root: folder.path().to_path_buf(),
            branch: None,
            files: Vec::new(),
            db: None,
            revisions: None,
            renamed_from: Default::default(),
            sides: revisions::Sides::default(),
            told: review::Told::default(),
            counted: line_counts::Counted::default(),
        };
        attach_db(app.handle(), &mut repo);
        assert_eq!(repo.db, Some(db));

        let none = tauri::test::mock_app();
        none.manage(sessions::Db::default());
        none.manage(data::Data(Err("no folder".into())));
        set_session_db(none.handle());
        assert_eq!(*none.state::<sessions::Db>().0.lock().unwrap(), None);
        assert_eq!(review_db(none.handle()), None);
    }

    /// #521: the folder for relative paths. `OWD` first; in an AppImage
    /// without `OWD` (extract-and-run), the `PWD` of the shell; else the
    /// working folder. The flag says whether to run again with absolute paths.
    #[test]
    fn the_start_folder_falls_back_to_pwd_in_an_appimage() {
        let d = tempfile::tempdir().unwrap();
        let pwd = d.path().to_path_buf();
        let usr = std::path::PathBuf::from("/tmp/appimage_extracted_x/usr");
        let env = |owd: Option<&str>, appimage: bool, pwd: Option<&std::path::Path>| StartEnv {
            owd: owd.map(Into::into),
            appimage,
            pwd: pwd.map(|p| p.as_os_str().to_owned()),
        };
        // A FUSE start: OWD wins. It is built from the temporary folder, so it
        // is absolute on each system (a path like /home/u is not on Windows).
        let owd = pwd.join("work");
        let owd_text = owd.to_string_lossy().into_owned();
        assert_eq!(
            start_folder(env(Some(&owd_text), true, Some(&pwd)), usr.clone()),
            (owd, true)
        );
        // Extract-and-run: no OWD, so the PWD of the shell.
        assert_eq!(
            start_folder(env(None, true, Some(&pwd)), usr.clone()),
            (pwd.clone(), true)
        );
        // A PWD that is not an absolute folder is not used. "." is a folder,
        // so only the absolute check refuses it; a re-exec with it would loop.
        assert_eq!(
            start_folder(
                env(None, true, Some(std::path::Path::new("."))),
                usr.clone()
            ),
            (usr.clone(), false)
        );
        // No PWD at all.
        assert_eq!(
            start_folder(env(None, true, None), usr.clone()),
            (usr.clone(), false)
        );
        // A relative OWD is not used either: "." would loop the same way.
        assert_eq!(
            start_folder(env(Some("."), true, Some(&pwd)), usr.clone()),
            (pwd.clone(), true)
        );
        assert_eq!(
            start_folder(env(None, true, Some(&pwd.join("missing"))), usr.clone()),
            (usr.clone(), false)
        );
        // Not an AppImage: the working folder, and PWD is never read.
        assert_eq!(
            start_folder(env(None, false, Some(&pwd)), usr.clone()),
            (usr, false)
        );
    }

    #[test]
    fn files_are_read_into_a_session_before_startup_returns() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), "one\n").unwrap();
        std::fs::write(d.path().join("b"), "two\n").unwrap();
        let start = startup_for(cli::Launch::Files {
            left: d.path().join("a"),
            right: d.path().join("b"),
        })
        .unwrap();
        assert!(start.session.is_some() && start.repository.is_none());
        // The inputs are in memory: removing the files does not matter now.
        std::fs::remove_file(d.path().join("a")).unwrap();
        let c = start.session.unwrap().comparison().unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("one\n", "two\n"));
    }

    #[test]
    fn an_unreadable_input_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let err = startup_for(cli::Launch::Files {
            left: d.path().join("missing-a"),
            right: d.path().join("missing-b"),
        });
        assert!(err.is_err());
    }

    #[test]
    fn open_and_a_bad_repository_give_a_default_or_an_error() {
        let start = startup_for(cli::Launch::Open).unwrap();
        assert!(start.session.is_none() && start.repository.is_none());
        let d = tempfile::tempdir().unwrap();
        assert!(startup_for(cli::Launch::Repository(d.path().join("missing"))).is_err());
    }

    // The re-run exists on Unix only, and the paths below are Unix paths.
    #[cfg(unix)]
    #[test]
    fn relative_paths_become_absolute_and_options_stay() {
        let cwd = std::path::Path::new("/work");
        let args = ["a.txt", "-h", "/abs/b.txt", "sub/c"].map(String::from);
        assert_eq!(
            absolute_args(&args, cwd),
            ["/work/a.txt", "-h", "/abs/b.txt", "/work/sub/c"].map(String::from)
        );
        // Absolute arguments give the same list, so the run again happens once.
        let again = absolute_args(&absolute_args(&args, cwd), cwd);
        assert_eq!(again, absolute_args(&args, cwd));
    }

    #[test]
    fn the_config_keeps_the_prototype_unfrozen() {
        // With "freezePrototype": true, the page never ran: no command reached
        // Rust, and not even the error report did. Do not turn it on without
        // running the app and checking that the page loads its comparison.
        let config = include_str!("../tauri.conf.json");
        assert!(config.contains(r#""freezePrototype": false"#));
    }

    /// The forwarded input, run on the mock runtime: the body of the single
    /// instance callback, with no window and no second process.
    mod forwarded {
        use super::*;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tauri::{Listener, Manager};

        fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
            let app = tauri::test::mock_app();
            app.manage(ipc::Open::default());
            app.manage(ipc::FileOpens::default());
            app.manage(ipc::Repository::default());
            app.manage(revisions::RenameJob::default());
            app.manage(tabs::Tabs::default());
            app.manage(live::Live::default());
            app
        }

        fn forward_args(
            app: &tauri::App<tauri::test::MockRuntime>,
            cwd: &std::path::Path,
            args: &[&str],
            db: Option<&std::path::Path>,
        ) {
            let mut argv = vec!["diffy".to_owned()];
            argv.extend(args.iter().map(|a| (*a).to_owned()));
            forward_in(app.handle(), argv, &cwd.display().to_string(), db);
        }

        fn titles(app: &tauri::App<tauri::test::MockRuntime>) -> Vec<(String, bool)> {
            app.state::<tabs::Tabs>()
                .list(&app.state::<ipc::Repository>().0, &app.state::<ipc::Open>())
                .unwrap()
                .tabs
                .into_iter()
                .map(|t| (t.title, t.active))
                .collect()
        }

        fn counter(app: &tauri::App<tauri::test::MockRuntime>, event: &str) -> Arc<AtomicUsize> {
            let n = Arc::new(AtomicUsize::new(0));
            let c = Arc::clone(&n);
            app.listen(event, move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            });
            n
        }

        #[test]
        fn a_forwarded_input_that_does_not_open_is_told_to_the_page() {
            let d = tempfile::tempdir().unwrap();
            let app = mock_app();
            let (refused, changed) = (
                counter(&app, "diffy-refused"),
                counter(&app, "diffy-changed"),
            );
            forward_args(&app, d.path(), &["gone", "gone-too"], None);
            // A folder with no repository.
            forward_args(&app, d.path(), &["."], None);
            assert_eq!(refused.load(Ordering::SeqCst), 2);
            assert_eq!(changed.load(Ordering::SeqCst), 0);
        }

        #[test]
        fn a_forwarded_file_pair_opens_in_its_own_tab_and_the_same_pair_selects_it() {
            let d = tempfile::tempdir().unwrap();
            for (n, text) in [
                ("a.txt", "a\n"),
                ("b.txt", "b\n"),
                ("c.txt", "c\n"),
                ("d.txt", "d\n"),
            ] {
                std::fs::write(d.path().join(n), text).unwrap();
            }
            let app = mock_app();
            let changed = counter(&app, "diffy-changed");
            let tabs_changed = counter(&app, "diffy-tabs-changed");
            // Relative paths are made absolute against the folder that the second
            // diffy was started in (the cwd that the plugin forwards).
            forward_args(&app, d.path(), &["a.txt", "b.txt"], None);
            assert_eq!(titles(&app), [("a.txt \u{2194} b.txt".to_owned(), true)]);
            forward_args(&app, d.path(), &["c.txt", "d.txt"], None);
            assert_eq!(
                titles(&app),
                [
                    ("a.txt \u{2194} b.txt".to_owned(), false),
                    ("c.txt \u{2194} d.txt".to_owned(), true)
                ]
            );
            // The first pair again selects the first tab: no third tab, and the
            // open comparison is the first pair.
            forward_args(&app, d.path(), &["a.txt", "b.txt"], None);
            assert_eq!(titles(&app).len(), 2);
            assert!(titles(&app)[0].1);
            let open = app.state::<ipc::Open>();
            let guard = open.0.lock().unwrap();
            let c = guard.as_ref().unwrap().comparison().unwrap();
            assert_eq!((c.base.as_str(), c.head.as_str()), ("a\n", "b\n"));
            drop(guard);
            // Every input tells the page twice: the strip, and the comparison.
            assert_eq!(
                (
                    changed.load(Ordering::SeqCst),
                    tabs_changed.load(Ordering::SeqCst)
                ),
                (3, 3)
            );
            // An input that cannot be read is logged and changes nothing.
            forward_args(&app, d.path(), &["missing.txt", "b.txt"], None);
            assert_eq!(titles(&app).len(), 2);
        }

        #[test]
        fn a_forwarded_repository_gets_a_tab_a_database_and_a_watcher_and_a_file_pair_stops_it() {
            let d = tempfile::tempdir().unwrap();
            let repo = d.path().join("project");
            std::fs::create_dir(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            std::fs::write(repo.join("a.txt"), "one\n").unwrap();
            git(&repo, &["add", "."]);
            git(&repo, &["commit", "-q", "-m", "c1"]);
            std::fs::write(repo.join("a.txt"), "two\n").unwrap();
            std::fs::write(d.path().join("x.txt"), "x\n").unwrap();
            std::fs::write(d.path().join("y.txt"), "y\n").unwrap();
            let db = d.path().join("diffy.db");
            let app = mock_app();
            forward_args(&app, d.path(), &["project"], Some(&db));
            assert_eq!(titles(&app), [("project".to_owned(), true)]);
            {
                let repository = app.state::<ipc::Repository>();
                let guard = repository.0.lock().unwrap();
                let state = guard.as_ref().unwrap();
                assert_eq!(state.files.len(), 1);
                assert_eq!(state.db.as_deref(), Some(db.as_path()));
            }
            // The watcher of the repository runs: the live status exists.
            assert!(app.state::<live::Live>().status().is_some());
            // A file pair opens in a new tab: nothing is watched, the controls go.
            forward_args(&app, d.path(), &["x.txt", "y.txt"], None);
            assert_eq!(titles(&app).len(), 2);
            assert!(app.state::<live::Live>().status().is_none());
            // The repository again selects its tab and watches it again.
            forward_args(&app, d.path(), &["project"], Some(&db));
            assert_eq!(titles(&app).len(), 2);
            assert!(titles(&app)[0].1);
            assert!(app.state::<live::Live>().status().is_some());
            live::invalidate(app.handle());
        }

        /// FD-01 (#539): two folders are a comparison of their own. They get a tab
        /// that is named after both, and the same two folders select that tab.
        #[test]
        fn two_forwarded_folders_open_in_a_tab_of_their_own() {
            let d = tempfile::tempdir().unwrap();
            for (path, text) in [
                ("old/a.txt", "one\n"),
                ("new/a.txt", "two\n"),
                ("p.txt", "p\n"),
                ("q.txt", "q\n"),
            ] {
                let path = d.path().join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            let app = mock_app();
            forward_args(&app, d.path(), &["old", "new"], None);
            assert_eq!(titles(&app), [("old \u{2194} new".to_owned(), true)]);
            forward_args(&app, d.path(), &["p.txt", "q.txt"], None);
            forward_args(&app, d.path(), &["old", "new"], None);
            assert_eq!(
                titles(&app),
                [
                    ("old \u{2194} new".to_owned(), true),
                    ("p.txt \u{2194} q.txt".to_owned(), false)
                ]
            );
            // The other order is another comparison.
            forward_args(&app, d.path(), &["new", "old"], None);
            assert_eq!(titles(&app).len(), 3);
        }

        /// Real `git difftool` runs a command that copies the two files, and what it
        /// received goes through the forward as a second `diffy "$LOCAL" "$REMOTE"`
        /// would: it opens in a tab, with the committed text on the left and the
        /// worktree text on the right (C-09, Q24, Q74).
        #[cfg(unix)]
        #[test]
        fn what_git_difftool_passes_opens_in_a_tab_of_the_running_instance() {
            let d = tempfile::tempdir().unwrap();
            crate::testutil::init_with_a_txt(d.path(), "one\ntwo\n", "first");
            std::fs::write(d.path().join("a.txt"), "one\nTWO\n").unwrap();
            let out = d.path().join("seen");
            std::fs::create_dir(&out).unwrap();
            let script = d.path().join("record.sh");
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\ncp \"$1\" {0}/left\ncp \"$2\" {0}/right\n",
                    out.display()
                ),
            )
            .unwrap();
            git(
                d.path(),
                &[
                    "difftool",
                    "--no-prompt",
                    "-x",
                    &format!("sh '{}'", script.display()),
                ],
            );
            let app = mock_app();
            // A comparison is open already: the difftool one must not replace it.
            std::fs::write(d.path().join("p.txt"), "p\n").unwrap();
            std::fs::write(d.path().join("q.txt"), "q\n").unwrap();
            forward_args(&app, d.path(), &["p.txt", "q.txt"], None);
            let (left, right) = (out.join("left"), out.join("right"));
            forward_args(
                &app,
                d.path(),
                &[&left.display().to_string(), &right.display().to_string()],
                None,
            );
            let list = titles(&app);
            assert_eq!(list.len(), 2, "the difftool input is a tab of its own");
            assert_eq!(list[0], ("p.txt \u{2194} q.txt".to_owned(), false));
            assert_eq!(list[1], ("left \u{2194} right".to_owned(), true));
            let open = app.state::<ipc::Open>();
            let guard = open.0.lock().unwrap();
            let c = guard.as_ref().unwrap().comparison().unwrap();
            assert_eq!(
                (c.base.as_str(), c.head.as_str()),
                ("one\ntwo\n", "one\nTWO\n")
            );
        }
    }
}
