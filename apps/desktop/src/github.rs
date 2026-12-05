//! GitHub sign-in with the OAuth device flow, and the GitHub accounts (G-01).
//!
//! The page asks Rust to start a sign-in and gets the user code and the
//! address to type it at. The device code stays in Rust. Rust then polls
//! GitHub until the person authorizes Diffy, the codes expire or the person
//! cancels. The token goes only to the OS credential store, under
//! `github:<user id>`. It never goes to the page, to the database, to a log or
//! to an error text. The database keeps the user ID, the login, whether the
//! account is signed in and which account is selected.
//!
//! This module logs nothing: the app has no logging framework, and a print
//! could leak a token.

use crate::sessions::{Db, db_path};
use diffy_providers::credentials::{CredentialKey, CredentialStore, StoreError};
use diffy_providers::github_auth::{
    AuthError, DeviceCode, Endpoints, GithubUser, Poll, Step, api_headers, code_request,
    parse_device_code, parse_user, token_request,
};
use diffy_providers::transport::Transport;
use diffy_remote::{KeyringStore, UreqTransport};
use diffy_storage::github_accounts::{self, GithubAccount};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// The longest single sleep while the flow waits, so a cancel is seen fast.
const SLICE: Duration = Duration::from_millis(250);

/// The answer of a cancelled sign-in. The page knows that it cancelled.
pub const CANCELLED: &str = "the sign-in was cancelled. Nothing was stored";

const STORE_MISSING: &str = "the credential store of this system is not available, so Diffy cannot keep a GitHub token. Nothing was stored";

const STORE_NO_REMOVE: &str = "the credential store of this system is not available, so Diffy cannot remove the GitHub token. The account stays";

/// What the page shows to start a sign-in. It has no device code.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct StartDto {
    /// The number of this sign-in. Finish and cancel take it back.
    pub sign_in: u64,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
}

/// One GitHub account, as the page shows it. It has no token.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct AccountDto {
    pub user_id: u64,
    pub login: String,
    pub signed_in: bool,
    pub selected: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountRef {
    pub user_id: u64,
}

fn dto(a: GithubAccount) -> AccountDto {
    AccountDto {
        user_id: a.user_id,
        login: a.login,
        signed_in: a.signed_in,
        selected: a.selected,
    }
}

/// The sign-ins of this app. Each start gets its own number. The page gets
/// it with the user code and gives it back to finish or cancel that sign-in,
/// so an answer is always about one sign-in and never about another one.
#[derive(Default)]
pub struct SignIn {
    /// The lock also makes a cancel and the save of a token wait for each
    /// other: a cancel comes before the last check, and nothing is kept, or
    /// after the save, and it says so.
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// The last number that was given.
    last: u64,
    /// The sign-in that is running. A new start replaces it, and its poll
    /// loop then stops.
    live: Option<Flow>,
    /// The number of the last sign-in whose token and account were saved.
    saved: Option<u64>,
    /// The last sign-in that stopped with an error that is not `CANCELLED`,
    /// and that error. A cancel of that sign-in gives the error back, so the
    /// page shows it even when it dropped the finish answer.
    failed: Option<(u64, String)>,
}

/// No `Debug`: the device code must not be printed by chance.
struct Flow {
    id: u64,
    /// `None` until GitHub gives the codes.
    code: Option<DeviceCode>,
    started: Duration,
}

impl SignIn {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_live(&self, id: u64) -> bool {
        self.lock().live.as_ref().is_some_and(|f| f.id == id)
    }

    /// Forget the sign-in `id` if it is still the one that runs.
    fn clear(&self, id: u64) {
        let mut inner = self.lock();
        if inner.live.as_ref().is_some_and(|f| f.id == id) {
            inner.live = None;
        }
    }

    /// End the finish of the sign-in `id`: forget it, and note its error for
    /// a cancel, in one lock.
    fn end(&self, id: u64, result: &Result<AccountDto, String>) {
        let mut inner = self.lock();
        if inner.live.as_ref().is_some_and(|f| f.id == id) {
            inner.live = None;
        }
        note_failure(&mut inner, id, result);
    }

    #[cfg(test)]
    fn live_user_code(&self) -> Option<String> {
        self.lock()
            .live
            .as_ref()
            .and_then(|f| f.code.as_ref().map(|c| c.user_code.clone()))
    }
}

/// The time, so a test can run the flow without waiting.
pub trait Clock {
    /// The time since a fixed start.
    fn now(&self) -> Duration;
    fn sleep(&self, d: Duration);
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

use crate::remote::connect;

fn store_message(_: StoreError) -> String {
    STORE_MISSING.to_owned()
}

/// The text for the person. It names no token and no device code.
fn auth_message(e: AuthError) -> String {
    match e {
        AuthError::Expired => "the code expired before you authorized Diffy: sign in again".into(),
        AuthError::Denied => "you did not authorize Diffy on GitHub. Nothing was stored".into(),
        AuthError::Disabled => "the device flow is off for the Diffy app on GitHub".into(),
        AuthError::Rejected(code) => format!("GitHub refused the sign-in ({code})"),
        AuthError::Server(status) => format!("GitHub answered with the status {status}"),
        AuthError::Unavailable(why) => format!("the answer of GitHub could not be read: {why}"),
    }
}

fn unreachable(why: String) -> String {
    format!("GitHub could not be reached: {why}")
}

/// Ask GitHub for a user code. A sign-in that still runs stops. The
/// credential store is checked first: with no store, no request is sent.
pub fn start_in(
    state: &SignIn,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    clock: &dyn Clock,
    endpoints: &Endpoints,
) -> Result<StartDto, String> {
    // User ID 0 is no GitHub account, so this reads an entry that does not
    // exist. It fails when the store is locked or missing.
    store
        .load(&CredentialKey::github(0))
        .map_err(store_message)?;
    let id = {
        let mut inner = state.lock();
        inner.last += 1;
        let id = inner.last;
        inner.live = Some(Flow {
            id,
            code: None,
            started: clock.now(),
        });
        id
    };
    let answer = transport
        .post_form(&endpoints.device_code_url(), &code_request())
        .map_err(unreachable)
        .and_then(|r| parse_device_code(r.status, &r.body).map_err(auth_message));
    let code = match answer {
        Ok(code) => code,
        Err(e) => {
            state.clear(id);
            return Err(e);
        }
    };
    let out = StartDto {
        sign_in: id,
        user_code: code.user_code.clone(),
        verification_uri: code.verification_uri.clone(),
        expires_in: code.expires_in,
    };
    let mut inner = state.lock();
    match inner.live.as_mut() {
        Some(flow) if flow.id == id => {
            flow.code = Some(code);
            flow.started = clock.now();
            Ok(out)
        }
        // A cancel or another start came while GitHub answered.
        _ => Err(CANCELLED.to_owned()),
    }
}

/// What a cancel did. It speaks only about the sign-in that the page named.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CancelDto {
    /// `stopped`: the sign-in stopped before a save, and nothing was stored.
    /// `signed_in`: the sign-in had already finished, so the account is
    /// saved and selected. `failed`: the sign-in had already stopped with
    /// `error`, which can name an entry that still holds the token.
    /// `unknown`: no sign-in has this number now, so the cancel says nothing.
    pub outcome: &'static str,
    /// The finish error, only for `failed`. It has no token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl CancelDto {
    fn new(outcome: &'static str) -> Self {
        Self {
            outcome,
            error: None,
        }
    }
    pub fn stopped() -> Self {
        Self::new("stopped")
    }
    pub fn signed_in() -> Self {
        Self::new("signed_in")
    }
    pub fn failed(error: String) -> Self {
        Self {
            outcome: "failed",
            error: Some(error),
        }
    }
    pub fn unknown() -> Self {
        Self::new("unknown")
    }
}

