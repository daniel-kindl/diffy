//! The projects of the start screen: the recent ones (#688) and the ones that Diffy finds
//! (#715). Rust keeps the paths. The page gets an id for each one and sends only that id
//! back (Q87).

use crate::files::{Chosen, open_folder_as_project};
use crate::revisions::short;
use crate::sessions::connect;
use diffy_git::Head;
use serde::Serialize;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

/// The most projects on the start screen.
const MAX_SHOWN: usize = 5;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// The folder, for the eye only.
    pub place: String,
    /// The branch or the commit. A recent project has it when the search found it too.
    pub branch: Option<String>,
    /// It is a worktree of the project before it.
    pub linked: bool,
}

impl Project {
    fn new(path: &str, home: Option<&Path>) -> Self {
        let place = place_of(path, home);
        Self {
            id: id_of(path),
            name: Path::new(path)
                .file_name()
                .map_or_else(|| place.clone(), |n| n.to_string_lossy().into_owned()),
            place,
            branch: None,
            linked: false,
        }
    }
}

/// The folders that the searches found, by the id that the page has.
#[derive(Default)]
pub struct Found(Mutex<HashMap<String, PathBuf>>);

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

fn list_in(db: &Path, home: Option<&Path>) -> Result<Vec<Project>, String> {
    Ok(paths(db)?
        .iter()
        .take(MAX_SHOWN)
        .map(|path| Project::new(path, home))
        .collect())
}

/// Look for the projects below the home folder and beside the recent ones.
fn find_in(db: Option<&Path>, home: Option<&Path>, found: &Found) -> Result<Vec<Project>, String> {
    let beside: Vec<PathBuf> = db
        .map_or_else(|| Ok(Vec::new()), paths)?
        .iter()
        .filter_map(|path| Path::new(path).parent().map(Path::to_owned))
        .collect();
    let mut folders = HashMap::new();
    let list = diffy_git::projects::find(home, &beside)
        .into_iter()
        .filter_map(|project| {
            // A name that is not Unicode would reach the page as another one.
            let mut shown = Project::new(project.folder.to_str()?, home);
            shown.linked = project.linked;
            shown.branch = Some(match project.head {
                Head::Branch(name) | Head::Unborn(name) => name,
                Head::Detached(id) => short(&id),
            });
            folders.insert(shown.id.clone(), project.folder);
            Some(shown)
        })
        .collect();
    // An older search can end later. An id stays the same, so both can add.
    found.0.lock().map_err(|e| e.to_string())?.extend(folders);
    Ok(list)
}

fn open_in<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: Option<&Path>,
    found: &Found,
    id: &str,
) -> Result<Chosen, String> {
    let recent = db.map_or_else(|| Ok(Vec::new()), paths)?;
    let path = match recent.into_iter().find(|path| id_of(path) == id) {
        Some(path) => Some(path.into()),
        None => found.0.lock().map_err(|e| e.to_string())?.get(id).cloned(),
    }
    .ok_or("the folder of this project is missing")?;
    open_folder_as_project(app, Some(path), db)
}

/// The home folder without links, as the projects have it: `/home` can be a link.
fn home_of(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path().home_dir().ok()?.canonicalize().ok()
}

/// The recent projects. A folder on a drive that does not answer can take long, so the
/// check runs off the main thread.
#[tauri::command]
pub async fn recent_projects(app: tauri::AppHandle) -> Result<Vec<Project>, String> {
    crate::ipc::off_main_thread(app, |app| {
        let home = home_of(app);
        crate::review_db(app).map_or_else(|| Ok(Vec::new()), |db| list_in(&db, home.as_deref()))
    })
    .await
}

/// The projects that Diffy finds. It can take seconds, so the page shows the recent ones
/// meanwhile.
#[tauri::command]
pub async fn find_projects(app: tauri::AppHandle) -> Result<Vec<Project>, String> {
    crate::ipc::off_main_thread(app, |app| {
        let home = home_of(app);
        find_in(
            crate::review_db(app).as_deref(),
            home.as_deref(),
            &app.state::<Found>(),
        )
    })
    .await
}

#[tauri::command]
pub async fn open_listed_project(app: tauri::AppHandle, id: String) -> Result<Chosen, String> {
    crate::ipc::off_main_thread(app, move |app| {
        open_in(
            app,
            crate::review_db(app).as_deref(),
            &app.state::<Found>(),
            &id,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ipc, live, revisions, tabs};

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
        let found = Found::default();
        let open_id = |id: &str| open_in(app.handle(), Some(&db), &found, id);
        assert_eq!(open_id(&shop.id), Ok(Chosen::Opened));
        assert_eq!(names(None)[0].0, "shop");
        let repository = app.state::<ipc::Repository>();
        let shown = repository.0.lock().unwrap().as_ref().unwrap().root.clone();
        assert_eq!(shown.file_name().unwrap(), "shop");

        // The page cannot name a folder, and a folder that is gone is not offered.
        let path = root.join("blog").display().to_string();
        open_id(&path).unwrap_err();

        // A project that never opened is found beside them, and it opens by its id.
        std::fs::create_dir(root.join("new")).unwrap();
        crate::testutil::init_with_a_txt(&root.join("new"), "one\n", "first");
        let list = find_in(Some(&db), None, &found).unwrap();
        let row = |p: &Project| (p.name.clone(), p.branch.is_some(), p.linked);
        assert_eq!(
            list.iter().map(row).collect::<Vec<_>>(),
            ["blog", "new", "shop"].map(|name| (name.to_owned(), true, false))
        );
        crate::shown::assert_shown(&list);
        assert_eq!(list[2].id, shop.id, "a recent project is the same one");
        assert_eq!(open_id(&list[1].id), Ok(Chosen::Opened));
        assert_eq!(names(None)[0].0, "new");
        std::fs::remove_dir_all(root.join("blog")).unwrap();
        assert_eq!(names(None).len(), 2);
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
