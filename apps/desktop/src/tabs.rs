//! The tabs of the one app instance (Q25): one tab for each comparison or review
//! session, with the page showing one at a time.
//!
//! The active tab's state lives where it always did: the open comparison (`Open`)
//! and the repository (`Repository`). So every command works on the active tab
//! with no change. A tab that is not active keeps its two states in a stash, and
//! a switch swaps them. Opening a source that already has a tab selects that tab.

use crate::folders::FolderComparison;
use crate::ipc::{Base, Open, RepoState, Repository, Revisions, Session};
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// What a tab keeps while it is not the active one.
#[derive(Default)]
struct Stash {
    session: Option<Session>,
    repository: Option<RepoState>,
}

struct Tab {
    id: u64,
    /// `None` for the active tab: its state is in `Open` and `Repository`.
    stash: Option<Stash>,
    /// The two folders that the tab compares (FD-01). The tab keeps them also
    /// while it is active, so a switch moves nothing.
    folder: Option<Arc<FolderComparison>>,
}

#[derive(Default)]
struct List {
    tabs: Vec<Tab>,
    active: u64,
    next: u64,
}

#[derive(Default)]
pub struct Tabs(Mutex<List>);

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct TabDto {
    pub id: u64,
    pub title: String,
    pub active: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct TabsDto {
    pub tabs: Vec<TabDto>,
}

/// The title of a tab: the repository folder (and the two revisions), the names of
/// two folders, the two source names of a comparison, or "New tab" when nothing is
/// open.
fn title_of(
    session: Option<&Session>,
    repository: Option<&RepoState>,
    folder: Option<&FolderComparison>,
) -> String {
    let name = |p: &str| {
        std::path::Path::new(p)
            .file_name()
            .map_or_else(|| p.to_owned(), |n| n.to_string_lossy().into_owned())
    };
    if let Some(r) = repository {
        let folder = r.root.file_name().map_or_else(
            || crate::shown::shown(&r.root.display().to_string()),
            |n| n.to_string_lossy().into_owned(),
        );
        return match &r.revisions {
            Some(Revisions {
                base: Base::Folder { before, after, .. },
                ..
            }) => {
                let name = crate::revisions::folder_name;
                format!("{} \u{2194} {}", name(before), name(after))
            }
            Some(
                v @ Revisions {
                    base: Base::Commit(base),
                    ..
                },
            ) => format!(
                "{folder}: {}..{}",
                crate::revisions::short(base),
                v.head
                    .as_deref()
                    .map_or_else(|| "working copy".to_owned(), crate::revisions::short)
            ),
            None => folder,
        };
    }
    if let Some(f) = folder {
        let (l, r) = f.roots();
        let text = |p: std::path::PathBuf| crate::shown::shown(&name(&p.display().to_string()));
        return format!("{} \u{2194} {}", text(l), text(r));
    }
    match session {
        Some(s) => {
            let (l, r) = s.labels();
            match (l.as_str(), r.as_str()) {
                // A new or a deleted file has a name on one side only.
                ("/dev/null", file) | (file, "/dev/null") => name(file),
                _ => format!("{} \u{2194} {}", name(&l), name(&r)),
            }
        }
        None => "New tab".to_owned(),
    }
}

/// The key that finds a tab again: the repository folder (and the revisions), the
/// two folders, or the two file paths. A pasted text has none, so it always opens
/// a tab.
fn key_of(
    session: Option<&Session>,
    repository: Option<&RepoState>,
    folder: Option<&FolderComparison>,
) -> Option<String> {
    if let Some(r) = repository {
        return Some(match &r.revisions {
            Some(v) => format!(
                "repo:{}@{}..{}",
                r.review_root().display(),
                v.base,
                v.head.as_deref().unwrap_or("worktree")
            ),
            None => format!("repo:{}", r.root.display()),
        });
    }
    if let Some(f) = folder {
        let (l, r) = f.roots();
        // No path has a NUL, and a path can have each other separator.
        return Some(format!("folders:{}\0{}", l.display(), r.display()));
    }
    let s = session.filter(|s| s.is_file_pair())?;
    let (l, r) = s.labels();
    Some(format!("files:{l}|{r}"))
}

impl Tab {
    fn empty(id: u64) -> Self {
        Self {
            id,
            stash: None,
            folder: None,
        }
    }

    /// The tab goes away, or shows something else: its folders are not compared
    /// any more.
    fn close_folder(&mut self) {
        if let Some(folder) = self.folder.take() {
            folder.stop();
        }
    }
}

impl List {
    /// The first tab exists from the start: the one that holds what is open.
    fn ensure(&mut self) {
        if self.tabs.is_empty() {
            self.next = 2;
            self.active = 1;
            self.tabs.push(Tab::empty(1));
        }
    }

    fn active_tab(&mut self) -> Option<&mut Tab> {
        let active = self.active;
        self.tabs.iter_mut().find(|t| t.id == active)
    }
}

type RepositoryState = Mutex<Option<RepoState>>;

/// Take the active state out of `Open` and `Repository`. The lock order is the
/// usual one, the repository and then the comparison.
fn take_active(repository: &RepositoryState, open: &Open) -> Result<Stash, String> {
    let mut repo = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let mut session = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    Ok(Stash {
        session: session.take(),
        repository: repo.take(),
    })
}

fn put_active(repository: &RepositoryState, open: &Open, stash: Stash) -> Result<(), String> {
    let mut repo = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let mut session = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    *session = stash.session;
    *repo = stash.repository;
    Ok(())
}

impl Tabs {
    fn dto(list: &List, repository: &RepositoryState, open: &Open) -> Result<TabsDto, String> {
        let repo = repository
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        let session = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?;
        Ok(TabsDto {
            tabs: list
                .tabs
                .iter()
                .map(|t| TabDto {
                    id: t.id,
                    title: match &t.stash {
                        Some(s) => title_of(
                            s.session.as_ref(),
                            s.repository.as_ref(),
                            t.folder.as_deref(),
                        ),
                        None => title_of(session.as_ref(), repo.as_ref(), t.folder.as_deref()),
                    },
                    active: t.id == list.active,
                })
                .collect(),
        })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, List>, String> {
        self.0.lock().map_err(|_| "the tabs are locked".to_owned())
    }

    /// The id of the active tab and the number of tabs.
    pub fn shape(&self) -> Result<(u64, usize), String> {
        let mut list = self.lock()?;
        list.ensure();
        Ok((list.active, list.tabs.len()))
    }

    pub fn list(&self, repository: &RepositoryState, open: &Open) -> Result<TabsDto, String> {
        let mut list = self.lock()?;
        list.ensure();
        Self::dto(&list, repository, open)
    }

    /// A new tab with nothing open: the state of the active tab is kept in its stash.
    pub fn new_tab(&self, repository: &RepositoryState, open: &Open) -> Result<TabsDto, String> {
        let mut list = self.lock()?;
        list.ensure();
        let kept = take_active(repository, open)?;
        let active = list.active;
        if let Some(t) = list.tabs.iter_mut().find(|t| t.id == active) {
            t.stash = Some(kept);
        }
        let id = list.next;
        list.next += 1;
        list.tabs.push(Tab::empty(id));
        list.active = id;
        Self::dto(&list, repository, open)
    }

    /// Make a tab the active one: the two states are swapped.
    pub fn select(
        &self,
        repository: &RepositoryState,
        open: &Open,
        id: u64,
    ) -> Result<TabsDto, String> {
        let mut list = self.lock()?;
        list.ensure();
        Self::select_in(&mut list, repository, open, id)?;
        Self::dto(&list, repository, open)
    }

    fn select_in(
        list: &mut List,
        repository: &RepositoryState,
        open: &Open,
        id: u64,
    ) -> Result<(), String> {
        if id == list.active {
            return Ok(());
        }
        let target = list
            .tabs
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or("there is no such tab")?
            .stash
            .take()
            .unwrap_or_default();
        let kept = take_active(repository, open)?;
        let active = list.active;
        if let Some(t) = list.tabs.iter_mut().find(|t| t.id == active) {
            t.stash = Some(kept);
        }
        put_active(repository, open, target)?;
        list.active = id;
        Ok(())
    }

    /// Close a tab. The last tab is not removed: it is emptied.
    pub fn close(
        &self,
        repository: &RepositoryState,
        open: &Open,
        id: u64,
    ) -> Result<TabsDto, String> {
        let mut list = self.lock()?;
        list.ensure();
        let position = list
            .tabs
            .iter()
            .position(|t| t.id == id)
            .ok_or("there is no such tab")?;
        if list.tabs.len() == 1 {
            take_active(repository, open)?;
            list.tabs[position].close_folder();
        } else {
            if id == list.active {
                // The neighbour on the left, or the next one for the first tab.
                let neighbour = if position > 0 { position - 1 } else { 1 };
                let neighbour_id = list.tabs[neighbour].id;
                Self::select_in(&mut list, repository, open, neighbour_id)?;
            }
            list.tabs.remove(position).close_folder();
        }
        Self::dto(&list, repository, open)
    }

    /// Open an input that arrived from outside (a second `diffy`). A source that
    /// has a tab selects that tab. Any other opens in a new tab, so what the person
    /// was looking at stays in its own. It returns whether the tab was new.
    pub fn open_in_tab(
        &self,
        repository: &RepositoryState,
        open: &Open,
        session: Option<Session>,
        new_repository: Option<RepoState>,
    ) -> Result<bool, String> {
        self.open_input(repository, open, session, new_repository, None)
    }

    /// The same for two folders.
    pub fn open_folder_in_tab(
        &self,
        repository: &RepositoryState,
        open: &Open,
        folder: Arc<FolderComparison>,
    ) -> Result<bool, String> {
        self.open_input(repository, open, None, None, Some(folder))
    }

    /// The two folders that the active tab compares.
    pub fn active_folder(&self) -> Option<Arc<FolderComparison>> {
        self.lock().ok()?.active_tab()?.folder.clone()
    }

    /// Read what the active tab shows, with its two folders, if it compares folders.
    /// No other tab becomes active meanwhile.
    pub fn read_active<T>(
        &self,
        read: impl FnOnce(Option<&FolderComparison>) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut list = self.lock()?;
        let folder = list.active_tab().and_then(|t| t.folder.clone());
        read(folder.as_deref())
    }

    /// Something else replaced these two folders in their tab, which need not be
    /// the active one any more. It returns whether it is.
    pub fn close_folder(&self, folder: &Arc<FolderComparison>) -> bool {
        let Ok(mut list) = self.lock() else {
            return false;
        };
        let active = list.active;
        let Some(tab) = list
            .tabs
            .iter_mut()
            .find(|t| t.folder.as_ref().is_some_and(|f| Arc::ptr_eq(f, folder)))
        else {
            return false;
        };
        tab.close_folder();
        tab.id == active
    }

    /// The active tab shows something else now, not its two folders.
    pub fn close_active_folder(&self) {
        if let Ok(mut list) = self.lock()
            && let Some(tab) = list.active_tab()
        {
            tab.close_folder();
        }
    }

    /// Show two folders in the active tab, in the place of what it shows now, as a
    /// restored session does. Nothing changes when `superseded` is true: an input
    /// that came meanwhile stays. It runs under the lock of the tabs, so the next
    /// input waits.
    pub fn replace_with_folder(
        &self,
        repository: &RepositoryState,
        open: &Open,
        superseded: impl FnOnce() -> bool,
        folder: Arc<FolderComparison>,
    ) -> Result<(), String> {
        let mut list = self.lock()?;
        list.ensure();
        if superseded() {
            return Err("something else was opened meanwhile".to_owned());
        }
        take_active(repository, open)?;
        if let Some(tab) = list.active_tab() {
            tab.close_folder();
            tab.folder = Some(folder);
        }
        Ok(())
    }

    fn open_input(
        &self,
        repository: &RepositoryState,
        open: &Open,
        session: Option<Session>,
        new_repository: Option<RepoState>,
        folder: Option<Arc<FolderComparison>>,
    ) -> Result<bool, String> {
        let mut list = self.lock()?;
        list.ensure();
        let wanted = key_of(session.as_ref(), new_repository.as_ref(), folder.as_deref());
        if let Some(key) = &wanted {
            let found = {
                let repo = repository
                    .lock()
                    .map_err(|_| "the repository is locked".to_owned())?;
                let current = open
                    .0
                    .lock()
                    .map_err(|_| "the session is locked".to_owned())?;
                list.tabs.iter().find_map(|t| {
                    let same = match &t.stash {
                        Some(s) => key_of(
                            s.session.as_ref(),
                            s.repository.as_ref(),
                            t.folder.as_deref(),
                        ),
                        None => key_of(current.as_ref(), repo.as_ref(), t.folder.as_deref()),
                    };
                    (same.as_ref() == Some(key)).then_some(t.id)
                })
            };
            if let Some(id) = found {
                Self::select_in(&mut list, repository, open, id)?;
                return Ok(false);
            }
        }
        // The active tab shows nothing (an app started with no input, or a tab just
        // opened): the input fills it, and no empty tab is left behind.
        let shows_folders = list.active_tab().is_some_and(|t| t.folder.is_some());
        let empty = !shows_folders && {
            let repo = repository
                .lock()
                .map_err(|_| "the repository is locked".to_owned())?;
            let current = open
                .0
                .lock()
                .map_err(|_| "the session is locked".to_owned())?;
            repo.is_none() && current.is_none()
        };
        if empty {
            if let Some(tab) = list.active_tab() {
                tab.folder = folder;
            }
            put_active(
                repository,
                open,
                Stash {
                    session,
                    repository: new_repository,
                },
            )?;
            return Ok(true);
        }
        let kept = take_active(repository, open)?;
        let active = list.active;
        if let Some(t) = list.tabs.iter_mut().find(|t| t.id == active) {
            t.stash = Some(kept);
        }
        let id = list.next;
        list.next += 1;
        list.tabs.push(Tab::empty(id));
        list.active = id;
        if let Some(tab) = list.active_tab() {
            tab.folder = folder;
        }
        put_active(
            repository,
            open,
            Stash {
                session,
                repository: new_repository,
            },
        )?;
        Ok(true)
    }
}

/// After a switch: the search for renames of the tab that went away stops, and the
/// repository or the two folders of the tab that came are watched and read again
/// (nothing is watched in the background). A tab with something else watches
/// nothing, and the page hides its live controls. The read runs in the background,
/// so the switch does not wait for the scan of a large repository.
pub fn after_switch(app: &tauri::AppHandle) {
    use tauri::Manager;
    app.state::<crate::revisions::RenameJob>().cancel();
    if crate::live::watch_active(app) {
        let app = app.clone();
        std::thread::spawn(move || crate::live::refresh_now(&app));
    }
}

#[tauri::command]
pub fn list_tabs(
    tabs: tauri::State<'_, Tabs>,
    repository: tauri::State<'_, Repository>,
    open: tauri::State<'_, Open>,
) -> Result<TabsDto, String> {
    tabs.list(&repository.0, &open)
}

#[tauri::command]
pub async fn new_tab(app: tauri::AppHandle) -> Result<TabsDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        // The refresh jobs of the tab that goes to the background are made stale.
        crate::live::invalidate(&app);
        let dto = app
            .state::<Tabs>()
            .new_tab(&app.state::<Repository>().0, &app.state::<Open>())?;
        after_switch(&app);
        Ok(dto)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn select_tab(app: tauri::AppHandle, id: u64) -> Result<TabsDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let tabs = app.state::<Tabs>();
        let repository = app.state::<Repository>();
        let open = app.state::<Open>();
        // The tab that is active already: nothing moves, and the live state, a
        // pause included, stays as it is.
        if tabs.shape()?.0 == id {
            return tabs.list(&repository.0, &open);
        }
        crate::live::invalidate(&app);
        let result = tabs.select(&repository.0, &open, id);
        // The watcher stopped above: start the one of the active tab, also when
        // the selection failed and the same tab stays.
        after_switch(&app);
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn close_tab(app: tauri::AppHandle, id: u64) -> Result<TabsDto, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let tabs = app.state::<Tabs>();
        let repository = app.state::<Repository>();
        let open = app.state::<Open>();
        // Closing a tab that is in the background changes nothing of what is shown.
        let (active, count) = tabs.shape()?;
        if id != active && count > 1 {
            return tabs.close(&repository.0, &open, id);
        }
        crate::live::invalidate(&app);
        let result = tabs.close(&repository.0, &open, id);
        after_switch(&app);
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_comparison::{Snapshot, Source};

    fn files(left: &str, right: &str) -> Session {
        Session::new(
            Snapshot::new(Source::File(left.into()), b"a\n".to_vec()),
            Snapshot::new(Source::File(right.into()), b"b\n".to_vec()),
        )
    }

    fn text() -> Session {
        Session::new(
            Snapshot::new(Source::Text("Pasted text (before)".into()), b"a\n".to_vec()),
            Snapshot::new(Source::Text("Pasted text (after)".into()), b"b\n".to_vec()),
        )
    }

    fn repo(name: &str) -> (tempfile::TempDir, RepoState) {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        crate::testutil::init_with_a_txt(&dir, "one\n", "c1");
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        let state = RepoState::open(&dir).unwrap();
        (parent, state)
    }

    struct Fixture {
        tabs: Tabs,
        repository: Mutex<Option<RepoState>>,
        open: Open,
    }

    fn fixture() -> Fixture {
        Fixture {
            tabs: Tabs::default(),
            repository: Mutex::new(None),
            open: Open::default(),
        }
    }

    impl Fixture {
        fn set(&self, session: Option<Session>, repository: Option<RepoState>) {
            *self.open.0.lock().unwrap() = session;
            *self.repository.lock().unwrap() = repository;
        }

        fn shows_session(&self) -> bool {
            self.open.0.lock().unwrap().is_some()
        }

        fn shows_repository(&self) -> bool {
            self.repository.lock().unwrap().is_some()
        }

        fn titles(&self) -> Vec<(String, bool)> {
            self.tabs
                .list(&self.repository, &self.open)
                .unwrap()
                .tabs
                .into_iter()
                .map(|t| (t.title, t.active))
                .collect()
        }
    }

    #[test]
    fn the_first_tab_holds_what_is_open_and_is_named_after_it() {
        let f = fixture();
        assert_eq!(f.titles(), [("New tab".to_owned(), true)]);
        f.set(Some(files("/x/old.rs", "/y/new.rs")), None);
        assert_eq!(f.titles(), [("old.rs \u{2194} new.rs".to_owned(), true)]);
    }

    #[test]
    fn a_new_or_a_deleted_file_names_the_tab_alone() {
        let f = fixture();
        f.set(Some(files("/dev/null", "/y/new.rs")), None);
        assert_eq!(f.titles(), [("new.rs".to_owned(), true)]);
        f.set(Some(files("/x/old.rs", "/dev/null")), None);
        assert_eq!(f.titles(), [("old.rs".to_owned(), true)]);
    }

    #[test]
    fn a_new_tab_keeps_the_state_of_the_tab_before_and_a_switch_brings_it_back() {
        let f = fixture();
        let (_keep, state) = repo("project");
        f.set(Some(files("/x/a.rs", "/y/b.rs")), Some(state));
        assert_eq!(f.tabs.shape().unwrap().1, 1);
        let dto = f.tabs.new_tab(&f.repository, &f.open).unwrap();
        assert_eq!(dto.tabs.len(), 2);
        // The active tab is the new one, and the shape says so.
        assert_eq!(f.tabs.shape().unwrap(), (dto.tabs[1].id, 2));
        // The new tab has nothing open, and the first keeps both states.
        assert!(!f.shows_session() && !f.shows_repository());
        assert_eq!(
            f.titles(),
            [("project".to_owned(), false), ("New tab".to_owned(), true)]
        );
        // Something is opened in the second tab, then the first is selected.
        f.set(Some(text()), None);
        let first = dto.tabs[0].id;
        f.tabs.select(&f.repository, &f.open, first).unwrap();
        assert!(f.shows_session() && f.shows_repository());
        let titles = f.titles();
        assert_eq!(titles[0], ("project".to_owned(), true));
        assert!(!titles[1].1);
        assert!(titles[1].0.contains("Pasted text"), "{titles:?}");
        // The second tab comes back with its pasted text and no repository.
        let second = dto.tabs[1].id;
        f.tabs.select(&f.repository, &f.open, second).unwrap();
        assert!(f.shows_session() && !f.shows_repository());
        assert!(f.tabs.select(&f.repository, &f.open, 99).is_err());
    }

    #[test]
    fn closing_a_tab_selects_its_neighbour_and_the_last_tab_is_emptied() {
        let f = fixture();
        f.set(Some(files("/a", "/b")), None);
        let one = f.tabs.new_tab(&f.repository, &f.open).unwrap();
        f.set(Some(files("/c", "/d")), None);
        let ids: Vec<u64> = f
            .tabs
            .new_tab(&f.repository, &f.open)
            .unwrap()
            .tabs
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids.len(), 3);
        // Close the active third tab: the second becomes active with its files.
        let dto = f.tabs.close(&f.repository, &f.open, ids[2]).unwrap();
        assert_eq!(dto.tabs.len(), 2);
        assert_eq!(dto.tabs[1].id, one.tabs[1].id);
        assert!(dto.tabs[1].active && f.shows_session());
        assert_eq!(f.titles()[1].0, "c \u{2194} d");
        // Close a tab that is not active: the active one stays.
        let dto = f.tabs.close(&f.repository, &f.open, ids[0]).unwrap();
        assert_eq!(dto.tabs.len(), 1);
        assert!(dto.tabs[0].active && f.shows_session());
        // The last tab is emptied, not removed.
        let dto = f
            .tabs
            .close(&f.repository, &f.open, dto.tabs[0].id)
            .unwrap();
        assert_eq!(dto.tabs.len(), 1);
        assert!(!f.shows_session());
        assert!(f.tabs.close(&f.repository, &f.open, 99).is_err());
    }

    #[test]
    fn an_input_from_outside_opens_in_a_new_tab_or_selects_the_tab_that_shows_it() {
        let f = fixture();
        f.set(Some(files("/a", "/b")), None);
        // Another pair of files: a new tab, and the first keeps its files.
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, Some(files("/c", "/d")), None)
                .unwrap()
        );
        assert_eq!(f.titles().len(), 2);
        // The first pair again: that tab is selected, and no tab is added.
        assert!(
            !f.tabs
                .open_in_tab(&f.repository, &f.open, Some(files("/a", "/b")), None)
                .unwrap()
        );
        let titles = f.titles();
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[0], ("a \u{2194} b".to_owned(), true));
        // The pair that the active tab shows: nothing changes.
        assert!(
            !f.tabs
                .open_in_tab(&f.repository, &f.open, Some(files("/a", "/b")), None)
                .unwrap()
        );
        assert_eq!(f.titles().len(), 2);
        // A pasted text has no key: it always opens a tab, also a second time.
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, Some(text()), None)
                .unwrap()
        );
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, Some(text()), None)
                .unwrap()
        );
        assert_eq!(f.titles().len(), 4);
    }

    #[test]
    fn a_repository_is_found_again_by_its_folder_and_a_revision_comparison_has_its_own_tab() {
        let f = fixture();
        let (_keep, state) = repo("project");
        let root = state.root.clone();
        f.set(None, Some(state));
        // The same folder again selects the tab that has it.
        let same = RepoState::open(&root).unwrap();
        assert!(
            !f.tabs
                .open_in_tab(&f.repository, &f.open, None, Some(same))
                .unwrap()
        );
        assert_eq!(f.titles().len(), 1);
        // Two revisions of that folder are another tab, named with the commits.
        let probe = RepoState::open(&root).unwrap();
        let revisions = probe.compare_revisions("HEAD", "HEAD").unwrap();
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, None, Some(revisions))
                .unwrap()
        );
        let titles = f.titles();
        assert_eq!(titles.len(), 2);
        assert!(
            titles[1].0.starts_with("project: ") && titles[1].0.contains(".."),
            "{titles:?}"
        );
        // So are two worktrees of it.
        let folder = tempfile::tempdir().unwrap();
        let topic = folder.path().join("topic");
        let at = crate::shown::shown(&topic.display().to_string());
        crate::testutil::git(&root, &["worktree", "add", "-q", "--detach", &at]);
        let opened = || {
            let two = probe.compare_folder(&topic).unwrap();
            f.tabs
                .open_in_tab(&f.repository, &f.open, None, Some(two))
                .unwrap()
        };
        assert!(opened() && !opened());
        assert_eq!(f.titles()[2].0, "topic \u{2194} project");
    }

    #[test]
    fn an_input_from_outside_fills_an_empty_active_tab_and_leaves_no_empty_tab() {
        let f = fixture();
        // Nothing is open (the app started with no input): the input fills the tab.
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, Some(files("/a", "/b")), None)
                .unwrap()
        );
        assert_eq!(f.titles(), [("a \u{2194} b".to_owned(), true)]);
        // A new tab is empty, so the next input fills it too, not a third tab.
        f.tabs.new_tab(&f.repository, &f.open).unwrap();
        assert!(
            f.tabs
                .open_in_tab(&f.repository, &f.open, Some(files("/c", "/d")), None)
                .unwrap()
        );
        assert_eq!(
            f.titles(),
            [
                ("a \u{2194} b".to_owned(), false),
                ("c \u{2194} d".to_owned(), true)
            ]
        );
    }
}
