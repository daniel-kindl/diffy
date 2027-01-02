//! Save and restore a comparison of two files, a review of a repository or a
//! comparison of two folders (C-08). The frontend sends a name and
//! a view; Rust reads the paths from the open comparison and never sends one
//! back that the user did not open. A missing or changed file is reported, and
//! a missing file is never replaced.

use crate::cli;
use crate::folders::{FolderComparison, Options, RestoredFile};
use crate::intraline::parse_mode;
use crate::ipc::{Open, Revisions, Session, Side, ViewOptions, parse_status};
use diffy_comparison::profile::{Intraline, Profile};
use diffy_storage::sessions::{self, FolderFilters, InputStatus, Navigation, SavedSession};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The path of the database, set when the app starts.
#[derive(Default)]
pub struct Db(pub Mutex<Option<PathBuf>>);

const MAX_NAME_CHARS: usize = 100;
/// A larger line number is not a line of any input that is accepted.
const MAX_SCROLL_LINE: u32 = 100_000_000;
/// The longest search text of two folders that a session keeps.
const MAX_SEARCH_CHARS: usize = 1000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveInput {
    pub name: String,
    pub view: String,
    /// The intraline mode of the profile: off, word or character.
    pub intraline: String,
    /// Whether the unchanged runs are collapsed.
    pub collapse: bool,
    /// The first visible line of the head side, 1-based. 0 is the top.
    pub scroll_line: u32,
    /// The context lines, the generated-file visibility and the user's glob
    /// patterns of the profile (Q82, Q81). A session from an older page has none.
    #[serde(default = "crate::profiles::default_context_lines")]
    pub context_lines: u32,
    #[serde(default)]
    pub show_generated: bool,
    #[serde(default)]
    pub generated_globs: Vec<String>,
    /// The search text and the status filter of the file list. Only a session of
    /// two folders keeps them (#541).
    #[serde(default)]
    pub search: String,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SessionEntry {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Restore {
    /// False when a file is missing: the open comparison stays as it was.
    pub restored: bool,
    /// "unchanged", "changed" or "missing", for each side.
    pub left: &'static str,
    pub right: &'static str,
    #[serde(serialize_with = "crate::shown::serialize")]
    pub left_path: String,
    #[serde(serialize_with = "crate::shown::serialize")]
    pub right_path: String,
    pub view: String,
    /// The intraline mode and the collapse of the saved profile.
    pub intraline: &'static str,
    pub collapse: bool,
    /// The restored repository shows two revisions, not the worktree.
    pub revisions: bool,
    /// The context lines, the generated-file visibility and the glob patterns of the profile.
    pub context_lines: u32,
    pub show_generated: bool,
    pub generated_globs: Vec<String>,
    /// The first visible line of the head side to scroll to, 0 for the top.
    pub scroll_line: u32,
    /// The session is a repository review: the paths above are the repository.
    pub repository: bool,
    /// The session is a comparison of two folders: the paths above are the folders.
    pub folders: bool,
    /// The search text and the status filter of two folders.
    pub search: String,
    pub status: Option<String>,
    /// The changed file that the review had selected, if it is still changed.
    pub selected_file: Option<String>,
    /// A thing the person should know, for example a file that is no longer changed.
    #[serde(serialize_with = "crate::shown::serialize_some")]
    pub note: Option<String>,
}

fn status(s: &InputStatus) -> &'static str {
    match s {
        InputStatus::Unchanged => "unchanged",
        InputStatus::Changed { .. } => "changed",
        InputStatus::Missing => "missing",
    }
}

pub(crate) fn mode_label(mode: Intraline) -> &'static str {
    match mode {
        Intraline::Off => "off",
        Intraline::Word => "word",
        Intraline::Character => "character",
    }
}

pub(crate) fn connect(db: &Path) -> Result<rusqlite::Connection, String> {
    diffy_storage::open(db).map_err(|e| e.to_string())
}

/// The name of a session, trimmed, with its length checked.
pub(crate) fn clean_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "the name must have 1 to {MAX_NAME_CHARS} characters"
        ));
    }
    Ok(name)
}

pub fn rename_in(db: &Path, id: i64, name: &str) -> Result<(), String> {
    let name = clean_name(name)?;
    if sessions::rename(&connect(db)?, id, name).map_err(|e| e.to_string())? {
        Ok(())
    } else {
        Err("there is no such saved session".to_owned())
    }
}

pub fn save_in(session: &Session, db: &Path, input: &SaveInput) -> Result<i64, String> {
    let (left, right) = session
        .file_inputs()
        .ok_or("only a comparison of two files can be saved")?;
    let nav = navigation_of(input, session.encoding_labels(), None);
    save_row(
        db,
        input,
        view_of(session),
        [left, right],
        nav,
        String::new(),
    )
}

fn view_of(session: &Session) -> ViewOptions {
    ViewOptions {
        whitespace: session.whitespace(),
        ignore_cr: session.ignore_cr(),
        ignore_blank_lines: session.ignore_blank_lines(),
    }
}

const WORKTREE: &str = "worktree";

/// The baseline of a repository session: empty for the worktree (against `HEAD`),
/// or the two commits of a comparison of two revisions, as `base..head` (full ids). For
/// the worktree against a commit, `head` is the word `worktree`: an older Diffy finds no
/// such commit and says so. Another worktree has its folder in place of `base`.
fn baseline_of(revisions: Option<&Revisions>) -> String {
    revisions.map_or_else(String::new, |v| {
        format!("{}..{}", v.base, v.head.as_deref().unwrap_or(WORKTREE))
    })
}

/// Add a thing to tell the person: it follows an earlier one instead of replacing it.
fn add_note(note: &mut Option<String>, more: String) {
    *note = Some(match note.take() {
        Some(earlier) => format!("{earlier}. {more}"),
        None => more,
    });
}

/// The two versions of a saved baseline, if it names them. A worktree is at the end only,
/// and a folder before it can have `..` in its name.
fn revisions_of(baseline: &str) -> Option<(&str, &str)> {
    baseline
        .strip_suffix(WORKTREE)
        .and_then(|rest| Some((rest.strip_suffix("..")?, WORKTREE)))
        .or_else(|| baseline.split_once(".."))
        .filter(|(b, h)| !b.is_empty() && !h.is_empty())
}

/// Save the review of a repository: the repository folder and the changed file
/// that is open, with the view settings. The two sources are the repository
/// marker, so no migration is needed (provisional, see `REPOSITORY_MARKER`).
pub fn save_repo_in(
    root: &Path,
    revisions: Option<&Revisions>,
    session: &Session,
    db: &Path,
    input: &SaveInput,
) -> Result<i64, String> {
    let file = session
        .repo_path()
        .ok_or("no changed file of a repository is open")?;
    let source = sessions::SavedInput {
        source: sessions::repository_source(&root.display().to_string()),
        content_id: String::new(),
    };
    let navigation = Navigation {
        swapped: session.is_swapped(),
        ..navigation_of(input, session.encoding_labels(), Some(file.to_owned()))
    };
    save_row(
        db,
        input,
        view_of(session),
        [source.clone(), source],
        navigation,
        baseline_of(revisions),
    )
}

/// Save the comparison of two folders (#541): the two folders, the options, the
/// filters and the file that is open, if one is.
pub fn save_folders_in(
    folder: &FolderComparison,
    session: Option<&Session>,
    db: &Path,
    input: &SaveInput,
) -> Result<i64, String> {
    // The filter is one that the list knows.
    input.status.as_deref().map(parse_status).transpose()?;
    if input.search.chars().count() > MAX_SEARCH_CHARS {
        return Err(format!(
            "the search text must have at most {MAX_SEARCH_CHARS} characters"
        ));
    }
    let source = |root: PathBuf| {
        // The stored source is a text: a name that is not one would not come back.
        let path = root
            .to_str()
            .ok_or_else(|| format!("the name of {} is not valid Unicode", root.display()))?;
        Ok::<_, String>(sessions::SavedInput {
            source: sessions::folder_source(path),
            content_id: String::new(),
        })
    };
    let (base, head) = folder.roots();
    let options = folder.options();
    // A restore opens a file of the list. A file that the list leaves out stays open
    // only until then, so it is not saved.
    let shown = session.and_then(|s| Some((s, folder.listed_path(s.folder_path()?)?)));
    let (encodings, file) = shown.map(|(s, path)| (s.encoding_labels(), path)).unzip();
    let mut nav = navigation_of(input, encodings.unwrap_or_default(), file);
    nav.folders = Some(FolderFilters {
        gitignore: options.gitignore,
        search: input.search.clone(),
        status: input.status.clone().unwrap_or_default(),
    });
    save_row(
        db,
        input,
        options.view,
        [source(base)?, source(head)?],
        nav,
        String::new(),
    )
}

