//! The remote servers that the person added (O-01, Q86). The page sends a base
//! URL and a token to Rust. Rust checks them with the server, keeps the token
//! in the OS credential store and saves the instance (URL, version, user) in
//! the database. The token never goes back to the page, to the database, to a
//! log or to an error text.

use crate::sessions::{Db, db_path};
use diffy_providers::github_auth::Endpoints;
use diffy_providers::github_pulls::is_github;
use diffy_providers::onedev::{
    Accounts, AddError, CredentialStore, InstanceUrl, ListState, MAX_PAGE_SIZE, Transport,
    UrlError, list_url, number_lookup_url, older_than_tested, pull_request_id, pull_request_target,
    pull_requests_from_json, revision_points, updates_url, user_id,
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
    /// A OneDev server older than the tested version, or with a version that
    /// cannot be read: the list shows a warning (Q17, Q95).
    pub old_version: bool,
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
    let old_version = i.provider == ONEDEV && older_than_tested(&i.version);
    InstanceDto {
        url: i.url,
        provider: i.provider,
        version: i.version,
        user: i.user_name,
        signed_in: i.signed_in,
        plain_http: i.plain_http,
        old_version,
    }
}

/// Open the central database. The GitHub accounts use it too.
pub(crate) fn connect(db: &Path) -> Result<rusqlite::Connection, String> {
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
        .and_then(|url| store.load(&url.key()).ok().flatten());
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
            Some(old) => store.save(&account.instance.key(), old),
            None => store.delete(&account.instance.key()),
        };
        return Err(e.to_string());
    }
    Ok(dto(row))
}

/// Remove an instance and its token. An unknown URL is not an error.
pub fn remove_in(db: &Path, url: &str, store: &dyn CredentialStore) -> Result<(), String> {
    let instance = InstanceUrl::parse(url).map_err(|e| add_message(&AddError::Url(e)))?;
    store
        .delete(&instance.key())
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

/// One authorized request. A 401 marks the server as signed out (Q86) and any
/// other status than 200 is an error; no error text holds the token.
pub(crate) fn get_ok(
    conn: &rusqlite::Connection,
    instance: &InstanceUrl,
    url: &str,
    token: &str,
    transport: &dyn Transport,
) -> Result<String, String> {
    let response = transport
        .get(url, token)
        .map_err(|why| format!("the server could not be used: {why}"))?;
    match response.status {
        200 => Ok(response.body),
        401 => {
            // The person must hear about the 401 also when the mark cannot be
            // saved, so a failed write is not the answer.
            let _ = instances::set_signed_in(conn, instance.as_str(), false);
            Err("the server did not accept the token (401): add a new token".to_owned())
        }
        // OneDev answers 400 for a project that does not exist (a reference to
        // a project that is not found), so the person is told where to look.
        400 => Err(
            "the server answered with the status 400: check the project path (it may not exist)"
                .to_owned(),
        ),
        status => Err(format!("the server answered with the status {status}")),
    }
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
        .load(&instance.key())
        .map_err(|e| add_message(&AddError::Store(e)))?
        .ok_or("the server has no token: add it again in the Servers dialog")?;
    let body = get_ok(&conn, &instance, &url, &token, transport)?;
    let list = pull_requests_from_json(&body, &instance, &input.project)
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

/// The largest number that the page holds exactly (2^53 - 1). A larger one would
/// be shown and sent as another pull request.
const JS_SAFE_NUMBER: u64 = 9_007_199_254_740_991;

/// A pull request address that a person pasted (O-02).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UrlInput {
    pub address: String,
}

/// Which pull request an address names: the server (as it was added), the
/// project and the number. The page uses it as it uses a row of the list.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ParsedPullRequest {
    pub url: String,
    pub project: String,
    pub number: u64,
}

