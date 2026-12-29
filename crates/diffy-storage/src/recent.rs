//! The projects that the person opened last (#688): one row of the `app_meta`
//! table with the paths as JSON, the newest first. It needs no migration.

use crate::StorageError;
use rusqlite::{Connection, OptionalExtension, params};

const KEY: &str = "recent_projects";
/// More than a page shows, so a folder that is missing for a while, such as one on
/// an external drive, does not push the others out.
const MAX_KEPT: usize = 20;

/// The paths of the projects, the newest first. A row that this build cannot read
/// is an empty list.
pub fn list(conn: &Connection) -> Result<Vec<String>, StorageError> {
    let json: Option<String> = conn
        .query_row("SELECT value FROM app_meta WHERE key = ?1", [KEY], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(json
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

/// Put a project at the top of the list.
pub fn add(conn: &Connection, path: &str) -> Result<(), StorageError> {
    let mut paths = list(conn)?;
    paths.retain(|p| p != path);
    paths.insert(0, path.to_owned());
    paths.truncate(MAX_KEPT);
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![KEY, serde_json::json!(paths).to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_project_is_first_and_each_one_is_there_once() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        assert!(list(&conn).unwrap().is_empty());
        for path in ["/a", "/b", "/a"] {
            add(&conn, path).unwrap();
        }
        assert_eq!(list(&conn).unwrap(), ["/a", "/b"]);
        for i in 0..30 {
            add(&conn, &format!("/p{i}")).unwrap();
        }
        let kept = list(&conn).unwrap();
        assert_eq!((kept.len(), kept[0].as_str()), (MAX_KEPT, "/p29"));
        // It is no view profile.
        assert!(crate::profiles::list(&conn).unwrap().is_empty());
    }

    #[test]
    fn a_row_that_cannot_be_read_is_an_empty_list() {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        conn.execute("INSERT INTO app_meta VALUES (?1, '{')", [KEY])
            .unwrap();
        assert!(list(&conn).unwrap().is_empty());
        add(&conn, "/a").unwrap();
        assert_eq!(list(&conn).unwrap(), ["/a"]);
    }
}
