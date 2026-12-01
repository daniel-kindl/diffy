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
    Ok(changed)
}

fn emit_status(app: &tauri::AppHandle, dto: &LiveDto) {
    use tauri::Emitter;
    let _ = app.emit("diffy-live-status", dto);
}

/// Run a refresh now and tell the page what changed. `announce` is false for the
/// calm reconcile: it says nothing unless something changed or went wrong, so a
/// quiet repository does not flash "stale" every 30 s. A refresh of an older
/// generation (an earlier repository) is dropped.
fn refresh_and_tell(app: &tauri::AppHandle, generation: u64, announce: bool) {
    use tauri::{Emitter, Manager};
    let result = refresh_in(&app.state::<Repository>().0, &app.state::<Open>());
    let live = app.state::<Live>();
    if live.generation.load(Ordering::SeqCst) != generation {
        return;
    }
    let changed = matches!(result, Ok(true));
    if let Ok(mut guard) = live.state.lock()
        && let Some(state) = guard.as_mut()
    {
        // A calm refresh that went well and has nothing to clear stays silent.
        let quiet = !announce && result.is_ok() && state.dto().error.is_none();
        if !quiet {
            state.on_refreshed(result.map(|_| ()));
            emit_status(app, &state.dto());
        }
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
        let fresh = LiveState::default();
        // The page may show the state of the repository before: tell it.
        emit_status(app, &fresh.dto());
        *guard = Some(fresh);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let live = app.state::<Live>();
        let watcher = match RepoWatcher::start(&root, 4096) {
            Ok(w) => w,
            Err(e) => {
                // A newer repository owns the state now.
                if live.generation.load(Ordering::SeqCst) != generation {
                    return;
                }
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
        first.set_ignore_cr(true);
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
        assert!(!refresh_in(&repo, &open).unwrap());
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
        assert!(refresh_in(&repo, &open).unwrap());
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
