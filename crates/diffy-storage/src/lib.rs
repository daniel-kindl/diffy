//! The central SQLite database (spec sections 10 and 13).
//!
//! One database holds the application data, outside each repository. It
//! stores no credential. Migrations use `PRAGMA user_version`. Before the
//! pending migrations run, a `VACUUM INTO` copy is written next to the
//! database. A released migration never changes. New migrations go at the
//! end. There are no down migrations.

use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use std::path::{Path, PathBuf};

/// The migrations, in order. Never edit or reorder a released entry.
const MIGRATION_SQL: &[&str] = &[
    // 1: the first schema. It holds the application metadata only.
    "CREATE TABLE app_meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL) STRICT;",
    // 2: saved comparison sessions (C-08).
    "CREATE TABLE comparison_sessions (
        id INTEGER PRIMARY KEY NOT NULL,
        name TEXT NOT NULL,
        left_source TEXT NOT NULL,
        left_content_id TEXT NOT NULL,
        right_source TEXT NOT NULL,
        right_content_id TEXT NOT NULL,
        profile_json TEXT NOT NULL,
        baseline TEXT NOT NULL,
        navigation_json TEXT NOT NULL
    ) STRICT;",
    // 3: review sessions, reviewed files, findings and checkpoints (R-03 to R-05).
    "CREATE TABLE review_sessions (
        id INTEGER PRIMARY KEY NOT NULL,
        repository TEXT NOT NULL,
        baseline_kind TEXT NOT NULL,
        baseline_value TEXT NOT NULL,
        head_revision TEXT NOT NULL,
        next_finding_id INTEGER NOT NULL,
        UNIQUE (repository, baseline_kind, baseline_value)
    ) STRICT;
    CREATE TABLE review_files (
        session_id INTEGER NOT NULL REFERENCES review_sessions(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        content_id TEXT NOT NULL,
        PRIMARY KEY (session_id, path)
    ) STRICT;
    CREATE TABLE findings (
        session_id INTEGER NOT NULL REFERENCES review_sessions(id) ON DELETE CASCADE,
        id INTEGER NOT NULL,
        path TEXT NOT NULL,
        revision TEXT NOT NULL,
        line_start INTEGER NOT NULL,
        line_end INTEGER NOT NULL,
        severity TEXT NOT NULL,
        category TEXT NOT NULL,
        notes TEXT NOT NULL,
        resolved INTEGER NOT NULL,
        PRIMARY KEY (session_id, id)
    ) STRICT;
    CREATE TABLE checkpoints (
        session_id INTEGER NOT NULL REFERENCES review_sessions(id) ON DELETE CASCADE,
        number INTEGER NOT NULL,
        PRIMARY KEY (session_id, number)
    ) STRICT;
    CREATE TABLE checkpoint_files (
        session_id INTEGER NOT NULL,
        number INTEGER NOT NULL,
        path TEXT NOT NULL,
        content_id TEXT NOT NULL,
        PRIMARY KEY (session_id, number, path),
        FOREIGN KEY (session_id, number) REFERENCES checkpoints(session_id, number) ON DELETE CASCADE
    ) STRICT;",
    // 4: the text of the lines a finding points to, when the finding was made
    // (R-06). It lets the review overview tell an anchor that moved from one that
    // is gone. A finding from before this migration has NULL and keeps the check
    // by the length of the file. The column is added; nothing else changes.
    "ALTER TABLE findings ADD COLUMN anchor_text TEXT;",
    // 5 to 8 came from a remote review feature that is removed. Their tables
    // (`remote_instances`, `pull_request_reviews`, `github_accounts`) and the
    // column `findings.carried_from` stay in the schema, unused. A released
    // migration never changes.
    // 5: the remote instances that the person added (O-01, Q86): one row for
    // each instance URL. The token is not here: it is in the OS credential
    // store, under the URL.
    "CREATE TABLE remote_instances (
        url TEXT PRIMARY KEY NOT NULL,
        provider TEXT NOT NULL,
        version TEXT NOT NULL,
        user_name TEXT NOT NULL,
        signed_in INTEGER NOT NULL,
        plain_http INTEGER NOT NULL
    ) STRICT;",
    // 6: the finding of an earlier review that a finding was carried from (O-05,
    // Q88), as `<review id>#<finding id>`. NULL for a finding that was made in its
    // own review, and for each finding from before this migration.
    "ALTER TABLE findings ADD COLUMN carried_from TEXT;",
    // 7: the link from a pull request to its last review (O-05, Q94): for each
    // pull request and repository folder, the last pair of commits that was
    // opened, and the last earlier pair whose review has findings (NULL when
    // there is none).
    "CREATE TABLE pull_request_reviews (
        url TEXT NOT NULL,
        project TEXT NOT NULL,
        number INTEGER NOT NULL,
        root TEXT NOT NULL,
        opened_base TEXT NOT NULL,
        opened_head TEXT NOT NULL,
        reviewed_base TEXT,
        reviewed_head TEXT,
        PRIMARY KEY (url, project, number, root)
    ) STRICT;",
    // 8: the GitHub accounts (G-01): one row for each numeric user ID. The
    // token is not here: it is in the OS credential store, under
    // `github:<user id>`. The index lets at most one row be selected.
    "CREATE TABLE github_accounts (
        user_id INTEGER PRIMARY KEY NOT NULL,
        login TEXT NOT NULL,
        signed_in INTEGER NOT NULL,
        selected INTEGER NOT NULL
    ) STRICT;
    CREATE UNIQUE INDEX github_accounts_one_selected ON github_accounts (selected) WHERE selected = 1;",
];

