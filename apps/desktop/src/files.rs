//! Open two files (C-02b, Q87) or two folders (FD-01) that the person chooses in
//! the dialog of the system, one side at a time (#651).
//!
//! Rust opens the dialog. The page has no dialog permission and never names a
//! path: it asks Rust to choose a side, and Rust keeps it until the other side
//! is there. Then Rust opens the comparison. The folder of a project opens alone.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A side of the comparison, as the page names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Before,
    After,
}

/// One chosen side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    side: Side,
    folder: bool,
    path: PathBuf,
}

/// The side that waits for the other one.
#[derive(Default)]
pub struct Waiting(Mutex<Option<Choice>>);

/// What happened to a request to choose a side.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase", tag = "state")]
pub enum Chosen {
    /// Both sides are there, and they show in a tab.
    Opened,
    /// The side waits for the other one. The page shows its name.
    Waiting { name: String },
    /// The person closed the dialog with no choice. Nothing changed.
    Cancelled,
}

/// Read a file. The error always names it.
pub(crate) fn read_named(path: &Path) -> Result<diffy_comparison::Snapshot, String> {
    crate::cli::read_snapshot(path).map_err(|e| {
        let (error, name) = (e.to_string(), path.display().to_string());
        // Some errors name the file already.
        if error.starts_with(&name) {
            error
        } else {
            format!("{name}: {error}")
        }
    })
}

/// Show the two chosen files like a second `diffy <left> <right>`: in a tab of
/// their own, or in the tab that already shows them. A file that cannot be read is
/// an error that names it, and nothing changes.
fn open_two_files<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    left: &Path,
    right: &Path,
) -> Result<(), String> {
    let start = crate::Startup {
        session: Some(crate::ipc::Session::new(
            read_named(left)?,
            read_named(right)?,
        )),
        ..crate::Startup::default()
    };
    crate::open_start(app, start, None).map(|_| ())
}

/// A dialog of the system in front of the window.
fn dialog<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    title: &str,
) -> tauri_plugin_dialog::FileDialogBuilder<R> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;
    let dialog = app.dialog().file().set_title(title);
    match app.get_webview_window("main") {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

/// Show the two chosen folders like a second `diffy <folder> <folder>`.
fn open_two_folders<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    left: PathBuf,
    right: PathBuf,
) -> Result<(), String> {
    let start = crate::startup_for(crate::cli::Launch::Folders { left, right })?;
    crate::open_start(app, start, None).map(|_| ())
}

/// Show the project in the chosen folder like a second `diffy <repo-path>`. `db` is the
/// database for its review.
pub fn open_folder_as_project<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    folder: Option<PathBuf>,
    db: Option<&Path>,
) -> Result<Chosen, String> {
    let Some(folder) = folder else {
        return Ok(Chosen::Cancelled);
    };
    let start = crate::startup_for(crate::cli::Launch::Repository(folder))?;
    crate::open_start(app, start, db)?;
    Ok(Chosen::Opened)
}

/// Take a chosen side. With the other side of the same kind it opens the comparison.
/// Alone it waits: a file and a folder do not compare, so the newer choice stays. When
/// the two do not open, the side that waited still waits.
pub fn choose<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    waiting: &Waiting,
    choice: Option<Choice>,
) -> Result<Chosen, String> {
    let Some(choice) = choice else {
        return Ok(Chosen::Cancelled);
    };
    let earlier = waiting.0.lock().map_err(|e| e.to_string())?.clone();
    match earlier {
        Some(other) if other.side != choice.side && other.folder == choice.folder => {
            let folder = choice.folder;
            let (before, after) = match choice.side {
                Side::Before => (choice.path, other.path),
                Side::After => (other.path, choice.path),
            };
            if folder {
                open_two_folders(app, before, after)?;
            } else {
                open_two_files(app, &before, &after)?;
            }
            *waiting.0.lock().map_err(|e| e.to_string())? = None;
            Ok(Chosen::Opened)
        }
        _ => {
            // Only the root of a drive or of a share has no name. The page never gets a path.
            let name = choice.path.file_name().map_or_else(
                || "The whole drive".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            *waiting.0.lock().map_err(|e| e.to_string())? = Some(choice);
            Ok(Chosen::Waiting { name })
        }
    }
}

/// Take a side for the page. `keep` is false when the page shows no side that waits: then
/// an older one, such as the one of a closed tab, is dropped.
fn take<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    waiting: &Waiting,
    choice: Option<Choice>,
    keep: bool,
) -> Result<Chosen, String> {
    if !keep {
        *waiting.0.lock().map_err(|e| e.to_string())? = None;
    }
    choose(app, waiting, choice)
}