/// The number of one sign-in, from the page.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignInRef {
    pub sign_in: u64,
}

/// Stop the sign-in `id`. Its poll loop stops within one slice. It waits
/// while a token is being saved, then says what happened to this sign-in.
pub fn cancel_in(state: &SignIn, id: u64) -> CancelDto {
    let mut inner = state.lock();
    if inner.live.as_ref().is_some_and(|f| f.id == id) {
        inner.live = None;
        CancelDto::stopped()
    } else if inner.saved == Some(id) {
        CancelDto::signed_in()
    } else if let Some((_, error)) = inner.failed.as_ref().filter(|(f, _)| *f == id) {
        CancelDto::failed(error.clone())
    } else {
        CancelDto::unknown()
    }
}

/// Wait until `at`, in slices. `false` when the sign-in was cancelled.
fn wait_until(state: &SignIn, id: u64, clock: &dyn Clock, at: Duration) -> bool {
    loop {
        if !state.is_live(id) {
            return false;
        }
        let now = clock.now();
        if now >= at {
            return true;
        }
        clock.sleep((at - now).min(SLICE));
    }
}

/// Poll until the person authorizes Diffy, then keep the token and select the
/// account. A cancel at any time before the save stores nothing.
pub fn finish_in(
    db: &Path,
    state: &SignIn,
    id: u64,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    clock: &dyn Clock,
    endpoints: &Endpoints,
) -> Result<AccountDto, String> {
    let (code, mut poll) = {
        let inner = state.lock();
        let (code, started) = inner
            .live
            .as_ref()
            .filter(|f| f.id == id)
            .and_then(|f| f.code.clone().map(|c| (c, f.started)))
            .ok_or("no sign-in is waiting: press Sign in to GitHub again")?;
        let poll = Poll::new(started, code.expires_in, code.interval);
        (code, poll)
    };
    // Each early return below ends the flow, so the state is cleared after.
    let result = (|| {
        let token = loop {
            if !wait_until(state, id, clock, poll.next_at()) {
                return Err(CANCELLED.to_owned());
            }
            if poll.expired(clock.now()) {
                return Err(auth_message(AuthError::Expired));
            }
            let r = transport
                .post_form(&endpoints.token_url(), &token_request(code.device_code()))
                .map_err(unreachable)?;
            match poll.answer(clock.now(), r.status, &r.body) {
                Step::Wait => {}
                Step::Token(t) => break t,
                Step::Stop(e) => return Err(auth_message(e)),
            }
        };
        let user = who(transport, token.secret(), endpoints)?;
        // Hold the lock from the check to the end of the save: a cancel then
        // comes before the check (nothing is kept) or after the save.
        save(&mut state.lock(), id, db, store, &user, token.secret())
    })();
    state.end(id, &result);
    result
}

/// The save step of the sign-in `id`. The caller holds the lock of the
/// sign-in state for the whole step.
fn save(
    inner: &mut Inner,
    id: u64,
    db: &Path,
    store: &dyn CredentialStore,
    user: &Result<GithubUser, u16>,
    token: &str,
) -> Result<AccountDto, String> {
    // Authorized, but the person cancelled meanwhile: keep nothing.
    if !inner.live.as_ref().is_some_and(|f| f.id == id) {
        return Err(CANCELLED.to_owned());
    }
    let kept = keep(db, store, user, token);
    if kept.is_ok() {
        inner.saved = Some(id);
    }
    // Note a failed save in this lock: a cancel that waits for the save
    // must see it before the finish ends.
    note_failure(inner, id, &kept);
    inner.live = None;
    kept
}

/// Keep the error of the sign-in `id` for a cancel. A cancelled sign-in has
/// nothing to add.
fn note_failure(inner: &mut Inner, id: u64, result: &Result<AccountDto, String>) {
    if let Err(e) = result
        && e != CANCELLED
    {
        inner.failed = Some((id, e.clone()));
    }
}

/// The user of a token: `GET /user`.
fn who(
    transport: &dyn Transport,
    token: &str,
    endpoints: &Endpoints,
) -> Result<Result<GithubUser, u16>, String> {
    let r = transport
        .get_with_headers(&endpoints.user_url(), token, &api_headers())
        .map_err(unreachable)?;
    if r.status != 200 {
        return Ok(Err(r.status));
    }
    parse_user(&r.body)
        .map(Ok)
        .map_err(|_| "the answer of GitHub has no user".to_owned())
}