fn navigation_of(
    input: &SaveInput,
    (left_encoding, right_encoding): (String, String),
    selected_file: Option<String>,
) -> Navigation {
    Navigation {
        selected_file,
        scroll_line: input.scroll_line.min(MAX_SCROLL_LINE),
        view: input.view.clone(),
        left_encoding,
        right_encoding,
        folders: None,
        swapped: false,
    }
}

fn save_row(
    db: &Path,
    input: &SaveInput,
    view: ViewOptions,
    [left, right]: [sessions::SavedInput; 2],
    navigation: Navigation,
    baseline: String,
) -> Result<i64, String> {
    let name = clean_name(&input.name)?;
    if input.view != "side" && input.view != "unified" {
        return Err("the view must be side or unified".to_owned());
    }
    let saved = SavedSession {
        name: name.to_owned(),
        left,
        right,
        profile: Profile {
            whitespace: view.whitespace,
            ignore_cr_at_eol: view.ignore_cr,
            ignore_blank_lines: view.ignore_blank_lines,
            intraline: parse_mode(&input.intraline)?,
            collapse_unchanged: input.collapse,
            context_lines: input.context_lines.min(crate::profiles::MAX_CONTEXT_LINES),
            collapse_generated: !input.show_generated,
            generated_globs: crate::ipc::clean_globs(&input.generated_globs)?,
            ..Profile::default()
        },
        baseline,
        navigation,
    };
    sessions::save(&connect(db)?, &saved).map_err(|e| e.to_string())
}

pub fn delete_in(db: &Path, id: i64) -> Result<(), String> {
    if sessions::delete(&connect(db)?, id).map_err(|e| e.to_string())? {
        Ok(())
    } else {
        Err("there is no such saved session".to_owned())
    }
}

pub fn list_in(db: &Path) -> Result<Vec<SessionEntry>, String> {
    Ok(sessions::list(&connect(db)?)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|e| SessionEntry {
            id: e.id,
            name: e.name,
        })
        .collect())
}

/// Read a saved session and check its inputs.
fn load(db: &Path, id: i64) -> Result<sessions::Restored, String> {
    sessions::restore(&connect(db)?, id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "there is no such saved session".to_owned())
}

/// Restore a session of two files. The files are read again, so a changed file shows its
/// current content and is reported as changed.
fn restore_files(open: &Open, r: &sessions::Restored) -> Result<Restore, String> {
    let left_path = r.session.left.source.clone();
    let right_path = r.session.right.source.clone();
    let mut left_status = status(&r.left);
    let mut right_status = status(&r.right);
    let restored = left_status != "missing" && right_status != "missing";
    if restored {
        for path in [&left_path, &right_path] {
            if path == diffy_comparison::NULL_DEVICE {
                continue;
            }
            let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > crate::ipc::MAX_SIDE_BYTES as u64 {
                return Err(format!(
                    "{path} is not a regular file of a size that can be compared"
                ));
            }
        }
        let (l, rt) = cli::read_snapshots(Path::new(&left_path), Path::new(&right_path))
            .map_err(|e| e.to_string())?;
        // The shown snapshots decide the status, so it cannot differ from the content.
        let same = |s: &diffy_comparison::Snapshot, saved: &str| {
            if s.id().to_hex() == saved {
                "unchanged"
            } else {
                "changed"
            }
        };
        left_status = same(&l, &r.session.left.content_id);
        right_status = same(&rt, &r.session.right.content_id);
        let mut session = Session::new(l, rt);
        // The saved choice of a legacy encoding comes back with the files.
        let nav = &r.session.navigation;
        session.set_encoding(Side::Left, &nav.left_encoding)?;
        session.set_encoding(Side::Right, &nav.right_encoding)?;
        session.set_whitespace(r.session.profile.whitespace);
        session.set_ignore_cr(r.session.profile.ignore_cr_at_eol);
        session.set_ignore_blank_lines(r.session.profile.ignore_blank_lines);
        *open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())? = Some(session);
    }
    Ok(Restore {
        restored,
        left: left_status,
        right: right_status,
        left_path,
        right_path,
        view: r.session.navigation.view.clone(),
        intraline: mode_label(r.session.profile.intraline),
        collapse: r.session.profile.collapse_unchanged,
        context_lines: r.session.profile.context_lines,
        show_generated: !r.session.profile.collapse_generated,
        generated_globs: r.session.profile.generated_globs.clone(),
        scroll_line: r.session.navigation.scroll_line,
        repository: false,
        folders: false,
        search: String::new(),
        status: None,
        revisions: false,
        selected_file: None,
        note: None,
    })
}

/// A session of two folders, read from the database.
struct SavedFolders {
    restore: Restore,
    /// Not started yet, or `None` when a folder is missing: nothing is opened then.
    folder: Option<Arc<FolderComparison>>,
}

/// The two folders of a saved session, or `None` for a session of another kind.
fn folders_of(r: &sessions::Restored) -> Result<Option<SavedFolders>, String> {
    let s = &r.session;
    let (Some(base), Some(head)) = (s.left.folder(), s.right.folder()) else {
        return Ok(None);
    };
    let nav = &s.navigation;
    let filters = nav.folders.clone().unwrap_or_default();
    let restored = r.left != InputStatus::Missing && r.right != InputStatus::Missing;
    let mut restore = Restore {
        restored,
        left: status(&r.left),
        right: status(&r.right),
        left_path: base.to_owned(),
        right_path: head.to_owned(),
        view: nav.view.clone(),
        intraline: mode_label(s.profile.intraline),
        collapse: s.profile.collapse_unchanged,
        context_lines: s.profile.context_lines,
        show_generated: !s.profile.collapse_generated,
        generated_globs: s.profile.generated_globs.clone(),
        // The open file waits in the comparison, with its line.
        scroll_line: 0,
        repository: false,
        folders: true,
        search: filters.search,
        status: Some(filters.status).filter(|s| !s.is_empty()),
        revisions: false,
        selected_file: None,
        note: None,
    };
    if !restored {
        return Ok(Some(SavedFolders {
            restore,
            folder: None,
        }));
    }
    let options = Options {
        gitignore: filters.gitignore,
        view: ViewOptions {
            whitespace: s.profile.whitespace,
            ignore_cr: s.profile.ignore_cr_at_eol,
            ignore_blank_lines: s.profile.ignore_blank_lines,
        },
    };
    let file = nav.selected_file.clone().map(|path| RestoredFile {
        path,
        line: nav.scroll_line,
        encodings: [nav.left_encoding.clone(), nav.right_encoding.clone()],
    });
    let folder = FolderComparison::with(Path::new(base), Path::new(head), options, file)?;
    // The saved paths had no link in them. One that came since then leads elsewhere.
    let (now_base, now_head) = folder.roots();
    if (now_base.as_path(), now_head.as_path()) != (Path::new(base), Path::new(head)) {
        restore.note = Some("A saved folder is now a link to another folder".to_owned());
        restore.left_path = now_base.display().to_string();
        restore.right_path = now_head.display().to_string();
    }
    Ok(Some(SavedFolders {
        restore,
        folder: Some(folder),
    }))
}

