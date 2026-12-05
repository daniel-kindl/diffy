//! The GitHub accounts that the person signed in with (G-01). One row for
//! each numeric user ID. At most one account is selected. The table holds no
//! token: a token is in the OS credential store under `github:<user id>`.

use crate::StorageError;
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubAccount {
    pub user_id: u64,
    pub login: String,
    /// `false` after GitHub answered 401: the person must sign in again.
    pub signed_in: bool,
    pub selected: bool,
}

/// SQLite keeps a signed 64-bit number. A GitHub user ID is far below the limit.
fn id(user_id: u64) -> Result<i64, StorageError> {
    i64::try_from(user_id)
        .map_err(|e| StorageError::Sqlite(rusqlite::Error::ToSqlConversionFailure(Box::new(e))))
}

/// One row of `user_id, login, signed_in, selected`.
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<GithubAccount> {
    let user_id: i64 = r.get(0)?;
    Ok(GithubAccount {
        user_id: u64::try_from(user_id).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Integer,
                Box::new(e),
            )
        })?,
        login: r.get(1)?,
        signed_in: r.get(2)?,
        selected: r.get(3)?,
    })
}

/// Save an account after a sign-in and select it, in one transaction. A row
/// with the same user ID is replaced and signed in again.
pub fn sign_in(conn: &mut Connection, user_id: u64, login: &str) -> Result<(), StorageError> {
    let user_id = id(user_id)?;
    let tx = conn.transaction()?;
    tx.execute("UPDATE github_accounts SET selected = 0", [])?;
    tx.execute(
        "INSERT INTO github_accounts (user_id, login, signed_in, selected) VALUES (?1, ?2, 1, 1)
         ON CONFLICT(user_id) DO UPDATE SET login = excluded.login, signed_in = 1, selected = 1",
        params![user_id, login],
    )?;
    tx.commit()?;
    Ok(())
}

/// The accounts, by login name.
pub fn list(conn: &Connection) -> Result<Vec<GithubAccount>, StorageError> {
    let mut stmt = conn.prepare(
        "SELECT user_id, login, signed_in, selected FROM github_accounts ORDER BY login, user_id",
    )?;
    let rows = stmt.query_map([], row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// One account, or `None`.
pub fn get(conn: &Connection, user_id: u64) -> Result<Option<GithubAccount>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT user_id, login, signed_in, selected FROM github_accounts WHERE user_id = ?1",
            [id(user_id)?],
            row,
        )
        .optional()?)
}

/// Select one account, in one transaction. An unknown user ID changes
/// nothing and gives `false`.
pub fn select(conn: &mut Connection, user_id: u64) -> Result<bool, StorageError> {
    let user_id = id(user_id)?;
    let tx = conn.transaction()?;
    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM github_accounts WHERE user_id = ?1)",
        [user_id],
        |r| r.get(0),
    )?;
    if known {
        tx.execute("UPDATE github_accounts SET selected = 0", [])?;
        tx.execute(
            "UPDATE github_accounts SET selected = 1 WHERE user_id = ?1",
            [user_id],
        )?;
    }
    tx.commit()?;
    Ok(known)
}

/// Mark an account as signed in or signed out, and keep the login that GitHub
/// gave last. Nothing changes for an unknown user ID.
pub fn set_status(
    conn: &Connection,
    user_id: u64,
    login: &str,
    signed_in: bool,
) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE github_accounts SET login = ?2, signed_in = ?3 WHERE user_id = ?1",
        params![id(user_id)?, login, signed_in],
    )?;
    Ok(())
}

/// Remove an account. If it was selected, no account is selected after.
pub fn delete(conn: &Connection, user_id: u64) -> Result<(), StorageError> {
    conn.execute(
        "DELETE FROM github_accounts WHERE user_id = ?1",
        [id(user_id)?],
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

    fn selected(c: &Connection) -> Vec<u64> {
        list(c)
            .unwrap()
            .into_iter()
            .filter(|a| a.selected)
            .map(|a| a.user_id)
            .collect()
    }

    #[test]
    fn accounts_are_saved_by_user_id_and_replaced() {
        let (_d, mut c) = db();
        assert!(list(&c).unwrap().is_empty());
        sign_in(&mut c, 2, "zed").unwrap();
        sign_in(&mut c, 1, "ada").unwrap();
        set_status(&c, 2, "zed", false).unwrap();
        // The same user again, with a new login: one row, signed in again.
        sign_in(&mut c, 2, "zed-renamed").unwrap();
        let all = list(&c).unwrap();
        assert_eq!(
            all,
            vec![
                GithubAccount {
                    user_id: 1,
                    login: "ada".into(),
                    signed_in: true,
                    selected: false
                },
                GithubAccount {
                    user_id: 2,
                    login: "zed-renamed".into(),
                    signed_in: true,
                    selected: true
                },
            ]
        );
        assert_eq!(get(&c, 1).unwrap().unwrap().login, "ada");
        assert_eq!(get(&c, 9).unwrap(), None);
        assert!(get(&c, u64::MAX).is_err(), "too large for SQLite");
    }

    #[test]
    fn select_keeps_exactly_one_selected() {
        let (_d, mut c) = db();
        sign_in(&mut c, 1, "ada").unwrap();
        sign_in(&mut c, 2, "bob").unwrap();
        assert_eq!(selected(&c), [2], "a new sign-in selects its account");
        assert!(select(&mut c, 1).unwrap());
        assert_eq!(selected(&c), [1]);
        assert!(!select(&mut c, 7).unwrap(), "an unknown user ID");
        assert_eq!(selected(&c), [1], "nothing changed");
        // The database itself refuses a second selected row.
        assert!(
            c.execute("UPDATE github_accounts SET selected = 1", [])
                .is_err()
        );
    }

    #[test]
    fn remove_clears_the_selection() {
        let (_d, mut c) = db();
        sign_in(&mut c, 1, "ada").unwrap();
        sign_in(&mut c, 2, "bob").unwrap();
        delete(&c, 2).unwrap();
        assert!(selected(&c).is_empty());
        assert_eq!(list(&c).unwrap().len(), 1);
        delete(&c, 2).unwrap();
        set_status(&c, 2, "bob", true).unwrap();
        assert_eq!(list(&c).unwrap().len(), 1, "no row for an unknown ID");
    }

    #[test]
    fn the_table_has_no_column_for_a_token() {
        let (_d, c) = db();
        let cols: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('github_accounts')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(cols, ["user_id", "login", "signed_in", "selected"]);
    }
}
