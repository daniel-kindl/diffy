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
    // 5 to 8 came from a remote review feature that is removed (ADR 0007).
    // Migration 9 drops what they added. A released migration never changes.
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
    // 9: drop what no code uses (#544): the tables of the removed remote review
    // (migrations 5, 7 and 8) and the column of migration 6 (ADR 0007), and the
    // checkpoint tables of migration 3, because re-review is dropped (Q99).
    // The copy from before the migration keeps the dropped data.
    "DROP TABLE checkpoint_files;
    DROP TABLE checkpoints;
    DROP TABLE remote_instances;
    DROP TABLE pull_request_reviews;
    DROP TABLE github_accounts;
    ALTER TABLE findings DROP COLUMN carried_from;",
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
    if found > 0 && found < supported {
        tracing::info!(
            from = found,
            to = supported,
            "the database is migrated; a copy is kept"
        );
    }
    Ok(conn)
}

pub mod profiles;
pub mod recent;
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

    /// Each `table.column` of a database, in table and column order.
    fn columns(c: &Connection) -> Vec<String> {
        let mut stmt = c
            .prepare(
                "SELECT m.name || '.' || p.name FROM sqlite_master m, pragma_table_info(m.name) p
                 WHERE m.type = 'table' ORDER BY m.name, p.cid",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// The rows of the kept tables, as text. Only the columns that each
    /// version from 3 has are read, so a row compares across versions.
    fn kept_rows(c: &Connection, version: u32) -> Vec<String> {
        let mut queries = vec!["SELECT quote(key) || quote(value) FROM app_meta ORDER BY key"];
        if version >= 2 {
            queries.push(
                "SELECT quote(id) || quote(name) || quote(left_source) || quote(left_content_id)
                 || quote(right_source) || quote(right_content_id) || quote(profile_json)
                 || quote(baseline) || quote(navigation_json) FROM comparison_sessions ORDER BY id",
            );
        }
        if version >= 3 {
            queries.extend([
                "SELECT quote(id) || quote(repository) || quote(baseline_kind) || quote(baseline_value)
                 || quote(head_revision) || quote(next_finding_id) FROM review_sessions ORDER BY id",
                "SELECT quote(session_id) || quote(path) || quote(content_id) FROM review_files
                 ORDER BY session_id, path",
                "SELECT quote(session_id) || quote(id) || quote(path) || quote(revision)
                 || quote(line_start) || quote(line_end) || quote(severity) || quote(category)
                 || quote(notes) || quote(resolved) FROM findings ORDER BY session_id, id",
            ]);
        }
        let mut rows = Vec::new();
        for q in queries {
            let mut stmt = c.prepare(q).unwrap();
            rows.extend(
                stmt.query_map([], |r| r.get::<_, String>(0))
                    .unwrap()
                    .map(Result::unwrap),
            );
        }
        rows
    }

    /// Put one row in each kept table that the database of `version` has.
    fn fill_kept(c: &Connection, version: u32) {
        c.execute(
            "INSERT INTO app_meta VALUES ('view_profile:p', '{\"whitespace\":\"Exact\"}')",
            [],
        )
        .unwrap();
        if version >= 2 {
            c.execute(
                "INSERT INTO comparison_sessions VALUES (1, 'n', 'file:/l', 'aa', 'file:/r', 'bb', '{}', 'head', '{}')",
                [],
            )
            .unwrap();
        }
        if version >= 3 {
            c.execute_batch(
                "INSERT INTO review_sessions VALUES (1, '/r', 'head', '', 'h', 2);
                 INSERT INTO review_files VALUES (1, 'a.txt', 'cc');
                 INSERT INTO findings (session_id, id, path, revision, line_start, line_end, severity, category, notes, resolved)
                 VALUES (1, 1, 'a.txt', 'h', 1, 2, 'major', 'security', 'note', 0);",
            )
            .unwrap();
        }
    }

    #[test]
    fn a_database_at_each_older_version_keeps_its_data() {
        let latest = MIGRATION_SQL.len() as u32;
        for v in 1..latest {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("diffy.db");
            let before = {
                let mut c = Connection::open(&path).unwrap();
                migrations().to_version(&mut c, v as usize).unwrap();
                fill_kept(&c, v);
                kept_rows(&c, v)
            };
            let conn = open(&path).unwrap();
            assert_eq!(version(&conn), latest, "from version {v}");
            assert_eq!(kept_rows(&conn, v), before, "from version {v}");
            assert!(backup_path(&path, v).exists(), "a copy of version {v}");
        }
    }

    #[test]
    fn migration_9_drops_only_the_unused_tables_and_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        // A database of version 8 with a row in each table, the unused ones too.
        let before = {
            let mut c = Connection::open(&path).unwrap();
            migrations().to_version(&mut c, 8).unwrap();
            fill_kept(&c, 8);
            c.execute_batch(
                "UPDATE findings SET anchor_text = 'a line', carried_from = 'r#1';
                 INSERT INTO checkpoints VALUES (1, 1);
                 INSERT INTO checkpoint_files VALUES (1, 1, 'a.txt', 'cc');
                 INSERT INTO remote_instances VALUES ('https://h.example', 'onedev', '17', 'ada', 1, 0);
                 INSERT INTO pull_request_reviews VALUES ('https://h.example', 'p', 1, '/r', 'b', 'h', NULL, NULL);
                 INSERT INTO github_accounts VALUES (7, 'ada', 1, 1);",
            )
            .unwrap();
            kept_rows(&c, 8)
        };
        let conn = open(&path).unwrap();
        assert_eq!(version(&conn), 9);
        assert_eq!(
            columns(&conn),
            [
                "app_meta.key",
                "app_meta.value",
                "comparison_sessions.id",
                "comparison_sessions.name",
                "comparison_sessions.left_source",
                "comparison_sessions.left_content_id",
                "comparison_sessions.right_source",
                "comparison_sessions.right_content_id",
                "comparison_sessions.profile_json",
                "comparison_sessions.baseline",
                "comparison_sessions.navigation_json",
                "findings.session_id",
                "findings.id",
                "findings.path",
                "findings.revision",
                "findings.line_start",
                "findings.line_end",
                "findings.severity",
                "findings.category",
                "findings.notes",
                "findings.resolved",
                "findings.anchor_text",
                "review_files.session_id",
                "review_files.path",
                "review_files.content_id",
                "review_sessions.id",
                "review_sessions.repository",
                "review_sessions.baseline_kind",
                "review_sessions.baseline_value",
                "review_sessions.head_revision",
                "review_sessions.next_finding_id",
            ]
        );
        // Each kept row is the same, the anchored text too.
        assert_eq!(kept_rows(&conn, 9), before);
        let text: String = conn
            .query_row("SELECT anchor_text FROM findings", [], |r| r.get(0))
            .unwrap();
        assert_eq!(text, "a line");
        // No index of a dropped table stays.
        let indexes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_autoindex_%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(indexes, 0);
        // The copy from before the migration still has the dropped data.
        let copy = Connection::open(backup_path(&path, 8)).unwrap();
        let accounts: i64 = copy
            .query_row("SELECT COUNT(*) FROM github_accounts", [], |r| r.get(0))
            .unwrap();
        assert_eq!((version(&copy), accounts), (8, 1));
    }
}
