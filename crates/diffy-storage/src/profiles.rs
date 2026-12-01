//! Named view profiles (C-04, Q82). A profile is a row of the `app_meta` table
//! (key `view_profile:<name>`, value the JSON of the profile), so it needs no
//! migration. This is a provisional choice: a profile can move to its own table
//! later, and the functions here are the only code that knows the key.

use crate::StorageError;
use diffy_comparison::profile::Profile;
use rusqlite::{Connection, params};

const PREFIX: &str = "view_profile:";

fn json_err(e: serde_json::Error) -> StorageError {
    StorageError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Save a profile under its name. A profile with that name is replaced.
pub fn save(conn: &Connection, profile: &Profile) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![
            format!("{PREFIX}{}", profile.name),
            serde_json::to_string(profile).map_err(json_err)?
        ],
    )?;
    Ok(())
}

/// The saved profiles, by name. A row that this build cannot read is skipped,
/// so one bad row does not hide the others.
pub fn list(conn: &Connection) -> Result<Vec<Profile>, StorageError> {
    // GLOB, not LIKE: the underscore of the prefix is a wildcard in LIKE. The
    // prefix has none of the GLOB characters (`*`, `?`, `[`).
    let mut stmt =
        conn.prepare("SELECT key, value FROM app_meta WHERE key GLOB ?1 ORDER BY key")?;
    let rows = stmt.query_map([format!("{PREFIX}*")], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (key, json) = row?;
        if let Ok(mut profile) = serde_json::from_str::<Profile>(&json) {
            // The key is the name that get and delete use: take it from there.
            profile.name = key.strip_prefix(PREFIX).unwrap_or(&key).to_owned();
            out.push(profile);
        }
    }
    Ok(out)
}

/// One saved profile, or `None`.
pub fn get(conn: &Connection, name: &str) -> Result<Option<Profile>, StorageError> {
    let row = conn.query_row(
        "SELECT value FROM app_meta WHERE key = ?1",
        [format!("{PREFIX}{name}")],
        |r| r.get::<_, String>(0),
    );
    match row {
        Ok(json) => Ok(serde_json::from_str::<Profile>(&json).ok().map(|mut p| {
            p.name = name.to_owned();
            p
        })),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Delete a profile. It returns false when no profile has this name.
pub fn delete(conn: &Connection, name: &str) -> Result<bool, StorageError> {
    Ok(conn.execute(
        "DELETE FROM app_meta WHERE key = ?1",
        [format!("{PREFIX}{name}")],
    )? > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_comparison::profile::{Intraline, Whitespace};

    fn profile(name: &str) -> Profile {
        Profile {
            name: name.into(),
            whitespace: Whitespace::Amount,
            ignore_cr_at_eol: true,
            intraline: Intraline::Character,
            collapse_unchanged: false,
            ..Profile::default()
        }
    }

    fn db() -> (tempfile::TempDir, Connection) {
        let d = tempfile::tempdir().unwrap();
        let conn = crate::open(&d.path().join("db")).unwrap();
        (d, conn)
    }

    #[test]
    fn a_profile_is_saved_listed_replaced_and_deleted() {
        let (_d, conn) = db();
        assert!(list(&conn).unwrap().is_empty());
        save(&conn, &profile("b review")).unwrap();
        save(&conn, &profile("a review")).unwrap();
        let names: Vec<_> = list(&conn).unwrap().into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["a review", "b review"], "by name");
        assert_eq!(get(&conn, "a review").unwrap(), Some(profile("a review")));
        // The same name replaces the profile.
        let mut changed = profile("a review");
        changed.whitespace = Whitespace::All;
        save(&conn, &changed).unwrap();
        assert_eq!(
            get(&conn, "a review").unwrap().unwrap().whitespace,
            Whitespace::All
        );
        assert_eq!(list(&conn).unwrap().len(), 2);
        assert!(delete(&conn, "a review").unwrap());
        assert!(!delete(&conn, "a review").unwrap());
        assert_eq!(get(&conn, "a review").unwrap(), None);
        assert_eq!(list(&conn).unwrap().len(), 1);
    }

    #[test]
    fn other_app_meta_rows_are_not_profiles_and_a_bad_row_is_skipped() {
        let (_d, conn) = db();
        conn.execute("INSERT INTO app_meta VALUES ('something', 'else')", [])
            .unwrap();
        // A key that differs only where the prefix has an underscore is not a profile.
        conn.execute(
            "INSERT INTO app_meta VALUES ('viewXprofile:lookalike', ?1)",
            [serde_json::to_string(&profile("lookalike")).unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_meta VALUES ('view_profile:broken', '{\"whitespace\":\"Odd\"}')",
            [],
        )
        .unwrap();
        save(&conn, &profile("good")).unwrap();
        let names: Vec<_> = list(&conn).unwrap().into_iter().map(|p| p.name).collect();
        assert_eq!(names, vec!["good"]);
        assert_eq!(get(&conn, "broken").unwrap(), None);
        // Deleting a profile never touches another row of the table.
        delete(&conn, "good").unwrap();
        let other: String = conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'something'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(other, "else");
    }

    #[test]
    fn the_name_comes_from_the_key_when_a_row_was_edited() {
        let (_d, conn) = db();
        save(&conn, &profile("foo")).unwrap();
        conn.execute(
            "UPDATE app_meta SET value = ?1 WHERE key = 'view_profile:foo'",
            [serde_json::to_string(&profile("bar")).unwrap()],
        )
        .unwrap();
        assert_eq!(list(&conn).unwrap()[0].name, "foo");
        assert_eq!(get(&conn, "foo").unwrap().unwrap().name, "foo");
        assert!(delete(&conn, "foo").unwrap());
    }

    #[test]
    fn names_are_case_sensitive() {
        let (_d, conn) = db();
        save(&conn, &profile("Quiet")).unwrap();
        save(&conn, &profile("quiet")).unwrap();
        assert_eq!(list(&conn).unwrap().len(), 2);
        assert!(get(&conn, "QUIET").unwrap().is_none());
    }

    #[test]
    fn a_name_with_a_percent_sign_or_an_underscore_is_a_plain_name() {
        let (_d, conn) = db();
        save(&conn, &profile("100%_done")).unwrap();
        save(&conn, &profile("100x")).unwrap();
        assert_eq!(get(&conn, "100%_done").unwrap().unwrap().name, "100%_done");
        assert_eq!(list(&conn).unwrap().len(), 2);
        assert!(delete(&conn, "100%_done").unwrap());
        assert!(get(&conn, "100x").unwrap().is_some());
    }
}
