//! Saved comparison sessions (C-08).
//!
//! A session keeps the two input sources with their content identity, the
//! profile, the baseline and the navigation state. On restore, each input is
//! checked against the saved identity: a missing or changed file is shown
//! explicitly, never silently replaced.

use crate::StorageError;
use diffy_comparison::profile::Profile;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The start of the source of a repository session. The two sources of such a
/// session are `repo:<path of the repository>`, and the selected file is in the
/// navigation. A provisional encoding, so that no migration is needed.
pub const REPOSITORY_MARKER: &str = "repo:";

/// The source text of a repository session.
pub fn repository_source(root: &str) -> String {
    format!("{REPOSITORY_MARKER}{root}")
}

/// The start of the source of a session of two folders (#541): each of the two
/// sources is `folder:<path of the folder>`. The filters and the selected file are
/// in the navigation. No migration is needed, and a build that does not know the
/// marker finds no such file, so it reports both as missing and opens nothing.
pub const FOLDER_MARKER: &str = "folder:";

/// The source text of one folder.
pub fn folder_source(path: &str) -> String {
    format!("{FOLDER_MARKER}{path}")
}

/// One input of a saved session: a file path and the identity it had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedInput {
    pub source: String,
    pub content_id: String,
}

impl SavedInput {
    /// The repository path, when this input is the source of a repository session.
    pub fn repository(&self) -> Option<&str> {
        self.source.strip_prefix(REPOSITORY_MARKER)
    }

    /// The path of the folder, when this input is one of two folders.
    pub fn folder(&self) -> Option<&str> {
        self.source.strip_prefix(FOLDER_MARKER)
    }
}

/// What the list of two folders shows (#541).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderFilters {
    /// The `.gitignore` files in each folder apply.
    pub gitignore: bool,
    /// The text that a path must hold.
    pub search: String,
    /// The only status that is listed, or an empty text for all.
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Navigation {
    pub selected_file: Option<String>,
    pub scroll_line: u32,
    pub view: String,
    /// The legacy encoding of each side, or an empty string for the automatic
    /// decoding. A session saved before these fields exist reads as automatic.
    #[serde(default)]
    pub left_encoding: String,
    #[serde(default)]
    pub right_encoding: String,
    /// Only a session of two folders has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<FolderFilters>,
    /// A session of a repository shows the newer version on the left. A session saved
    /// before this field exists shows it on the right.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swapped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSession {
    pub name: String,
    pub left: SavedInput,
    pub right: SavedInput,
    pub profile: Profile,
    pub baseline: String,
    pub navigation: Navigation,
}

/// What a restore finds for one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputStatus {
    Unchanged,
    /// The file differs from the saved content.
    Changed {
        now: String,
    },
    Missing,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Restored {
    pub session: SavedSession,
    pub left: InputStatus,
    pub right: InputStatus,
}

