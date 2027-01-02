//! Live review of a repository (L-05, spec section 20) and of two folders
//! (FD-03). Rust watches the worktree, or both folders. A change refreshes the
//! listed files and the open file, and tells the page. The person can pause: the
//! view stays as it is, the status says paused, and the changes that come
//! meanwhile are only counted as waiting. A resume reads the current state at
//! once.

use crate::ipc::{Base, Open, RepoState, Repository, Scan, scan_files, scan_since};
use diffy_git::watch::LiveWatcher;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The state of the live refresh, apart from the threads, so it is tested alone.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LiveState {
    paused: bool,
    /// Changes were seen while paused, or a refresh is waiting to run.
    waiting: bool,
    error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LiveDto {
    /// "live", "paused", "stale" or "error". An error comes first, so the
    /// `paused` flag below is what the pause button follows.
    pub status: &'static str,
    pub paused: bool,
    /// Changes are waiting for a resume.
    pub waiting: bool,
    pub error: Option<String>,
}

impl LiveState {
    /// Error first, then paused, then stale (a change seen and not yet shown).
    pub fn dto(&self) -> LiveDto {
        let status = if self.error.is_some() {
            "error"
        } else if self.paused {
            "paused"
        } else if self.waiting {
            "stale"
        } else {
            "live"
        };
        LiveDto {
            status,
            paused: self.paused,
            waiting: self.waiting,
            error: self.error.as_deref().map(crate::shown::shown),
        }
    }

    /// A change was seen. It returns true when the refresh must run now.
    pub fn on_change(&mut self) -> bool {
        self.waiting = true;
        !self.paused
    }

    /// The result of a refresh that ran. A failure keeps the last shown state
    /// and says so.
    pub fn on_refreshed(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.waiting = false;
                self.error = None;
            }
            Err(e) => {
                // Log a new error once, not at each refresh that repeats it.
                if self.error.as_ref() != Some(&e) {
                    tracing::warn!("the live refresh failed: {e}");
                }
                self.error = Some(e);
            }
        }
    }

    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// Resume: the current state is read at once, whatever came meanwhile.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }
}

/// The live refresh of the open repository. The generation tells an old watcher
/// thread to stop when a newer repository is opened.
#[derive(Default)]
pub struct Live {
    state: Mutex<Option<LiveState>>,
    generation: AtomicU64,
}

/// What a refresh found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Something that the page shows changed.
    pub changed: bool,
    /// Why the open file cannot be read now. Its last comparison stays on the screen.
    pub unread: Option<String>,
}