/// Restore a session of either kind. A repository session opens the repository
/// again, reads its changed files and opens the file that was selected.
fn restore_any(
    open: &Open,
    repository: &std::sync::Mutex<Option<crate::ipc::RepoState>>,
    db: &Path,
    r: &sessions::Restored,
    before_replace: impl FnOnce(),
) -> Result<Restore, String> {
    let Some(root) = r.session.left.repository().map(str::to_owned) else {
        return restore_files(open, r);
    };
    let nav = &r.session.navigation;
    let base = Restore {
        restored: false,
        left: status(&r.left),
        right: status(&r.right),
        left_path: root.clone(),
        right_path: root.clone(),
        view: nav.view.clone(),
        intraline: mode_label(r.session.profile.intraline),
        collapse: r.session.profile.collapse_unchanged,
        context_lines: r.session.profile.context_lines,
        show_generated: !r.session.profile.collapse_generated,
        generated_globs: r.session.profile.generated_globs.clone(),
        scroll_line: nav.scroll_line,
        repository: true,
        folders: false,
        search: String::new(),
        status: None,
        revisions: false,
        selected_file: None,
        note: None,
    };
    if base.left == "missing" {
        // The folder is gone: nothing is opened, and the review on screen stays.
        return Ok(Restore {
            note: Some(format!("The repository folder is missing: {root}")),
            ..base
        });
    }
    // Another repository can be around, or in, the folder of a worktree that is gone, so
    // nothing of it is opened.
    let pair = revisions_of(&r.session.baseline).filter(|(base, _)| Path::new(base).is_absolute());
    if let Some((before, _)) = pair
        && crate::copies::open_pair(Path::new(before), Path::new(&root)).is_err()
    {
        let [before, after] = [before, &root].map(crate::shown::shown);
        return Ok(Restore {
            note: Some(format!(
                "{before} and {after} are not two worktrees of one repository any more"
            )),
            ..base
        });
    }
    let mut state = crate::ipc::RepoState::open(Path::new(&root))?;
    state.db = Some(db.to_path_buf());
    let mut note = None;
    let mut is_reversed = false;
    // A baseline of two commits opens that comparison again. If a commit is gone,
    // the worktree shows and the note says so.
    if let Some((base, head)) = revisions_of(&r.session.baseline) {
        let compared = if Path::new(base).is_absolute() {
            // It is a worktree of the repository: both were opened above.
            let folder = Path::new(base);
            // The pair can have got its review in the other order since then.
            is_reversed = crate::revisions::is_saved_reversed(&state, folder, &state.root);
            if is_reversed {
                crate::ipc::RepoState::open(folder).and_then(|mut other| {
                    other.db = state.db.clone();
                    other.compare_folder(&state.root)
                })
            } else {
                state.compare_folder(folder)
            }
        } else if head == WORKTREE {
            state.compare_since(base)
        } else {
            state.compare_revisions(base, head)
        };
        match compared {
            Ok(compared) => state = compared,
            Err(e) => {
                is_reversed = false;
                note = Some(format!(
                    "The versions of this session could not be opened ({e}): the worktree is shown"
                ));
            }
        }
    }
    // Before the file opens: its encodings are the ones of the left and the right side.
    state.sides.flipped = nav.swapped != is_reversed;
    // The open comparison belongs to the repository: build the new one first,
    // then replace both at once. With no file to open there is no comparison,
    // so the file list of this repository is never shown with a file of another.
    let mut selected_file = None;
    let mut new_open = None;
    if let Some(saved) = &nav.selected_file {
        // In the other order, a renamed file is listed with its other name.
        let other_name = state
            .revisions
            .as_ref()
            .filter(|_| is_reversed)
            .and_then(|r| {
                let mut renames = r.renamed_from.iter();
                renames.find_map(|(to, from)| (from == saved).then_some(to))
            });
        let file = other_name.unwrap_or(saved);
        if state.files.iter().any(|f| f.path == *file) {
            match state.session_for(file) {
                Ok(mut session) => {
                    session.set_encoding(Side::Left, &nav.left_encoding)?;
                    session.set_encoding(Side::Right, &nav.right_encoding)?;
                    session.set_whitespace(r.session.profile.whitespace);
                    session.set_ignore_cr(r.session.profile.ignore_cr_at_eol);
                    session.set_ignore_blank_lines(r.session.profile.ignore_blank_lines);
                    new_open = Some(session);
                    selected_file = Some(file.clone());
                }
                Err(e) => add_note(&mut note, format!("{file} could not be read: {e}")),
            }
        } else {
            add_note(&mut note, format!("{file} is no longer changed"));
        }
    }
    // The canonical folder: the live refresh watches this one.
    let canonical = state.root.display().to_string();
    let showing_revisions = state.frozen_head().is_some();
    // The refresh of the repository that is open now must cancel before the
    // replacement, not after it.
    before_replace();
    // The same order as the live refresh: the repository, then the comparison.
    let mut repo_guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let mut open_guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    *repo_guard = Some(state);
    *open_guard = new_open;
    Ok(Restore {
        restored: true,
        left_path: canonical.clone(),
        right_path: canonical,
        revisions: showing_revisions,
        selected_file,
        note,
        ..base
    })
}

pub(crate) fn db_path(db: &Db) -> Result<PathBuf, String> {
    db.0.lock()
        .map_err(|_| "the database path is locked".to_owned())?
        .clone()
        .ok_or_else(|| "the app has no data folder, so sessions cannot be saved".to_owned())
}

#[tauri::command]
pub fn save_session(
    open: tauri::State<'_, Open>,
    repository: tauri::State<'_, crate::ipc::Repository>,
    tabs: tauri::State<'_, crate::tabs::Tabs>,
    db: tauri::State<'_, Db>,
    input: SaveInput,
) -> Result<i64, String> {
    save_active(&tabs, &repository.0, &open, &db_path(&db)?, &input)
}

/// Save what the active tab shows. Its parts are read while no other tab can become
/// the active one, so a session never mixes two tabs.
fn save_active(
    tabs: &crate::tabs::Tabs,
    repository: &Mutex<Option<crate::ipc::RepoState>>,
    open: &Open,
    path: &Path,
    input: &SaveInput,
) -> Result<i64, String> {
    // The order of the locks is the one of a tab switch and of the live refresh: the
    // tabs, the repository, then the open comparison.
    tabs.read_active(|folder| {
        let root = repository
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?
            .as_ref()
            .map(|r| (r.review_root().to_owned(), r.revisions.clone()));
        // A swap changes the folders and the open file under this lock.
        let guard = open
            .0
            .lock()
            .map_err(|_| "the session is locked".to_owned())?;
        if let Some(folder) = folder {
            return save_folders_in(folder, guard.as_ref(), path, input);
        }
        let session = guard.as_ref().ok_or("no comparison is open")?;
        // A changed file of a repository is saved as a repository review.
        if session.repo_path().is_some() {
            let (root, revisions) = root.ok_or("the repository is not open")?;
            // The two commits of a comparison of two revisions are the baseline.
            return save_repo_in(&root, revisions.as_ref(), session, path, input);
        }
        save_in(session, path, input)
    })
}

#[tauri::command]
pub fn list_sessions(db: tauri::State<'_, Db>) -> Result<Vec<SessionEntry>, String> {
    list_in(&db_path(&db)?)
}

#[tauri::command]
pub fn rename_session(db: tauri::State<'_, Db>, id: i64, name: String) -> Result<(), String> {
    rename_in(&db_path(&db)?, id, &name)
}

#[tauri::command]
pub fn delete_session(db: tauri::State<'_, Db>, id: i64) -> Result<(), String> {
    delete_in(&db_path(&db)?, id)
}

#[tauri::command]
pub async fn restore_session(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    id: i64,
) -> Result<Restore, String> {
    restore_in_tab(&app, &db_path(&db)?, id).map_err(|e| crate::shown::shown(&e))
}