/// Read a pasted pull request address. It sends nothing and reads no token:
/// only the saved servers decide, so an address of a server that was not added
/// is refused here, and no token can go to it.
pub fn parse_url_in(db: &Path, input: &UrlInput) -> Result<ParsedPullRequest, String> {
    let conn = connect(db)?;
    let known: Vec<InstanceUrl> = instances::list(&conn)
        .map_err(|e| e.to_string())?
        .iter()
        .filter_map(|i| InstanceUrl::parse(&i.url).ok())
        .collect();
    let refs: Vec<&InstanceUrl> = known.iter().collect();
    diffy_providers::onedev::parse_pull_request_url(&input.address, &refs)
        // The same checks as the lookup that follows, so an address that the lookup
        // would refuse is refused here with this message, and a number that a
        // JavaScript number cannot hold exactly is not opened as another one.
        .filter(|p| {
            p.number <= JS_SAFE_NUMBER
                && InstanceUrl::parse(&p.instance)
                    .ok()
                    .is_some_and(|i| number_lookup_url(&i, &p.repository, p.number).is_some())
        })
        .map(|p| ParsedPullRequest {
            url: p.instance,
            project: p.repository,
            number: p.number,
        })
        .ok_or_else(|| {
            "this is not the address of a pull request that Diffy can open. A GitHub address looks like https://github.com/owner/repository/pull/5. A OneDev address looks like https://server/team/app/~pulls/5, and the server must be added in Servers first".to_owned()
        })
}