#[cfg(test)]
pub fn refresh_in(
    repo: &Mutex<Option<RepoState>>,
    open: &Open,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<bool>, String> {
    Ok(refresh_repository(repo, open, cancelled)?.map(|found| found.changed))
}

/// Read the changed files again, and the open file if it shows a changed file
/// of the repository. It returns what it found, or `None` when the refresh was
/// cancelled.
///
/// The refresh is a job of four steps: the scan of the worktree (no lock), the
/// replacement of the file list and the rebuild of the open file (under the
/// locks), the replacement of the open comparison, and the check of the review
/// marks (no lock). `cancelled` is asked
/// before each step that changes shared state, so a refresh of an older
/// repository never writes into the state of a newer one. A single call (the Git
/// status) is not interrupted: the cancel is acknowledged at the next step.
pub fn refresh_repository(
    repo: &Mutex<Option<RepoState>>,
    open: &Open,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Refreshed>, String> {
    let (root, key, base) = {
        let guard = repo
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        match guard.as_ref() {
            // Two commits do not change with the worktree: nothing to read again.
            Some(state) if state.frozen_head().is_some() => return Ok(Some(Refreshed::default())),
            Some(state) => (
                state.review_root().to_owned(),
                state.review_key,
                state.revisions.as_ref().map(|r| r.base.clone()),
            ),
            None => return Ok(Some(Refreshed::default())),
        }
    };
    // Step 1: the scan reads Git with no lock held.
    let scan = match &base {
        Some(Base::Commit(base)) => scan_since(&root, base)?,
        Some(Base::Folder {
            before,
            after,
            common,
        }) => {
            let open = |folder| crate::copies::open_in(folder, common);
            crate::copies::scan([open(before)?, open(after)?])?
        }
        None => Scan {
            files: scan_files(&root)?,
            ..Scan::default()
        },
    };
    let branch = crate::revisions::branch_of(&root);
    if cancelled() {
        return Ok(None);
    }
    // Step 2: the file list and the open file, in the usual lock order.
    let (mut changed, rebuilt, unread) = {
        let mut guard = repo
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        let Some(state) = guard.as_mut() else {
            return Ok(Some(Refreshed::default()));
        };
        // Another repository or another version may have been opened since the scan.
        if state.review_key != key || cancelled() {
            return Ok(None);
        }
        let mut changed = state.replace_files(scan.files);
        // Another branch can be on the same commit, with the same files.
        changed |= state.branch != branch;
        state.branch = branch;
        if let Some(revisions) = state.revisions.as_mut() {
            revisions.renamed_from = scan.renamed_from;
        }
        let path = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?
            .as_ref()
            .and_then(|s| s.repo_path().map(str::to_owned));
        // A file can get back the content of an older commit: it then shows no
        // change. Against `HEAD` the last change stays on the screen.
        let read = path
            .filter(|p| state.revisions.is_some() || state.files.iter().any(|f| f.path == *p))
            .map(|p| state.reread_session(&p));
        let (rebuilt, unread) = match read {
            Some(Ok(session)) => (Some(session), None),
            Some(Err(e)) => (None, Some(e)),
            None => (None, None),
        };
        (changed, rebuilt, unread)
    };
    // Step 3: the open comparison.
    if cancelled() {
        return Ok(None);
    }
    if let Some(mut new) = rebuilt {
        let mut guard = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?;
        // The check is made inside the lock: a restore holds this lock while it
        // replaces the comparison, and it makes this job stale before that. A
        // check before the lock would leave a gap between the check and the write.
        if cancelled() {
            return Ok(None);
        }
        if let Some(old) = guard.as_ref() {
            // The rebuilt session takes the side order, the whitespace mode and
            // the encodings of the one on screen before the contents are
            // compared, so a swap is not undone and not counted as a change.
            new.keep_choices_of(old);
            if old.content_ids() != new.content_ids() {
                *guard = Some(new);
                changed = true;
            }
        }
    }
    // Step 4: the marks and the line counts of the files that are not open.
    if !changed {
        changed = crate::line_counts::differs(repo)? || crate::review::differs_from_told(repo)?;
        if cancelled() {
            return Ok(None);
        }
    }
    Ok(Some(Refreshed { changed, unread }))
}

fn emit_status<R: tauri::Runtime>(app: &tauri::AppHandle<R>, dto: &LiveDto) {
    use tauri::Emitter;
    let _ = app.emit("diffy-live-status", dto);
}

/// Run a refresh now and tell the page what changed. `announce` is false for the
/// calm reconcile: it says nothing unless something changed or went wrong, so a
/// quiet repository does not flash "stale" every 30 s. A refresh of an older
/// generation (an earlier repository) is dropped.
fn refresh_and_tell<R: tauri::Runtime>(app: &tauri::AppHandle<R>, generation: u64, announce: bool) {
    use tauri::{Emitter, Manager};
    let live = app.state::<Live>();
    let superseded = || live.generation.load(Ordering::SeqCst) != generation;
    let open = app.state::<Open>();
    let result = match active_folder(app) {
        Some(folder) => folder.refresh(&open, &superseded).map(|found| {
            found.map(|changed| Refreshed {
                changed,
                unread: None,
            })
        }),
        None => refresh_repository(&app.state::<Repository>().0, &open, &superseded),
    };
    // A cancelled refresh, or one of an older repository, says nothing.
    if superseded() || matches!(result, Ok(None)) {
        return;
    }
    let found = result.map(Option::unwrap_or_default);
    let changed = found.as_ref().is_ok_and(|found| found.changed);
    let result = found.and_then(|found| found.unread.map_or(Ok(()), Err));
    if let Ok(mut guard) = live.state.lock()
        && let Some(state) = guard.as_mut()
    {
        // A calm refresh that went well and has nothing to clear stays silent.
        let quiet = !announce && result.is_ok() && state.dto().error.is_none();
        if !quiet {
            state.on_refreshed(result);
            emit_status(app, &state.dto());
        }
    }
    if changed {
        let _ = app.emit("diffy-live-refreshed", ());
    }
}

/// The two folders of the active tab.
fn active_folder<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<std::sync::Arc<crate::folders::FolderComparison>> {
    use tauri::Manager;
    app.try_state::<crate::tabs::Tabs>()?.active_folder()
}

/// Watch what the active tab shows: its two folders, its repository or nothing. Two
/// revisions are two commits, which never change, so nothing is watched for them. It
/// returns whether the caller must read a tab again that comes from the
/// background. Only a repository needs that: the watcher of two folders reads them
/// when it starts.
pub fn watch_active<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    use tauri::Manager;
    if let Some(folder) = active_folder(app) {
        watch(app, Watched::Folders(folder));
        return false;
    }
    let repository = app.state::<Repository>();
    let roots = repository.0.lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|r| r.frozen_head().is_none())
            .map(|r| r.folders().map(ToOwned::to_owned).collect())
    });
    match roots {
        Some(roots) => {
            watch(app, Watched::Worktrees(roots));
            true
        }
        None => {
            stop(app);
            false
        }
    }
}

/// Watch the repository at `root`, and stop watching what an earlier call watched.
#[cfg(test)]
pub fn start<R: tauri::Runtime>(app: &tauri::AppHandle<R>, root: PathBuf) {
    watch(app, Watched::Worktrees(vec![root]));
}

/// What a watcher thread watches.
enum Watched {
    Worktrees(Vec<PathBuf>),
    Folders(std::sync::Arc<crate::folders::FolderComparison>),
}

impl Watched {
    fn watcher(&self) -> Result<LiveWatcher, String> {
        match self {
            Self::Worktrees(roots) => {
                let roots: Vec<&std::path::Path> = roots.iter().map(PathBuf::as_path).collect();
                LiveWatcher::worktrees(&roots, 4096)
                    .map_err(|e| format!("cannot watch the repository: {e}"))
            }
            Self::Folders(folder) => {
                let (base, head) = folder.roots();
                LiveWatcher::folders(&base, &head, 4096)
                    .map_err(|e| format!("cannot watch the folders: {e}"))
            }
        }
    }

    /// A quiet 300 ms, at most 2 s for a steady stream, and a full reconcile
    /// after 30 s of calm, in case an event was lost. Two folders can be of any
    /// size, so a refresh that takes long comes less often.
    fn pace(&self) -> [Duration; 3] {
        match self {
            Self::Worktrees(_) => PACE,
            Self::Folders(folder) => slowed(folder.refresh_took()),
        }
    }
}

const PACE: [Duration; 3] = [
    Duration::from_millis(300),
    Duration::from_secs(2),
    Duration::from_secs(30),
];

/// The pace after a refresh that took `last`.
fn slowed(last: Duration) -> [Duration; 3] {
    let [quiet, longest, calm] = PACE;
    [
        quiet.max(last.min(longest)),
        longest.max(last * 4),
        calm.max(last * 20),
    ]
}

