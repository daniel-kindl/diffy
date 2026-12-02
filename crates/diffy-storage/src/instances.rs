//! The remote instances that the person added (O-01, Q86). One row for each
//! instance URL. The table holds the version and the user that the server
//! reported, whether the instance is signed in, and whether the URL is plain
//! `http`. It holds no token: a token is in the OS credential store.

use crate::StorageError;
use rusqlite::{Connection, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub url: String,
    /// The kind of server, for example `onedev`.
    pub provider: String,
    pub version: String,
    pub user_name: String,
    pub signed_in: bool,
    pub plain_http: bool,
}

/// Save an instance. A row with the same URL is replaced.
pub fn save(conn: &Connection, i: &Instance) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO remote_instances (url, provider, version, user_name, signed_in, plain_http)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(url) DO UPDATE SET provider = excluded.provider,
             version = excluded.version, user_name = excluded.user_name,
             signed_in = excluded.signed_in, plain_http = excluded.plain_http",
        params![
            i.url,
            i.provider,
            i.version,
            i.user_name,
            i.signed_in,
            i.plain_http
        ],
    )?;
    Ok(())
}

/// The instances, by URL.
pub fn list(conn: &Connection) -> Result<Vec<Instance>, StorageError> {
    let mut stmt = conn.prepare(
        "SELECT url, provider, version, user_name, signed_in, plain_http
         FROM remote_instances ORDER BY url",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Instance {
            url: r.get(0)?,
            provider: r.get(1)?,
            version: r.get(2)?,
            user_name: r.get(3)?,
            signed_in: r.get(4)?,
            plain_http: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Mark an instance as signed in or signed out. Nothing changes for a URL that
/// is not saved.
pub fn set_signed_in(conn: &Connection, url: &str, signed_in: bool) -> Result<(), StorageError> {
    conn.execute(
        "UPDATE remote_instances SET signed_in = ?2 WHERE url = ?1",
        params![url, signed_in],
    )?;
    Ok(())
}

/// Remove an instance. A URL that is not saved is not an error.
pub fn delete(conn: &Connection, url: &str) -> Result<(), StorageError> {
    conn.execute("DELETE FROM remote_instances WHERE url = ?1", [url])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let dir = std::env::temp_dir().join(format!("diffy-inst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path =
            dir.join(format!("{:?}.db", std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::remove_file(&path).ok();
        crate::open(&path).unwrap()
    }

    fn inst(url: &str) -> Instance {
        Instance {
            url: url.into(),
            provider: "onedev".into(),
            version: "17.2.4".into(),
            user_name: "ada".into(),
            signed_in: true,
            plain_http: false,
        }
    }

    #[test]
    fn instances_are_saved_listed_by_url_and_replaced() {
        let c = db();
        assert!(list(&c).unwrap().is_empty());
        save(&c, &inst("https://b.example")).unwrap();
        save(&c, &inst("https://a.example")).unwrap();
        let mut again = inst("https://a.example");
        again.version = "17.3.0".into();
        again.plain_http = true;
        save(&c, &again).unwrap();
        let all = list(&c).unwrap();
        assert_eq!(all.len(), 2, "one row for each URL");
        assert_eq!(all[0], again);
        assert_eq!(all[1].url, "https://b.example");
    }

    #[test]
    fn a_401_signs_an_instance_out_and_a_new_token_signs_it_in() {
        let c = db();
        save(&c, &inst("https://a.example")).unwrap();
        set_signed_in(&c, "https://a.example", false).unwrap();
        assert!(!list(&c).unwrap()[0].signed_in);
        set_signed_in(&c, "https://a.example", true).unwrap();
        assert!(list(&c).unwrap()[0].signed_in);
        set_signed_in(&c, "https://none.example", false).unwrap();
        assert_eq!(
            list(&c).unwrap().len(),
            1,
            "no row is made for an unknown URL"
        );
    }

    #[test]
    fn an_instance_is_deleted_and_an_unknown_url_is_not_an_error() {
        let c = db();
        save(&c, &inst("https://a.example")).unwrap();
        delete(&c, "https://a.example").unwrap();
        delete(&c, "https://a.example").unwrap();
        assert!(list(&c).unwrap().is_empty());
    }

    #[test]
    fn the_table_has_no_column_for_a_token() {
        let c = db();
        let cols: Vec<String> = c
            .prepare("SELECT name FROM pragma_table_info('remote_instances')")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            !cols
                .iter()
                .any(|n| n.contains("token") || n.contains("secret") || n.contains("password")),
            "{cols:?}"
        );
    }
}