/// Keep the token in the store and the account in the database. If the
/// database fails, the store is put back as it was.
fn keep(
    db: &Path,
    store: &dyn CredentialStore,
    user: &Result<GithubUser, u16>,
    token: &str,
) -> Result<AccountDto, String> {
    let user = match user {
        Ok(u) => u,
        Err(status) => {
            return Err(format!(
                "GitHub did not give the user of the new token (status {status}). Nothing was stored"
            ));
        }
    };
    // Open the database first: a failure here has no side effect.
    let mut conn = connect(db)?;
    let key = CredentialKey::github(user.id);
    let previous = store.load(&key).map_err(store_message)?;
    store.save(&key, token).map_err(store_message)?;
    let saved = github_accounts::sign_in(&mut conn, user.id, &user.login)
        .and_then(|()| github_accounts::get(&conn, user.id));
    match saved {
        Ok(Some(row)) => Ok(dto(row)),
        Ok(None) | Err(_) => {
            let undone = match &previous {
                Some(old) => store.save(&key, old),
                None => store.delete(&key),
            };
            match undone {
                Ok(()) => Err(
                    "the account could not be saved in the database. Nothing was stored".to_owned(),
                ),
                Err(_) => Err(format!(
                    "the account could not be saved in the database, and the credential store did not take back the new token. The entry {} can hold it: sign in again, or delete the entry in the credential store",
                    key.as_str()
                )),
            }
        }
    }
}

pub fn list_in(db: &Path) -> Result<Vec<AccountDto>, String> {
    Ok(github_accounts::list(&connect(db)?)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(dto)
        .collect())
}

const UNKNOWN: &str = "this GitHub account is not signed in: sign in to GitHub first";

/// Select an account. The other accounts stay signed in.
pub fn select_in(db: &Path, input: &AccountRef) -> Result<Vec<AccountDto>, String> {
    let mut conn = connect(db)?;
    if !github_accounts::select(&mut conn, input.user_id).map_err(|e| e.to_string())? {
        return Err(UNKNOWN.to_owned());
    }
    list_in(db)
}

/// Remove an account and its token.
pub fn remove_in(
    db: &Path,
    input: &AccountRef,
    store: &dyn CredentialStore,
) -> Result<Vec<AccountDto>, String> {
    let conn = connect(db)?;
    store
        .delete(&CredentialKey::github(input.user_id))
        .map_err(|_| STORE_NO_REMOVE.to_owned())?;
    github_accounts::delete(&conn, input.user_id).map_err(|e| e.to_string())?;
    list_in(db)
}

/// Ask GitHub whether the token of an account still works. A 401, or no
/// token in the store, marks the account as signed out: the person must sign
/// in again. An answer that works signs it in and keeps the login of today.
pub fn check_in(
    db: &Path,
    input: &AccountRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<AccountDto, String> {
    let conn = connect(db)?;
    let account = github_accounts::get(&conn, input.user_id)
        .map_err(|e| e.to_string())?
        .ok_or(UNKNOWN)?;
    let mark = |login: &str, signed_in: bool| -> Result<AccountDto, String> {
        github_accounts::set_status(&conn, input.user_id, login, signed_in)
            .and_then(|()| github_accounts::get(&conn, input.user_id))
            .map_err(|e| e.to_string())?
            .map(dto)
            .ok_or_else(|| UNKNOWN.to_owned())
    };
    let Some(token) = store
        .load(&CredentialKey::github(input.user_id))
        .map_err(store_message)?
    else {
        return mark(&account.login, false);
    };
    match who(transport, &token, endpoints)? {
        Ok(user) if user.id == input.user_id => mark(&user.login, true),
        Ok(_) => Err("the token in the store belongs to another GitHub user: sign in again".into()),
        Err(401) => mark(&account.login, false),
        Err(status) => Err(format!("GitHub answered with the status {status}")),
    }
}

fn native_store() -> Result<KeyringStore, String> {
    KeyringStore::native().map_err(store_message)
}

// A network call and the credential store can block, so each runs on a
// thread for blocking work, as in remote.rs.
#[tauri::command]
pub async fn start_github_sign_in(app: tauri::AppHandle) -> Result<StartDto, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || {
        let store = native_store()?;
        start_in(
            &app.state::<SignIn>(),
            &UreqTransport::new(),
            &store,
            &SystemClock,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the sign-in stopped".to_owned())?
}

#[tauri::command]
pub async fn finish_github_sign_in(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: SignInRef,
) -> Result<AccountDto, String> {
    use tauri::Manager;
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let store = native_store()?;
        finish_in(
            &path,
            &app.state::<SignIn>(),
            input.sign_in,
            &UreqTransport::new(),
            &store,
            &SystemClock,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the sign-in stopped".to_owned())?
}

// A cancel waits while a token is being saved, so it runs on a blocking thread.
#[tauri::command]
pub async fn cancel_github_sign_in(
    app: tauri::AppHandle,
    input: SignInRef,
) -> Result<CancelDto, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || cancel_in(&app.state::<SignIn>(), input.sign_in))
        .await
        .map_err(|_| "the cancel stopped".to_owned())
}

#[tauri::command]
pub fn list_github_accounts(db: tauri::State<'_, Db>) -> Result<Vec<AccountDto>, String> {
    list_in(&db_path(&db)?)
}

#[tauri::command]
pub fn select_github_account(
    db: tauri::State<'_, Db>,
    input: AccountRef,
) -> Result<Vec<AccountDto>, String> {
    select_in(&db_path(&db)?, &input)
}

#[tauri::command]
pub async fn remove_github_account(
    db: tauri::State<'_, Db>,
    input: AccountRef,
) -> Result<Vec<AccountDto>, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || remove_in(&path, &input, &native_store()?))
        .await
        .map_err(|_| "the removal stopped".to_owned())?
}