fn watch<R: tauri::Runtime>(app: &tauri::AppHandle<R>, watched: Watched) {
    use tauri::Manager;
    let live = app.state::<Live>();
    let generation = live.generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut guard) = live.state.lock() {
        let fresh = LiveState::default();
        // The page may show the state of the repository before: tell it.
        emit_status(app, &fresh.dto());
        *guard = Some(fresh);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let live = app.state::<Live>();
        let watcher = watched.watcher();
        if matches!(watched, Watched::Folders(_)) {
            // A change between the read of the folders and this watch, or while the
            // tab was in the background. It comes also when the watch failed.
            refresh_and_tell(&app, generation, false);
        }
        let watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                // A newer tab or repository owns the state now.
                if live.generation.load(Ordering::SeqCst) != generation {
                    return;
                }
                if let Ok(mut guard) = live.state.lock()
                    && let Some(state) = guard.as_mut()
                {
                    state.on_refreshed(Err(e));
                    emit_status(&app, &state.dto());
                }
                return;
            }
        };
        loop {
            let [quiet, longest, calm] = watched.pace();
            let batch = watcher.queue.take_settled(quiet, longest, calm);
            if live.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            // What to do with the batch. A real change (or a lost event) makes
            // the view stale, or only waiting while paused. The calm reconcile
            // reads silently, and not at all while paused.
            enum Step {
                Skip,
                Quiet,
                Loud,
            }
            let step = {
                let Ok(mut guard) = live.state.lock() else {
                    return;
                };
                let Some(state) = guard.as_mut() else {
                    return;
                };
                if batch.idle {
                    if state.is_paused() {
                        Step::Skip
                    } else {
                        Step::Quiet
                    }
                } else if state.on_change() {
                    emit_status(&app, &state.dto());
                    Step::Loud
                } else {
                    emit_status(&app, &state.dto());
                    Step::Skip
                }
            };
            match step {
                Step::Skip => {}
                Step::Quiet => refresh_and_tell(&app, generation, false),
                Step::Loud => refresh_and_tell(&app, generation, true),
            }
        }
    });
}

/// Read the active tab now and tell the page, for a tab that was
/// not watched while it was in the background. It runs on the caller's thread.
pub fn refresh_now<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    let generation = app.state::<Live>().generation.load(Ordering::SeqCst);
    refresh_and_tell(app, generation, true);
}

impl Live {
    /// The live status, or `None` when nothing is watched.
    #[cfg(test)]
    pub fn status(&self) -> Option<LiveDto> {
        self.state.lock().ok()?.as_ref().map(LiveState::dto)
    }
}

/// Watch nothing: the refresh jobs are made stale, the status is cleared and the
/// page hides its live controls. For an active tab with nothing to watch.
pub fn stop<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::{Emitter, Manager};
    let live = app.state::<Live>();
    live.generation.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut guard) = live.state.lock() {
        *guard = None;
    }
    let _ = app.emit("diffy-live-status", ());
}

/// A check that is true when a tab switch or another repository came after
/// this call. A job that stores into the open session after a long step uses
/// it, so it does not overwrite the session of a newer tab.
pub fn superseded_check<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> impl Fn() -> bool + use<R> {
    use tauri::Manager;
    let app = app.clone();
    let generation = app.state::<Live>().generation.load(Ordering::SeqCst);
    move || app.state::<Live>().generation.load(Ordering::SeqCst) != generation
}

/// Make the running refresh jobs stale. Call it before the repository is
/// replaced, so a refresh of the old one cancels before it can write.
pub fn invalidate<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    app.state::<Live>()
        .generation
        .fetch_add(1, Ordering::SeqCst);
}

/// The status, or `None` when nothing is watched.
#[tauri::command]
pub fn live_status(live: tauri::State<'_, Live>) -> Option<LiveDto> {
    live.state.lock().ok()?.as_ref().map(LiveState::dto)
}

