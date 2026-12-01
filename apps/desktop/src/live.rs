//! Live review of a repository (L-05, spec section 20). Rust watches the
//! worktree. A change refreshes the changed files and the open file, and tells
//! the page. The person can pause: the view stays as it is, the status says
//! paused, and the changes that come meanwhile are only counted as waiting. A
//! resume reads the current state at once.

use crate::ipc::{Open, RepoState, Repository};
use diffy_git::watch::RepoWatcher;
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
    /// "live", "paused", "stale" or "error".
    pub status: &'static str,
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
            waiting: self.waiting,
            error: self.error.clone(),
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
            Err(e) => self.error = Some(e),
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

/// Read the changed files again, and the open file if it shows a changed file
/// of the repository. It returns whether something that the page shows changed.
pub fn refresh_in(repo: &Mutex<Option<RepoState>>, open: &Open) -> Result<bool, String> {
    // Take what the open file needs, then free the repository lock.
    let (mut changed, rebuilt) = {
        let mut guard = repo
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        let Some(state) = guard.as_mut() else {
            return Ok(false);
        };
        let changed = state.refresh()?;
        let path = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?
            .as_ref()
            .and_then(|s| s.repo_path().map(str::to_owned));
        let rebuilt = path.and_then(|p| state.session_for(&p).ok());
        (changed, rebuilt)
    };
    if let Some(mut new) = rebuilt {
        let mut guard = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?;
        if let Some(old) = guard.as_ref()
            && old.content_ids() != new.content_ids()
        {
            new.keep_choices_of(old);
            *guard = Some(new);
            changed = true;
        }
    }
    Ok(changed)
}

fn emit_status(app: &tauri::AppHandle, dto: &LiveDto) {
    use tauri::Emitter;
    let _ = app.emit("diffy-live-status", dto);
}

/// Run a refresh now and tell the page what changed.
fn refresh_and_tell(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    let result = refresh_in(&app.state::<Repository>().0, &app.state::<Open>());
    let live = app.state::<Live>();
    let changed = matches!(result, Ok(true));
    if let Ok(mut guard) = live.state.lock()
        && let Some(state) = guard.as_mut()
    {
        state.on_refreshed(result.map(|_| ()));
        emit_status(app, &state.dto());
    }
    if changed {
        let _ = app.emit("diffy-live-refreshed", ());
    }
}

/// Watch `root`, and stop watching what an earlier call watched.
pub fn start(app: &tauri::AppHandle, root: PathBuf) {
    use tauri::Manager;
    let live = app.state::<Live>();
    let generation = live.generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut guard) = live.state.lock() {
        *guard = Some(LiveState::default());
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let live = app.state::<Live>();
        let watcher = match RepoWatcher::start(&root, 4096) {
            Ok(w) => w,
            Err(e) => {
                if let Ok(mut guard) = live.state.lock()
                    && let Some(state) = guard.as_mut()
                {
                    state.on_refreshed(Err(format!("cannot watch the repository: {e}")));
                    emit_status(&app, &state.dto());
                }
                return;
            }
        };
        loop {
            // A quiet 300 ms, at most 2 s for a steady stream, and a full
            // reconcile after 30 s of calm, in case an event was lost.
            let batch = watcher.queue.take_settled(
                Duration::from_millis(300),
                Duration::from_secs(2),
                Duration::from_secs(30),
            );
            if live.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let reconcile_only = batch.paths.is_empty();
            let run = {
                let Ok(mut guard) = live.state.lock() else {
                    return;
                };
                let Some(state) = guard.as_mut() else {
                    return;
                };
                if reconcile_only && state.is_paused() {
                    // A calm check while paused reads nothing.
                    false
                } else {
                    let run = state.on_change();
                    emit_status(&app, &state.dto());
                    run
                }
            };
            if run {
                refresh_and_tell(&app);
            }
        }
    });
}

/// The status, or `None` when no repository is watched.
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
        refresh_and_tell(&app);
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
    use diffy_comparison::profile::Whitespace;

    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo_with_a_change() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "first"]);
        std::fs::write(d.path().join("a.txt"), "two\n").unwrap();
        d
    }

    #[test]
    fn the_status_follows_the_changes_the_pause_and_the_errors() {
        let mut s = LiveState::default();
        assert_eq!(s.dto().status, "live");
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
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(first)));

        // Nothing changed: no refresh to show.
        assert!(!refresh_in(&repo, &open).unwrap());

        // The open file changes on disk, and another file appears.
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "n\n").unwrap();
        assert!(refresh_in(&repo, &open).unwrap());
        let guard = open.0.lock().unwrap();
        let session = guard.as_ref().unwrap();
        assert_eq!(session.comparison().unwrap().head, "three\n");
        assert_eq!(
            session.whitespace(),
            Whitespace::All,
            "the view choice stays"
        );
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

    #[test]
    fn a_file_that_is_no_longer_changed_leaves_the_open_comparison_and_updates_the_list() {
        let d = repo_with_a_change();
        let state = RepoState::open(d.path()).unwrap();
        let session = state.session_for("a.txt").unwrap();
        let repo = Mutex::new(Some(state));
        let open = Open(Mutex::new(Some(session)));
        // The change is undone: the file is not in the list any more.
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        assert!(refresh_in(&repo, &open).unwrap());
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
    fn with_no_repository_a_refresh_does_nothing() {
        let repo = Mutex::new(None);
        assert!(!refresh_in(&repo, &Open::default()).unwrap());
    }
}
