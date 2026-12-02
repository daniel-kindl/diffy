//! The remote servers that the person added (O-01, Q86). The page sends a base
//! URL and a token to Rust. Rust checks them with the server, keeps the token
//! in the OS credential store and saves the instance (URL, version, user) in
//! the database. The token never goes back to the page, to the database, to a
//! log or to an error text.

use crate::sessions::{Db, db_path};
use diffy_providers::onedev::{
    Accounts, AddError, CredentialStore, InstanceUrl, ListState, MAX_PAGE_SIZE, Transport,
    UrlError, list_url, pull_requests_from_json,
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

/// One pull request in the list (O-02). The page shows the number, the title
/// and whether it is open.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PullRequestDto {
    pub number: u64,
    pub title: String,
    pub open: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListPullRequests {
    /// The address of a server that was added.
    pub url: String,
    /// The project path on that server, for example `team/app`.
    pub project: String,
    /// Only the open pull requests.
    #[serde(default)]
    pub open_only: bool,
    #[serde(default)]
    pub offset: u32,
}

/// List one page of the pull requests of a project on a server that was added.
/// A server that answers 401 is marked as signed out (Q86), and an answer that
/// works after that marks it as signed in again. The token comes from the
/// credential store and goes only to the transport.
pub fn list_pull_requests_in(
    db: &Path,
    input: &ListPullRequests,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<Vec<PullRequestDto>, String> {
    let instance = InstanceUrl::parse(&input.url).map_err(|e| add_message(&AddError::Url(e)))?;
    let conn = connect(db)?;
    let known = instances::list(&conn).map_err(|e| e.to_string())?;
    let row = known
        .iter()
        .find(|i| i.url == instance.as_str())
        .ok_or("this server was not added: add it in the Servers dialog first")?;
    let was_signed_in = row.signed_in;
    let url = list_url(
        &instance,
        &input.project,
        if input.open_only {
            ListState::Open
        } else {
            ListState::All
        },
        input.offset,
        MAX_PAGE_SIZE,
    )
    .ok_or("the project path is not valid: use the path of one project, for example team/app")?;
    let token = store
        .load(&instance)
        .map_err(|e| add_message(&AddError::Store(e)))?
        .ok_or("the server has no token: add it again in the Servers dialog")?;
    let response = transport
        .get(&url, &token)
        .map_err(|why| format!("the server could not be used: {why}"))?;
    match response.status {
        200 => {}
        401 => {
            // The person must hear about the 401 also when the mark cannot be
            // saved, so a failed write is not the answer.
            let _ = instances::set_signed_in(&conn, instance.as_str(), false);
            return Err("the server did not accept the token (401): add a new token".to_owned());
        }
        status => return Err(format!("the server answered with the status {status}")),
    }
    let list = pull_requests_from_json(&response.body, &instance, &input.project)
        .map_err(|_| "the answer of the server is not a list of pull requests".to_owned())?;
    if !was_signed_in {
        instances::set_signed_in(&conn, instance.as_str(), true).map_err(|e| e.to_string())?;
    }
    Ok(list
        .into_iter()
        .map(|p| PullRequestDto {
            number: p.reference.number,
            title: p.title,
            open: p.open,
        })
        .collect())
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

// A network call and the credential store can block (see add_onedev_instance).
#[tauri::command]
pub async fn list_onedev_pull_requests(
    db: tauri::State<'_, Db>,
    input: ListPullRequests,
) -> Result<Vec<PullRequestDto>, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = KeyringStore::native().map_err(|e| add_message(&AddError::Store(e)))?;
        list_pull_requests_in(&path, &input, &UreqTransport::new(), &store)
    })
    .await
    .map_err(|_| "the list stopped".to_owned())?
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

    /// A server that records each request and answers the same every time.
    struct Recording {
        status: u16,
        body: String,
        seen: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl Recording {
        fn new(status: u16, body: &str) -> Self {
            Self {
                status,
                body: body.into(),
                seen: Default::default(),
            }
        }
    }

    impl Transport for Recording {
        fn get(&self, url: &str, token: &str) -> Result<Response, String> {
            self.seen.lock().unwrap().push((url.into(), token.into()));
            Ok(Response {
                status: self.status,
                body: self.body.clone(),
            })
        }
    }

    fn added(path: &std::path::Path, s: &KeyringStore) {
        add_in(
            path,
            &input("https://h.example", false),
            &Server { me_status: 200 },
            s,
        )
        .unwrap();
    }

    fn list_input(project: &str) -> ListPullRequests {
        ListPullRequests {
            url: "https://H.example/".into(),
            project: project.into(),
            open_only: true,
            offset: 0,
        }
    }

    const LIST: &str = r#"[{"id":74,"number":5,"status":"OPEN","title":"First"},
        {"id":75,"number":4,"status":"MERGED","title":"Second"}]"#;

    #[test]
    fn the_list_asks_with_the_stored_token_and_maps_the_answer() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let t = Recording::new(200, LIST);
        let list = list_pull_requests_in(&path, &list_input("team/app"), &t, &s).unwrap();
        assert_eq!(
            list,
            vec![
                PullRequestDto {
                    number: 5,
                    title: "First".into(),
                    open: true
                },
                PullRequestDto {
                    number: 4,
                    title: "Second".into(),
                    open: false
                },
            ]
        );
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(
            seen[0]
                .0
                .starts_with("https://h.example/~api/pulls?query=open%20and%20"),
            "{}",
            seen[0].0
        );
        assert!(seen[0].0.ends_with("&offset=0&count=100"), "{}", seen[0].0);
        assert_eq!(seen[0].1, "tok-1", "the token of the store, trimmed");
    }

    #[test]
    fn a_401_marks_the_server_signed_out_and_the_next_good_answer_signs_it_in() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let e = list_pull_requests_in(&path, &list_input("team/app"), &Recording::new(401, ""), &s)
            .unwrap_err();
        assert!(e.contains("401") && !e.contains("tok-1"), "{e}");
        assert!(!list_in(&path).unwrap()[0].signed_in);
        list_pull_requests_in(
            &path,
            &list_input("team/app"),
            &Recording::new(200, LIST),
            &s,
        )
        .unwrap();
        assert!(list_in(&path).unwrap()[0].signed_in);
    }

    #[test]
    fn nothing_is_sent_for_an_unknown_server_a_bad_project_or_a_missing_token() {
        let (_d, path) = db();
        let s = store();
        let t = Recording::new(200, LIST);
        let e = list_pull_requests_in(&path, &list_input("team/app"), &t, &s).unwrap_err();
        assert!(e.contains("not added"), "{e}");
        added(&path, &s);
        let e = list_pull_requests_in(&path, &list_input("team/"), &t, &s).unwrap_err();
        assert!(e.contains("project path"), "{e}");
        s.delete(&InstanceUrl::parse("https://h.example").unwrap())
            .unwrap();
        let e = list_pull_requests_in(&path, &list_input("team/app"), &t, &s).unwrap_err();
        assert!(e.contains("no token"), "{e}");
        assert!(t.seen.lock().unwrap().is_empty(), "no request was sent");
    }

    #[test]
    fn another_status_a_bad_answer_and_a_failed_connection_are_plain_errors() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let e = list_pull_requests_in(&path, &list_input("a/b"), &Recording::new(500, ""), &s)
            .unwrap_err();
        assert!(e.contains("500"), "{e}");
        let e = list_pull_requests_in(&path, &list_input("a/b"), &Recording::new(200, "{}"), &s)
            .unwrap_err();
        assert!(e.contains("not a list"), "{e}");
        assert!(
            list_in(&path).unwrap()[0].signed_in,
            "a 500 does not sign the server out"
        );
        struct Down;
        impl Transport for Down {
            fn get(&self, _: &str, token: &str) -> Result<Response, String> {
                let _ = token;
                Err("connection refused".into())
            }
        }
        let e = list_pull_requests_in(&path, &list_input("a/b"), &Down, &s).unwrap_err();
        assert!(
            e.contains("connection refused") && !e.contains("tok-1"),
            "{e}"
        );
    }

    #[test]
    fn the_state_and_the_offset_go_into_the_query() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let t = Recording::new(200, "[]");
        let mut all = list_input("team/app");
        all.open_only = false;
        all.offset = 100;
        list_pull_requests_in(&path, &all, &t, &s).unwrap();
        list_pull_requests_in(&path, &list_input("team/app"), &t, &s).unwrap();
        let seen = t.seen.lock().unwrap();
        assert!(
            !seen[0].0.contains("open%20and"),
            "all states: {}",
            seen[0].0
        );
        assert!(
            seen[0].0.ends_with("&offset=100&count=100"),
            "{}",
            seen[0].0
        );
        assert!(seen[1].0.contains("open%20and"), "open only: {}", seen[1].0);
        assert!(seen[1].0.ends_with("&offset=0&count=100"), "{}", seen[1].0);
    }
}