/// The page asks Rust to choose one side: a file or a folder. It sends no path (Q87).
/// The dialog blocks until the person answers, so it runs off the main thread, which it
/// waits for.
#[tauri::command]
pub async fn choose_side(
    app: tauri::AppHandle,
    side: Side,
    folder: bool,
    keep: bool,
) -> Result<Chosen, String> {
    crate::ipc::off_main_thread(app, move |app| {
        let title = match (side, folder) {
            (Side::Before, false) => "Choose the Before file",
            (Side::After, false) => "Choose the After file",
            (Side::Before, true) => "Choose the Before folder",
            (Side::After, true) => "Choose the After folder",
        };
        let dialog = dialog(app, title);
        let path = if folder {
            dialog.blocking_pick_folder()
        } else {
            dialog.blocking_pick_file()
        };
        let choice = path
            .and_then(|path| path.into_path().ok())
            .map(|path| Choice { side, folder, path });
        take(app, &tauri::Manager::state::<Waiting>(app), choice, keep)
    })
    .await
}

/// The other side is the one that waits now, and what it compares with is still open.
#[tauri::command]
pub fn swap_waiting(waiting: tauri::State<'_, Waiting>) -> Result<(), String> {
    swap(&waiting)
}

fn swap(waiting: &Waiting) -> Result<(), String> {
    if let Some(choice) = waiting.0.lock().map_err(|e| e.to_string())?.as_mut() {
        choice.side = match choice.side {
            Side::Before => Side::After,
            Side::After => Side::Before,
        };
    }
    Ok(())
}

/// The side that waits is not wanted any more.
#[tauri::command]
pub fn clear_waiting(waiting: tauri::State<'_, Waiting>) -> Result<(), String> {
    *waiting.0.lock().map_err(|e| e.to_string())? = None;
    Ok(())
}

/// What the person dropped on the window last, until the page says on which side.
#[derive(Default)]
pub struct Dropped(Mutex<Vec<PathBuf>>);

/// Something is dragged over the window. The page gets the place, and never a path (Q87).
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "lowercase", tag = "state")]
enum Drag {
    Over { x: f64, y: f64 },
    Drop { x: f64, y: f64 },
    Leave,
}

/// Tell the page about a drag, in the pixels of the page.
pub fn dragged(window: &tauri::Window, event: &tauri::DragDropEvent) {
    use tauri::{DragDropEvent, Emitter, Manager};
    // GTK counts in the pixels of the page already.
    let scale = if cfg!(target_os = "linux") {
        1.0
    } else {
        window.scale_factor().unwrap_or(1.0)
    };
    let drag = match event {
        DragDropEvent::Enter { position, .. } | DragDropEvent::Over { position } => Drag::Over {
            x: position.x / scale,
            y: position.y / scale,
        },
        DragDropEvent::Drop { paths, position } => {
            if let Ok(mut dropped) = window.state::<Dropped>().0.lock() {
                dropped.clone_from(paths);
            }
            Drag::Drop {
                x: position.x / scale,
                y: position.y / scale,
            }
        }
        _ => Drag::Leave,
    };
    let _ = window.emit("diffy-drag", drag);
}

/// The side for what the person dropped: one file or one folder.
fn dropped_choice(dropped: &Dropped, side: Side) -> Result<Choice, String> {
    let mut paths = std::mem::take(&mut *dropped.0.lock().map_err(|e| e.to_string())?);
    match (paths.pop(), paths.is_empty()) {
        (Some(path), true) => Ok(Choice {
            side,
            folder: path.is_dir(),
            path,
        }),
        _ => Err("drop one file or one folder on a side".to_owned()),
    }
}

/// The page says on which side the person dropped something. It sends no path (Q87).
#[tauri::command]
pub async fn drop_side(app: tauri::AppHandle, side: Side, keep: bool) -> Result<Chosen, String> {
    crate::ipc::off_main_thread(app, move |app| {
        use tauri::Manager;
        let choice = dropped_choice(&app.state::<Dropped>(), side)?;
        take(app, &app.state::<Waiting>(), Some(choice), keep)
    })
    .await
}