fn migrations() -> Migrations<'static> {
    Migrations::new(MIGRATION_SQL.iter().map(|s| M::up(s)).collect())
}

#[derive(Debug)]
pub enum StorageError {
    /// The database is newer than this app. The app did not change it.
    NewerDatabase {
        found: u32,
        supported: u32,
    },
    Sqlite(rusqlite::Error),
    Migration(rusqlite_migration::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NewerDatabase { found, supported } => write!(
                f,
                "the database has schema version {found}, and this app supports up to {supported}"
            ),
            Self::Sqlite(e) => write!(f, "database error: {e}"),
            Self::Migration(e) => write!(f, "migration error: {e}"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

/// The path of the copy that is written before a migration from `version`.
pub fn backup_path(db: &Path, version: u32) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".v{version}.bak"));
    db.with_file_name(name)
}

/// Open the database, copy it and migrate it to the latest version.
pub fn open(path: &Path) -> Result<Connection, StorageError> {
    let mut conn = Connection::open(path)?;
    let supported = MIGRATION_SQL.len() as u32;
    let found: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    // Check the version before any write, so an older app leaves a newer
    // database as it is.
    if found > supported {
        return Err(StorageError::NewerDatabase { found, supported });
    }
    if found > 0 && found < supported {
        let copy = backup_path(path, found);
        if copy.exists() {
            std::fs::remove_file(&copy).ok();
        }
        conn.execute("VACUUM INTO ?1", [copy.to_string_lossy().as_ref()])?;
    }
    // WAL where the file system supports it. The pragma returns the mode.
    let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrations()
        .to_latest(&mut conn)
        .map_err(StorageError::Migration)?;
    Ok(conn)
}

pub mod profiles;
pub mod review_store;
pub mod sessions;

#[cfg(test)]
mod tests {
    use super::*;