/// Restore a session of each kind in the active tab, and watch what it shows.
fn restore_in_tab<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &Path,
    id: i64,
) -> Result<Restore, String> {
    use tauri::Manager;
    let open = app.state::<Open>();
    let repository = app.state::<crate::ipc::Repository>();
    let tabs = app.state::<crate::tabs::Tabs>();
    // The read below can take a while, and another input can come meanwhile.
    let superseded = crate::live::superseded_check(app);
    let saved = load(db, id)?;
    if let Some(SavedFolders { restore, folder }) = folders_of(&saved)? {
        if let Some(folder) = folder {
            let superseded = || {
                let newer = superseded();
                if !newer {
                    // The jobs of what the tab shows now must not write after this.
                    crate::live::invalidate(app);
                }
                newer
            };
            tabs.replace_with_folder(&repository.0, &open, superseded, folder.clone())?;
            app.state::<crate::revisions::RenameJob>().cancel();
            crate::folders::start(app, folder);
            crate::live::watch_active(app);
        }
        return Ok(restore);
    }
    let restore = restore_any(&open, &repository.0, db, &saved, || {
        crate::live::invalidate(app);
    })?;
    if restore.restored {
        // The session replaces two folders in the active tab.
        tabs.close_active_folder();
        // The restored input is watched, and the old one is not.
        crate::live::watch_active(app);
        let root = repository
            .0
            .lock()
            .ok()
            .and_then(|r| r.as_ref().map(|r| r.root.clone()));
        if let Some(root) = root {
            crate::projects::remember(Some(db), &root);
        }
    }
    Ok(restore)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;
    use diffy_comparison::{Snapshot, Source};
    use std::fs;

    fn restore_in(open: &Open, db: &Path, id: i64) -> Result<Restore, String> {
        restore_files(open, &load(db, id)?)
    }

    fn restore_any_in(
        open: &Open,
        repository: &Mutex<Option<crate::ipc::RepoState>>,
        db: &Path,
        id: i64,
        before_replace: impl FnOnce(),
    ) -> Result<Restore, String> {
        restore_any(open, repository, db, &load(db, id)?, before_replace)
    }

    fn setup() -> (tempfile::TempDir, Open) {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "one\n").unwrap();
        fs::write(d.path().join("b.txt"), "two\n").unwrap();
        let (l, r) = cli::read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        (d, Open(Mutex::new(Some(Session::new(l, r)))))
    }

    fn input(name: &str) -> SaveInput {
        SaveInput {
            name: name.into(),
            view: "unified".into(),
            intraline: "word".into(),
            collapse: true,
            scroll_line: 0,
            context_lines: 3,
            show_generated: false,
            generated_globs: Vec::new(),
            search: String::new(),
            status: None,
        }
    }

    fn save_open(open: &Open, db: &Path, name: &str) -> Result<i64, String> {
        save_in(open.0.lock().unwrap().as_ref().unwrap(), db, &input(name))
    }

    #[test]
    fn a_saved_session_is_listed_and_restores_unchanged() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, " My review ").unwrap();
        assert_eq!(
            list_in(&db).unwrap(),
            vec![SessionEntry {
                id,
                name: "My review".into()
            }]
        );
        *open.0.lock().unwrap() = None;
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!(
            (r.restored, r.left, r.right, r.view.as_str()),
            (true, "unchanged", "unchanged", "unified")
        );
        assert!(open.0.lock().unwrap().is_some());
    }

    #[test]
    fn a_session_with_the_null_device_of_git_restores() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let (l, r) = cli::read_snapshots(
            Path::new(diffy_comparison::NULL_DEVICE),
            &d.path().join("b.txt"),
        )
        .unwrap();
        *open.0.lock().unwrap() = Some(Session::new(l, r));
        let id = save_open(&open, &db, "new file").unwrap();
        *open.0.lock().unwrap() = None;
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!(
            (r.restored, r.left, r.right),
            (true, "unchanged", "unchanged")
        );
    }

    #[test]
    fn a_changed_file_is_reported_and_shown_with_its_new_content() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        fs::write(d.path().join("a.txt"), "edited\n").unwrap();
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!(
            (r.restored, r.left, r.right),
            (true, "changed", "unchanged")
        );
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(c.base, "edited\n");
    }

    #[test]
    fn a_missing_file_is_reported_and_the_open_comparison_stays() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        fs::remove_file(d.path().join("b.txt")).unwrap();
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!((r.restored, r.right), (false, "missing"));
        assert_eq!(
            open.0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .comparison()
                .unwrap()
                .head,
            "two\n"
        );
    }

    #[test]
    fn a_swapped_comparison_is_saved_and_restored_in_the_swapped_order() {
        let (d, open) = setup();
        let db = d.path().join("db");
        open.0.lock().unwrap().as_mut().unwrap().swap();
        let id = save_open(&open, &db, "s").unwrap();
        *open.0.lock().unwrap() = None;
        let r = restore_in(&open, &db, id).unwrap();
        assert!(r.left_path.ends_with("b.txt") && r.right_path.ends_with("a.txt"));
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("two\n", "one\n"));
    }

    #[test]
    fn a_legacy_encoding_choice_is_saved_and_restored() {
        let d = tempfile::tempdir().unwrap();
        // 0xE9 is "é" in windows-1252 and not valid UTF-8.
        fs::write(d.path().join("a.txt"), b"caf\xE9\n").unwrap();
        fs::write(d.path().join("b.txt"), b"cafe\n").unwrap();
        let (l, r) = cli::read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        let mut session = Session::new(l, r);
        session.set_encoding(Side::Left, "windows-1252").unwrap();
        let open = Open(Mutex::new(Some(session)));
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        *open.0.lock().unwrap() = None;
        restore_in(&open, &db, id).unwrap();
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(c.base, "café\n");
        assert_eq!(
            c.sides[0].encoding_override.as_deref(),
            Some("windows-1252")
        );
        assert_eq!(c.sides[1].encoding_override.as_deref(), Some(""));
    }

    #[test]
    fn a_session_is_renamed_with_the_same_rules_as_a_new_one() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, "old").unwrap();
        rename_in(&db, id, "  a better name ").unwrap();
        assert_eq!(list_in(&db).unwrap()[0].name, "a better name");
        // A blank or a too long name, and an unknown id, are errors that change nothing.
        assert!(rename_in(&db, id, "   ").is_err());
        // Exactly the longest name is accepted, and inner white space is kept.
        rename_in(&db, id, &"y".repeat(MAX_NAME_CHARS)).unwrap();
        assert_eq!(
            list_in(&db).unwrap()[0].name.chars().count(),
            MAX_NAME_CHARS
        );
        rename_in(&db, id, "two  spaces\tand a tab").unwrap();
        assert_eq!(list_in(&db).unwrap()[0].name, "two  spaces\tand a tab");
        rename_in(&db, id, "a better name").unwrap();
        assert!(rename_in(&db, id, &"x".repeat(MAX_NAME_CHARS + 1)).is_err());
        assert!(rename_in(&db, 999, "x").is_err());
        assert_eq!(list_in(&db).unwrap()[0].name, "a better name");
    }

    #[test]
    fn a_deleted_session_is_gone_from_the_list_and_its_files_stay() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let keep = save_open(&open, &db, "keep").unwrap();
        let gone = save_open(&open, &db, "gone").unwrap();
        delete_in(&db, gone).unwrap();
        let names: Vec<_> = list_in(&db).unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(names, vec![keep]);
        assert!(delete_in(&db, gone).is_err());
        assert!(d.path().join("a.txt").exists() && d.path().join("b.txt").exists());
    }

    #[test]
    fn the_intraline_mode_and_the_collapse_are_saved_and_restored() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_in(
            open.0.lock().unwrap().as_ref().unwrap(),
            &db,
            &SaveInput {
                intraline: "character".into(),
                collapse: false,
                ..input("s")
            },
        )
        .unwrap();
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!((r.intraline, r.collapse), ("character", false));
        // A bad mode is refused before anything is saved.
        let bad = SaveInput {
            intraline: "words".into(),
            ..input("s")
        };
        assert!(save_in(open.0.lock().unwrap().as_ref().unwrap(), &db, &bad).is_err());
        assert_eq!(list_in(&db).unwrap().len(), 1);
    }

    #[test]
    fn every_intraline_mode_round_trips_and_a_bad_mode_creates_no_database() {
        for mode in ["off", "word", "character"] {
            assert_eq!(mode_label(parse_mode(mode).unwrap()), mode);
        }
        let (d, open) = setup();
        let fresh = d.path().join("never-created");
        let bad = SaveInput {
            intraline: "sentence".into(),
            ..input("s")
        };
        assert!(save_in(open.0.lock().unwrap().as_ref().unwrap(), &fresh, &bad).is_err());
        assert!(
            !fresh.exists(),
            "a refused save must not create the database"
        );
    }

    #[test]
    fn the_whitespace_mode_is_saved_and_restored() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "a  b\n").unwrap();
        fs::write(d.path().join("b.txt"), "a b\n").unwrap();
        let (l, r) = cli::read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        let mut session = Session::new(l, r);
        session.set_whitespace(diffy_comparison::profile::Whitespace::Amount);
        let open = Open(Mutex::new(Some(session)));
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        *open.0.lock().unwrap() = None;
        restore_in(&open, &db, id).unwrap();
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!((c.whitespace, c.hunks.len()), ("amount", 0));
    }

    #[test]
    fn the_cr_option_is_saved_and_restored() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "a\nb\n").unwrap();
        fs::write(d.path().join("b.txt"), "a\r\nb\r\n").unwrap();
        let (l, r) = cli::read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        let mut session = Session::new(l, r);
        session.set_ignore_cr(true);
        let open = Open(Mutex::new(Some(session)));
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        *open.0.lock().unwrap() = None;
        restore_in(&open, &db, id).unwrap();
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!((c.ignore_cr, c.hunks.len()), (true, 0));
    }

    #[test]
    fn the_scroll_line_is_saved_restored_and_limited() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let save = |line: u32| {
            save_in(
                open.0.lock().unwrap().as_ref().unwrap(),
                &db,
                &SaveInput {
                    scroll_line: line,
                    ..input("s")
                },
            )
            .unwrap()
        };
        let id = save(1234);
        assert_eq!(restore_in(&open, &db, id).unwrap().scroll_line, 1234);
        // A session without a scroll starts at the top, and a huge number is cut.
        assert_eq!(restore_in(&open, &db, save(0)).unwrap().scroll_line, 0);
        assert_eq!(
            restore_in(&open, &db, save(u32::MAX)).unwrap().scroll_line,
            MAX_SCROLL_LINE
        );
    }

    /// A repository with two changed files, a.txt and b.txt.
    fn repo_with_changes() -> (tempfile::TempDir, crate::ipc::RepoState) {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        fs::write(d.path().join("a.txt"), "one\n").unwrap();
        fs::write(d.path().join("b.txt"), "x\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "first"]);
        fs::write(d.path().join("a.txt"), "two\n").unwrap();
        fs::write(d.path().join("b.txt"), "y\n").unwrap();
        let state = crate::ipc::RepoState::open(d.path()).unwrap();
        (d, state)
    }

    /// A repository with two commits and a change in the worktree.
    fn repo_with_two_commits() -> (tempfile::TempDir, crate::ipc::RepoState) {
        let d = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(d.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        fs::write(d.path().join("a.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "c1"]);
        fs::write(d.path().join("a.txt"), "two\n").unwrap();
        git(&["commit", "-q", "-am", "c2"]);
        fs::write(d.path().join("a.txt"), "worktree\n").unwrap();
        let state = crate::ipc::RepoState::open(d.path()).unwrap();
        (d, state)
    }

    #[test]
    fn a_comparison_of_two_revisions_is_saved_with_its_baseline_and_restored() {
        let (_d, state) = repo_with_two_commits();
        let compared = state.compare_revisions("HEAD~1", "HEAD").unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &compared.root,
            compared.revisions.as_ref(),
            &compared.session_for("a.txt").unwrap(),
            &db,
            &input("revisions"),
        )
        .unwrap();
        // A fresh start: the two commits come back, not the worktree.
        let open = Open::default();
        let repository = Mutex::new(None);
        let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(r.restored && r.repository, "{r:?}");
        assert!(r.revisions, "the page is told that two revisions show");
        assert_eq!(r.note, None);
        assert_eq!(r.selected_file.as_deref(), Some("a.txt"));
        let guard = repository.lock().unwrap();
        let restored = guard.as_ref().unwrap();
        assert_eq!(restored.revisions, compared.revisions);
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("one\n", "two\n"));
    }

    #[test]
    fn a_comparison_of_a_commit_with_the_worktree_is_saved_and_restored() {
        let (d, state) = repo_with_two_commits();
        std::fs::write(d.path().join("a.txt"), "three\n").unwrap();
        let compared = state.compare_since("HEAD~1").unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &compared.root,
            compared.revisions.as_ref(),
            &compared.session_for("a.txt").unwrap(),
            &db,
            &input("since"),
        )
        .unwrap();
        let open = Open::default();
        let repository = Mutex::new(None);
        let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(r.restored && !r.revisions, "the worktree is live: {r:?}");
        assert_eq!(r.note, None);
        let guard = repository.lock().unwrap();
        assert_eq!(guard.as_ref().unwrap().revisions, compared.revisions);
        let c = open.0.lock().unwrap().as_ref().unwrap().comparison();
        let c = c.unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("one\n", "three\n"));
    }

    #[test]
    fn a_comparison_of_two_worktrees_is_restored_while_both_are_there() {
        let (d, state) = repo_with_two_commits();
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().canonicalize().unwrap().join("v1..v2");
        let at = crate::shown::shown(&other.display().to_string());
        let git = |args: &[&str]| crate::testutil::git(d.path(), args);
        git(&["worktree", "add", "-q", "--detach", &at]);
        let compared = state.compare_folder(&other).unwrap();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &compared.root,
            compared.revisions.as_ref(),
            &compared.session_for("a.txt").unwrap(),
            &db,
            &input("two"),
        )
        .unwrap();
        let repository = Mutex::new(None);
        let restore = || {
            let open = Open::default();
            let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
            let guard = repository.lock().unwrap();
            (r, guard.as_ref().unwrap().revisions.clone())
        };
        let (r, revisions) = restore();
        assert!(r.restored && !r.revisions, "both are live: {r:?}");
        assert_eq!((r.note, revisions), (None, compared.revisions.clone()));
        assert_eq!(r.selected_file.as_deref(), Some("a.txt"));

        // The pair got its review in the other order: the session shows it, with each
        // version on the side that it had.
        let shown = |repository: &Mutex<Option<crate::ipc::RepoState>>| {
            let guard = repository.lock().unwrap();
            let state = guard.as_ref().unwrap();
            let c = state.session_for("a.txt").unwrap().comparison().unwrap();
            let reviewed = crate::review::reviewed_paths(state).unwrap().len();
            (c.base, c.head, reviewed)
        };
        std::fs::write(d.path().join("a.txt"), "other\n").unwrap();
        restore();
        let (base, head, _) = shown(&repository);
        let mut reversed = crate::ipc::RepoState::open(&other)
            .unwrap()
            .compare_folder(&state.root)
            .unwrap();
        reversed.db = Some(db.clone());
        crate::review::mark_reviewed(&reversed, "a.txt").unwrap();
        let (r, _) = restore();
        assert_eq!(r.note, None);
        assert_eq!(shown(&repository), (base, head, 1));
        git(&["worktree", "remove", "--force", &at]);
        let is_refused = || {
            let (r, revisions) = restore();
            let note = r.note.unwrap();
            assert!(note.contains("are not two worktrees"), "{note}");
            assert!(!r.restored && revisions.is_some(), "the open one stays");
        };
        is_refused();

        // The newer side was a worktree in the main one, and its folder is there again.
        let inside = state.root.join("inside");
        let at = crate::shown::shown(&inside.display().to_string());
        git(&["worktree", "add", "-q", "--detach", &at]);
        let at = crate::shown::shown(&other.display().to_string());
        git(&["worktree", "add", "-q", "--detach", &at]);
        std::fs::write(inside.join("a.txt"), "inside\n").unwrap();
        let compared = crate::ipc::RepoState::open(&inside).unwrap();
        let compared = compared.compare_folder(&other).unwrap();
        let id = save_repo_in(
            compared.review_root(),
            compared.revisions.as_ref(),
            &compared.session_for("a.txt").unwrap(),
            &db,
            &input("inside"),
        )
        .unwrap();
        std::fs::remove_dir_all(&inside).unwrap();
        std::fs::create_dir(&inside).unwrap();
        let repository = Mutex::new(None);
        let r = restore_any_in(&Open::default(), &repository, &db, id, || {}).unwrap();
        assert!(!r.restored && r.note.unwrap().contains("are not two worktrees"));
        assert!(repository.lock().unwrap().is_none(), "nothing is opened");
        // Or another repository is in the folder.
        crate::testutil::git(&inside, &["init", "-q"]);
        let r = restore_any_in(&Open::default(), &repository, &db, id, || {}).unwrap();
        assert!(!r.restored && r.note.unwrap().contains("are not two worktrees"));
        assert!(repository.lock().unwrap().is_none(), "nothing is opened");
    }

    /// The list of the linked worktree does not have the main one then.
    #[test]
    fn a_pair_with_its_git_folder_elsewhere_is_restored() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let (main, linked) = (root.join("main"), root.join("linked"));
        std::fs::create_dir(&main).unwrap();
        let git = |args: &[&str]| crate::testutil::git(&main, args);
        let shown = |name: &str| crate::shown::shown(&root.join(name).display().to_string());
        git(&["init", "-q", "--separate-git-dir", &shown("store")]);
        std::fs::write(main.join("a.txt"), "one\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        git(&["worktree", "add", "-q", "--detach", &shown("linked")]);
        std::fs::write(linked.join("a.txt"), "two\n").unwrap();
        let compared = crate::ipc::RepoState::open(&linked).unwrap();
        let compared = compared.compare_folder(&main).unwrap();
        let session = compared.session_for("a.txt").unwrap();
        let (revisions, db) = (compared.revisions.as_ref(), root.join("db"));
        let id = save_repo_in(&linked, revisions, &session, &db, &input("apart")).unwrap();
        let repository = Mutex::new(None);
        let r = restore_any_in(&Open::default(), &repository, &db, id, || {}).unwrap();
        assert_eq!((r.restored, r.note), (true, None));
        let guard = repository.lock().unwrap();
        assert_eq!(guard.as_ref().unwrap().revisions, compared.revisions);
    }

    #[test]
    fn a_renamed_file_comes_back_when_the_pair_has_its_review_in_the_other_order() {
        let (d, state) = repo_with_two_commits();
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().canonicalize().unwrap().join("other");
        let at = crate::shown::shown(&other.display().to_string());
        crate::testutil::git(d.path(), &["worktree", "add", "-q", "--detach", &at]);
        // Only a committed rename is found.
        crate::testutil::git(d.path(), &["checkout", "-q", "a.txt"]);
        crate::testutil::git(&other, &["mv", "a.txt", "b.txt"]);
        crate::testutil::git(&other, &["commit", "-q", "-m", "rename"]);
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let compared = crate::ipc::RepoState::open(&other).unwrap();
        let compared = compared.compare_folder(&state.root).unwrap();
        let session = compared.session_for("b.txt").unwrap();
        let revisions = compared.revisions.as_ref();
        let id = save_repo_in(
            compared.review_root(),
            revisions,
            &session,
            &db,
            &input("renamed"),
        )
        .unwrap();
        let mut reversed = state.compare_folder(&other).unwrap();
        reversed.db = Some(db.clone());
        crate::review::mark_reviewed(&reversed, "a.txt").unwrap();
        let repository = Mutex::new(None);
        let r = restore_any_in(&Open::default(), &repository, &db, id, || {}).unwrap();
        assert_eq!((r.note, r.selected_file.as_deref()), (None, Some("a.txt")));
    }

    #[test]
    fn a_session_with_the_working_copy_on_the_left_comes_back_that_way() {
        let (_d, state) = repo_with_two_commits();
        let mut compared = state.compare_since("HEAD~1").unwrap();
        compared.sides.flipped = true;
        let mut session = compared.session_for("a.txt").unwrap();
        session.set_encoding(Side::Left, "windows-1252").unwrap();
        let encodings = session.encoding_labels();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let revisions = compared.revisions.as_ref();
        let id = save_repo_in(&compared.root, revisions, &session, &db, &input("left")).unwrap();
        let open = Open::default();
        let repository = Mutex::new(None);
        restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(repository.lock().unwrap().as_ref().unwrap().sides.flipped);
        let guard = open.0.lock().unwrap();
        let restored = guard.as_ref().unwrap();
        assert_eq!(restored.encoding_labels(), encodings);
        let c = restored.comparison().unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("worktree\n", "one\n"));
    }

    #[test]
    fn a_session_of_two_revisions_whose_commit_is_gone_shows_the_worktree_and_says_so() {
        let (_d, state) = repo_with_two_commits();
        let missing = crate::ipc::Revisions {
            base: crate::ipc::Base::Commit("0".repeat(40)),
            head: Some("1".repeat(40)),
            renamed_from: std::collections::HashMap::new(),
        };
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &state.root,
            Some(&missing),
            &state.session_for("a.txt").unwrap(),
            &db,
            &input("gone"),
        )
        .unwrap();
        let open = Open::default();
        let repository = Mutex::new(None);
        let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(r.restored, "the worktree is shown");
        assert!(!r.revisions);
        assert!(
            r.note
                .as_deref()
                .is_some_and(|n| n.contains("could not be opened")),
            "{:?}",
            r.note
        );
        assert!(
            repository
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .revisions
                .is_none()
        );
    }

    #[test]
    fn the_baseline_text_is_two_commits_or_empty() {
        assert_eq!(baseline_of(None), "");
        assert_eq!(revisions_of(""), None);
        assert_eq!(revisions_of("abc..def"), Some(("abc", "def")));
        assert_eq!(revisions_of("..def"), None);
        assert_eq!(revisions_of("abc.."), None);
        assert_eq!(revisions_of("HEAD"), None);
        assert_eq!(revisions_of("..worktree"), None);
        assert_eq!(
            revisions_of("/p/a..b..worktree"),
            Some(("/p/a..b", "worktree"))
        );
    }

    #[test]
    fn a_repository_review_is_saved_and_restored_with_its_selected_file() {
        let (d, state) = repo_with_changes();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let mut shown = state.session_for("b.txt").unwrap();
        shown.set_whitespace(diffy_comparison::profile::Whitespace::All);
        let id = save_repo_in(&state.root, None, &shown, &db, &input("review")).unwrap();
        // A fresh start: nothing is open.
        let open = Open::default();
        let repository = Mutex::new(None);
        let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(r.restored && r.repository);
        assert_eq!(r.selected_file.as_deref(), Some("b.txt"));
        assert_eq!(r.note, None);
        // The paths are the canonical folder, which the watcher uses.
        assert_eq!(Path::new(&r.left_path), state.root);
        assert_eq!(r.left_path, r.right_path);
        let guard = open.0.lock().unwrap();
        let session = guard.as_ref().unwrap();
        assert_eq!(session.repo_path(), Some("b.txt"));
        assert_eq!(
            session.whitespace(),
            diffy_comparison::profile::Whitespace::All
        );
        assert_eq!(session.comparison().unwrap().head, "y\n");
        let paths: Vec<_> = repository
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .files
            .iter()
            .map(|f| f.path.clone())
            .collect();
        assert_eq!(paths, vec!["a.txt", "b.txt"]);
        assert!(d.path().exists());
    }

    #[test]
    fn a_repository_session_whose_file_is_no_longer_changed_says_so_and_clears_the_old_comparison()
    {
        let (d, state) = repo_with_changes();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &state.root,
            None,
            &state.session_for("b.txt").unwrap(),
            &db,
            &input("r"),
        )
        .unwrap();
        // b.txt is changed back. Another review is open meanwhile: its file must not
        // stay on screen under the file list of the restored repository.
        fs::write(d.path().join("b.txt"), "x\n").unwrap();
        let (_other, other_state) = repo_with_changes();
        let open = Open(Mutex::new(Some(other_state.session_for("a.txt").unwrap())));
        let repository = Mutex::new(Some(other_state));
        let r = restore_any_in(&open, &repository, &db, id, || {}).unwrap();
        assert!(r.restored && r.selected_file.is_none());
        assert_eq!(r.note.as_deref(), Some("b.txt is no longer changed"));
        // The repository is open and lists only a.txt. No comparison was invented,
        // and the other review's file is gone from the open comparison.
        assert!(open.0.lock().unwrap().is_none());
        assert_eq!(repository.lock().unwrap().as_ref().unwrap().files.len(), 1);
    }

    #[test]
    fn a_repository_session_whose_folder_is_gone_restores_nothing() {
        let (d, state) = repo_with_changes();
        let db_dir = tempfile::tempdir().unwrap();
        let db = db_dir.path().join("db");
        let id = save_repo_in(
            &state.root,
            None,
            &state.session_for("a.txt").unwrap(),
            &db,
            &input("r"),
        )
        .unwrap();
        drop(state);
        drop(d);
        let kept = Open::default();
        let repository = Mutex::new(None);
        let r = restore_any_in(&kept, &repository, &db, id, || {}).unwrap();
        assert!(!r.restored && r.repository);
        assert_eq!((r.left, r.right), ("missing", "missing"));
        crate::shown::assert_shown(&r);
        assert!(r.note.unwrap().contains("folder is missing"));
        assert!(repository.lock().unwrap().is_none(), "nothing was opened");
    }

    #[test]
    fn a_file_session_restores_through_the_same_function_and_a_text_cannot_be_a_repository_review()
    {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, "files").unwrap();
        let repository = Mutex::new(None);
        let r = restore_any_in(&Open::default(), &repository, &db, id, || {}).unwrap();
        assert!(r.restored && !r.repository && r.selected_file.is_none());
        // A comparison that is not a file of a repository has no repository to save.
        let guard = open.0.lock().unwrap();
        let e =
            save_repo_in(d.path(), None, guard.as_ref().unwrap(), &db, &input("x")).unwrap_err();
        assert!(e.contains("no changed file of a repository"), "{e}");
    }

    #[test]
    fn a_swapped_session_keeps_each_encoding_with_its_file() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), b"caf\xE9\n").unwrap();
        fs::write(d.path().join("b.txt"), b"cafe\n").unwrap();
        let (l, r) = cli::read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        let mut session = Session::new(l, r);
        session.set_encoding(Side::Left, "windows-1252").unwrap();
        session.swap();
        let open = Open(Mutex::new(Some(session)));
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        *open.0.lock().unwrap() = None;
        restore_in(&open, &db, id).unwrap();
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        // The Latin-1 file is on the head side now, and keeps its encoding.
        assert_eq!(c.head, "café\n");
        assert_eq!(
            c.sides[1].encoding_override.as_deref(),
            Some("windows-1252")
        );
    }

    #[test]
    fn a_stored_folder_is_reported_missing_and_the_comparison_stays() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_open(&open, &db, "s").unwrap();
        connect(&db)
            .unwrap()
            .execute(
                "UPDATE comparison_sessions SET left_source = ?1",
                [d.path().display().to_string()],
            )
            .unwrap();
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!((r.restored, r.left), (false, "missing"));
        let c = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(c.base, "one\n");
    }

    #[test]
    fn a_bad_name_view_input_or_id_is_an_error() {
        let (d, open) = setup();
        let db = d.path().join("db");
        assert!(save_open(&open, &db, "  ").is_err());
        assert!(save_open(&open, &db, &"x".repeat(101)).is_err());
        let bad_view = SaveInput {
            view: "other".into(),
            ..input("s")
        };
        assert!(save_in(open.0.lock().unwrap().as_ref().unwrap(), &db, &bad_view).is_err());
        assert!(restore_in(&open, &db, 99).is_err());
        let text = Session::new(
            Snapshot::new(Source::Text("a".into()), b"a".to_vec()),
            Snapshot::new(Source::Text("b".into()), b"b".to_vec()),
        );
        assert!(save_in(&text, &db, &input("s")).is_err());
    }

    #[test]
    fn a_session_keeps_the_context_the_generated_files_and_the_patterns() {
        let (d, open) = setup();
        let db = d.path().join("db");
        let id = save_in(
            open.0.lock().unwrap().as_ref().unwrap(),
            &db,
            &SaveInput {
                context_lines: 9,
                show_generated: true,
                generated_globs: vec!["  gen/**  ".into()],
                ..input("wide")
            },
        )
        .unwrap();
        let r = restore_in(&open, &db, id).unwrap();
        assert_eq!(r.context_lines, 9);
        assert!(r.show_generated);
        assert_eq!(r.generated_globs, ["gen/**"]);
        // A context above the limit is cut to it, and a bad pattern is an error.
        let id = save_in(
            open.0.lock().unwrap().as_ref().unwrap(),
            &db,
            &SaveInput {
                context_lines: 500,
                ..input("too wide")
            },
        )
        .unwrap();
        assert_eq!(
            restore_in(&open, &db, id).unwrap().context_lines,
            crate::profiles::MAX_CONTEXT_LINES
        );
        let bad = SaveInput {
            generated_globs: vec!["[".into()],
            ..input("bad")
        };
        assert!(save_in(open.0.lock().unwrap().as_ref().unwrap(), &db, &bad).is_err());
    }

    #[test]
    fn an_input_without_the_view_settings_gets_the_defaults() {
        // A page from before these fields sends none: the defaults of the plan.
        let old: SaveInput = serde_json::from_str(
            r#"{"name":"n","view":"side","intraline":"word","collapse":true,"scroll_line":0}"#,
        )
        .unwrap();
        assert_eq!(
            (
                old.context_lines,
                old.show_generated,
                old.generated_globs.len()
            ),
            (3, false, 0)
        );
    }

    mod folders {
        use super::*;
        use crate::ipc::{FileOpens, Repository};
        use crate::tabs::Tabs;
        use diffy_comparison::profile::Whitespace;
        use tauri::Manager;

        fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
            let app = tauri::test::mock_app();
            app.manage(Open::default());
            app.manage(FileOpens::default());
            app.manage(Repository::default());
            app.manage(crate::revisions::RenameJob::default());
            app.manage(Tabs::default());
            app.manage(crate::live::Live::default());
            app
        }

        /// Two folders with one file that is not UTF-8, and a database.
        fn trees() -> (tempfile::TempDir, PathBuf) {
            let d = tempfile::tempdir().unwrap();
            for side in ["old", "new"] {
                fs::create_dir(d.path().join(side)).unwrap();
            }
            fs::write(d.path().join("old/a.txt"), b"caf\xE9\n").unwrap();
            fs::write(d.path().join("new/a.txt"), b"cafe\n").unwrap();
            let db = d.path().join("db");
            (d, db)
        }

        fn view() -> ViewOptions {
            ViewOptions {
                whitespace: Whitespace::All,
                ignore_cr: true,
                ignore_blank_lines: true,
            }
        }

        fn compare(d: &tempfile::TempDir) -> Arc<FolderComparison> {
            let options = Options {
                gitignore: true,
                view: view(),
            };
            let side = |name| d.path().join(name);
            FolderComparison::with(&side("old"), &side("new"), options, None).unwrap()
        }

        /// The open file of the folders, with a chosen encoding of the base side.
        fn shown() -> Session {
            let side = |bytes: &[u8]| Snapshot::new(Source::File("x".into()), bytes.to_vec());
            let mut s = Session::in_folders("a.txt", side(b"\xE9"), side(b"e"), view(), None);
            s.set_encoding(Side::Left, "windows-1252").unwrap();
            s
        }

        fn filtered() -> SaveInput {
            SaveInput {
                scroll_line: 7,
                search: "a.".into(),
                status: Some("modified".into()),
                ..input("two folders")
            }
        }

        /// The folders and the open file are of one tab: no other tab becomes active
        /// while they are read.
        #[test]
        fn a_save_keeps_the_active_tab_until_it_has_read_it_all() {
            use std::sync::mpsc::channel;
            use std::time::Duration;
            let (d, db) = trees();
            let app = mock_app();
            let (repository, open) = (app.state::<Repository>(), app.state::<Open>());
            let tabs = app.state::<Tabs>();
            tabs.open_folder_in_tab(&repository.0, &open, compare(&d))
                .unwrap();
            *open.0.lock().unwrap() = Some(shown());
            std::thread::scope(|scope| {
                let (send, saved) = channel();
                let (send_tabs, tabs_free) = channel();
                // The save stops here, before the open file.
                let guard = open.0.lock().unwrap();
                let (tabs, repository, open) = (&*tabs, &repository.0, &*open);
                let db = &db;
                scope
                    .spawn(move || send.send(save_active(tabs, repository, open, db, &filtered())));
                assert!(saved.recv_timeout(Duration::from_millis(200)).is_err());
                scope.spawn(move || send_tabs.send(tabs.shape().is_ok()));
                assert!(tabs_free.recv_timeout(Duration::from_millis(200)).is_err());
                drop(guard);
                assert!(tabs_free.recv().unwrap());
                let id = saved.recv().unwrap().unwrap();
                let file = load(db, id).unwrap().session.navigation.selected_file;
                assert_eq!(file.as_deref(), Some("a.txt"));
            });
        }

        /// The person opened a file, and then the `.gitignore` rules left it out.
        #[test]
        fn an_open_file_that_the_list_leaves_out_is_not_saved() {
            let (d, db) = trees();
            let folder = compare(&d);
            let saved = |folder: &FolderComparison| {
                let id = save_folders_in(folder, Some(&shown()), &db, &filtered()).unwrap();
                load(&db, id).unwrap().session.navigation
            };
            folder.run_now();
            assert_eq!(saved(&folder).selected_file.as_deref(), Some("a.txt"));
            for side in ["old", "new"] {
                fs::write(d.path().join(side).join(".gitignore"), "a.txt\n").unwrap();
            }
            folder.run_now();
            let nav = saved(&folder);
            assert_eq!(
                (nav.selected_file, nav.left_encoding),
                (None, String::new())
            );
        }

        #[test]
        fn two_folders_come_back_with_their_options_filters_and_open_file() {
            let (d, db) = trees();
            let folder = compare(&d);
            let id = save_folders_in(&folder, Some(&shown()), &db, &filtered()).unwrap();
            // Two folders are in a background tab, and the active tab shows a repository.
            let app = mock_app();
            let (repository, open) = (app.state::<Repository>(), app.state::<Open>());
            let tabs = app.state::<Tabs>();
            let other = FolderComparison::new(d.path(), &d.path().join("old")).unwrap();
            tabs.open_folder_in_tab(&repository.0, &open, other.clone())
                .unwrap();
            let background = tabs.shape().unwrap().0;
            tabs.new_tab(&repository.0, &open).unwrap();
            let active = tabs.shape().unwrap().0;
            let (_repo, state) = repo_with_changes();
            *open.0.lock().unwrap() = Some(state.session_for("a.txt").unwrap());
            *repository.0.lock().unwrap() = Some(state);

            let r = restore_in_tab(app.handle(), &db, id).unwrap();
            assert!(r.restored && r.folders && !r.repository, "{r:?}");
            assert_eq!((r.left, r.right), ("unchanged", "unchanged"));
            let roots = folder.roots();
            let text = |p: &Path| p.display().to_string();
            assert_eq!(
                (&r.left_path, &r.right_path),
                (&text(&roots.0), &text(&roots.1))
            );
            assert_eq!(r.search, "a.");
            assert_eq!(r.status.as_deref(), Some("modified"));
            assert_eq!(r.note, None);

            // The folders took the place of the repository, in the same tab.
            assert_eq!(tabs.shape().unwrap(), (active, 2));
            assert!(open.0.lock().unwrap().is_none());
            assert!(repository.0.lock().unwrap().is_none());
            let shown = tabs.active_folder().unwrap();
            assert_eq!(shown.roots(), roots);
            assert_eq!(shown.options(), folder.options());
            let file = RestoredFile {
                path: "a.txt".into(),
                line: 7,
                encodings: ["windows-1252".into(), String::new()],
            };
            assert_eq!(shown.restored(), Some(file));
            assert!(crate::live::live_status(app.state()).is_some(), "watched");
            // The tab in the background kept its folders.
            tabs.select(&repository.0, &open, background).unwrap();
            assert!(Arc::ptr_eq(&tabs.active_folder().unwrap(), &other));
        }

        /// An input that a second `diffy` sends while the session is read stays, also
        /// when it filled the empty tab that the person restores in.
        #[test]
        fn a_restore_does_not_replace_what_came_meanwhile() {
            let (d, _) = trees();
            let app = mock_app();
            let (repository, open) = (app.state::<Repository>(), app.state::<Open>());
            let tabs = app.state::<Tabs>();
            let superseded = crate::live::superseded_check(app.handle());
            let newer = FolderComparison::new(d.path(), &d.path().join("old")).unwrap();
            // As `open_start` does it.
            crate::live::invalidate(app.handle());
            crate::folders::open(app.handle(), newer.clone()).unwrap();
            assert_eq!(tabs.shape().unwrap().1, 1);
            let replaced = tabs.replace_with_folder(&repository.0, &open, superseded, compare(&d));
            assert!(replaced.unwrap_err().contains("meanwhile"));
            assert!(Arc::ptr_eq(&tabs.active_folder().unwrap(), &newer));
        }

        #[test]
        fn swapped_folders_come_back_swapped() {
            let (d, db) = trees();
            let folder = FolderComparison::new(&d.path().join("new"), &d.path().join("old"));
            let folder = folder.unwrap();
            // No file is open, and no filter is set.
            let id = save_folders_in(&folder, None, &db, &input("s")).unwrap();
            let app = mock_app();
            let r = restore_in_tab(app.handle(), &db, id).unwrap();
            assert!(r.left_path.ends_with("new") && r.right_path.ends_with("old"));
            assert_eq!(r.status, None);
            let shown = app.state::<Tabs>().active_folder().unwrap();
            assert_eq!(shown.restored(), None);
            assert_eq!(shown.options(), Options::default());
        }

        #[test]
        fn a_missing_folder_is_reported_and_the_tab_stays() {
            let (d, db) = trees();
            let id = save_folders_in(&compare(&d), None, &db, &input("s")).unwrap();
            let app = mock_app();
            let (_repo, state) = repo_with_changes();
            *app.state::<Repository>().0.lock().unwrap() = Some(state);
            fs::remove_dir_all(d.path().join("new")).unwrap();
            let r = restore_in_tab(app.handle(), &db, id).unwrap();
            assert!(!r.restored && r.folders);
            assert_eq!((r.left, r.right), ("unchanged", "missing"));
            assert!(r.right_path.ends_with("new"), "{}", r.right_path);
            crate::shown::assert_shown(&r);
            assert!(app.state::<Repository>().0.lock().unwrap().is_some());
            assert!(app.state::<Tabs>().active_folder().is_none());
        }

        #[cfg(unix)]
        #[test]
        fn a_folder_that_is_a_link_now_is_said() {
            let (d, db) = trees();
            let id = save_folders_in(&compare(&d), None, &db, &input("s")).unwrap();
            fs::rename(d.path().join("new"), d.path().join("moved")).unwrap();
            std::os::unix::fs::symlink("moved", d.path().join("new")).unwrap();
            let r = restore_in_tab(mock_app().handle(), &db, id).unwrap();
            assert!(r.restored && r.right_path.ends_with("moved"), "{r:?}");
            assert!(r.note.unwrap().contains("link"));
        }

        /// A name that is not Unicode would come back as another name.
        #[cfg(target_os = "linux")]
        #[test]
        fn a_folder_whose_name_is_not_unicode_is_not_saved() {
            use std::os::unix::ffi::OsStrExt;
            let (d, db) = trees();
            let odd = d.path().join(std::ffi::OsStr::from_bytes(b"odd\xFF"));
            fs::create_dir(&odd).unwrap();
            let folder = FolderComparison::new(&d.path().join("old"), &odd).unwrap();
            let e = save_folders_in(&folder, None, &db, &input("s")).unwrap_err();
            assert!(e.contains("Unicode"), "{e}");
            assert!(!db.exists());
        }

        #[test]
        fn a_filter_that_the_list_does_not_know_is_not_saved() {
            let (d, db) = trees();
            let bad = |change: fn(&mut SaveInput)| {
                let mut input = input("s");
                change(&mut input);
                save_folders_in(&compare(&d), None, &db, &input).is_err()
            };
            assert!(bad(|i| i.status = Some("strange".into())));
            assert!(bad(|i| i.search = "x".repeat(MAX_SEARCH_CHARS + 1)));
            assert!(!db.exists());
        }

        #[test]
        fn a_session_of_two_files_replaces_restored_folders() {
            let (d, db) = trees();
            let app = mock_app();
            let folders = save_folders_in(&compare(&d), None, &db, &input("s")).unwrap();
            restore_in_tab(app.handle(), &db, folders).unwrap();
            let (_files, open) = setup();
            let files = save_open(&open, &db, "files").unwrap();
            let r = restore_in_tab(app.handle(), &db, files).unwrap();
            assert!(r.restored && !r.folders);
            assert!(app.state::<Tabs>().active_folder().is_none());
            assert!(crate::live::live_status(app.state()).is_none());
        }

        /// #639: two commits do not change, so they have no live status. The worktree
        /// has one.
        #[test]
        fn a_restored_worktree_is_live_and_two_restored_revisions_are_not() {
            let (_repo, state) = repo_with_two_commits();
            let compared = state.compare_revisions("HEAD~1", "HEAD").unwrap();
            let d = tempfile::tempdir().unwrap();
            let db = d.path().join("diffy.db");
            let save = |shown: &crate::ipc::RepoState, name: &str| {
                let file = shown.session_for("a.txt").unwrap();
                save_repo_in(
                    &shown.root,
                    shown.revisions.as_ref(),
                    &file,
                    &db,
                    &input(name),
                )
            };
            let worktree = save(&state, "worktree").unwrap();
            let revisions = save(&compared, "revisions").unwrap();
            let app = mock_app();
            assert!(
                restore_in_tab(app.handle(), &db, worktree)
                    .unwrap()
                    .restored
            );
            assert!(crate::live::live_status(app.state()).is_some());
            assert!(
                restore_in_tab(app.handle(), &db, revisions)
                    .unwrap()
                    .revisions
            );
            assert!(crate::live::live_status(app.state()).is_none());
            assert!(
                restore_in_tab(app.handle(), &db, worktree)
                    .unwrap()
                    .restored
            );
            assert!(crate::live::live_status(app.state()).is_some());
        }
    }
}