/// List one page of the pull requests of a GitHub repository or of a project
/// on a OneDev server that was added. The URL decides which.
pub fn list_any_in(
    db: &Path,
    input: &ListPullRequests,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<Vec<PullRequestDto>, String> {
    if is_github(&input.url) {
        crate::github_pulls::list_in(db, input, transport, store, &Endpoints::production())
    } else {
        list_pull_requests_in(db, input, transport, store)
    }
}

/// Read a pasted pull request address of GitHub or of a OneDev server that
/// was added. It sends nothing and reads no token.
pub fn parse_any_in(db: &Path, input: &UrlInput) -> Result<ParsedPullRequest, String> {
    match crate::github_pulls::parse_url(&input.address) {
        Some(p) => Ok(p),
        None => parse_url_in(db, input),
    }
}

#[tauri::command]
pub fn parse_pull_request_url(
    db: tauri::State<'_, Db>,
    input: UrlInput,
) -> Result<ParsedPullRequest, String> {
    parse_any_in(&db_path(&db)?, &input)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullRequestRef {
    /// The address of a server that was added.
    pub url: String,
    /// The project path on that server.
    pub project: String,
    /// The number of the pull request, as the person sees it.
    pub number: u64,
}

/// The two commits that a pull request is reviewed between, in the open
/// repository: the merge base of the target head and the head, and the head.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PullRequestRevisions {
    pub base: String,
    pub head: String,
}

/// What the server says about a pull request, with the token that was used.
/// It has no `Debug`, so the token cannot be printed by chance.
pub struct Resolved {
    pub instance: InstanceUrl,
    pub token: String,
    pub pull_request_id: u64,
    /// The target project, only when asked for (`with_user`).
    pub project_id: Option<u64>,
    /// The ID of the signed-in user, only when asked for (`with_user`).
    pub user_id: Option<u64>,
    pub points: diffy_providers::RevisionPoints,
}

/// Ask the server about a pull request: its ID (OneDev's calls take the
/// internal ID, so the number is looked up first) and the head and the target
/// head of its latest update. With `with_user` it also reads the target project
/// and the ID of the signed-in user, which a publication needs (three requests
/// instead of two). The sign-out rules are those of the list.
pub fn resolve_in(
    db: &Path,
    input: &PullRequestRef,
    with_user: bool,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<Resolved, String> {
    let instance = InstanceUrl::parse(&input.url).map_err(|e| add_message(&AddError::Url(e)))?;
    let conn = connect(db)?;
    let known = instances::list(&conn).map_err(|e| e.to_string())?;
    let was_signed_in = known
        .iter()
        .find(|i| i.url == instance.as_str())
        .ok_or("this server was not added: add it in the Servers dialog first")?
        .signed_in;
    let lookup = number_lookup_url(&instance, &input.project, input.number)
        .ok_or("the project path or the number is not valid")?;
    let token = store
        .load(&instance.key())
        .map_err(|e| add_message(&AddError::Store(e)))?
        .ok_or("the server has no token: add it again in the Servers dialog")?;
    let body = get_ok(&conn, &instance, &lookup, &token, transport)?;
    let not_a_list = || "the answer of the server is not a list of pull requests".to_owned();
    let missing = || {
        format!(
            "there is no pull request #{} in {}",
            input.number, input.project
        )
    };
    let (id, project_id) = if with_user {
        let t = pull_request_target(&body, input.number)
            .map_err(|_| not_a_list())?
            .ok_or_else(missing)?;
        (t.id, Some(t.project_id))
    } else {
        let id = pull_request_id(&body, input.number)
            .map_err(|_| not_a_list())?
            .ok_or_else(missing)?;
        (id, None)
    };
    let body = get_ok(
        &conn,
        &instance,
        &updates_url(&instance, id),
        &token,
        transport,
    )?;
    let points = revision_points(&body)
        .map_err(|_| "the pull request has no update that Diffy can read".to_owned())?;
    let user_id = if with_user {
        let body = get_ok(
            &conn,
            &instance,
            &instance.api_path("users/me"),
            &token,
            transport,
        )?;
        Some(user_id(&body).map_err(|_| "the answer of the server has no user ID".to_owned())?)
    } else {
        None
    };
    if !was_signed_in {
        instances::set_signed_in(&conn, instance.as_str(), true).map_err(|e| e.to_string())?;
    }
    Ok(Resolved {
        instance,
        token,
        pull_request_id: id,
        project_id,
        user_id,
        points,
    })
}

/// Ask the server for the head and the target head of the latest update of a
/// pull request (two requests).
pub fn pull_request_points_in(
    db: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<diffy_providers::RevisionPoints, String> {
    resolve_in(db, input, false, transport, store).map(|r| r.points)
}

/// The comparison of a pull request in the open repository, from GitHub or
/// from a OneDev server that was added. The URL decides which.
pub fn revisions_of(
    db: &Path,
    root: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<PullRequestRevisions, String> {
    if is_github(&input.url) {
        crate::github_pulls::revisions_in(
            db,
            root,
            input,
            transport,
            store,
            &Endpoints::production(),
        )
    } else {
        let points = pull_request_points_in(db, input, transport, store)?;
        revisions_in_repo(root, &points.head, &points.target_head, "target", None)
    }
}

/// A full commit id: 40 hex digits (SHA-1) or 64 (SHA-256).
pub(crate) fn is_full_commit_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Turn the two points of a pull request into the comparison of the open
/// repository: the merge base of the target head and the head, and the head.
/// A commit that the repository does not have is said in words, with what to
/// do: Diffy never writes to a repository, so the person fetches it.
/// `target_name` is the word of the provider for the target head: `target`
/// for OneDev, `base` for GitHub. `fetch_hint` is a command that the text
/// names, for example the one that fetches the head of a GitHub pull request.
///
/// OneDev compares against its own comparison base (`getComparisonBase`). It
/// is the same commit as this merge base for a plain pull request, for one
/// whose target branch was merged into the source, and for a rebased one. It
/// can differ when OneDev builds a helper merge commit, or when the original
/// base of the pull request is a descendant of the merge base.
pub fn revisions_in_repo(
    root: &Path,
    head: &str,
    target_head: &str,
    target_name: &str,
    fetch_hint: Option<&str>,
) -> Result<PullRequestRevisions, String> {
    // `resolve_commit` reads any revision: a name, `HEAD`, a short id. The
    // server must give full commit ids, or a bad value could name another commit.
    for id in [head, target_head] {
        if !is_full_commit_id(id) {
            return Err(format!(
                "the server gave a commit id that Diffy cannot read: {}",
                id.chars().take(80).collect::<String>()
            ));
        }
    }
    let repo = diffy_git::Repo::discover(root).map_err(|e| e.to_string())?;
    let how = fetch_hint.map_or_else(String::new, |h| format!(", for example with `{h}`"));
    let missing = |what: &str, id: &str| {
        format!(
            "the {what} commit {id} of the pull request is not in the open repository: fetch it first{how} (Diffy never writes to a repository)"
        )
    };
    let head_id = repo
        .resolve_commit(head)
        .map_err(|_| missing("head", head))?;
    let target_id = repo
        .resolve_commit(target_head)
        .map_err(|_| missing(target_name, target_head))?;
    let base = repo
        .merge_base(&head_id, &target_id)
        .map_err(|e| e.to_string())?;
    Ok(PullRequestRevisions {
        base,
        head: head_id,
    })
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
pub async fn list_pull_requests(
    db: tauri::State<'_, Db>,
    input: ListPullRequests,
) -> Result<Vec<PullRequestDto>, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = KeyringStore::native().map_err(|e| add_message(&AddError::Store(e)))?;
        list_any_in(&path, &input, &UreqTransport::new(), &store)
    })
    .await
    .map_err(|_| "the list stopped".to_owned())?
}

// The server and the repository are both read on a blocking thread.
#[tauri::command]
pub async fn pull_request_revisions(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: PullRequestRef,
) -> Result<PullRequestRevisions, String> {
    use tauri::Manager;
    let path = db_path(&db)?;
    let root =
        crate::revisions::root_of(&app.state::<crate::ipc::Repository>().0).map_err(|_| {
            "no repository is open: open the repository that holds the pull request first"
                .to_owned()
        })?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = KeyringStore::native().map_err(|e| add_message(&AddError::Store(e)))?;
        revisions_of(&path, &root, &input, &UreqTransport::new(), &store)
    })
    .await
    .map_err(|_| "the lookup stopped".to_owned())?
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
                Ok(Response::new(200, "\"17.2.4\""))
            } else {
                Ok(Response::new(self.me_status, r#"{"id":1,"name":"ada"}"#))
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

    fn save_instance(path: &std::path::Path, url: &str, signed_in: bool) {
        let conn = diffy_storage::open(path).unwrap();
        instances::save(
            &conn,
            &Instance {
                url: url.into(),
                provider: "onedev".into(),
                version: "17.2.4".into(),
                user_name: "ada".into(),
                signed_in,
                plain_http: false,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_pasted_address_names_the_server_the_project_and_the_number() {
        let (_d, path) = db();
        save_instance(&path, "https://h.example", true);
        let p = |a: &str| parse_url_in(&path, &UrlInput { address: a.into() });
        assert_eq!(
            p("  https://H.example/team/app/~pulls/12  ").unwrap(),
            ParsedPullRequest {
                url: "https://h.example".into(),
                project: "team/app".into(),
                number: 12
            },
            "case of the host, spaces around"
        );
        // The largest number that a JavaScript number holds exactly is accepted.
        assert_eq!(
            p("https://h.example/team/app/~pulls/9007199254740991")
                .unwrap()
                .number,
            9_007_199_254_740_991
        );
        // A signed-out server is still a server that was added: the address is read
        // here and the list or the open call says that the token is refused.
        save_instance(&path, "https://old.example", false);
        assert!(p("https://old.example/a/~pulls/1").is_ok());
    }

    #[test]
    fn an_address_of_a_server_that_was_not_added_is_refused_and_no_token_is_read() {
        let (_d, path) = db();
        save_instance(&path, "https://h.example", true);
        let p = |a: &str| parse_url_in(&path, &UrlInput { address: a.into() });
        for bad in [
            "https://evil.example/team/app/~pulls/12",
            "https://h.example.evil.example/team/app/~pulls/12",
            "https://h.example/team/app/~pulls/12/changes",
            "https://h.example/team/app/~pulls/0",
            "https://h.example/~pulls/12",
            "https://h.example/../x/~pulls/1",
            "https://h.example/team/app/~pulls/9007199254740992",
            "https://h.example/team/app/~pulls/9223372036854775808",
            "https://h.example/-team/app/~pulls/1",
            "https://h.example/team/app./~pulls/1",
            "not an address",
            "",
        ] {
            let e = p(bad).unwrap_err();
            assert!(
                e.starts_with("this is not the address of a pull request that Diffy can open.")
                    && e.contains("added in Servers first"),
                "{bad}: {e}"
            );
        }
    }

    #[test]
    fn the_list_marks_a_onedev_server_older_than_the_tested_version() {
        let (_d, path) = db();
        let conn = diffy_storage::open(&path).unwrap();
        for (url, provider, version) in [
            ("https://old.example", "onedev", "11.0.0"),
            ("https://new.example", "onedev", "17.2.4"),
            ("https://odd.example", "onedev", "unknown"),
            ("https://other.example", "github", ""),
        ] {
            instances::save(
                &conn,
                &Instance {
                    url: url.into(),
                    provider: provider.into(),
                    version: version.into(),
                    user_name: "ada".into(),
                    signed_in: true,
                    plain_http: false,
                },
            )
            .unwrap();
        }
        let old: Vec<(String, bool)> = list_in(&path)
            .unwrap()
            .into_iter()
            .map(|i| (i.url, i.old_version))
            .collect();
        assert_eq!(
            old,
            vec![
                ("https://new.example".to_owned(), false),
                ("https://odd.example".to_owned(), true),
                ("https://old.example".to_owned(), true),
                ("https://other.example".to_owned(), false),
            ]
        );
    }

    #[test]
    fn the_page_names_the_same_tested_version() {
        let page = include_str!("../ui/src/servers.ts");
        let line = format!(
            "export const TESTED_ONEDEV_VERSION = \"{}\";",
            diffy_providers::onedev::TESTED_VERSION
        );
        assert!(page.contains(&line), "servers.ts must have: {line}");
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
        assert_eq!(
            s.load(&key.key()).unwrap().as_deref(),
            Some("tok-1"),
            "trimmed"
        );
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
        assert_eq!(s.load(&key.key()).unwrap(), None);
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
        assert_eq!(s.load(&key.key()).unwrap(), None);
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
        assert_eq!(s.load(&key.key()).unwrap(), None, "no token without a row");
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
            s.load(&key.key()).unwrap().as_deref(),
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
            Ok(Response::new(self.status, self.body.clone()))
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
        s.delete(&InstanceUrl::parse("https://h.example").unwrap().key())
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

    /// A server with two answers: the lookup of a number and the updates.
    struct Routing {
        lookup: (u16, String),
        updates: (u16, String),
        seen: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl Routing {
        fn ok() -> Self {
            Self {
                lookup: (
                    200,
                    r#"[{"id":74,"number":5,"status":"OPEN","title":"T"}]"#.into(),
                ),
                updates: (
                    200,
                    r#"[{"id":1,"headCommitHash":"h1","targetHeadCommitHash":"t1"},
                        {"id":2,"headCommitHash":"h2","targetHeadCommitHash":"t2"}]"#
                        .into(),
                ),
                seen: Default::default(),
            }
        }
    }

    impl Transport for Routing {
        fn get(&self, url: &str, token: &str) -> Result<Response, String> {
            self.seen.lock().unwrap().push((url.into(), token.into()));
            let (status, body) = if url.ends_with("/updates") {
                self.updates.clone()
            } else {
                self.lookup.clone()
            };
            Ok(Response::new(status, body))
        }
    }

    fn pr_ref(project: &str, number: u64) -> PullRequestRef {
        PullRequestRef {
            url: "https://H.example/".into(),
            project: project.into(),
            number,
        }
    }

    #[test]
    fn a_number_is_looked_up_to_an_id_and_the_latest_update_gives_the_points() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let t = Routing::ok();
        let points = pull_request_points_in(&path, &pr_ref("team/app", 5), &t, &s).unwrap();
        assert_eq!(
            (points.head.as_str(), points.target_head.as_str()),
            ("h2", "t2")
        );
        let seen = t.seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "the lookup and the updates");
        assert!(
            seen[0].0.contains("~api/pulls?query=") && seen[0].0.contains("%235"),
            "{}",
            seen[0].0
        );
        assert_eq!(seen[1].0, "https://h.example/~api/pulls/74/updates");
        assert!(
            seen.iter().all(|(_, token)| token == "tok-1"),
            "the stored token on both"
        );
    }

    #[test]
    fn a_missing_pull_request_a_bad_input_or_a_401_are_plain_errors() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        // No pull request with that number.
        let t = Routing::ok();
        let e = pull_request_points_in(&path, &pr_ref("team/app", 9), &t, &s).unwrap_err();
        assert!(e.contains("no pull request #9"), "{e}");
        assert_eq!(
            t.seen.lock().unwrap().len(),
            1,
            "no updates call without an ID"
        );
        // A project path that is not plain, and the number 0: nothing is sent.
        let t = Routing::ok();
        assert!(pull_request_points_in(&path, &pr_ref("team/", 5), &t, &s).is_err());
        assert!(pull_request_points_in(&path, &pr_ref("team/app", 0), &t, &s).is_err());
        assert!(t.seen.lock().unwrap().is_empty());
        // A 401 on the second request signs the server out, with no token in the text.
        let mut t = Routing::ok();
        t.updates = (401, String::new());
        let e = pull_request_points_in(&path, &pr_ref("team/app", 5), &t, &s).unwrap_err();
        assert!(e.contains("401") && !e.contains("tok-1"), "{e}");
        assert!(!list_in(&path).unwrap()[0].signed_in);
        // A good answer signs it in again; a pull request with no update is an error.
        let mut t = Routing::ok();
        t.updates = (200, "[]".into());
        let e = pull_request_points_in(&path, &pr_ref("team/app", 5), &t, &s).unwrap_err();
        assert!(e.contains("no update"), "{e}");
        assert!(
            !list_in(&path).unwrap()[0].signed_in,
            "an error does not sign in"
        );
        pull_request_points_in(&path, &pr_ref("team/app", 5), &Routing::ok(), &s).unwrap();
        assert!(list_in(&path).unwrap()[0].signed_in);
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn the_points_become_the_merge_base_and_the_head_of_the_open_repository() {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "root"]);
        let root = git(d.path(), &["rev-parse", "HEAD"]);
        git(d.path(), &["checkout", "-q", "-b", "topic"]);
        std::fs::write(d.path().join("t.txt"), "topic\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "topic"]);
        let head = git(d.path(), &["rev-parse", "HEAD"]);
        git(d.path(), &["checkout", "-q", "main"]);
        std::fs::write(d.path().join("m.txt"), "main\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "main"]);
        let target = git(d.path(), &["rev-parse", "HEAD"]);
        let r = revisions_in_repo(d.path(), &head, &target, "target", None).unwrap();
        assert_eq!(
            r,
            PullRequestRevisions {
                base: root,
                head: head.clone()
            }
        );
        // A commit that the repository does not have says what to do.
        let gone = "0123456789abcdef0123456789abcdef01234567";
        let e = revisions_in_repo(d.path(), gone, &target, "target", None).unwrap_err();
        assert!(
            e.contains("head commit") && e.contains("fetch it first"),
            "{e}"
        );
        let e = revisions_in_repo(d.path(), &head, gone, "target", None).unwrap_err();
        assert!(
            e.contains("target commit") && e.contains("fetch it first"),
            "{e}"
        );
    }

    /// OneDev on `get` and GitHub on `get_with_headers`. It records which one
    /// each request used.
    struct Both {
        seen: std::sync::Mutex<Vec<String>>,
    }

    impl Transport for Both {
        fn get(&self, url: &str, _: &str) -> Result<Response, String> {
            self.seen.lock().unwrap().push(format!("onedev {url}"));
            Ok(Response::new(200, LIST))
        }

        fn get_with_headers(
            &self,
            url: &str,
            _: &str,
            _: &[(&str, &str)],
        ) -> Result<Response, String> {
            self.seen.lock().unwrap().push(format!("github {url}"));
            Ok(Response::new(
                200,
                r#"[{"number":3,"title":"G","state":"open"}]"#,
            ))
        }
    }

    #[test]
    fn a_github_url_goes_to_github_and_an_instance_url_to_onedev() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        crate::github_pulls::tests::signed_in(&path, &s);
        let t = Both {
            seen: Default::default(),
        };
        let github = ListPullRequests {
            url: "https://github.com".into(),
            project: "o/r".into(),
            open_only: false,
            offset: 0,
        };
        let numbers = |l: Vec<PullRequestDto>| l.iter().map(|p| p.number).collect::<Vec<_>>();
        assert_eq!(numbers(list_any_in(&path, &github, &t, &s).unwrap()), [3]);
        assert_eq!(
            numbers(list_any_in(&path, &list_input("team/app"), &t, &s).unwrap()),
            [5, 4]
        );
        let seen = t.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert!(
            seen[0].starts_with("github https://api.github.com/repos/o/r/pulls?"),
            "{seen:?}"
        );
        assert!(
            seen[1].starts_with("onedev https://h.example/~api/"),
            "{seen:?}"
        );
        // A pasted address: GitHub with no server added, OneDev for a server
        // that was added. It sends nothing.
        let p = |a: &str| parse_any_in(&path, &UrlInput { address: a.into() });
        assert_eq!(
            p("https://github.com/O/R/pull/8/files").unwrap(),
            ParsedPullRequest {
                url: "https://github.com".into(),
                project: "o/r".into(),
                number: 8
            }
        );
        assert_eq!(
            p("https://h.example/team/app/~pulls/12").unwrap().url,
            "https://h.example"
        );
        for bad in [
            "https://github.com/o/r/pull/0",
            "https://evil.example/o/r/pull/1",
        ] {
            let e = p(bad).unwrap_err();
            assert!(
                e.contains("https://github.com/owner/repository/pull/5")
                    && e.contains("https://server/team/app/~pulls/5"),
                "{e}"
            );
        }
        assert_eq!(t.seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_missing_commit_names_the_given_fetch_hint() {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "root"]);
        let full = git(d.path(), &["rev-parse", "HEAD"]);
        let gone = "0123456789abcdef0123456789abcdef01234567";
        let hint = "git fetch <github remote> pull/7/head";
        let e = revisions_in_repo(d.path(), gone, &full, "target", Some(hint)).unwrap_err();
        assert!(
            e.contains("head commit") && e.contains(hint) && e.contains("never writes"),
            "{e}"
        );
        let e = revisions_in_repo(d.path(), &full, gone, "target", Some(hint)).unwrap_err();
        assert!(e.contains("target commit") && e.contains(hint), "{e}");
        // With no hint, the text names no command.
        let e = revisions_in_repo(d.path(), gone, &full, "target", None).unwrap_err();
        assert!(
            !e.contains("git fetch") && e.contains("fetch it first"),
            "{e}"
        );
    }

    #[test]
    fn only_a_full_commit_id_from_the_server_is_used() {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(d.path().join("a.txt"), "one\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "root"]);
        let full = git(d.path(), &["rev-parse", "HEAD"]);
        // A name, `HEAD`, a short id and text from the server are not read as a revision.
        for bad in [
            "HEAD",
            "main",
            &full[..12],
            "",
            "zz",
            &format!("{full}x"),
            ":/root",
        ] {
            let e = revisions_in_repo(d.path(), bad, &full, "target", None).unwrap_err();
            assert!(e.contains("cannot read"), "{bad:?}: {e}");
            let e = revisions_in_repo(d.path(), &full, bad, "target", None).unwrap_err();
            assert!(e.contains("cannot read"), "{bad:?}: {e}");
        }
        assert!(revisions_in_repo(d.path(), &full, &full, "target", None).is_ok());
        // The upper case of a full id is still a full id.
        assert!(is_full_commit_id(&full.to_uppercase()));
        assert!(is_full_commit_id(&"a".repeat(64)) && !is_full_commit_id(&"a".repeat(41)));
    }

    #[test]
    fn a_400_on_the_lookup_says_to_check_the_project_path() {
        let (_d, path) = db();
        let s = store();
        added(&path, &s);
        let mut t = Routing::ok();
        t.lookup = (400, String::new());
        let e = pull_request_points_in(&path, &pr_ref("no/such", 5), &t, &s).unwrap_err();
        assert!(e.contains("400") && e.contains("project path"), "{e}");
        assert!(
            list_in(&path).unwrap()[0].signed_in,
            "a 400 does not sign the server out"
        );
    }
}
