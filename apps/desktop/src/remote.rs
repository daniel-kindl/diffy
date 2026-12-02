//! The remote servers that the person added (O-01, Q86). The page sends a base
//! URL and a token to Rust. Rust checks them with the server, keeps the token
//! in the OS credential store and saves the instance (URL, version, user) in
//! the database. The token never goes back to the page, to the database, to a
//! log or to an error text.

use crate::sessions::{Db, db_path};
use diffy_providers::onedev::{
    Accounts, AddError, CredentialStore, InstanceUrl, Transport, UrlError,
};
use diffy_remote::{KeyringStore, UreqTransport};
use diffy_storage::instances::{self, Instance};
use serde::{Deserialize, Serialize};
use std::path::Path;

const ONEDEV: &str = "onedev";

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct InstanceDto {
    pub url: String,
    pub provider: String,
    pub version: String,
    pub user: String,
    pub signed_in: bool,
    /// The URL is plain `http`: the list shows a warning (Q86).
    pub plain_http: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddInstance {
    pub url: String,
    pub token: String,
    /// The person accepted the warning for a plain `http` URL.
    #[serde(default)]
    pub accept_plain_http: bool,
}

// No `Debug` for `AddInstance`: a derived `Debug` would print the token.

fn dto(i: Instance) -> InstanceDto {
    InstanceDto {
        url: i.url,
        provider: i.provider,
        version: i.version,
        user: i.user_name,
        signed_in: i.signed_in,
        plain_http: i.plain_http,
    }
}

fn connect(db: &Path) -> Result<rusqlite::Connection, String> {
    diffy_storage::open(db).map_err(|e| e.to_string())
}

/// The text for the person. It names no token.
fn add_message(e: &AddError) -> String {
    match e {
        AddError::Url(UrlError::Empty) => "type the address of the server".to_owned(),
        AddError::Url(UrlError::Scheme) => {
            "the address must start with https:// or http://".to_owned()
        }
        AddError::Url(UrlError::NoHost | UrlError::Host) => {
            "the address of the server is not valid".to_owned()
        }
        AddError::Url(UrlError::Extra) => {
            "the address must have no user name, no query and no fragment".to_owned()
        }
        AddError::PlainHttpNotAccepted => {
            "plain http sends the token in clear text: accept the warning to use it".to_owned()
        }
        AddError::Unauthorized => "the server did not accept the token (401)".to_owned(),
        AddError::Server(status) => format!("the server answered with the status {status}"),
        AddError::Unavailable(why) => format!("the server could not be used: {why}"),
        AddError::Store(_) => {
            "the credential store of this system is not available, so the token cannot be kept"
                .to_owned()
        }
    }
}

pub fn list_in(db: &Path) -> Result<Vec<InstanceDto>, String> {
    Ok(instances::list(&connect(db)?)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(dto)
        .collect())
}

/// Check the token with the server, keep it in the store and save the instance.
/// A second add for the same URL replaces the first one (Q86).
pub fn add_in(
    db: &Path,
    input: &AddInstance,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<InstanceDto, String> {
    // Open the database first: a failure here has no side effect.
    let conn = connect(db)?;
    // A second add for the same URL replaces the token. Keep the old one, so
    // a failure below can put it back and the account that worked still works.
    let previous = InstanceUrl::parse(&input.url)
        .ok()
        .and_then(|url| store.load(&url).ok().flatten());
    let mut accounts = Accounts::default();
    let account = accounts
        .add(
            &input.url,
            input.token.trim(),
            input.accept_plain_http,
            transport,
            store,
        )
        .map_err(|e| add_message(&e))?;
    let row = Instance {
        url: account.instance.as_str().to_owned(),
        provider: ONEDEV.to_owned(),
        version: account.version.clone(),
        user_name: account.user.clone(),
        signed_in: true,
        plain_http: account.instance.is_plain_http(),
    };
    // The token is in the store now. If the row cannot be saved, put the
    // store back as it was: the old token, or nothing, so the store holds
    // nothing that the list does not show.
    if let Err(e) = instances::save(&conn, &row) {
        let _ = match &previous {
            Some(old) => store.save(&account.instance, old),
            None => store.delete(&account.instance),
        };
        return Err(e.to_string());
    }
    Ok(dto(row))
}

/// Remove an instance and its token. An unknown URL is not an error.
pub fn remove_in(db: &Path, url: &str, store: &dyn CredentialStore) -> Result<(), String> {
    let instance = InstanceUrl::parse(url).map_err(|e| add_message(&AddError::Url(e)))?;
    store
        .delete(&instance)
        .map_err(|e| add_message(&AddError::Store(e)))?;
    instances::delete(&connect(db)?, instance.as_str()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_instances(db: tauri::State<'_, Db>) -> Result<Vec<InstanceDto>, String> {
    list_in(&db_path(&db)?)
}

// A network call and the credential store can block, so each runs on a
// thread for blocking work, not on the main thread or an async worker.
#[tauri::command]
pub async fn add_onedev_instance(
    db: tauri::State<'_, Db>,
    input: AddInstance,
) -> Result<InstanceDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = KeyringStore::native().map_err(|e| add_message(&AddError::Store(e)))?;
        add_in(&path, &input, &UreqTransport::new(), &store)
    })
    .await
    .map_err(|_| "the check of the server stopped".to_owned())?
}

#[tauri::command]
pub async fn remove_instance(db: tauri::State<'_, Db>, url: String) -> Result<(), String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = KeyringStore::native().map_err(|e| add_message(&AddError::Store(e)))?;
        remove_in(&path, &url, &store)
    })
    .await
    .map_err(|_| "the removal stopped".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_providers::onedev::Response;

    struct Server {
        me_status: u16,
    }

    impl Transport for Server {
        fn get(&self, url: &str, _token: &str) -> Result<Response, String> {
            if url.ends_with("/server/version") {
                Ok(Response {
                    status: 200,
                    body: "\"17.2.4\"".into(),
                })
            } else {
                Ok(Response {
                    status: self.me_status,
                    body: r#"{"id":1,"name":"ada"}"#.into(),
                })
            }
        }
    }

    fn store() -> KeyringStore {
        KeyringStore::with_store(keyring_core::mock::Store::new().unwrap())
    }

    fn input(url: &str, accept: bool) -> AddInstance {
        AddInstance {
            url: url.into(),
            token: " tok-1 ".into(),
            accept_plain_http: accept,
        }
    }

    fn db() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        (dir, path)
    }

    #[test]
    fn an_added_instance_is_listed_and_its_token_is_in_the_store_only() {
        let (_d, path) = db();
        let s = store();
        let i = add_in(
            &path,
            &input("https://H.example/", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap();
        assert_eq!(
            (i.url.as_str(), i.version.as_str(), i.user.as_str()),
            ("https://h.example", "17.2.4", "ada")
        );
        assert!(i.signed_in && !i.plain_http);
        assert_eq!(list_in(&path).unwrap(), vec![i]);
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap().as_deref(), Some("tok-1"), "trimmed");
        let raw = std::fs::read(&path).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("tok-1"),
            "no token in the database"
        );
    }

    #[test]
    fn plain_http_needs_the_warning_and_the_list_shows_it() {
        let (_d, path) = db();
        let s = store();
        let e = add_in(
            &path,
            &input("http://h.example", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap_err();
        assert!(e.contains("accept the warning"), "{e}");
        assert!(list_in(&path).unwrap().is_empty());
        let i = add_in(
            &path,
            &input("http://h.example", true),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap();
        assert!(i.plain_http);
    }

    #[test]
    fn a_rejected_token_adds_nothing_and_the_message_has_no_token() {
        let (_d, path) = db();
        let s = store();
        let mut bad = input("https://h.example", false);
        bad.token = "secret-token-xyz".into();
        let e = add_in(&path, &bad, &Server { me_status: 401 }, &s).unwrap_err();
        assert!(e.contains("401") && !e.contains("secret-token-xyz"), "{e}");
        assert!(list_in(&path).unwrap().is_empty());
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap(), None);
    }

    #[test]
    fn a_bad_address_has_a_plain_message() {
        let (_d, path) = db();
        let e = add_in(
            &path,
            &input("ftp://h", false),
            &Server { me_status: 200 },
            &store(),
        )
        .unwrap_err();
        assert!(e.contains("https://"), "{e}");
    }

    #[test]
    fn the_same_url_is_one_instance_and_remove_takes_out_the_token() {
        let (_d, path) = db();
        let s = store();
        add_in(
            &path,
            &input("https://h.example", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap();
        add_in(
            &path,
            &input("https://H.example/", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap();
        assert_eq!(list_in(&path).unwrap().len(), 1);
        remove_in(&path, "https://h.example", &s).unwrap();
        assert!(list_in(&path).unwrap().is_empty());
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap(), None);
        remove_in(&path, "https://h.example", &s).unwrap();
    }

    #[test]
    fn a_database_that_cannot_be_opened_stores_no_token() {
        let (dir, path) = db();
        let s = store();
        // A directory in place of the database file makes the open fail first.
        std::fs::create_dir(&path).unwrap();
        let e = add_in(
            &path,
            &input("https://h.example", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap_err();
        assert!(!e.is_empty());
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap(), None, "no token without a row");
        drop(dir);
    }

    #[test]
    fn a_failed_save_puts_the_old_token_back_for_a_known_url() {
        let (_d, path) = db();
        let s = store();
        add_in(
            &path,
            &input("https://h.example", false),
            &Server { me_status: 200 },
            &s,
        )
        .unwrap();
        // A trigger makes the next insert fail, as a full disk would.
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER no_more BEFORE INSERT ON remote_instances
                 BEGIN SELECT RAISE(ABORT, 'no'); END;",
            )
            .unwrap();
        let mut again = input("https://h.example", false);
        again.token = "new-token".into();
        assert!(add_in(&path, &again, &Server { me_status: 200 }, &s).is_err());
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(
            s.load(&key).unwrap().as_deref(),
            Some("tok-1"),
            "the account that worked still has its token"
        );
        assert_eq!(list_in(&path).unwrap().len(), 1);
    }
}
