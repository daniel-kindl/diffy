//! The recent projects of the start screen (#688). Rust keeps the paths. The page
//! gets an id for each one and sends only that id back (Q87).

use crate::files::{Chosen, open_folder_as_project};
use crate::sessions::connect;
use serde::Serialize;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

/// The most projects on the start screen.
const MAX_SHOWN: usize = 5;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RecentProject {
    pub id: String,
    pub name: String,
    /// The folder, for the eye only.
    pub place: String,
}

/// The name of a path for the page. It is no path and it lives as long as the process.
fn id_of(path: &str) -> String {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Keep the project as the newest one. A list that cannot be written stops nothing.
pub fn remember(db: Option<&Path>, root: &Path) {
    // A path that is not Unicode cannot be kept as text without a change.
    let (Some(db), Some(root)) = (db, root.to_str()) else {
        return;
    };
    let added = connect(db)
        .and_then(|conn| diffy_storage::recent::add(&conn, root).map_err(|e| e.to_string()));
    if let Err(e) = added {
        tracing::warn!("the recent projects are not saved: {e}");
    }
}

/// The projects whose folder is there now.
fn paths(db: &Path) -> Result<Vec<String>, String> {
    let mut paths = diffy_storage::recent::list(&connect(db)?).map_err(|e| e.to_string())?;
    paths.retain(|path| Path::new(path).is_dir());
    Ok(paths)
}

/// The folder as the person writes it: with `~` for the home folder on Linux.
fn place_of(path: &str, home: Option<&Path>) -> String {
    let inside = home
        .filter(|_| !cfg!(windows))
        .and_then(|home| Path::new(path).strip_prefix(home).ok())
        .filter(|rest| !rest.as_os_str().is_empty());
    match inside {
        Some(rest) => format!("~/{}", rest.display()),
        None => crate::shown::shown(path),
    }
}

fn list_in(db: &Path, home: Option<&Path>) -> Result<Vec<RecentProject>, String> {
    Ok(paths(db)?
        .into_iter()
        .take(MAX_SHOWN)
        .map(|path| {
            let place = place_of(&path, home);
            RecentProject {
                id: id_of(&path),
                name: Path::new(&path)
                    .file_name()
                    .map_or_else(|| place.clone(), |n| n.to_string_lossy().into_owned()),
                place,
            }
        })
        .collect())
}

fn open_in<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &Path,
    id: &str,
) -> Result<Chosen, String> {
    let path = paths(db)?
        .into_iter()
        .find(|path| id_of(path) == id)
        .ok_or("the folder of this project is missing")?;
    open_folder_as_project(app, Some(path.into()), Some(db))
}

/// The projects for the start screen. A folder on a drive that does not answer can
/// take long, so the check runs off the main thread.
#[tauri::command]
pub async fn recent_projects(app: tauri::AppHandle) -> Result<Vec<RecentProject>, String> {
    crate::ipc::off_main_thread(app, |app| {
        let home = tauri::Manager::path(app).home_dir().ok();
        crate::review_db(app).map_or_else(|| Ok(Vec::new()), |db| list_in(&db, home.as_deref()))
    })
    .await
}

#[tauri::command]
pub async fn open_recent_project(app: tauri::AppHandle, id: String) -> Result<Chosen, String> {
    crate::ipc::off_main_thread(app, move |app| {
        let db = crate::review_db(app).ok_or("the app has no data folder")?;
        open_in(app, &db, &id)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ipc, live, revisions, tabs};
    use tauri::Manager;

    #[test]
    fn a_project_that_opened_is_offered_and_opens_again_by_its_id() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let db = root.join("diffy.db");
        for name in ["shop", "blog"] {
            std::fs::create_dir(root.join(name)).unwrap();
            crate::testutil::init_with_a_txt(&root.join(name), "one\n", "first");
        }
        let app = tauri::test::mock_app();
        app.manage(ipc::Open::default());
        app.manage(ipc::Repository::default());
        app.manage(revisions::RenameJob::default());
        app.manage(tabs::Tabs::default());
        app.manage(live::Live::default());
        let open = |name: &str| {
            open_folder_as_project(app.handle(), Some(root.join(name)), Some(&db)).unwrap()
        };
        let names = |home: Option<&Path>| -> Vec<(String, String)> {
            list_in(&db, home)
                .unwrap()
                .into_iter()
                .map(|p| (p.name, p.place))
                .collect()
        };
        assert!(names(None).is_empty());
        open("shop");
        open("blog");
        assert_eq!(names(None)[0].0, "blog", "the newest one is first");
        if cfg!(not(windows)) {
            assert_eq!(names(Some(&root))[1], ("shop".into(), "~/shop".into()));
        }

        let shop = list_in(&db, None).unwrap().remove(1);
        assert_eq!(open_in(app.handle(), &db, &shop.id), Ok(Chosen::Opened));
        assert_eq!(names(None)[0].0, "shop");
        let repository = app.state::<ipc::Repository>();
        let shown = repository.0.lock().unwrap().as_ref().unwrap().root.clone();
        assert_eq!(shown.file_name().unwrap(), "shop");

        // The page cannot name a folder, and a folder that is gone is not offered.
        let path = root.join("blog").display().to_string();
        open_in(app.handle(), &db, &path).unwrap_err();
        std::fs::remove_dir_all(root.join("blog")).unwrap();
        assert_eq!(names(None).len(), 1);
        live::invalidate(app.handle());
    }

    #[test]
    fn a_folder_that_did_not_open_is_not_a_recent_project() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("diffy.db");
        let notes = d.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        let app = tauri::test::mock_app();
        open_folder_as_project(app.handle(), Some(notes), Some(&db)).unwrap_err();
        assert!(list_in(&db, None).unwrap().is_empty());
    }
}
