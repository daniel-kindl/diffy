//! The data folder (A-01, #562): where Diffy keeps its database, the copy of
//! the database before a migration, the update file (Q77), and later the
//! config file (A-02) and the log (H-01).
//!
//! - By default, Diffy uses the app data folder of the OS.
//! - Portable mode: when a folder named `diffy-data` is next to the app, Diffy
//!   uses that folder. Next to the app means the folder of the AppImage file,
//!   or the folder of the executable.
//! - If the portable folder cannot be written, Diffy does not use the app data
//!   folder in its place. It saves no sessions, reviews or profiles for the run
//!   and tells the person.
//!
//! The folder is selected once, at start.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

/// The name of the folder that turns on the portable mode.
pub const PORTABLE_DIR: &str = "diffy-data";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The app data folder of the OS.
    AppData,
    /// A `diffy-data` folder next to the app.
    Portable,
}

/// The data folder of this run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Folder {
    pub mode: Mode,
    pub path: PathBuf,
}

/// The folder that holds the app: the folder of the AppImage file when Diffy
/// runs as an AppImage, else the folder of the executable. An AppImage runs
/// from a mounted image, so its executable is not next to the AppImage file.
pub fn app_folder(appimage: Option<&OsStr>, exe: Option<&Path>) -> Option<PathBuf> {
    match appimage.filter(|p| !p.is_empty()) {
        Some(file) => Path::new(file).parent().map(Path::to_path_buf),
        None => exe.and_then(Path::parent).map(Path::to_path_buf),
    }
    .filter(|dir| !dir.as_os_str().is_empty())
}

/// Select the data folder. A `diffy-data` folder in `app_folder` wins, and it
/// must be writable. Else the app data folder of the OS, which is created if
/// needed.
pub fn select(app_folder: Option<&Path>, app_data: Option<PathBuf>) -> Result<Folder, String> {
    if let Some(dir) = app_folder
        .map(|d| d.join(PORTABLE_DIR))
        .filter(|d| d.is_dir())
    {
        return match check_writable(&dir) {
            Ok(()) => Ok(Folder {
                mode: Mode::Portable,
                path: dir,
            }),
            Err(e) => Err(format!(
                "The portable data folder {} cannot be written ({e}). Diffy saves no sessions, reviews or profiles in this run.",
                dir.display()
            )),
        };
    }
    let dir = app_data.ok_or_else(|| {
        "Diffy has no app data folder. Diffy saves no sessions, reviews or profiles in this run.".to_string()
    })?;
    std::fs::create_dir_all(&dir).map_err(|e| {
        format!(
            "Diffy cannot create its data folder {} ({e}). Diffy saves no sessions, reviews or profiles in this run.",
            dir.display()
        )
    })?;
    Ok(Folder {
        mode: Mode::AppData,
        path: dir,
    })
}

/// The name of the file that the write check makes and removes.
const WRITE_CHECK: &str = ".diffy-write-check";

/// Write and remove a small file, to know that the folder can be written.
fn check_writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(WRITE_CHECK);
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)
}

/// The data folder of this run, or the reason why there is none.
pub struct Data(pub Result<Folder, String>);

/// Select the data folder of this run. It runs once, at start.
pub fn init<R: Runtime>(app: &AppHandle<R>) -> Data {
    let appimage = std::env::var_os("APPIMAGE");
    let exe = std::env::current_exe().ok();
    let folder = app_folder(appimage.as_deref(), exe.as_deref());
    let data = select(folder.as_deref(), app.path().app_data_dir().ok());
    if let Err(e) = &data {
        eprintln!("diffy: {e}");
    }
    Data(data)
}

/// The data folder of this run, or `None` when there is none.
pub fn dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.try_state::<Data>()
        .and_then(|d| d.0.as_ref().ok().map(|f| f.path.clone()))
}