/// The page asks Rust to open a project: a folder with a Git repository, which the person
/// chooses in the dialog of the system. It sends no path (Q87).
#[tauri::command]
pub async fn open_project(app: tauri::AppHandle) -> Result<Chosen, String> {
    crate::ipc::off_main_thread(app, |app| {
        let mut dialog = dialog(app, "Choose the project folder");
        // The dialog of GTK starts in its list of recent files, which has no folder to open.
        // Windows starts in the last folder.
        if cfg!(target_os = "linux")
            && let Ok(home) = tauri::Manager::path(app).home_dir()
        {
            dialog = dialog.set_directory(home);
        }
        let folder = dialog
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok());
        open_folder_as_project(app, folder, crate::review_db(app).as_deref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ipc, live, revisions, tabs};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tauri::{Listener, Manager};

    fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
        let app = tauri::test::mock_app();
        app.manage(ipc::Open::default());
        app.manage(ipc::Repository::default());
        app.manage(revisions::RenameJob::default());
        app.manage(tabs::Tabs::default());
        app.manage(live::Live::default());
        app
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

    /// Wait until `count` is not zero, for an event that was sent before. Tauri puts
    /// an event in a queue when another thread, such as the watcher of two folders,
    /// sends one at the same time. An event with a listener empties the queue. A new
    /// listener and an event from the queue can wait in the queue again, so each turn
    /// adds a listener and sends an event. The first turn comes before the check, so
    /// a second event that waits in the queue also counts.
    fn wait_for_event(app: &tauri::App<tauri::test::MockRuntime>, count: &AtomicUsize) {
        use tauri::Emitter;
        for _ in 0..1000 {
            counter(app, "test-flush");
            app.emit("test-flush", ()).unwrap();
            if count.load(Ordering::SeqCst) > 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("Tauri delivered no event in 5 s");
    }

    fn files(d: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        for (n, text) in [
            ("a.txt", "a\n"),
            ("b.txt", "b\n"),
            ("c.txt", "c\n"),
            ("d.txt", "d\n"),
        ] {
            std::fs::write(d.join(n), text).unwrap();
        }
        (
            d.join("a.txt"),
            d.join("b.txt"),
            d.join("c.txt"),
            d.join("d.txt"),
        )
    }

    fn choice(side: Side, folder: bool, path: &Path) -> Option<Choice> {
        let path = path.to_path_buf();
        Some(Choice { side, folder, path })
    }

    fn name(text: &str) -> Chosen {
        Chosen::Waiting {
            name: text.to_owned(),
        }
    }

    /// Choose the two sides one after the other.
    fn choose_both(
        app: &tauri::App<tauri::test::MockRuntime>,
        folder: bool,
        before: &Path,
        after: &Path,
    ) -> Result<Chosen, String> {
        let waiting = Waiting::default();
        choose(app.handle(), &waiting, choice(Side::Before, folder, before))?;
        choose(app.handle(), &waiting, choice(Side::After, folder, after))
    }

    fn open_pair(app: &tauri::App<tauri::test::MockRuntime>) -> (String, String) {
        let open = app.state::<ipc::Open>();
        let guard = open.0.lock().unwrap();
        let c = guard.as_ref().unwrap().comparison().unwrap();
        (c.base, c.head)
    }

    #[test]
    fn chosen_files_open_in_a_new_tab_and_tell_the_page() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c, e) = files(d.path());
        let app = mock_app();
        assert_eq!(choose_both(&app, false, &a, &b), Ok(Chosen::Opened));
        let changed = counter(&app, "diffy-changed");
        let tabs_changed = counter(&app, "diffy-tabs-changed");
        assert_eq!(choose_both(&app, false, &c, &e), Ok(Chosen::Opened));
        assert_eq!(
            titles(&app),
            [
                ("a.txt \u{2194} b.txt".to_owned(), false),
                ("c.txt \u{2194} d.txt".to_owned(), true)
            ]
        );
        assert_eq!(open_pair(&app), ("c\n".to_owned(), "d\n".to_owned()));
        assert_eq!(
            (
                changed.load(Ordering::SeqCst),
                tabs_changed.load(Ordering::SeqCst)
            ),
            (1, 1)
        );
    }

    #[test]
    fn a_side_that_waits_can_change_its_side() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, ..) = files(d.path());
        let app = mock_app();
        let waiting = Waiting::default();
        swap(&waiting).unwrap();
        choose(app.handle(), &waiting, choice(Side::Before, false, &a)).unwrap();
        swap(&waiting).unwrap();
        let opened = choose(app.handle(), &waiting, choice(Side::Before, false, &b));
        assert_eq!(opened, Ok(Chosen::Opened));
        assert_eq!(open_pair(&app), ("b\n".to_owned(), "a\n".to_owned()));
    }

    #[test]
    fn one_dropped_file_or_folder_is_a_side_and_it_counts_once() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, ..) = files(d.path());
        let dropped = Dropped::default();
        let put = |paths: &[&Path]| {
            *dropped.0.lock().unwrap() = paths.iter().map(|p| p.to_path_buf()).collect();
        };
        put(&[&a]);
        assert_eq!(
            dropped_choice(&dropped, Side::After).ok(),
            choice(Side::After, false, &a)
        );
        dropped_choice(&dropped, Side::After).unwrap_err();
        put(&[d.path()]);
        let folder = dropped_choice(&dropped, Side::Before).ok();
        assert_eq!(folder, choice(Side::Before, true, d.path()));
        put(&[&a, &b]);
        dropped_choice(&dropped, Side::Before).unwrap_err();
    }

    #[test]
    fn the_page_gets_the_place_of_a_drag_and_no_path() {
        let drop = serde_json::to_value(Drag::Drop { x: 3.0, y: 4.0 }).unwrap();
        assert_eq!(
            drop,
            serde_json::json!({ "state": "drop", "x": 3.0, "y": 4.0 })
        );
    }

    #[test]
    fn the_same_chosen_pair_selects_its_tab() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c, e) = files(d.path());
        let app = mock_app();
        choose_both(&app, false, &a, &b).unwrap();
        choose_both(&app, false, &c, &e).unwrap();
        assert_eq!(choose_both(&app, false, &a, &b), Ok(Chosen::Opened));
        let list = titles(&app);
        assert_eq!(list.len(), 2);
        assert!(list[0].1);
        assert_eq!(open_pair(&app), ("a\n".to_owned(), "b\n".to_owned()));
    }

    #[test]
    fn a_cancel_changes_nothing_and_sends_no_event() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, _, _) = files(d.path());
        let app = mock_app();
        choose_both(&app, false, &a, &b).unwrap();
        let changed = counter(&app, "diffy-changed");
        let tabs_changed = counter(&app, "diffy-tabs-changed");
        assert_eq!(
            choose(app.handle(), &Waiting::default(), None),
            Ok(Chosen::Cancelled)
        );
        assert_eq!(titles(&app), [("a.txt \u{2194} b.txt".to_owned(), true)]);
        assert_eq!(
            (
                changed.load(Ordering::SeqCst),
                tabs_changed.load(Ordering::SeqCst)
            ),
            (0, 0)
        );
    }

    #[test]
    fn an_unreadable_chosen_file_is_an_error_that_names_it_and_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, _, _) = files(d.path());
        let app = mock_app();
        choose_both(&app, false, &a, &b).unwrap();
        let changed = counter(&app, "diffy-changed");
        let missing = d.path().join("missing.txt");
        // The message names the file that failed, and only that file.
        let named = |err: &str, failed: &Path, other: &Path| {
            err.starts_with(&format!("{}: ", failed.display()))
                && !err.contains(&other.display().to_string())
        };
        let err = choose_both(&app, false, &a, &missing).unwrap_err();
        assert!(named(&err, &missing, &a), "{err}");
        let err = choose_both(&app, false, &missing, &b).unwrap_err();
        assert!(named(&err, &missing, &b), "{err}");
        // A sparse file, which takes no disk space.
        let large = d.path().join("large.bin");
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(crate::ipc::MAX_SIDE_BYTES as u64 + 1).unwrap();
        let err = choose_both(&app, false, &a, &large).unwrap_err();
        let expected = format!("{} is larger than 67108864 bytes", large.display());
        assert_eq!(err, expected);
        assert_eq!(titles(&app).len(), 1);
        assert_eq!(changed.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn chosen_folders_open_in_a_tab_and_a_wrong_choice_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (a, ..) = files(d.path());
        let (old, new) = (d.path().join("old"), d.path().join("new"));
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        let app = mock_app();
        let changed = counter(&app, "diffy-changed");
        assert_eq!(
            choose(app.handle(), &Waiting::default(), None),
            Ok(Chosen::Cancelled)
        );
        let err = choose_both(&app, true, &old, &a).unwrap_err();
        assert!(err.contains("a.txt"), "{err}");
        assert_eq!(changed.load(Ordering::SeqCst), 0);
        assert_eq!(titles(&app), [("New tab".to_owned(), true)]);
        assert_eq!(choose_both(&app, true, &old, &new), Ok(Chosen::Opened));
        assert_eq!(titles(&app), [("old \u{2194} new".to_owned(), true)]);
        // The page drops the file that the tab before showed.
        wait_for_event(&app, &changed);
        assert_eq!(changed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_project_opens_with_its_review_database() {
        let d = tempfile::tempdir().unwrap();
        let project = d.path().join("shop");
        std::fs::create_dir(&project).unwrap();
        crate::testutil::init_with_a_txt(&project, "one\n", "first");
        std::fs::write(project.join("a.txt"), "two\n").unwrap();
        let db = d.path().join("diffy.db");
        let app = mock_app();
        let open = |folder| open_folder_as_project(app.handle(), folder, Some(&db));
        assert_eq!(open(Some(project)), Ok(Chosen::Opened));
        assert_eq!(titles(&app), [("shop".to_owned(), true)]);
        let repository = app.state::<ipc::Repository>();
        let kept = repository.0.lock().unwrap().as_ref().unwrap().db.clone();
        assert_eq!(kept, Some(db.clone()));
        // A cancel and a folder with no repository change nothing.
        assert_eq!(open(None), Ok(Chosen::Cancelled));
        let empty = d.path().join("notes");
        std::fs::create_dir(&empty).unwrap();
        let error = open(Some(empty)).unwrap_err();
        assert!(error.contains("notes"), "{error}");
        assert_eq!(titles(&app), [("shop".to_owned(), true)]);
    }

    #[test]
    fn a_side_waits_for_the_other_one_in_either_order() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, ..) = files(d.path());
        let app = mock_app();
        let waiting = Waiting::default();
        let take = |choice| choose(app.handle(), &waiting, choice);
        assert_eq!(take(choice(Side::After, false, &b)), Ok(name("b.txt")));
        assert_eq!(titles(&app), [("New tab".to_owned(), true)]);
        // A cancel keeps the side that waits.
        assert_eq!(take(None), Ok(Chosen::Cancelled));
        assert_eq!(take(choice(Side::Before, false, &a)), Ok(Chosen::Opened));
        assert_eq!(open_pair(&app), ("a\n".to_owned(), "b\n".to_owned()));
        // The next side starts a new pair.
        assert_eq!(take(choice(Side::After, false, &a)), Ok(name("a.txt")));
    }

    #[test]
    fn a_newer_choice_replaces_the_same_side_and_the_other_kind() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c, _) = files(d.path());
        let app = mock_app();
        let waiting = Waiting::default();
        let take = |choice| choose(app.handle(), &waiting, choice);
        take(choice(Side::Before, false, &a)).unwrap();
        assert_eq!(take(choice(Side::Before, false, &c)), Ok(name("c.txt")));
        // A folder does not compare with a file: the file no longer waits.
        let folder = d.path().join("old");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(take(choice(Side::After, true, &folder)), Ok(name("old")));
        assert_eq!(take(choice(Side::After, false, &b)), Ok(name("b.txt")));
        take(choice(Side::Before, false, &c)).unwrap();
        assert_eq!(open_pair(&app), ("c\n".to_owned(), "b\n".to_owned()));
    }

    #[test]
    fn a_side_that_does_not_open_leaves_the_other_one_waiting() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, ..) = files(d.path());
        let app = mock_app();
        let waiting = Waiting::default();
        let take = |choice| choose(app.handle(), &waiting, choice);
        take(choice(Side::Before, false, &a)).unwrap();
        let missing = d.path().join("missing.txt");
        take(choice(Side::After, false, &missing)).unwrap_err();
        assert_eq!(take(choice(Side::After, false, &b)), Ok(Chosen::Opened));
        assert_eq!(open_pair(&app), ("a\n".to_owned(), "b\n".to_owned()));
    }

    #[test]
    fn the_reply_has_the_shape_that_the_page_reads() {
        let json = |reply: &Chosen| serde_json::to_string(reply).unwrap();
        assert_eq!(json(&Chosen::Opened), r#"{"state":"opened"}"#);
        assert_eq!(json(&Chosen::Cancelled), r#"{"state":"cancelled"}"#);
        assert_eq!(
            json(&name("a.txt")),
            r#"{"state":"waiting","name":"a.txt"}"#
        );
        assert_eq!(
            serde_json::from_str::<Side>("\"before\"").unwrap(),
            Side::Before
        );
    }

    #[test]
    fn the_capability_grants_no_dialog_or_file_system_permission() {
        // Q87: Rust opens the dialog, so the page needs no permission for it.
        let capability = include_str!("../capabilities/main.json");
        assert!(!capability.contains("dialog"), "{capability}");
        assert!(!capability.contains("fs:"), "{capability}");
    }
}