fn json_err(e: serde_json::Error) -> StorageError {
    StorageError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

pub fn save(conn: &Connection, s: &SavedSession) -> Result<i64, StorageError> {
    conn.execute(
        "INSERT INTO comparison_sessions
         (name, left_source, left_content_id, right_source, right_content_id,
          profile_json, baseline, navigation_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            s.name,
            s.left.source,
            s.left.content_id,
            s.right.source,
            s.right.content_id,
            serde_json::to_string(&s.profile).map_err(json_err)?,
            s.baseline,
            serde_json::to_string(&s.navigation).map_err(json_err)?,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn check(input: &SavedInput) -> InputStatus {
    // A folder has no single content to compare: it is there or it is not.
    if let Some(root) = input.repository().or_else(|| input.folder()) {
        return if Path::new(root).is_dir() {
            InputStatus::Unchanged
        } else {
            InputStatus::Missing
        };
    }
    // Windows has no file with the name that Git gives the null device.
    let content = if input.source == diffy_comparison::NULL_DEVICE {
        Ok(Vec::new())
    } else {
        std::fs::read(Path::new(&input.source))
    };
    match content {
        Err(_) => InputStatus::Missing,
        Ok(bytes) => {
            let now = diffy_comparison::Snapshot::new(
                diffy_comparison::Source::File(input.source.clone()),
                bytes,
            )
            .id()
            .to_hex();
            if now == input.content_id {
                InputStatus::Unchanged
            } else {
                InputStatus::Changed { now }
            }
        }
    }
}

/// A saved session in a list: its id and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub name: String,
}

/// The saved sessions, newest first.
pub fn list(conn: &Connection) -> Result<Vec<Entry>, StorageError> {
    let mut stmt = conn.prepare("SELECT id, name FROM comparison_sessions ORDER BY id DESC")?;
    let rows = stmt.query_map([], |r| {
        Ok(Entry {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Give a saved session a new name. It returns false when no session has this id.
pub fn rename(conn: &Connection, id: i64, name: &str) -> Result<bool, StorageError> {
    Ok(conn.execute(
        "UPDATE comparison_sessions SET name = ?1 WHERE id = ?2",
        params![name, id],
    )? > 0)
}

/// Delete a saved session. It returns false when no session has this id.
pub fn delete(conn: &Connection, id: i64) -> Result<bool, StorageError> {
    Ok(conn.execute("DELETE FROM comparison_sessions WHERE id = ?1", [id])? > 0)
}

/// Load a session and check its inputs.
pub fn restore(conn: &Connection, id: i64) -> Result<Option<Restored>, StorageError> {
    let row = conn.query_row(
        "SELECT name, left_source, left_content_id, right_source, right_content_id,
                profile_json, baseline, navigation_json
         FROM comparison_sessions WHERE id = ?1",
        [id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                SavedInput {
                    source: r.get(1)?,
                    content_id: r.get(2)?,
                },
                SavedInput {
                    source: r.get(3)?,
                    content_id: r.get(4)?,
                },
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        },
    );
    let (name, left, right, profile, baseline, nav) = match row {
        Ok(v) => v,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let session = SavedSession {
        name,
        // A profile that this build cannot read (a mode of a newer build, say)
        // gives the default one. The files, the view and the encodings still
        // restore, which is better than losing the whole session.
        profile: serde_json::from_str(&profile).unwrap_or_default(),
        navigation: serde_json::from_str(&nav).map_err(json_err)?,
        baseline,
        left: left.clone(),
        right: right.clone(),
    };
    Ok(Some(Restored {
        left: check(&left),
        right: check(&right),
        session,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_comparison::{Snapshot, Source};
    use std::fs;

    fn input(path: &Path, content: &[u8]) -> SavedInput {
        fs::write(path, content).unwrap();
        SavedInput {
            source: path.display().to_string(),
            content_id: Snapshot::new(Source::File("x".into()), content.to_vec())
                .id()
                .to_hex(),
        }
    }

    fn session(dir: &Path) -> SavedSession {
        SavedSession {
            name: "s".into(),
            left: input(&dir.join("l.txt"), b"left\n"),
            right: input(&dir.join("r.txt"), b"right\n"),
            profile: Profile {
                context_lines: 7,
                ..Profile::default()
            },
            baseline: "HEAD".into(),
            navigation: Navigation {
                selected_file: Some("a.rs".into()),
                scroll_line: 42,
                view: "unified".into(),
                left_encoding: "windows-1252".into(),
                right_encoding: String::new(),
                folders: None,
                swapped: false,
            },
        }
    }

    #[test]
    fn a_session_round_trips_with_its_profile_baseline_and_navigation() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let s = session(d.path());
        let id = save(&conn, &s).unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert_eq!(r.session, s);
        assert_eq!(
            (r.left, r.right),
            (InputStatus::Unchanged, InputStatus::Unchanged)
        );
        assert!(restore(&conn, 999).unwrap().is_none());
    }

    #[test]
    fn a_renamed_session_keeps_its_data_and_its_place_in_the_list() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let s = session(d.path());
        let first = save(&conn, &s).unwrap();
        let second = save(&conn, &s).unwrap();
        assert!(rename(&conn, first, "new name").unwrap());
        assert!(!rename(&conn, 999, "x").unwrap());
        let names: Vec<_> = list(&conn)
            .unwrap()
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect();
        assert_eq!(
            names,
            vec![(second, "s".to_owned()), (first, "new name".to_owned())]
        );
        let r = restore(&conn, first).unwrap().unwrap();
        assert_eq!(r.session.name, "new name");
        assert_eq!(r.session.navigation, s.navigation, "only the name changes");
    }

    #[test]
    fn a_deleted_session_leaves_the_others() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let s = session(d.path());
        let first = save(&conn, &s).unwrap();
        let second = save(&conn, &s).unwrap();
        assert!(delete(&conn, first).unwrap());
        assert!(
            !delete(&conn, first).unwrap(),
            "a second delete finds nothing"
        );
        assert!(restore(&conn, first).unwrap().is_none());
        assert!(restore(&conn, second).unwrap().is_some());
        // Deleting a session never touches its files.
        assert!(d.path().join("l.txt").exists());
    }

    #[test]
    fn a_profile_that_this_build_cannot_read_gives_the_default_and_keeps_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let id = save(&conn, &session(d.path())).unwrap();
        conn.execute(
            "UPDATE comparison_sessions SET profile_json = ?1 WHERE id = ?2",
            params![r#"{"intraline":"Sentence"}"#, id],
        )
        .unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert_eq!(r.session.profile, Profile::default());
        assert_eq!(r.session.navigation.view, "unified");
        assert_eq!(r.left, InputStatus::Unchanged);
    }

    #[test]
    fn a_navigation_saved_before_the_encodings_reads_as_automatic() {
        let old = r#"{"selected_file":null,"scroll_line":3,"view":"side"}"#;
        let n: Navigation = serde_json::from_str(old).unwrap();
        assert_eq!(
            (n.left_encoding.as_str(), n.right_encoding.as_str()),
            ("", "")
        );
        assert_eq!(n.scroll_line, 3);
    }

    #[test]
    fn a_repository_session_is_checked_by_its_folder_not_read_as_a_file() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let root = d.path().display().to_string();
        let input = SavedInput {
            source: repository_source(&root),
            content_id: String::new(),
        };
        assert_eq!(input.repository(), Some(root.as_str()));
        let mut s = session(d.path());
        s.left = input.clone();
        s.right = input;
        s.navigation.selected_file = Some("src/a.rs".into());
        let id = save(&conn, &s).unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert_eq!(
            (r.left, r.right),
            (InputStatus::Unchanged, InputStatus::Unchanged)
        );
        assert_eq!(
            r.session.navigation.selected_file.as_deref(),
            Some("src/a.rs")
        );
        // A folder that is gone is missing. A plain file source has no marker.
        std::fs::remove_dir_all(d.path().join("sub")).ok();
        let gone = SavedInput {
            source: repository_source("/no/such/folder"),
            content_id: String::new(),
        };
        s.left = gone;
        let id = save(&conn, &s).unwrap();
        assert_eq!(
            restore(&conn, id).unwrap().unwrap().left,
            InputStatus::Missing
        );
        let plain = SavedInput {
            source: "/a/file.txt".into(),
            content_id: "x".into(),
        };
        assert_eq!(plain.repository(), None);
    }

    #[test]
    fn a_session_of_two_folders_keeps_its_filters_and_reports_a_missing_folder() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let folder = |name: &str| {
            let path = d.path().join(name);
            fs::create_dir(&path).unwrap();
            SavedInput {
                source: folder_source(&path.display().to_string()),
                content_id: String::new(),
            }
        };
        let mut s = session(d.path());
        (s.left, s.right) = (folder("old"), folder("new"));
        s.navigation.folders = Some(FolderFilters {
            gitignore: true,
            search: "src/".into(),
            status: "added".into(),
        });
        let id = save(&conn, &s).unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert_eq!(r.session, s);
        assert_eq!(
            (r.left, r.right),
            (InputStatus::Unchanged, InputStatus::Unchanged)
        );
        assert!(s.left.folder().unwrap().ends_with("old"));
        assert_eq!(s.left.repository(), None);
        // A file that took the place of a folder is not the folder.
        fs::remove_dir(d.path().join("new")).unwrap();
        fs::write(d.path().join("new"), "a file").unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert_eq!(
            (r.left, r.right),
            (InputStatus::Unchanged, InputStatus::Missing)
        );
    }

    /// The stored text is a format: an older build reads it, and a newer one must.
    #[test]
    fn the_navigation_of_two_folders_has_a_fixed_form_and_the_others_do_not_change() {
        let mut n = Navigation::default();
        let text = serde_json::to_string(&n).unwrap();
        assert!(!text.contains("folders"), "{text}");
        n.folders = Some(FolderFilters::default());
        let text = serde_json::to_string(&n).unwrap();
        assert!(
            text.ends_with(r#""folders":{"gitignore":false,"search":"","status":""}}"#),
            "{text}"
        );
    }

    #[test]
    fn the_list_has_the_newest_session_first() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        assert!(list(&conn).unwrap().is_empty());
        let mut s = session(d.path());
        let first = save(&conn, &s).unwrap();
        s.name = "second".into();
        let second = save(&conn, &s).unwrap();
        let names: Vec<_> = list(&conn)
            .unwrap()
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect();
        assert_eq!(
            names,
            vec![(second, "second".to_owned()), (first, "s".to_owned())]
        );
    }

    #[test]
    fn a_changed_or_missing_file_is_shown_explicitly() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        let id = save(&conn, &session(d.path())).unwrap();
        fs::write(d.path().join("l.txt"), b"edited\n").unwrap();
        fs::remove_file(d.path().join("r.txt")).unwrap();
        let r = restore(&conn, id).unwrap().unwrap();
        assert!(matches!(r.left, InputStatus::Changed { .. }));
        assert_eq!(r.right, InputStatus::Missing);
        // Restoring never rewrites a file.
        assert_eq!(fs::read(d.path().join("l.txt")).unwrap(), b"edited\n");
    }

    #[test]
    fn migration_two_keeps_the_first_migration_data() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("db");
        {
            let mut c = Connection::open(&p).unwrap();
            crate::migrations().to_version(&mut c, 1).unwrap();
            c.execute("INSERT INTO app_meta VALUES ('k','v')", [])
                .unwrap();
        }
        let c = crate::open(&p).unwrap();
        let v: String = c
            .query_row("SELECT value FROM app_meta", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, "v");
        assert!(
            crate::backup_path(&p, 1).exists(),
            "a copy is written before the migration"
        );
    }
}