/// The data folder of this run, for the page.
#[tauri::command]
pub fn data_folder(data: tauri::State<'_, Data>) -> Result<Folder, String> {
    data.0.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_appimage_uses_the_folder_of_the_appimage_file() {
        assert_eq!(
            app_folder(
                Some(OsStr::new("/home/a/apps/Diffy.AppImage")),
                Some(Path::new("/tmp/.mount_Diffy/usr/bin/diffy-desktop"))
            ),
            Some(PathBuf::from("/home/a/apps"))
        );
    }

    #[test]
    fn another_build_uses_the_folder_of_the_executable() {
        let exe = Path::new("/opt/diffy/diffy-desktop.exe");
        assert_eq!(
            app_folder(None, Some(exe)),
            Some(PathBuf::from("/opt/diffy"))
        );
        // An empty APPIMAGE is not an AppImage.
        assert_eq!(
            app_folder(Some(OsStr::new("")), Some(exe)),
            Some(PathBuf::from("/opt/diffy"))
        );
        assert_eq!(app_folder(None, None), None);
        assert_eq!(app_folder(Some(OsStr::new("Diffy.AppImage")), None), None);
    }

    #[test]
    fn without_a_portable_folder_the_app_data_folder_is_used_and_created() {
        let root = tempfile::tempdir().unwrap();
        let app = root.path().join("app");
        std::fs::create_dir(&app).unwrap();
        let app_data = root.path().join("data").join("dev.diffy.app");
        let folder = select(Some(&app), Some(app_data.clone())).unwrap();
        assert_eq!(
            folder,
            Folder {
                mode: Mode::AppData,
                path: app_data.clone()
            }
        );
        assert!(app_data.is_dir());
        // Nothing is made next to the app.
        assert!(!app.join(PORTABLE_DIR).exists());
    }

    #[test]
    fn a_portable_folder_next_to_the_app_is_used() {
        let root = tempfile::tempdir().unwrap();
        let portable = root.path().join(PORTABLE_DIR);
        std::fs::create_dir(&portable).unwrap();
        let app_data = root.path().join("app-data");
        let folder = select(Some(root.path()), Some(app_data.clone())).unwrap();
        assert_eq!(
            folder,
            Folder {
                mode: Mode::Portable,
                path: portable.clone()
            }
        );
        // The write check leaves nothing, and the app data folder is not made.
        assert_eq!(std::fs::read_dir(&portable).unwrap().count(), 0);
        assert!(!app_data.exists());
    }

    #[test]
    fn a_file_named_like_the_portable_folder_is_not_a_portable_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(PORTABLE_DIR), b"").unwrap();
        let app_data = root.path().join("app-data");
        let folder = select(Some(root.path()), Some(app_data.clone())).unwrap();
        assert_eq!(folder.mode, Mode::AppData);
    }

    #[test]
    fn a_portable_folder_that_cannot_be_written_keeps_no_data_and_says_why() {
        let root = tempfile::tempdir().unwrap();
        let portable = root.path().join(PORTABLE_DIR);
        // A folder in the place of the check file makes the write fail on
        // each system, also for an administrator.
        std::fs::create_dir_all(portable.join(WRITE_CHECK)).unwrap();
        let app_data = root.path().join("app-data");
        let message = select(Some(root.path()), Some(app_data.clone())).unwrap_err();
        assert!(message.contains(PORTABLE_DIR), "{message}");
        assert!(message.contains("saves no sessions"), "{message}");
        // No silent fall back to the app data folder.
        assert!(!app_data.exists());
    }

    #[test]
    fn no_app_data_folder_keeps_no_data_and_says_why() {
        let root = tempfile::tempdir().unwrap();
        let message = select(Some(root.path()), None).unwrap_err();
        assert!(message.contains("saves no sessions"), "{message}");
        // An app data folder that cannot be made: a file is in its place.
        let blocked = root.path().join("file");
        std::fs::write(&blocked, b"").unwrap();
        let message = select(None, Some(blocked.join("dev.diffy.app"))).unwrap_err();
        assert!(message.contains("cannot create"), "{message}");
    }

    #[test]
    fn the_page_gets_the_mode_and_the_path() {
        let folder = Folder {
            mode: Mode::Portable,
            path: PathBuf::from("/a/diffy-data"),
        };
        assert_eq!(
            serde_json::to_value(folder).unwrap(),
            serde_json::json!({ "mode": "portable", "path": "/a/diffy-data" })
        );
    }

    #[test]
    fn the_app_uses_the_selected_folder_and_none_after_a_failure() {
        let app = tauri::test::mock_app();
        assert_eq!(dir(app.handle()), None, "no folder before init");
        app.manage(Data(Err("no".into())));
        assert_eq!(dir(app.handle()), None);
        let app = tauri::test::mock_app();
        app.manage(Data(Ok(Folder {
            mode: Mode::AppData,
            path: PathBuf::from("/d"),
        })));
        assert_eq!(dir(app.handle()), Some(PathBuf::from("/d")));
    }
}