    fn version(c: &Connection) -> u32 {
        c.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn the_migrations_are_valid() {
        migrations().validate().unwrap();
    }

    #[test]
    fn a_new_database_gets_the_latest_version() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("diffy.db")).unwrap();
        assert_eq!(version(&conn), MIGRATION_SQL.len() as u32);
    }

    #[test]
    fn an_older_app_does_not_change_a_newer_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE t (x); PRAGMA user_version = 99;")
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        assert!(matches!(
            open(&path),
            Err(StorageError::NewerDatabase { found: 99, .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_failed_migration_keeps_the_data_and_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A version-0 migration set is not reachable, so build version 1 by
        // hand, then migrate with a broken second migration.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 1).unwrap();
            c.execute("INSERT INTO app_meta VALUES ('k', 'v')", [])
                .unwrap();
        }
        let copy = backup_path(&path, 1);
        {
            let c = Connection::open(&path).unwrap();
            c.execute("VACUUM INTO ?1", [copy.to_string_lossy().as_ref()])
                .unwrap();
        }
        let mut c = Connection::open(&path).unwrap();
        let broken = Migrations::new(vec![
            M::up(MIGRATION_SQL[0]),
            M::up("CREATE TABLE ok (x); THIS IS NOT SQL;"),
        ]);
        assert!(broken.to_latest(&mut c).is_err());
        assert_eq!(version(&c), 1);
        let v: String = c
            .query_row("SELECT value FROM app_meta WHERE key = 'k'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(v, "v");
        let cc = Connection::open(&copy).unwrap();
        assert_eq!(version(&cc), 1);
    }

    #[test]
    fn open_writes_no_copy_when_no_migration_is_pending() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        open(&path).unwrap();
        // Same version as the app: no pending migration, so no copy.
        open(&path).unwrap();
        let latest = MIGRATION_SQL.len() as u32;
        assert!((1..=latest).all(|v| !backup_path(&path, v).exists()));
    }

    #[test]
    fn the_schema_has_no_credential_column() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&dir.path().join("diffy.db")).unwrap();
        let mut stmt = conn
            .prepare("SELECT m.name || '.' || p.name FROM sqlite_master m, pragma_table_info(m.name) p WHERE m.type = 'table'")
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for c in cols {
            let c = c.to_lowercase();
            assert!(
                !["token", "password", "secret", "credential"]
                    .iter()
                    .any(|w| c.contains(w)),
                "{c}"
            );
        }
    }

    #[test]
    fn the_anchor_text_column_is_added_and_an_older_finding_keeps_null() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 3 (before the anchor text) with one finding.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 3).unwrap();
            c.execute(
                "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
                 VALUES ('/r', 'head', '', 'abc', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO findings VALUES (1, 0, 'a.txt', 'abc', 1, 2, 'major', 'security', 'old', 0)",
                [],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), MIGRATION_SQL.len() as u32);
        assert!(
            backup_path(&path, 3).exists(),
            "a copy is made before the migration"
        );
        let (notes, text): (String, Option<String>) = conn
            .query_row("SELECT notes, anchor_text FROM findings", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((notes.as_str(), text), ("old", None));
    }

    #[test]
    fn the_instances_table_is_added_and_a_version_four_database_keeps_its_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 4 (before the instances) with one finding.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 4).unwrap();
            c.execute(
                "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
                 VALUES ('/r', 'head', '', 'abc', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO findings VALUES (1, 0, 'a.txt', 'abc', 1, 2, 'major', 'security', 'old', 0, NULL)",
                [],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), MIGRATION_SQL.len() as u32);
        assert!(
            backup_path(&path, 4).exists(),
            "a copy is made before the migration"
        );
        let notes: String = conn
            .query_row("SELECT notes FROM findings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(notes, "old");
        let instances: i64 = conn
            .query_row("SELECT COUNT(*) FROM remote_instances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(instances, 0);
    }

    #[test]
    fn the_carried_from_column_is_added_and_an_older_finding_keeps_null() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 5 (before the carried findings) with one finding.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 5).unwrap();
            c.execute(
                "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
                 VALUES ('/r', 'head', '', 'abc', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO findings VALUES (1, 0, 'a.txt', 'abc', 1, 2, 'major', 'security', 'old', 0, 'x')",
                [],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), MIGRATION_SQL.len() as u32);
        assert!(
            backup_path(&path, 5).exists(),
            "a copy is made before the migration"
        );
        let (notes, text, from): (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT notes, anchor_text, carried_from FROM findings",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (notes.as_str(), text.as_deref(), from),
            ("old", Some("x"), None)
        );
    }

    #[test]
    fn the_pull_request_reviews_table_is_added_after_a_v6_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 6 (before the pull request links) with one finding.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 6).unwrap();
            c.execute(
                "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
                 VALUES ('/r@b..h', 'head', '', 'h', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO findings VALUES (1, 0, 'a.txt', 'h', 1, 2, 'major', 'security', 'old', 0, NULL, NULL)",
                [],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), MIGRATION_SQL.len() as u32);
        assert!(
            backup_path(&path, 6).exists(),
            "a copy is made before the migration"
        );
        let notes: String = conn
            .query_row("SELECT notes FROM findings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(notes, "old");
        conn.execute(
            "INSERT INTO pull_request_reviews VALUES ('https://h.example', 'p', 1, '/r', 'b', 'h', NULL, NULL)",
            [],
        )
        .unwrap();
        // The table is STRICT: a number that is not an integer is refused.
        assert!(
            conn.execute(
                "INSERT INTO pull_request_reviews VALUES ('u', 'p', 'x', '/r', 'b', 'h', NULL, NULL)",
                [],
            )
            .is_err()
        );
    }

    #[test]
    fn migration_8_keeps_older_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 7 (before the GitHub accounts) with a finding
        // and a OneDev instance.
        {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 7).unwrap();
            c.execute(
                "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
                 VALUES ('/r', 'head', '', 'h', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO findings VALUES (1, 0, 'a.txt', 'h', 1, 2, 'major', 'security', 'old', 0, NULL, NULL)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO remote_instances VALUES ('https://h.example', 'onedev', '17', 'ada', 1, 0)",
                [],
            )
            .unwrap();
        }
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), 8);
        assert!(
            backup_path(&path, 7).exists(),
            "a copy is made before the migration"
        );
        let notes: String = conn
            .query_row("SELECT notes FROM findings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(notes, "old");
        let instances: i64 = conn
            .query_row("SELECT COUNT(*) FROM remote_instances", [], |r| r.get(0))
            .unwrap();
        assert_eq!(instances, 1);
        let accounts: i64 = conn
            .query_row("SELECT COUNT(*) FROM github_accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(accounts, 0);
        // The table is STRICT: a user ID that is not an integer is refused.
        assert!(
            conn.execute("INSERT INTO github_accounts VALUES ('x', 'l', 1, 0)", [],)
                .is_err()
        );
    }
}
