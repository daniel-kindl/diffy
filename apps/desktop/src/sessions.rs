//! Save and restore a two-file comparison (C-08). The frontend sends a name and
//! a view; Rust reads the paths from the open comparison and never sends one
//! back that the user did not open. A missing or changed file is reported, and
//! a missing file is never replaced.

use crate::cli;
use crate::intraline::parse_mode;
use crate::ipc::{Open, Revisions, Session, Side};
use diffy_comparison::profile::{Intraline, Profile};
use diffy_storage::sessions::{self, InputStatus, Navigation, SavedSession};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The path of the database, set when the app starts.
#[derive(Default)]
pub struct Db(pub Mutex<Option<PathBuf>>);

const MAX_NAME_CHARS: usize = 100;
/// A larger line number is not a line of any input that is accepted.
const MAX_SCROLL_LINE: u32 = 100_000_000;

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
    pub left_path: String,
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
    /// The changed file that the review had selected, if it is still changed.
    pub selected_file: Option<String>,
    /// A thing the person should know, for example a file that is no longer changed.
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

fn connect(db: &Path) -> Result<rusqlite::Connection, String> {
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
    save_row(db, input, session, left, right, None, String::new())
}

/// The baseline of a repository session: empty for the worktree (against `HEAD`),
/// or the two commits of a comparison of two revisions, as `base..head` (full ids).
fn baseline_of(revisions: Option<&Revisions>) -> String {
    revisions.map_or_else(String::new, |v| format!("{}..{}", v.base, v.head))
}

/// Add a thing to tell the person: it follows an earlier one instead of replacing it.
fn add_note(note: &mut Option<String>, more: String) {
    *note = Some(match note.take() {
        Some(earlier) => format!("{earlier}. {more}"),
        None => more,
    });
}

/// The two commits of a saved baseline, if it names two revisions.
fn revisions_of(baseline: &str) -> Option<(&str, &str)> {
    baseline
        .split_once("..")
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
    save_row(
        db,
        input,
        session,
        source.clone(),
        source,
        Some(file.to_owned()),
        baseline_of(revisions),
    )
}

fn save_row(
    db: &Path,
    input: &SaveInput,
    session: &Session,
    left: sessions::SavedInput,
    right: sessions::SavedInput,
    selected_file: Option<String>,
    baseline: String,
) -> Result<i64, String> {
    let name = clean_name(&input.name)?;
    if input.view != "side" && input.view != "unified" {
        return Err("the view must be side or unified".to_owned());
    }
    let (left_encoding, right_encoding) = session.encoding_labels();
    let saved = SavedSession {
        name: name.to_owned(),
        left,
        right,
        profile: Profile {
            whitespace: session.whitespace(),
            ignore_cr_at_eol: session.ignore_cr(),
            ignore_blank_lines: session.ignore_blank_lines(),
            intraline: parse_mode(&input.intraline)?,
            collapse_unchanged: input.collapse,
            context_lines: input.context_lines.min(crate::profiles::MAX_CONTEXT_LINES),
            collapse_generated: !input.show_generated,
            generated_globs: crate::ipc::clean_globs(&input.generated_globs)?,
            ..Profile::default()
        },
        baseline,
        navigation: Navigation {
            selected_file,
            scroll_line: input.scroll_line.min(MAX_SCROLL_LINE),
            view: input.view.clone(),
            left_encoding,
            right_encoding,
        },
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

/// Restore a session. The files are read again, so a changed file shows its
/// current content and is reported as changed.
pub fn restore_in(open: &Open, db: &Path, id: i64) -> Result<Restore, String> {
    let r = sessions::restore(&connect(db)?, id)
        .map_err(|e| e.to_string())?
        .ok_or("there is no such saved session")?;
    let left_path = r.session.left.source.clone();
    let right_path = r.session.right.source.clone();
    let mut left_status = status(&r.left);
    let mut right_status = status(&r.right);
    let restored = left_status != "missing" && right_status != "missing";
    if restored {
        for path in [&left_path, &right_path] {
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
        view: r.session.navigation.view,
        intraline: mode_label(r.session.profile.intraline),
        collapse: r.session.profile.collapse_unchanged,
        context_lines: r.session.profile.context_lines,
        show_generated: !r.session.profile.collapse_generated,
        generated_globs: r.session.profile.generated_globs.clone(),
        scroll_line: r.session.navigation.scroll_line,
        repository: false,
        revisions: false,
        selected_file: None,
        note: None,
    })
}

/// Restore a session of either kind. A repository session opens the repository
/// again, reads its changed files and opens the file that was selected.
pub fn restore_any_in(
    open: &Open,
    repository: &std::sync::Mutex<Option<crate::ipc::RepoState>>,
    db: &Path,
    id: i64,
    before_replace: impl FnOnce(),
) -> Result<Restore, String> {
    let r = sessions::restore(&connect(db)?, id)
        .map_err(|e| e.to_string())?
        .ok_or("there is no such saved session")?;
    let Some(root) = r.session.left.repository().map(str::to_owned) else {
        return restore_in(open, db, id);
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
    let mut state = crate::ipc::RepoState::open(Path::new(&root))?;
    state.db = Some(db.to_path_buf());
    let mut note = None;
    // A baseline of two commits opens that comparison again. If a commit is gone,
    // the worktree shows and the note says so.
    if let Some((base, head)) = revisions_of(&r.session.baseline) {
        match state.compare_revisions(base, head) {
            Ok(compared) => state = compared,
            Err(e) => {
                note = Some(format!(
                    "The two revisions of this session could not be opened ({e}): the worktree is shown"
                ));
            }
        }
    }
    // The open comparison belongs to the repository: build the new one first,
    // then replace both at once. With no file to open there is no comparison,
    // so the file list of this repository is never shown with a file of another.
    let mut selected_file = None;
    let mut new_open = None;
    if let Some(file) = &nav.selected_file {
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
    let showing_revisions = state.revisions.is_some();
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
    db: tauri::State<'_, Db>,
    input: SaveInput,
) -> Result<i64, String> {
    let path = db_path(&db)?;
    // The repository lock is taken and freed first: the live refresh takes the
    // repository, then the open comparison, so the order here must not differ.
    let root = repository
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?
        .as_ref()
        .map(|r| (r.root.clone(), r.revisions.clone()));
    let guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    let session = guard.as_ref().ok_or("no comparison is open")?;
    // A changed file of a repository is saved as a repository review.
    if session.repo_path().is_some() {
        let (root, revisions) = root.ok_or("the repository is not open")?;
        // The two commits of a comparison of two revisions are the baseline.
        return save_repo_in(&root, revisions.as_ref(), session, &path, &input);
    }
    save_in(session, &path, &input)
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
    open: tauri::State<'_, Open>,
    repository: tauri::State<'_, crate::ipc::Repository>,
    db: tauri::State<'_, Db>,
    id: i64,
) -> Result<Restore, String> {
    let restore = restore_any_in(&open, &repository.0, &db_path(&db)?, id, || {
        crate::live::invalidate(&app);
    })?;
    if restore.restored && restore.repository {
        // The restored repository is watched, and the old one is not.
        crate::live::start(&app, std::path::PathBuf::from(&restore.left_path));
    }
    Ok(restore)
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_comparison::{Snapshot, Source};
    use std::fs;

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

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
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
    fn a_session_of_two_revisions_whose_commit_is_gone_shows_the_worktree_and_says_so() {
        let (_d, state) = repo_with_two_commits();
        let missing = crate::ipc::Revisions {
            base: "0".repeat(40),
            head: "1".repeat(40),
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
}