#[tauri::command]
pub async fn check_github_account(
    db: tauri::State<'_, Db>,
    input: AccountRef,
) -> Result<AccountDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        check_in(
            &path,
            &input,
            &UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the check stopped".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_providers::transport::Response;
    use std::collections::VecDeque;
    use std::sync::Arc;

    const TOKEN: &str = "gho_fake_token_for_tests";
    const DEVICE: &str = "dc_fake_device_code";
    const PENDING: &str = r#"{"error":"authorization_pending"}"#;

    fn code_body(user_code: &str) -> String {
        format!(
            r#"{{"device_code":"{DEVICE}","user_code":"{user_code}","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}}"#
        )
    }

    fn token_body(token: &str) -> String {
        format!(r#"{{"access_token":"{token}","token_type":"bearer","scope":"repo"}}"#)
    }

    /// The token and the headers of one GET.
    type Get = (String, Vec<(String, String)>);

    /// GitHub as a script: the code answer, then one answer per poll (the
    /// last one repeats), then the user answer.
    struct Fake {
        codes: Mutex<VecDeque<String>>,
        polls: Mutex<VecDeque<(u16, String)>>,
        user: (u16, String),
        calls: Mutex<Vec<String>>,
        /// The token and the headers of each GET.
        gets: Mutex<Vec<Get>>,
        /// Runs inside each GET, for example a cancel.
        on_get: Mutex<Option<Box<dyn Fn() + Send>>>,
    }

    impl Fake {
        fn new(polls: &[(u16, &str)], user: &str) -> Self {
            Self {
                codes: Mutex::new(VecDeque::from([code_body("WDJB-MJHT")])),
                polls: Mutex::new(polls.iter().map(|(s, b)| (*s, b.to_string())).collect()),
                user: (200, user.to_owned()),
                calls: Mutex::new(Vec::new()),
                gets: Mutex::new(Vec::new()),
                on_get: Mutex::new(None),
            }
        }

        fn signs_in(token: &str, user: &str) -> Self {
            Self::new(&[(200, PENDING), (200, &token_body(token))], user)
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Transport for Fake {
        fn get(&self, _url: &str, _token: &str) -> Result<Response, String> {
            Err("the GitHub calls must send their headers".into())
        }

        fn get_with_headers(
            &self,
            url: &str,
            token: &str,
            headers: &[(&str, &str)],
        ) -> Result<Response, String> {
            self.calls.lock().unwrap().push(format!("GET {url}"));
            let headers = headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.gets.lock().unwrap().push((token.to_owned(), headers));
            if let Some(hook) = self.on_get.lock().unwrap().as_ref() {
                hook();
            }
            Ok(Response {
                status: self.user.0,
                body: self.user.1.clone(),
            })
        }

        fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Response, String> {
            let names: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
            self.calls
                .lock()
                .unwrap()
                .push(format!("POST {url} {}", names.join(",")));
            let body = if url.ends_with("/login/device/code") {
                let mut codes = self.codes.lock().unwrap();
                if codes.len() > 1 {
                    codes.pop_front().unwrap()
                } else {
                    codes[0].clone()
                }
            } else {
                let mut polls = self.polls.lock().unwrap();
                let (status, body) = if polls.len() > 1 {
                    polls.pop_front().unwrap()
                } else {
                    polls[0].clone()
                };
                return Ok(Response { status, body });
            };
            Ok(Response { status: 200, body })
        }
    }

    /// A clock that moves only when the code sleeps.
    #[derive(Default)]
    struct FakeClock(Mutex<Duration>);

    impl Clock for FakeClock {
        fn now(&self) -> Duration {
            *self.0.lock().unwrap()
        }
        fn sleep(&self, d: Duration) {
            assert!(d <= SLICE, "one sleep is at most one slice: {d:?}");
            *self.0.lock().unwrap() += d;
        }
    }

    fn user(id: u64, login: &str) -> String {
        format!(r#"{{"id":{id},"login":"{login}"}}"#)
    }

    fn store() -> (KeyringStore, Arc<keyring_core::api::CredentialStore>) {
        let backing: Arc<keyring_core::api::CredentialStore> =
            keyring_core::mock::Store::new().unwrap();
        (KeyringStore::with_store(backing.clone()), backing)
    }

    /// A store that refuses each call, as a locked or missing Secret Service does.
    struct Broken;

    impl CredentialStore for Broken {
        fn save(&self, _: &CredentialKey, _: &str) -> Result<(), StoreError> {
            Err(StoreError::Unavailable("no store".into()))
        }
        fn load(&self, _: &CredentialKey) -> Result<Option<String>, StoreError> {
            Err(StoreError::Unavailable("no store".into()))
        }
        fn delete(&self, _: &CredentialKey) -> Result<(), StoreError> {
            Err(StoreError::Unavailable("no store".into()))
        }
    }

    /// A store that reads but refuses to save.
    struct ReadOnlyStore;

    impl CredentialStore for ReadOnlyStore {
        fn save(&self, _: &CredentialKey, _: &str) -> Result<(), StoreError> {
            Err(StoreError::Unavailable("locked".into()))
        }
        fn load(&self, _: &CredentialKey) -> Result<Option<String>, StoreError> {
            Ok(None)
        }
        fn delete(&self, _: &CredentialKey) -> Result<(), StoreError> {
            Ok(())
        }
    }

    fn db() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        (dir, path)
    }

    fn endpoints() -> Endpoints {
        Endpoints::at("https://login.test", "https://api.test")
    }

    fn sign_in(
        path: &Path,
        fake: &Fake,
        store: &dyn CredentialStore,
    ) -> Result<AccountDto, String> {
        let state = SignIn::default();
        let clock = FakeClock::default();
        let id = start_in(&state, fake, store, &clock, &endpoints())?.sign_in;
        finish_in(path, &state, id, fake, store, &clock, &endpoints())
    }

    #[test]
    fn sign_in_stores_the_token_only_in_the_store_and_selects_the_account() {
        let (_d, path) = db();
        let (s, backing) = store();
        let fake = Fake::signs_in(TOKEN, &user(583231, "octocat"));
        let state = SignIn::default();
        let clock = FakeClock::default();
        let started = start_in(&state, &fake, &s, &clock, &endpoints()).unwrap();
        assert_eq!(
            started,
            StartDto {
                sign_in: 1,
                user_code: "WDJB-MJHT".into(),
                verification_uri: "https://github.com/login/device".into(),
                expires_in: 900,
            }
        );
        let account = finish_in(
            &path,
            &state,
            started.sign_in,
            &fake,
            &s,
            &clock,
            &endpoints(),
        )
        .unwrap();
        assert_eq!(
            account,
            AccountDto {
                user_id: 583231,
                login: "octocat".into(),
                signed_in: true,
                selected: true,
            }
        );
        assert_eq!(list_in(&path).unwrap(), vec![account]);
        // Two polls, 5 s apart, then the user call.
        assert_eq!(clock.now(), Duration::from_secs(10));
        assert_eq!(
            fake.calls(),
            [
                "POST https://login.test/login/device/code client_id,scope",
                "POST https://login.test/login/oauth/access_token client_id,device_code,grant_type",
                "POST https://login.test/login/oauth/access_token client_id,device_code,grant_type",
                "GET https://api.test/user",
            ]
        );
        // The user call sends the new token and the GitHub API headers.
        let want: Vec<(String, String)> = diffy_providers::github_auth::api_headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        assert_eq!(*fake.gets.lock().unwrap(), vec![(TOKEN.to_owned(), want)]);
        let entry =
            keyring_core::Entry::new_in_store(&backing, diffy_remote::SERVICE, "github:583231")
                .unwrap();
        assert_eq!(entry.get_password().unwrap(), TOKEN);
        let raw = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains(TOKEN));
        assert_eq!(state.live_user_code(), None, "the flow is done");
    }

    #[test]
    fn an_unavailable_store_refuses_before_any_request() {
        let state = SignIn::default();
        let fake = Fake::signs_in(TOKEN, &user(1, "a"));
        let e = start_in(&state, &fake, &Broken, &FakeClock::default(), &endpoints()).unwrap_err();
        assert!(e.contains("credential store"), "{e}");
        assert!(fake.calls().is_empty(), "no request to GitHub");
        assert_eq!(state.live_user_code(), None);
    }

    #[test]
    fn a_store_failure_after_authorization_adds_nothing() {
        let (_d, path) = db();
        let fake = Fake::signs_in(TOKEN, &user(7, "ada"));
        let e = sign_in(&path, &fake, &ReadOnlyStore).unwrap_err();
        assert!(e.contains("Nothing was stored"), "{e}");
        assert!(!e.contains(TOKEN), "{e}");
        assert!(list_in(&path).unwrap().is_empty());
    }

    #[test]
    fn a_db_failure_puts_the_old_token_back() {
        let (_d, path) = db();
        let (s, _) = store();
        sign_in(&path, &Fake::signs_in("gho_old", &user(7, "ada")), &s).unwrap();
        // A database that cannot be written: the new token must not stay.
        let conn = diffy_storage::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER no_write BEFORE UPDATE ON github_accounts BEGIN SELECT RAISE(FAIL, 'read only'); END;",
        )
        .unwrap();
        let e = sign_in(&path, &Fake::signs_in("gho_new", &user(7, "ada")), &s).unwrap_err();
        assert!(!e.contains("gho_new"), "{e}");
        assert_eq!(
            s.load(&CredentialKey::github(7)).unwrap().as_deref(),
            Some("gho_old")
        );
        // A first sign-in that cannot be saved leaves no token.
        conn.execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON github_accounts BEGIN SELECT RAISE(FAIL, 'read only'); END;",
        )
        .unwrap();
        sign_in(&path, &Fake::signs_in("gho_x", &user(8, "bob")), &s).unwrap_err();
        assert_eq!(s.load(&CredentialKey::github(8)).unwrap(), None);
    }

    #[test]
    fn cancel_stops_polling_and_stores_nothing() {
        let (_d, path) = db();
        let (s, _) = store();
        let state = Arc::new(SignIn::default());
        let fake = Arc::new(Fake::new(&[(200, PENDING)], &user(1, "a")));
        let id = start_in(&state, &*fake, &s, &SystemClock, &endpoints())
            .unwrap()
            .sign_in;
        let (st, f, p) = (Arc::clone(&state), Arc::clone(&fake), path.clone());
        let waiter = std::thread::spawn(move || {
            let (s, _) = store();
            finish_in(&p, &st, id, &*f, &s, &SystemClock, &endpoints())
        });
        std::thread::sleep(Duration::from_millis(100));
        let cancelled_at = std::time::Instant::now();
        assert_eq!(cancel_in(&state, id), CancelDto::stopped());
        let result = waiter.join().unwrap();
        assert!(
            cancelled_at.elapsed() < Duration::from_secs(1),
            "{:?}",
            cancelled_at.elapsed()
        );
        assert_eq!(result.unwrap_err(), CANCELLED);
        assert!(list_in(&path).unwrap().is_empty());
        assert_eq!(state.live_user_code(), None);
        // Within the first 5 s no poll was sent.
        assert_eq!(fake.calls().len(), 1);
        // A finish with nothing waiting says so.
        let e = finish_in(&path, &state, id, &*fake, &s, &SystemClock, &endpoints()).unwrap_err();
        assert!(e.contains("no sign-in is waiting"), "{e}");
    }

    #[test]
    fn a_second_start_cancels_the_first() {
        let (_d, path) = db();
        let state = Arc::new(SignIn::default());
        let fake = Arc::new(Fake::new(&[(200, PENDING)], &user(1, "a")));
        *fake.codes.lock().unwrap() =
            VecDeque::from([code_body("FIRST-CODE"), code_body("SECOND-CODE")]);
        let (s, _) = store();
        let first = start_in(&state, &*fake, &s, &SystemClock, &endpoints())
            .unwrap()
            .sign_in;
        let (st, f, p) = (Arc::clone(&state), Arc::clone(&fake), path.clone());
        let waiter = std::thread::spawn(move || {
            let (s, _) = store();
            finish_in(&p, &st, first, &*f, &s, &SystemClock, &endpoints())
        });
        std::thread::sleep(Duration::from_millis(100));
        let second = start_in(&state, &*fake, &s, &SystemClock, &endpoints()).unwrap();
        assert_eq!(second.user_code, "SECOND-CODE");
        assert_ne!(second.sign_in, first);
        assert_eq!(waiter.join().unwrap().unwrap_err(), CANCELLED);
        assert_eq!(state.live_user_code().as_deref(), Some("SECOND-CODE"));
        // The first sign-in is gone: a cancel of it makes no claim and
        // leaves the second one alone.
        assert_eq!(cancel_in(&state, first), CancelDto::unknown());
        assert_eq!(state.live_user_code().as_deref(), Some("SECOND-CODE"));
    }

    #[test]
    fn the_flow_stops_on_expiry_and_on_a_refusal() {
        let (_d, path) = db();
        let (s, _) = store();
        let fake = Fake::new(&[(200, PENDING)], &user(1, "a"));
        let e = sign_in(&path, &fake, &s).unwrap_err();
        assert!(e.contains("expired"), "{e}");
        // 900 s at one poll each 5 s: the flow stops at the expiry.
        assert!(fake.calls().len() <= 900 / 5 + 1, "{}", fake.calls().len());
        for (body, words) in [
            (r#"{"error":"access_denied"}"#, "did not authorize"),
            (r#"{"error":"device_flow_disabled"}"#, "device flow is off"),
            (
                r#"{"error":"incorrect_device_code"}"#,
                "incorrect_device_code",
            ),
        ] {
            let fake = Fake::new(&[(200, body)], &user(1, "a"));
            let e = sign_in(&path, &fake, &s).unwrap_err();
            assert!(e.contains(words), "{body}: {e}");
        }
        let fake = Fake::signs_in(TOKEN, &user(1, "a"));
        *fake.codes.lock().unwrap() =
            VecDeque::from([r#"{"error":"device_flow_disabled"}"#.to_owned()]);
        let e = sign_in(&path, &fake, &s).unwrap_err();
        assert!(e.contains("device flow is off"), "{e}");
        assert!(list_in(&path).unwrap().is_empty());
    }

    #[test]
    fn a_user_answer_that_fails_stores_nothing() {
        let (_d, path) = db();
        let (s, _) = store();
        let mut fake = Fake::signs_in(TOKEN, "{}");
        fake.user = (401, "{}".into());
        let e = sign_in(&path, &fake, &s).unwrap_err();
        assert!(e.contains("401"), "{e}");
        fake.user = (200, "not json".into());
        let e = sign_in(&path, &fake, &s).unwrap_err();
        assert!(e.contains("user"), "{e}");
        assert!(list_in(&path).unwrap().is_empty());
        assert_eq!(s.load(&CredentialKey::github(1)).unwrap(), None);
    }

    #[test]
    fn the_same_user_again_replaces_the_token() {
        let (_d, path) = db();
        let (s, _) = store();
        sign_in(&path, &Fake::signs_in("gho_one", &user(5, "ada")), &s).unwrap();
        sign_in(&path, &Fake::signs_in("gho_two", &user(6, "bob")), &s).unwrap();
        let again = sign_in(&path, &Fake::signs_in("gho_three", &user(5, "ada2")), &s).unwrap();
        assert!(again.selected);
        let all = list_in(&path).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(
            s.load(&CredentialKey::github(5)).unwrap().as_deref(),
            Some("gho_three")
        );
        assert_eq!(all.iter().filter(|a| a.selected).count(), 1);
    }

    #[test]
    fn select_changes_the_selected_account() {
        let (_d, path) = db();
        let (s, _) = store();
        sign_in(&path, &Fake::signs_in("gho_1", &user(5, "ada")), &s).unwrap();
        sign_in(&path, &Fake::signs_in("gho_2", &user(6, "bob")), &s).unwrap();
        let all = select_in(&path, &AccountRef { user_id: 5 }).unwrap();
        let chosen: Vec<u64> = all
            .iter()
            .filter(|a| a.selected)
            .map(|a| a.user_id)
            .collect();
        assert_eq!(chosen, [5]);
        let e = select_in(&path, &AccountRef { user_id: 9 }).unwrap_err();
        assert!(e.contains("sign in"), "{e}");
    }

    #[test]
    fn a_401_marks_the_account_signed_out() {
        let (_d, path) = db();
        let (s, _) = store();
        sign_in(&path, &Fake::signs_in(TOKEN, &user(5, "ada")), &s).unwrap();
        let mut fake = Fake::signs_in(TOKEN, "");
        fake.user = (401, r#"{"message":"Bad credentials"}"#.into());
        let a = check_in(&path, &AccountRef { user_id: 5 }, &fake, &s, &endpoints()).unwrap();
        assert!(!a.signed_in);
        assert!(!list_in(&path).unwrap()[0].signed_in);
        assert_eq!(fake.calls(), ["GET https://api.test/user"]);
        // A check that works signs it in again and keeps the new login.
        fake.user = (200, user(5, "ada-new"));
        let a = check_in(&path, &AccountRef { user_id: 5 }, &fake, &s, &endpoints()).unwrap();
        assert!(a.signed_in && a.login == "ada-new");
        // Another status is an error, and the status stays.
        fake.user = (500, String::new());
        let e = check_in(&path, &AccountRef { user_id: 5 }, &fake, &s, &endpoints()).unwrap_err();
        assert!(e.contains("500"), "{e}");
        // A token of another user is not taken as this account.
        fake.user = (200, user(6, "bob"));
        assert!(check_in(&path, &AccountRef { user_id: 5 }, &fake, &s, &endpoints()).is_err());
        // An account with no token in the store is signed out.
        s.delete(&CredentialKey::github(5)).unwrap();
        let a = check_in(&path, &AccountRef { user_id: 5 }, &fake, &s, &endpoints()).unwrap();
        assert!(!a.signed_in);
        let e = check_in(&path, &AccountRef { user_id: 9 }, &fake, &s, &endpoints()).unwrap_err();
        assert!(e.contains("sign in"), "{e}");
    }

    #[test]
    fn remove_deletes_the_token_and_the_row() {
        let (_d, path) = db();
        let (s, _) = store();
        sign_in(&path, &Fake::signs_in(TOKEN, &user(5, "ada")), &s).unwrap();
        let left = remove_in(&path, &AccountRef { user_id: 5 }, &s).unwrap();
        assert!(left.is_empty());
        assert_eq!(s.load(&CredentialKey::github(5)).unwrap(), None);
        let e = remove_in(&path, &AccountRef { user_id: 5 }, &Broken).unwrap_err();
        assert!(e.contains("credential store"), "{e}");
    }

    #[test]
    fn no_dto_serializes_a_token() {
        let (_d, path) = db();
        let (s, _) = store();
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        let state = SignIn::default();
        let clock = FakeClock::default();
        let started = start_in(&state, &fake, &s, &clock, &endpoints()).unwrap();
        let account = finish_in(
            &path,
            &state,
            started.sign_in,
            &fake,
            &s,
            &clock,
            &endpoints(),
        )
        .unwrap();
        let text = [
            serde_json::to_string(&started).unwrap(),
            serde_json::to_string(&account).unwrap(),
            serde_json::to_string(&list_in(&path).unwrap()).unwrap(),
        ]
        .join("\n");
        assert!(!text.contains(TOKEN) && !text.contains(DEVICE), "{text}");
        assert!(text.contains("WDJB-MJHT"));
    }

    /// The mock store, with a hook in each save and an optional failing delete.
    struct Hooked {
        inner: KeyringStore,
        on_save: Mutex<Option<Box<dyn FnMut() + Send>>>,
        /// Runs inside each read, as a slow unlock prompt would.
        on_load: Mutex<Option<Box<dyn FnMut() + Send>>>,
        broken_delete: bool,
    }

    impl Hooked {
        fn new() -> Self {
            Self {
                inner: store().0,
                on_save: Mutex::new(None),
                on_load: Mutex::new(None),
                broken_delete: false,
            }
        }
    }

    impl CredentialStore for Hooked {
        fn save(&self, k: &CredentialKey, t: &str) -> Result<(), StoreError> {
            if let Some(hook) = self.on_save.lock().unwrap().as_mut() {
                hook();
            }
            self.inner.save(k, t)
        }
        fn load(&self, k: &CredentialKey) -> Result<Option<String>, StoreError> {
            if let Some(hook) = self.on_load.lock().unwrap().as_mut() {
                hook();
            }
            self.inner.load(k)
        }
        fn delete(&self, k: &CredentialKey) -> Result<(), StoreError> {
            if self.broken_delete {
                return Err(StoreError::Unavailable("locked".into()));
            }
            self.inner.delete(k)
        }
    }

    #[test]
    fn a_cancel_during_the_user_request_stores_nothing_and_says_so() {
        let (_d, path) = db();
        let s = Hooked::new();
        let state = Arc::new(SignIn::default());
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        let outcome = Arc::new(Mutex::new(None));
        let (st, out) = (Arc::clone(&state), Arc::clone(&outcome));
        *fake.on_get.lock().unwrap() = Some(Box::new(move || {
            *out.lock().unwrap() = Some(cancel_in(&st, 1));
        }));
        let clock = FakeClock::default();
        let id = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        assert_eq!(id, 1);
        let e = finish_in(&path, &state, id, &fake, &s, &clock, &endpoints()).unwrap_err();
        assert_eq!(e, CANCELLED);
        assert_eq!(*outcome.lock().unwrap(), Some(CancelDto::stopped()));
        assert!(list_in(&path).unwrap().is_empty());
        assert_eq!(s.load(&CredentialKey::github(5)).unwrap(), None);
    }

    #[test]
    fn a_cancel_during_keep_waits_and_tells_the_truth() {
        let (_d, path) = db();
        let s = Hooked::new();
        let state = Arc::new(SignIn::default());
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        let canceller = Arc::new(Mutex::new(None));
        let (st, slot) = (Arc::clone(&state), Arc::clone(&canceller));
        *s.on_save.lock().unwrap() = Some(Box::new(move || {
            // The person presses Cancel while the token is being saved.
            let st = Arc::clone(&st);
            *slot.lock().unwrap() = Some(std::thread::spawn(move || cancel_in(&st, 1)));
            std::thread::sleep(Duration::from_millis(200));
        }));
        let clock = FakeClock::default();
        let id = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        assert_eq!(id, 1);
        let result = finish_in(&path, &state, id, &fake, &s, &clock, &endpoints());
        let said = canceller.lock().unwrap().take().unwrap().join().unwrap();
        let stored = s.load(&CredentialKey::github(5)).unwrap().is_some();
        let listed = !list_in(&path).unwrap().is_empty();
        // What the cancel says must be what happened.
        assert_eq!(said == CancelDto::signed_in(), stored, "{result:?}");
        assert_eq!(stored, listed);
        assert_eq!(
            said,
            CancelDto::signed_in(),
            "the save that started finishes"
        );
        assert!(result.is_ok());
    }

    #[test]
    fn a_new_start_during_the_save_does_not_hide_the_save_from_the_cancel() {
        // The save holds the lock. Then a new start and the cancel of the
        // first sign-in both come. The cancel must still say that the first
        // sign-in was saved, and the new start must go on.
        let (_d, path) = db();
        let s = Hooked::new();
        let state = Arc::new(SignIn::default());
        let fake = Arc::new(Fake::signs_in(TOKEN, &user(5, "ada")));
        *fake.codes.lock().unwrap() =
            VecDeque::from([code_body("FIRST-CODE"), code_body("SECOND-CODE")]);
        type Started = std::thread::JoinHandle<Result<StartDto, String>>;
        type Cancelled = std::thread::JoinHandle<CancelDto>;
        let threads: Arc<Mutex<Option<(Started, Cancelled)>>> = Arc::new(Mutex::new(None));
        let (st, f, slot) = (Arc::clone(&state), Arc::clone(&fake), Arc::clone(&threads));
        *s.on_save.lock().unwrap() = Some(Box::new(move || {
            if slot.lock().unwrap().is_some() {
                return;
            }
            let (st1, f1) = (Arc::clone(&st), Arc::clone(&f));
            let start = std::thread::spawn(move || {
                let (store, _) = store();
                start_in(&st1, &*f1, &store, &FakeClock::default(), &endpoints())
            });
            std::thread::sleep(Duration::from_millis(100));
            let st2 = Arc::clone(&st);
            let cancel = std::thread::spawn(move || cancel_in(&st2, 1));
            std::thread::sleep(Duration::from_millis(100));
            *slot.lock().unwrap() = Some((start, cancel));
        }));
        let clock = FakeClock::default();
        let id = start_in(&state, &*fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        assert_eq!(id, 1);
        let result = finish_in(&path, &state, id, &*fake, &s, &clock, &endpoints());
        let (start, cancel) = threads.lock().unwrap().take().unwrap();
        let said = cancel.join().unwrap();
        let second = start.join().unwrap();
        let stored = s.load(&CredentialKey::github(5)).unwrap().is_some();
        assert!(result.is_ok() && stored, "{result:?}");
        assert_eq!(
            said,
            CancelDto::signed_in(),
            "the cancel must report the save"
        );
        assert_eq!(second.map(|d| d.user_code), Ok("SECOND-CODE".to_owned()));
    }

    #[test]
    fn a_cancel_during_the_store_read_of_a_new_start_claims_nothing_old() {
        // An earlier sign-in was saved. A new start then waits for the store
        // (an unlock prompt), and the person closes the dialog. The page has
        // no number for the new sign-in yet, so it cancels it by its number
        // when the start answers. Nothing about the earlier sign-in is said.
        let (_d, path) = db();
        let s = Hooked::new();
        let state = Arc::new(SignIn::default());
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        *fake.codes.lock().unwrap() =
            VecDeque::from([code_body("FIRST-CODE"), code_body("SECOND-CODE")]);
        let clock = FakeClock::default();
        let first = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        finish_in(&path, &state, first, &fake, &s, &clock, &endpoints()).unwrap();
        // A stale cancel of the earlier sign-in during the store read of the
        // new start: it names only the earlier sign-in.
        let said_old = Arc::new(Mutex::new(None));
        let (st, out) = (Arc::clone(&state), Arc::clone(&said_old));
        *s.on_load.lock().unwrap() = Some(Box::new(move || {
            *out.lock().unwrap() = Some(cancel_in(&st, first));
        }));
        let second = start_in(&state, &fake, &s, &clock, &endpoints()).unwrap();
        *s.on_load.lock().unwrap() = None;
        assert_eq!(second.user_code, "SECOND-CODE");
        assert_ne!(second.sign_in, first);
        assert_eq!(
            *said_old.lock().unwrap(),
            Some(CancelDto::signed_in()),
            "true for the earlier sign-in only"
        );
        // The stale cancel did not touch the new sign-in.
        assert_eq!(state.live_user_code().as_deref(), Some("SECOND-CODE"));
        // The page now cancels the new sign-in by its number.
        assert_eq!(cancel_in(&state, second.sign_in), CancelDto::stopped());
        assert_eq!(state.live_user_code(), None, "no device code is left");
        let e = finish_in(
            &path,
            &state,
            second.sign_in,
            &fake,
            &s,
            &clock,
            &endpoints(),
        )
        .unwrap_err();
        assert!(e.contains("no sign-in is waiting"), "{e}");
        // A number that was never given makes no claim.
        assert_eq!(cancel_in(&state, 99), CancelDto::unknown());
    }

    #[test]
    fn a_failed_rollback_says_that_the_token_may_stay() {
        let (_d, path) = db();
        let mut s = Hooked::new();
        s.broken_delete = true;
        let conn = diffy_storage::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON github_accounts BEGIN SELECT RAISE(FAIL, 'read only'); END;",
        )
        .unwrap();
        let e = sign_in(&path, &Fake::signs_in(TOKEN, &user(8, "bob")), &s).unwrap_err();
        assert!(!e.contains("Nothing was stored"), "{e}");
        assert!(e.contains("github:8"), "{e}");
        assert!(!e.contains(TOKEN), "{e}");
    }

    #[test]
    fn a_cancel_during_a_failed_save_and_rollback_gives_the_finish_error() {
        // Three failures together (#438): the person cancels during the save,
        // the database write fails, and the store does not take the token back.
        let (_d, path) = db();
        let mut s = Hooked::new();
        s.broken_delete = true;
        let conn = diffy_storage::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON github_accounts BEGIN SELECT RAISE(FAIL, 'read only'); END;",
        )
        .unwrap();
        let state = Arc::new(SignIn::default());
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        let canceller = Arc::new(Mutex::new(None));
        let (st, slot) = (Arc::clone(&state), Arc::clone(&canceller));
        *s.on_save.lock().unwrap() = Some(Box::new(move || {
            let st = Arc::clone(&st);
            *slot.lock().unwrap() = Some(std::thread::spawn(move || cancel_in(&st, 1)));
            std::thread::sleep(Duration::from_millis(200));
        }));
        let clock = FakeClock::default();
        let id = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        let e = finish_in(&path, &state, id, &fake, &s, &clock, &endpoints()).unwrap_err();
        let said = canceller.lock().unwrap().take().unwrap().join().unwrap();
        assert!(e.contains("github:5"), "{e}");
        assert_eq!(said, CancelDto::failed(e.clone()));
        assert!(!e.contains("Nothing was stored"), "{e}");
        assert!(!serde_json::to_string(&said).unwrap().contains(TOKEN));
    }

    #[test]
    fn a_cancel_between_a_failed_save_and_the_end_gives_the_finish_error() {
        // The cancel waits for the save lock. It can take the lock after the
        // save and before the finish ends. This test runs in that order.
        let (_d, path) = db();
        let mut s = Hooked::new();
        s.broken_delete = true;
        let conn = diffy_storage::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER no_insert BEFORE INSERT ON github_accounts BEGIN SELECT RAISE(FAIL, 'read only'); END;",
        )
        .unwrap();
        let state = SignIn::default();
        let fake = Fake::signs_in(TOKEN, &user(5, "ada"));
        let id = start_in(&state, &fake, &s, &FakeClock::default(), &endpoints())
            .unwrap()
            .sign_in;
        let ada = Ok(GithubUser {
            id: 5,
            login: "ada".into(),
        });
        let e = save(&mut state.lock(), id, &path, &s, &ada, TOKEN).unwrap_err();
        assert!(e.contains("github:5"), "{e}");
        // The lock is free again, and `end` has not run yet.
        assert_eq!(cancel_in(&state, id), CancelDto::failed(e));
    }

    #[test]
    fn a_cancel_after_a_finish_error_gives_that_error() {
        // The finish failed, and its answer crossed the cancel on its way.
        let (_d, path) = db();
        let (s, _) = store();
        let state = SignIn::default();
        let clock = FakeClock::default();
        let fake = Fake::new(&[(200, r#"{"error":"access_denied"}"#)], &user(1, "a"));
        let id = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        let e = finish_in(&path, &state, id, &fake, &s, &clock, &endpoints()).unwrap_err();
        assert_eq!(cancel_in(&state, id), CancelDto::failed(e));
        // A cancelled finish is no error to give.
        let id = start_in(&state, &fake, &s, &clock, &endpoints())
            .unwrap()
            .sign_in;
        assert_eq!(cancel_in(&state, id), CancelDto::stopped());
        let e = finish_in(&path, &state, id, &fake, &s, &clock, &endpoints()).unwrap_err();
        assert!(e.contains("no sign-in is waiting"), "{e}");
        assert_eq!(cancel_in(&state, id), CancelDto::unknown());
        // Serialized, a cancel without an error has only the outcome.
        assert_eq!(
            serde_json::to_string(&CancelDto::stopped()).unwrap(),
            r#"{"outcome":"stopped"}"#
        );
    }

    #[test]
    fn the_capability_grants_no_new_permission() {
        // The sign-in adds no opener, shell, HTTP or file system permission:
        // the window can still only listen to events.
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(
            capability["permissions"],
            serde_json::json!(["core:event:allow-listen", "core:event:allow-unlisten"])
        );
    }
}
