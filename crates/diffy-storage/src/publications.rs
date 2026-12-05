//! The IDs of publications (O-04, ADR 0003). A publication ID is the `a=` of the
//! hidden marker of a published comment. It lets a retry recognise the comments
//! of an earlier try, so it must be the same for every try of one review on one
//! pull request, and it must not be shared with any other review: finding IDs
//! start at 1 in every review, so two reviews with the same publication ID
//! would take the findings of each other for their own, and a finding would be
//! reported as published and never sent.
//!
//! So the ID is random, made once, and kept here. A row of the `app_meta`
//! table has it (key `publication:<key>`), so it needs no migration. A review
//! database that is rebuilt gets new IDs, and then a finding can be posted a
//! second time: a duplicate that a person sees, not a loss that nobody sees.

use crate::StorageError;
use rusqlite::{Connection, OptionalExtension, params};

const PREFIX: &str = "publication:";

fn read(conn: &Connection, key: &str) -> Result<Option<String>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = ?1",
            [format!("{PREFIX}{key}")],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
}

/// The ID stored under `key`, or `None` when none was made yet. It writes nothing.
pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, StorageError> {
    read(conn, key)
}

/// The ID stored under `key`. When there is none, `make` gives one and it is
/// stored first, so a call that dies later still finds it. Two callers at once
/// get the same ID: the first insert wins.
pub fn get_or_create(
    conn: &Connection,
    key: &str,
    make: impl FnOnce() -> String,
) -> Result<String, StorageError> {
    if let Some(id) = read(conn, key)? {
        return Ok(id);
    }
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
        params![format!("{PREFIX}{key}"), make()],
    )?;
    // Read it back: another caller may have inserted first.
    Ok(read(conn, key)?.expect("the row was just inserted or already there"))
}

const UNKNOWN: &str = "publication-unknown:";

/// Store that the last create call of the publication `key` got no clear
/// answer at `at` (UTC epoch seconds): the review can be on the server. Each
/// call replaces the stored time with `at`. The next Publish reads the markers
/// first, and waits a quiet time after `at` before it sends again.
pub fn set_unknown(conn: &Connection, key: &str, at: u64) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![format!("{UNKNOWN}{key}"), at.to_string()],
    )?;
    Ok(())
}

/// When the last create call of `key` got no clear answer, or `None`. A
/// value that is not a number counts as no time: the markers are still read.
pub fn unknown_since(conn: &Connection, key: &str) -> Result<Option<u64>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = ?1",
            [format!("{UNKNOWN}{key}")],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse().ok()))
}

/// Forget the unknown state of `key`: the markers were found, or a clear
/// answer came.
pub fn clear_unknown(conn: &Connection, key: &str) -> Result<(), StorageError> {
    conn.execute(
        "DELETE FROM app_meta WHERE key = ?1",
        [format!("{UNKNOWN}{key}")],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::open(&dir.path().join("diffy.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn an_unknown_is_stored_with_its_time_and_cleared() {
        let (_d, c) = db();
        assert_eq!(unknown_since(&c, "k").unwrap(), None);
        set_unknown(&c, "k", 100).unwrap();
        assert_eq!(unknown_since(&c, "k").unwrap(), Some(100));
        set_unknown(&c, "k", 250).unwrap();
        assert_eq!(unknown_since(&c, "k").unwrap(), Some(250));
        assert_eq!(unknown_since(&c, "other").unwrap(), None);
        // It is not the ID of the publication.
        assert_eq!(get(&c, "k").unwrap(), None);
        clear_unknown(&c, "k").unwrap();
        assert_eq!(unknown_since(&c, "k").unwrap(), None);
        clear_unknown(&c, "k").unwrap();
        // A value that is not a time counts as none.
        c.execute(
            "INSERT INTO app_meta (key, value) VALUES ('publication-unknown:bad', 'x')",
            [],
        )
        .unwrap();
        assert_eq!(unknown_since(&c, "bad").unwrap(), None);
    }

    #[test]
    fn get_never_creates_an_id() {
        let (_d, c) = db();
        assert_eq!(get(&c, "k").unwrap(), None);
        assert_eq!(get(&c, "k").unwrap(), None);
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM app_meta", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "a read writes no row");
    }

    #[test]
    fn an_id_is_made_once_and_kept_for_its_key() {
        let (_d, c) = db();
        assert_eq!(get(&c, "k1").unwrap(), None, "nothing is made by a read");
        let a = get_or_create(&c, "k1", || "first".into()).unwrap();
        assert_eq!(a, "first");
        // A second call does not make another one, and does not even ask for one.
        let again = get_or_create(&c, "k1", || panic!("an ID exists already")).unwrap();
        assert_eq!(again, "first");
        assert_eq!(get(&c, "k1").unwrap().as_deref(), Some("first"));
        // Another key has its own ID.
        assert_eq!(
            get_or_create(&c, "k2", || "second".into()).unwrap(),
            "second"
        );
    }

    #[test]
    fn the_id_survives_a_restart_and_a_rebuilt_database_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        let first = {
            let c = crate::open(&path).unwrap();
            get_or_create(&c, "k", || "one".into()).unwrap()
        };
        // The app is started again: the same file, the same ID.
        let c = crate::open(&path).unwrap();
        assert_eq!(get_or_create(&c, "k", || "two".into()).unwrap(), first);
        drop(c);
        // The database is deleted: there is no ID, so a new one is made. That is
        // a possible duplicate on the server, never a finding that is taken for one
        // that was published.
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        let c = crate::open(&path).unwrap();
        assert_eq!(get_or_create(&c, "k", || "two".into()).unwrap(), "two");
    }

    #[test]
    fn a_publication_id_is_not_a_profile_or_another_row_of_the_table() {
        let (_d, c) = db();
        c.execute(
            "INSERT INTO app_meta (key, value) VALUES ('view_profile:x', '{}')",
            [],
        )
        .unwrap();
        get_or_create(&c, "x", || "id".into()).unwrap();
        let n: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM app_meta WHERE key GLOB 'view_profile:*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "the profile is untouched");
        assert_eq!(
            get(&c, "view_profile:x").unwrap(),
            None,
            "the prefix keeps the namespaces apart"
        );
    }
}
