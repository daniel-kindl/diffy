//! Open two files (C-02b, Q87) or two folders (FD-01) that the person chooses in
//! the dialog of the system.
//!
//! Rust opens the dialog. The page has no dialog permission and never names a
//! path: it only asks Rust to choose the files, and Rust opens the comparison.

use std::path::PathBuf;

/// What happened to a request to choose two files.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Opened {
    /// The two files are read and shown in a tab.
    Opened,
    /// The person closed a dialog with no file. Nothing changed.
    Cancelled,
}

/// Show the two chosen files like a second `diffy <left> <right>`: in a tab of
/// their own, or in the tab that already shows them. `None` is a cancel. A
/// file that cannot be read is an error that names it, and nothing changes.
pub fn open_chosen<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    chosen: Option<(PathBuf, PathBuf)>,
) -> Result<Opened, String> {
    let Some((left, right)) = chosen else {
        return Ok(Opened::Cancelled);
    };
    let read = |path: &PathBuf| {
        crate::cli::read_snapshot(path).map_err(|e| {
            let (error, name) = (e.to_string(), path.display().to_string());
            // Some errors name the file already.
            if error.starts_with(&name) {
                error
            } else {
                format!("{name}: {error}")
            }
        })
    };
    let start = crate::Startup {
        session: Some(crate::ipc::Session::new(read(&left)?, read(&right)?)),
        ..crate::Startup::default()
    };
    crate::open_start(app, start, None)?;
    Ok(Opened::Opened)
}

/// Ask for the left file, then the right file. A cancel of either dialog is
/// `None`. It blocks until the person answers, so never call it on the main
/// thread: the dialog waits for the main thread.
fn pick_pair<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<(PathBuf, PathBuf)> {
    let left = pick(app, "Choose the base file (left side)")?;
    let right = pick(app, "Choose the head file (right side)")?;
    Some((left, right))
}

fn pick<R: tauri::Runtime>(app: &tauri::AppHandle<R>, title: &str) -> Option<PathBuf> {
    dialog(app, title).blocking_pick_file()?.into_path().ok()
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

/// The page asks Rust to choose two files. It sends no path (Q87). The dialogs
/// and the reads run off the main thread.
#[tauri::command]
pub async fn open_files(app: tauri::AppHandle) -> Result<Opened, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let chosen = pick_pair(&app);
        open_chosen(&app, chosen)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Show the two chosen folders like a second `diffy <folder> <folder>`.
pub fn open_chosen_folders<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    chosen: Option<(PathBuf, PathBuf)>,
) -> Result<Opened, String> {
    let Some((left, right)) = chosen else {
        return Ok(Opened::Cancelled);
    };
    let start = crate::startup_for(crate::cli::Launch::Folders { left, right })?;
    crate::open_start(app, start, None)?;
    Ok(Opened::Opened)
}

fn pick_folder<R: tauri::Runtime>(app: &tauri::AppHandle<R>, title: &str) -> Option<PathBuf> {
    dialog(app, title).blocking_pick_folder()?.into_path().ok()
}

/// The page asks Rust to choose two folders, as `open_files` does for files.
#[tauri::command]
pub async fn open_folders(app: tauri::AppHandle) -> Result<Opened, String> {
    crate::ipc::off_main_thread(app, |app| {
        // A cancel of the first dialog does not open the second.
        let chosen = pick_folder(app, "Choose the base folder (left side)").and_then(|left| {
            Some((
                left,
                pick_folder(app, "Choose the head folder (right side)")?,
            ))
        });
        open_chosen_folders(app, chosen)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ipc, live, revisions, tabs};
    use std::path::Path;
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
        assert_eq!(open_chosen(app.handle(), Some((a, b))), Ok(Opened::Opened));
        let changed = counter(&app, "diffy-changed");
        let tabs_changed = counter(&app, "diffy-tabs-changed");
        assert_eq!(open_chosen(app.handle(), Some((c, e))), Ok(Opened::Opened));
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
    fn the_same_chosen_pair_selects_its_tab() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c, e) = files(d.path());
        let app = mock_app();
        open_chosen(app.handle(), Some((a.clone(), b.clone()))).unwrap();
        open_chosen(app.handle(), Some((c, e))).unwrap();
        assert_eq!(open_chosen(app.handle(), Some((a, b))), Ok(Opened::Opened));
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
        open_chosen(app.handle(), Some((a, b))).unwrap();
        let changed = counter(&app, "diffy-changed");
        let tabs_changed = counter(&app, "diffy-tabs-changed");
        assert_eq!(open_chosen(app.handle(), None), Ok(Opened::Cancelled));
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
        open_chosen(app.handle(), Some((a.clone(), b.clone()))).unwrap();
        let changed = counter(&app, "diffy-changed");
        let missing = d.path().join("missing.txt");
        // The message names the file that failed, and only that file.
        let named = |err: &str, failed: &Path, other: &Path| {
            err.starts_with(&format!("{}: ", failed.display()))
                && !err.contains(&other.display().to_string())
        };
        let err = open_chosen(app.handle(), Some((a.clone(), missing.clone()))).unwrap_err();
        assert!(named(&err, &missing, &a), "{err}");
        let err = open_chosen(app.handle(), Some((missing.clone(), b.clone()))).unwrap_err();
        assert!(named(&err, &missing, &b), "{err}");
        // A sparse file, which takes no disk space.
        let large = d.path().join("large.bin");
        let file = std::fs::File::create(&large).unwrap();
        file.set_len(crate::ipc::MAX_SIDE_BYTES as u64 + 1).unwrap();
        let err = open_chosen(app.handle(), Some((a.clone(), large.clone()))).unwrap_err();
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
            open_chosen_folders(app.handle(), None),
            Ok(Opened::Cancelled)
        );
        let err = open_chosen_folders(app.handle(), Some((old.clone(), a.clone()))).unwrap_err();
        assert!(err.contains("a.txt"), "{err}");
        assert_eq!(changed.load(Ordering::SeqCst), 0);
        assert_eq!(titles(&app), [("New tab".to_owned(), true)]);
        assert_eq!(
            open_chosen_folders(app.handle(), Some((old, new))),
            Ok(Opened::Opened)
        );
        assert_eq!(titles(&app), [("old \u{2194} new".to_owned(), true)]);
        // The page drops the file that the tab before showed.
        wait_for_event(&app, &changed);
        assert_eq!(changed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_reply_is_a_plain_word_for_the_page() {
        assert_eq!(
            serde_json::to_string(&Opened::Opened).unwrap(),
            "\"opened\""
        );
        assert_eq!(
            serde_json::to_string(&Opened::Cancelled).unwrap(),
            "\"cancelled\""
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