/// Pause or resume. A resume reads the current state before it returns.
#[tauri::command]
pub async fn set_live_paused(
    app: tauri::AppHandle,
    live: tauri::State<'_, Live>,
    paused: bool,
) -> Result<Option<LiveDto>, String> {
    {
        let mut guard = live
            .state
            .lock()
            .map_err(|_| "the live state is locked".to_owned())?;
        let Some(state) = guard.as_mut() else {
            return Ok(None);
        };
        if paused {
            state.pause();
        } else {
            state.resume();
        }
        emit_status(&app, &state.dto());
    }
    if !paused {
        let generation = live.generation.load(Ordering::SeqCst);
        let app = app.clone();
        // The git scan blocks, so it does not run on an async worker.
        tauri::async_runtime::spawn_blocking(move || refresh_and_tell(&app, generation, true))
            .await
            .map_err(|e| e.to_string())?;
    }
    let guard = live
        .state
        .lock()
        .map_err(|_| "the live state is locked".to_owned())?;
    Ok(guard.as_ref().map(LiveState::dto))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;
    use diffy_comparison::profile::Whitespace;

    /// A refresh that is never cancelled, as a plain result.
    fn refresh(repo: &Mutex<Option<RepoState>>, open: &Open) -> bool {
        refresh_in(repo, open, &|| false).unwrap().unwrap()
    }

    fn repo_with_a_change() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "one\n", "first");
        std::fs::write(d.path().join("a.txt"), "two\n").unwrap();
        d
    }

    #[test]
    fn a_refresh_error_is_logged_once_until_it_changes() {
        let log = crate::logging::tests::logged(|| {
            let mut s = LiveState::default();
            s.on_refreshed(Err("cannot watch the repository: gone".into()));
            s.on_refreshed(Err("cannot watch the repository: gone".into()));
            s.on_refreshed(Err("other".into()));
            s.on_refreshed(Ok(()));
            s.on_refreshed(Err("other".into()));
        });
        assert_eq!(log.matches("WARN").count(), 3, "{log}");
        assert_eq!(log.matches("gone").count(), 1, "{log}");
    }

    #[test]
    fn the_status_follows_the_changes_the_pause_and_the_errors() {
        let mut s = LiveState::default();
        assert_eq!(s.dto().status, "live");
        let gone = r"\\?\C:\work: gone";
        s.on_refreshed(Err(gone.into()));
        assert_eq!(s.dto().error, Some(crate::shown::shown(gone)));
        s.on_refreshed(Ok(()));
        // A change seen while live: stale until the refresh has run, then live.
        assert!(s.on_change());
        assert_eq!(s.dto().status, "stale");
        s.on_refreshed(Ok(()));
        assert_eq!(s.dto().status, "live");
        // While paused, a change only waits and the refresh does not run.
        s.pause();
        assert_eq!(s.dto().status, "paused");
        assert!(!s.on_change());
        assert_eq!((s.dto().status, s.dto().waiting), ("paused", true));
        // A resume reads at once and the status is live after it.
        s.resume();
        assert_eq!(s.dto().status, "stale");
        s.on_refreshed(Ok(()));
        assert_eq!((s.dto().status, s.dto().waiting), ("live", false));
        // A failed refresh shows the error and keeps it until a refresh works.
        s.on_change();
        s.on_refreshed(Err("boom".into()));
        assert_eq!(
            (s.dto().status, s.dto().error.as_deref()),
            ("error", Some("boom"))
        );
        s.on_refreshed(Ok(()));
        assert_eq!(s.dto().status, "live");
    }

    #[test]
    fn a_refresh_reads_the_changed_files_and_the_open_file_and_keeps_the_choices() {
        let d = repo_with_a_change();
        let state = RepoState::open(d.path()).unwrap();
        let mut first = state.session_for("a.txt").unwrap();
        first.set_whitespace(Whitespace::All);
        first.set_ignore_cr(true);
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(first)));

        // Nothing changed: no refresh to show.
        assert!(!refresh(&repo, &open));

        // The open file changes on disk, and another file appears.
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "n\n").unwrap();
        assert!(refresh(&repo, &open));
        let guard = open.0.lock().unwrap();
        let session = guard.as_ref().unwrap();
        assert_eq!(session.comparison().unwrap().head, "three\n");
        assert_eq!(
            session.whitespace(),
            Whitespace::All,
            "the view choice stays"
        );
        assert!(session.ignore_cr(), "the CR option stays");
        drop(guard);
        let paths: Vec<_> = repo
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .files
            .iter()
            .map(|f| f.path.clone())
            .collect();
        assert_eq!(paths, vec!["a.txt", "new.txt"]);
    }

    /// What the page does after a refresh and after a mark: read the list and the counts.
    fn page_reads(app: &tauri::App<tauri::test::MockRuntime>) -> (bool, usize) {
        use tauri::Manager;
        let input = crate::ipc::ListInput {
            search: String::new(),
            show_generated: false,
            generated_globs: Vec::new(),
            status: None,
            reviewed: None,
        };
        let list = crate::ipc::repository_files(app.state(), input).unwrap();
        let counts = crate::review::review_overview(app.state()).unwrap();
        let first = list.unwrap().files.remove(0);
        assert_eq!(first.path, "a.txt");
        (first.reviewed, counts.unwrap().outdated)
    }

    /// The app with a repository whose review state is saved, and no open file.
    fn app_with_a_review(
        d: &tempfile::TempDir,
        db: &tempfile::TempDir,
        review: impl FnOnce(&RepoState),
    ) -> tauri::App<tauri::test::MockRuntime> {
        use tauri::Manager;
        let mut state = RepoState::open(d.path()).unwrap();
        state.db = Some(db.path().join("diffy.db"));
        review(&state);
        let app = tauri::test::mock_app();
        app.manage(Repository(Mutex::new(Some(state))));
        app
    }

    #[test]
    fn a_refresh_shows_that_a_reviewed_file_that_is_not_open_changed_again() {
        use tauri::Manager;
        let (d, db) = (repo_with_a_change(), tempfile::tempdir().unwrap());
        let app = app_with_a_review(&d, &db, |r| {
            crate::review::mark_reviewed(r, "a.txt").unwrap();
        });
        let repository = app.state::<Repository>();
        assert_eq!(page_reads(&app), (true, 0));
        // The mark is on the page already: a calm refresh shows nothing.
        assert!(!refresh(&repository.0, &Open::default()));

        // The file is modified before and after, so the list of files is equal.
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        assert!(refresh(&repository.0, &Open::default()));
        assert_eq!(page_reads(&app), (false, 0));
        assert!(!refresh(&repository.0, &Open::default()));

        // The reviewed content comes back, and so does the mark.
        std::fs::write(d.path().join("a.txt"), "two\n").unwrap();
        assert!(refresh(&repository.0, &Open::default()));
        assert_eq!(page_reads(&app), (true, 0));
    }

    #[test]
    fn a_refresh_shows_that_a_finding_no_longer_fits_a_file_that_is_not_open() {
        use tauri::Manager;
        let (d, db) = (repo_with_a_change(), tempfile::tempdir().unwrap());
        let app = app_with_a_review(&d, &db, |r| {
            let input = serde_json::json!({
                "path": "a.txt", "start_line": 1, "end_line": 1,
                "severity": "major", "category": "security", "notes": "check this",
            });
            crate::review::add_finding(r, &serde_json::from_value(input).unwrap()).unwrap();
        });
        let repository = app.state::<Repository>();
        assert_eq!(page_reads(&app), (false, 0));
        assert!(!refresh(&repository.0, &Open::default()));

        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        assert!(refresh(&repository.0, &Open::default()));
        assert_eq!(page_reads(&app), (false, 1));
        assert!(!refresh(&repository.0, &Open::default()));
    }

    #[test]
    fn a_refresh_shows_another_branch_on_the_same_commit() {
        let d = repo_with_a_change();
        let repo = Mutex::new(Some(RepoState::open(d.path()).unwrap()));
        let open = Open::default();
        crate::testutil::git(d.path(), &["checkout", "-qb", "feat/work"]);
        assert!(refresh(&repo, &open));
        assert!(!refresh(&repo, &open));
        let guard = repo.lock().unwrap();
        let sides = crate::revisions::SidesDto::of(guard.as_ref().unwrap());
        assert_eq!(sides.branch.as_deref(), Some("feat/work"));
        assert_eq!(
            Some(sides.project.as_str()),
            d.path().file_name().and_then(|name| name.to_str())
        );
    }

    #[test]
    fn a_refresh_does_not_undo_a_swap_or_move_the_encodings() {
        let d = repo_with_a_change();
        let state = RepoState::open(d.path()).unwrap();
        let mut shown = state.session_for("a.txt").unwrap();
        shown
            .set_encoding(crate::ipc::Side::Left, "windows-1252")
            .unwrap();
        shown.swap();
        let before = shown.comparison().unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(shown)));
        // Nothing changed on disk: the calm reconcile finds nothing to show.
        assert!(!refresh(&repo, &open));
        let after = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!((&after.base, &after.head), (&before.base, &before.head));
        assert_eq!(
            after.sides[0].label, before.sides[0].label,
            "the sides stay swapped"
        );
        assert_eq!(
            after.sides[1].encoding_override, before.sides[1].encoding_override,
            "the encoding stays with its file"
        );
        // A real change still shows, in the swapped order.
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        assert!(refresh(&repo, &open));
        let now = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(now.base, "three\n");
    }

    #[test]
    fn the_pause_flag_stays_true_when_an_error_hides_the_status() {
        let mut s = LiveState::default();
        s.pause();
        s.on_refreshed(Err("boom".into()));
        let d = s.dto();
        assert_eq!((d.status, d.paused), ("error", true));
        s.resume();
        assert!(!s.dto().paused);
    }

    #[test]
    fn a_file_that_is_no_longer_changed_leaves_the_open_comparison_and_updates_the_list() {
        let d = repo_with_a_change();
        let state = RepoState::open(d.path()).unwrap();
        let session = state.session_for("a.txt").unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(session)));
        // The change is undone: the file is not in the list any more.
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        assert!(refresh(&repo, &open));
        assert!(repo.lock().unwrap().as_ref().unwrap().files.is_empty());
        assert_eq!(
            open.0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .comparison()
                .unwrap()
                .head,
            "two\n",
            "the comparison on screen is not replaced by a missing file"
        );
    }

    #[test]
    fn an_open_file_that_cannot_be_read_is_an_error_until_it_can() {
        let d = repo_with_a_change();
        git(d.path(), &["commit", "-q", "-am", "second"]);
        let file = d.path().join("a.txt");
        std::fs::write(&file, "three\n").unwrap();
        let now = RepoState::open(d.path()).unwrap();
        let since = now.compare_since("HEAD~1").unwrap();
        for state in [now, since] {
            let session = state.session_for("a.txt").unwrap();
            let repo = Mutex::new(Some(state));
            let open = Open(Mutex::new(Some(session)));
            let refresh = || {
                refresh_repository(&repo, &open, &|| false)
                    .unwrap()
                    .unwrap()
            };
            let head = || {
                let guard = open.0.lock().unwrap();
                guard.as_ref().unwrap().comparison().unwrap().head
            };
            let large = std::fs::File::create(&file).unwrap();
            large
                .set_len(crate::ipc::MAX_SIDE_BYTES as u64 + 1)
                .unwrap();
            let error = refresh().unread.unwrap();
            assert!(error.contains("a.txt is larger than"), "{error}");
            assert_eq!(head(), "three\n");

            std::fs::write(&file, "four\n").unwrap();
            let found = refresh();
            assert_eq!((found.changed, found.unread), (true, None));
            assert_eq!(head(), "four\n");
            std::fs::write(&file, "three\n").unwrap();
        }
    }

    /// Git does not list an ignored file, so a file that the older commit does not have
    /// either is on no side.
    #[test]
    fn an_ignored_file_does_not_replace_the_open_file() {
        let d = repo_with_a_change();
        let p = d.path();
        std::fs::write(p.join("new.txt"), "added\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "second"]);
        let now = RepoState::open(p).unwrap();
        let state = now.compare_since("HEAD~1").unwrap();
        let session = state.session_for("new.txt").unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(session)));
        let sides = || {
            let c = open.0.lock().unwrap().as_ref().unwrap().comparison();
            let c = c.unwrap();
            (c.base, c.head)
        };
        assert_eq!(sides(), (String::new(), "added\n".to_owned()));

        std::fs::write(p.join(".gitignore"), "new.txt\n").unwrap();
        git(p, &["rm", "-q", "--cached", "new.txt"]);
        std::fs::write(p.join("new.txt"), "secret\n").unwrap();
        assert!(refresh(&repo, &open));
        assert_eq!(sides(), (String::new(), String::new()));
    }

    #[test]
    fn a_cancelled_refresh_changes_nothing_that_comes_after_the_cancel() {
        let d = repo_with_a_change();
        let state = RepoState::open(d.path()).unwrap();
        let session = state.session_for("a.txt").unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(session)));
        // The file changes and a new file appears, so a full refresh has a lot to do.
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "n\n").unwrap();
        let on_call = |n: usize| {
            let calls = std::cell::Cell::new(0);
            move || {
                calls.set(calls.get() + 1);
                calls.get() >= n
            }
        };
        let files =
            |repo: &Mutex<Option<RepoState>>| repo.lock().unwrap().as_ref().unwrap().files.len();
        let head = |open: &Open| {
            open.0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .comparison()
                .unwrap()
                .head
        };
        // Cancelled after the scan, or inside the lock: nothing is written.
        for n in [1, 2] {
            let cancel = on_call(n);
            assert_eq!(refresh_in(&repo, &open, &cancel).unwrap(), None, "call {n}");
            assert_eq!(files(&repo), 1, "the list stays");
            assert_eq!(head(&open), "two\n", "the comparison stays");
        }
        // Cancelled before the open comparison, or inside its lock (the check that
        // closes the gap before the write): the list of this repository is
        // current, the comparison on screen is left as it was.
        for n in [3, 4] {
            let cancel = on_call(n);
            assert_eq!(refresh_in(&repo, &open, &cancel).unwrap(), None, "call {n}");
            assert_eq!(files(&repo), 2);
            assert_eq!(head(&open), "two\n");
        }
        // A refresh that is not cancelled finishes the job.
        assert_eq!(refresh_in(&repo, &open, &|| false).unwrap(), Some(true));
        assert_eq!(head(&open), "three\n");
    }

    #[test]
    fn a_refresh_of_an_older_repository_does_not_write_into_a_newer_one() {
        let first = repo_with_a_change();
        let second = repo_with_a_change();
        let state = RepoState::open(first.path()).unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open::default();
        // While the refresh of the first repository runs, the second is opened.
        let swapped = std::cell::Cell::new(false);
        let cancel = || {
            if !swapped.replace(true) {
                // The first check is after the scan: replace the repository now.
                *repo.lock().unwrap() = Some(RepoState::open(second.path()).unwrap());
            }
            false
        };
        std::fs::write(first.path().join("extra.txt"), "x\n").unwrap();
        assert_eq!(refresh_in(&repo, &open, &cancel).unwrap(), None);
        let guard = repo.lock().unwrap();
        let state = guard.as_ref().unwrap();
        assert_eq!(state.root, second.path().canonicalize().unwrap());
        assert_eq!(
            state.files.len(),
            1,
            "the list of the second repository stays"
        );
    }

    #[test]
    fn with_no_repository_a_refresh_does_nothing() {
        let repo = Mutex::new(None);
        assert!(!refresh(&repo, &Open::default()));
    }

    /// The time from a cancel to the end of a refresh job, on a repository of 1,000
    /// changed files and one changed file of 50 MB that is open (the job rebuilds
    /// it). The job checks the cancel between its steps, so the longest step is the
    /// time to the answer. The target of spec section 18 is under 250 ms:
    /// `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_cancel`
    #[test]
    #[ignore = "a timing, run it in release mode"]
    fn perf_cancel_acknowledgement() {
        use std::sync::atomic::AtomicBool;
        use std::time::Instant;
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        for i in 0..1000 {
            let dir = d.path().join(format!("dir{}", i % 50));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("f{i}.txt")),
                "one\ntwo\nthree\n".repeat(50),
            )
            .unwrap();
        }
        // 50 MB of lines of 80 bytes, all different.
        let big: String = (0..655_360).map(|i| format!("{i:078}\n")).collect();
        std::fs::write(d.path().join("big.txt"), &big).unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "first"]);
        for i in 0..1000 {
            let path = d
                .path()
                .join(format!("dir{}", i % 50))
                .join(format!("f{i}.txt"));
            std::fs::write(path, "one\nTWO\nthree\n".repeat(50)).unwrap();
        }
        std::fs::write(
            d.path().join("big.txt"),
            big.replacen("0000000000", "9999999999", 100),
        )
        .unwrap();
        let state = RepoState::open(d.path()).unwrap();
        assert_eq!(state.files.len(), 1001);
        let session = state.session_for("big.txt").unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(session)));
        // The job without a cancel, to know how long it runs.
        let t = Instant::now();
        refresh_in(&repo, &open, &|| false).unwrap();
        let full = t.elapsed().as_secs_f64() * 1000.0;
        let (mut acks, mut finished_first) = (Vec::new(), 0);
        for k in 0..40 {
            let flag = AtomicBool::new(false);
            let offset = full * (f64::from(k) + 0.5) / 40.0;
            std::thread::scope(|scope| {
                let job = scope.spawn(|| {
                    let r = refresh_in(&repo, &open, &|| flag.load(Ordering::SeqCst));
                    (r, Instant::now())
                });
                std::thread::sleep(std::time::Duration::from_secs_f64(offset / 1000.0));
                let cancelled_at = Instant::now();
                flag.store(true, Ordering::SeqCst);
                let (result, done) = job.join().unwrap();
                match result {
                    Ok(None) => acks.push(done.duration_since(cancelled_at).as_secs_f64() * 1000.0),
                    _ => finished_first += 1,
                }
            });
        }
        assert!(
            !acks.is_empty(),
            "no run was cancelled: the job is too short ({full} ms)"
        );
        acks.sort_by(f64::total_cmp);
        let at = |q: f64| acks[((acks.len() as f64 * q).ceil() as usize).clamp(1, acks.len()) - 1];
        println!(
            "{{\"case\":\"cancel acknowledgement of a refresh\",\"job_ms\":{full:.0},\"cancelled\":{},\"finished_first\":{finished_first},\"median_ms\":{:.0},\"p95_ms\":{:.0},\"max_ms\":{:.0}}}",
            acks.len(),
            at(0.5),
            at(0.95),
            acks[acks.len() - 1],
        );
    }

    /// The watcher thread with a mock app: no window, the real thread.
    mod thread {
        use super::*;
        use crate::ipc::Repository;
        use std::time::{Duration, Instant};
        use tauri::Manager;

        fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
            let app = tauri::test::mock_app();
            app.manage(Live::default());
            app.manage(Repository::default());
            app.manage(Open::default());
            app
        }

        fn clean_repo() -> tempfile::TempDir {
            let d = tempfile::tempdir().unwrap();
            crate::testutil::init_with_a_txt(d.path(), "one\n", "first");
            d
        }

        fn open_in(app: &tauri::App<tauri::test::MockRuntime>, dir: &std::path::Path) {
            let state = RepoState::open(dir).unwrap();
            *app.state::<Repository>().0.lock().unwrap() = Some(state);
        }

        fn listed(app: &tauri::App<tauri::test::MockRuntime>) -> usize {
            app.state::<Repository>()
                .0
                .lock()
                .unwrap()
                .as_ref()
                .map_or(0, |r| r.files.len())
        }

        fn status(app: &tauri::App<tauri::test::MockRuntime>) -> Option<LiveDto> {
            app.state::<Live>()
                .state
                .lock()
                .unwrap()
                .as_ref()
                .map(LiveState::dto)
        }

        /// The time until `done` is true, or `None` after `limit`.
        fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> Option<Duration> {
            let start = Instant::now();
            loop {
                if done() {
                    return Some(start.elapsed());
                }
                if start.elapsed() > limit {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// The watcher needs a moment to start before it sees a write.
        const STARTED: Duration = Duration::from_millis(300);

        /// Write the file again, with other content each time, until `done` is true
        /// or `limit` has passed. A write that comes before the watcher is installed
        /// is lost, so a slow runner gets another write instead of a failure.
        fn write_until(
            path: &std::path::Path,
            limit: Duration,
            mut done: impl FnMut() -> bool,
        ) -> bool {
            let start = Instant::now();
            let mut n = 0;
            while start.elapsed() < limit {
                n += 1;
                std::fs::write(path, format!("changed {n}\n")).unwrap();
                if wait_until(Duration::from_millis(1500), &mut done).is_some() {
                    return true;
                }
            }
            false
        }

        /// #475: an open that computes outside the lock checks this before it
        /// stores. A tab switch and a new repository make it true.
        #[test]
        fn a_tab_switch_or_a_new_repository_supersedes_an_open() {
            let app = mock_app();
            let check = superseded_check(app.handle());
            assert!(!check());
            invalidate(app.handle());
            assert!(check());
            let d = clean_repo();
            let check = superseded_check(app.handle());
            start(app.handle(), d.path().to_path_buf());
            assert!(check());
            stop(app.handle());
        }

        #[test]
        fn the_watcher_thread_refreshes_the_list_after_a_change_and_ends_live() {
            let d = clean_repo();
            let app = mock_app();
            open_in(&app, d.path());
            assert_eq!(listed(&app), 0);
            start(app.handle(), d.path().to_path_buf());
            std::thread::sleep(STARTED);
            assert!(
                write_until(&d.path().join("a.txt"), Duration::from_secs(15), || listed(
                    &app
                ) == 1),
                "the list did not follow the change"
            );
            // The refresh ends with the status live again, with no error.
            assert!(
                wait_until(Duration::from_secs(5), || status(&app)
                    .is_some_and(|s| s.status == "live"))
                .is_some(),
                "{:?}",
                status(&app)
            );
            invalidate(app.handle());
        }

        /// FD-03 (#541): the active tab decides what is watched, and two folders
        /// follow the disk, also after a pause.
        #[test]
        fn two_folders_are_watched_while_their_tab_is_active() {
            use crate::folders::FolderComparison;
            use crate::tabs::Tabs;
            use tauri::Listener;
            let d = tempfile::tempdir().unwrap();
            for side in ["old", "new"] {
                std::fs::create_dir(d.path().join(side)).unwrap();
            }
            let app = mock_app();
            app.manage(Tabs::default());
            let (send, told) = std::sync::mpsc::channel();
            app.listen("diffy-live-refreshed", move |_| {
                let _ = send.send(());
            });
            assert!(!watch_active(app.handle()));
            let folder =
                FolderComparison::new(&d.path().join("old"), &d.path().join("new")).unwrap();
            crate::folders::open(app.handle(), folder).unwrap();
            assert!(!watch_active(app.handle()), "the watcher reads them");
            assert!(status(&app).is_some());
            let refreshed = |limit| wait_until(limit, || told.try_recv().is_ok()).is_some();
            assert!(!refreshed(Duration::from_secs(1)), "nothing changed");
            std::fs::write(d.path().join("new/a.txt"), "1").unwrap();
            assert!(refreshed(Duration::from_secs(15)));
            assert!(
                wait_until(Duration::from_secs(5), || status(&app)
                    .is_some_and(|s| s.status == "live"))
                .is_some()
            );
            // While paused, a change only waits.
            let state = app.state::<Live>();
            state.state.lock().unwrap().as_mut().unwrap().pause();
            std::fs::write(d.path().join("old/b.txt"), "1").unwrap();
            assert!(
                wait_until(Duration::from_secs(15), || status(&app)
                    .is_some_and(|s| s.waiting))
                .is_some()
            );
            assert!(!refreshed(Duration::from_secs(1)));
            state.state.lock().unwrap().as_mut().unwrap().resume();
            refresh_now(app.handle());
            assert!(refreshed(Duration::from_secs(1)));
            // What changed while the tab was in the background shows after the switch.
            stop(app.handle());
            std::fs::write(d.path().join("old/c.txt"), "1").unwrap();
            assert!(!watch_active(app.handle()));
            assert!(refreshed(Duration::from_secs(5)));
            // Pasted text or a session replaces the folders.
            app.state::<Tabs>().close_active_folder();
            assert!(!watch_active(app.handle()));
            assert!(status(&app).is_none());
        }

        #[test]
        fn a_slow_refresh_of_two_folders_comes_less_often() {
            let after = |last| slowed(Duration::from_secs(last)).map(|d| d.as_secs_f32());
            assert_eq!(after(0), [0.3, 2.0, 30.0]);
            assert_eq!(after(10), [2.0, 40.0, 200.0]);
        }

        #[test]
        fn a_pause_keeps_the_list_and_a_resume_reads_the_current_state() {
            let d = clean_repo();
            let app = mock_app();
            open_in(&app, d.path());
            start(app.handle(), d.path().to_path_buf());
            std::thread::sleep(STARTED);
            // Pause, as the command does, then change a file.
            app.state::<Live>()
                .state
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .pause();
            assert!(
                write_until(&d.path().join("a.txt"), Duration::from_secs(15), || {
                    status(&app).is_some_and(|s| s.paused && s.waiting)
                }),
                "a change while paused must be waiting: {:?}",
                status(&app)
            );
            assert_eq!(listed(&app), 0, "a pause freezes what is shown");
            // Resume, as the command does: it reads the current state before it returns.
            app.state::<Live>()
                .state
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .resume();
            let generation = app.state::<Live>().generation.load(Ordering::SeqCst);
            refresh_and_tell(app.handle(), generation, true);
            assert_eq!(listed(&app), 1, "a resume reconciles the current state");
            // A late event of the scan can make the status stale for a moment: it
            // ends not paused and not waiting.
            assert!(
                wait_until(Duration::from_secs(5), || status(&app)
                    .is_some_and(|s| !s.paused && !s.waiting))
                .is_some(),
                "{:?}",
                status(&app)
            );
            invalidate(app.handle());
        }

        #[test]
        fn a_new_repository_gets_its_own_watcher_and_the_old_one_stops() {
            use std::sync::Arc;
            use std::sync::atomic::AtomicUsize;
            use tauri::Listener;
            let first = clean_repo();
            let second = clean_repo();
            let app = mock_app();
            open_in(&app, first.path());
            start(app.handle(), first.path().to_path_buf());
            std::thread::sleep(STARTED);
            // Another repository replaces it, as a restore or a switch does.
            invalidate(app.handle());
            open_in(&app, second.path());
            start(app.handle(), second.path().to_path_buf());
            std::thread::sleep(STARTED);
            // Every status event of a watcher is counted. A change in the old
            // repository must make none: a thread of the old watcher that was still
            // running would call on_change and send one.
            let events = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&events);
            app.listen("diffy-live-status", move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            for n in 0..3 {
                std::fs::write(first.path().join("a.txt"), format!("old repo {n}\n")).unwrap();
                std::thread::sleep(Duration::from_millis(700));
            }
            assert_eq!(
                events.load(Ordering::SeqCst),
                0,
                "the old watcher must stay silent"
            );
            assert_eq!(listed(&app), 0);
            // A change in the new repository does reach the list.
            assert!(
                write_until(
                    &second.path().join("a.txt"),
                    Duration::from_secs(15),
                    || listed(&app) == 1
                ),
                "the new watcher did not refresh"
            );
            assert!(
                events.load(Ordering::SeqCst) > 0,
                "the new watcher sends its status"
            );
            invalidate(app.handle());
        }

        #[test]
        fn stopping_clears_the_status_and_silences_the_watcher() {
            use std::sync::Arc;
            use std::sync::atomic::AtomicUsize;
            use tauri::Listener;
            let d = clean_repo();
            let app = mock_app();
            open_in(&app, d.path());
            start(app.handle(), d.path().to_path_buf());
            std::thread::sleep(STARTED);
            assert!(status(&app).is_some());
            // A tab with no repository: nothing is watched, and the page hides its controls.
            stop(app.handle());
            assert!(status(&app).is_none());
            let events = Arc::new(AtomicUsize::new(0));
            let counter = Arc::clone(&events);
            app.listen("diffy-live-status", move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            for n in 0..3 {
                std::fs::write(d.path().join("a.txt"), format!("after stop {n}\n")).unwrap();
                std::thread::sleep(Duration::from_millis(700));
            }
            assert_eq!(
                events.load(Ordering::SeqCst),
                0,
                "a stopped watcher must stay silent"
            );
            assert!(status(&app).is_none());
        }

        /// Two commits do not change, so their comparison has no live status. The
        /// worktree gets it back.
        #[test]
        fn two_revisions_are_not_watched_and_the_worktree_is_again() {
            let d = clean_repo();
            let app = mock_app();
            open_in(&app, d.path());
            assert!(watch_active(app.handle()));
            assert!(status(&app).is_some());
            let (repository, open) = (app.state::<Repository>(), app.state::<Open>());
            crate::revisions::compare_in(&repository.0, &open, "HEAD", "HEAD", || {}).unwrap();
            assert!(!watch_active(app.handle()));
            assert_eq!(status(&app), None);
            crate::revisions::worktree_in(&repository.0, &open, || {}).unwrap();
            assert!(watch_active(app.handle()));
            assert!(status(&app).is_some());
            stop(app.handle());
        }

        /// The time from a write to the list that shows it (the settle of 300 ms
        /// and the refresh): `cargo test --release -p diffy-desktop -- --ignored
        /// --nocapture perf_settled`. The target of spec section 18 is under 500 ms.
        #[test]
        #[ignore = "a timing, run it in release mode"]
        fn perf_settled_live_refresh() {
            let d = clean_repo();
            let app = mock_app();
            open_in(&app, d.path());
            start(app.handle(), d.path().to_path_buf());
            std::thread::sleep(STARTED);
            let mut times = Vec::new();
            for run in 0..10 {
                // Alternate the content so each write is a change of the list.
                let changed = run % 2 == 0;
                let content = if changed { "two\n" } else { "one\n" };
                std::fs::write(d.path().join("a.txt"), content).unwrap();
                let want = usize::from(changed);
                let took = wait_until(Duration::from_secs(10), || listed(&app) == want)
                    .expect("the list followed the change");
                times.push(took.as_secs_f64() * 1000.0);
                // Let the status settle before the next write.
                std::thread::sleep(Duration::from_millis(700));
            }
            // With 10 runs the 95th percentile (nearest rank) is the maximum.
            times.sort_by(f64::total_cmp);
            println!(
                "{{\"case\":\"settled live refresh\",\"runs\":{},\"median_ms\":{:.0},\"p95_ms\":{:.0},\"max_ms\":{:.0}}}",
                times.len(),
                times[times.len() / 2],
                times[times.len() - 1],
                times[times.len() - 1],
            );
        }
    }
}
