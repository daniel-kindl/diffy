//! GitHub sign-in with the OAuth device flow (G-01, Q32).
//!
//! These are the rules only. The desktop app sends the requests through a
//! [`Transport`](crate::transport::Transport). The app has no client secret:
//! the device flow needs none. Source:
//! <https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps#device-flow>.
//!
//! The OAuth App has "Expire user access tokens" off, so a token has no
//! refresh. A token answer that has refresh fields is accepted, and the
//! refresh fields are not used. No token and no device code is in a `Debug`
//! output or in an error.

use serde::Deserialize;
use std::time::Duration;

/// The client ID of the Diffy OAuth App. It is public: the device flow has
/// no client secret.
pub const CLIENT_ID: &str = "Ov23liBGUKD7uxCyZjoA";
/// Read and write access to the repositories, which a pull request review needs.
pub const SCOPE: &str = "repo";
/// The REST API version that the calls ask for.
pub const API_VERSION: &str = "2022-11-28";
const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// The shortest wait between two polls, in seconds.
const MIN_INTERVAL: u64 = 5;
/// What `slow_down` adds to the wait, in seconds.
const SLOW_DOWN: u64 = 5;

/// Where the device flow and the API are. A test gives a local server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    login: String,
    api: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self::at("https://github.com", "https://api.github.com")
    }

    /// Other addresses, for a test. A trailing `/` is removed.
    pub fn at(login: &str, api: &str) -> Self {
        Self {
            login: login.trim_end_matches('/').to_owned(),
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    pub fn device_code_url(&self) -> String {
        format!("{}/login/device/code", self.login)
    }

    pub fn token_url(&self) -> String {
        format!("{}/login/oauth/access_token", self.login)
    }

    pub fn user_url(&self) -> String {
        format!("{}/user", self.api)
    }

    /// The URL of the GraphQL API.
    pub fn graphql_url(&self) -> String {
        format!("{}/graphql", self.api)
    }

    /// The URL of a REST API path, for example `repos/o/r/pulls/1`.
    pub fn api_url(&self, path: &str) -> String {
        format!("{}/{path}", self.api)
    }
}

/// The fields of the request for a device code and a user code.
pub fn code_request() -> [(&'static str, &'static str); 2] {
    [("client_id", CLIENT_ID), ("scope", SCOPE)]
}

/// The fields of one poll for the token.
pub fn token_request(device_code: &str) -> [(&'static str, &str); 3] {
    [
        ("client_id", CLIENT_ID),
        ("device_code", device_code),
        ("grant_type", GRANT_TYPE),
    ]
}

/// The headers of a REST API call, in place of `Accept: application/json`.
pub fn api_headers() -> [(&'static str, &'static str); 2] {
    [
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", API_VERSION),
    ]
}

/// The answer to the code request. The device code stays in Rust: it is not
/// in the `Debug` output and it never goes to the page.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    device_code: String,
    /// The code that the person types on GitHub.
    pub user_code: String,
    /// The page where the person types the code.
    pub verification_uri: String,
    /// The seconds until the codes expire.
    pub expires_in: u64,
    /// The seconds to wait between two polls.
    #[serde(default)]
    pub interval: u64,
}

impl DeviceCode {
    pub fn device_code(&self) -> &str {
        &self.device_code
    }
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Why the sign-in stopped. No variant holds a token or a device code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// The codes expired before the person authorized Diffy.
    Expired,
    /// The person pressed Cancel on GitHub.
    Denied,
    /// The device flow is off for the OAuth App.
    Disabled,
    /// Another error code of GitHub. Only a plain word is kept.
    Rejected(String),
    /// GitHub answered with another status than 200.
    Server(u16),
    /// The answer is not what GitHub sends.
    Unavailable(String),
}

#[derive(Deserialize)]
struct ErrorAnswer {
    error: String,
    #[serde(default)]
    interval: Option<u64>,
}

/// An error code of GitHub as it can be shown: a plain word, or `unknown`.
fn error_code(code: &str) -> String {
    let plain = !code.is_empty()
        && code.len() <= 64
        && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if plain { code } else { "unknown" }.to_owned()
}

fn auth_error(code: &str) -> AuthError {
    match code {
        "expired_token" => AuthError::Expired,
        "access_denied" => AuthError::Denied,
        "device_flow_disabled" => AuthError::Disabled,
        other => AuthError::Rejected(error_code(other)),
    }
}

/// Read the answer to the code request. An interval below 5 seconds is 5.
pub fn parse_device_code(status: u16, body: &str) -> Result<DeviceCode, AuthError> {
    if let Ok(e) = serde_json::from_str::<ErrorAnswer>(body) {
        return Err(auth_error(&e.error));
    }
    if status != 200 {
        return Err(AuthError::Server(status));
    }
    let mut code: DeviceCode = serde_json::from_str(body)
        .map_err(|_| AuthError::Unavailable("the answer has no device code".into()))?;
    code.interval = code.interval.max(MIN_INTERVAL);
    Ok(code)
}

/// A GitHub access token. The `Debug` output does not show it.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessToken(String);

impl AccessToken {
    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccessToken(hidden)")
    }
}

/// What to do after one poll.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Wait until [`Poll::next_at`], then poll again.
    Wait,
    Token(AccessToken),
    Stop(AuthError),
}

/// The token answer. The refresh fields are not read (no refresh, see the
/// module text), and serde ignores them.
#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
}

/// The polls for the token. The times are durations since a fixed start, so
/// a test gives the clock.
#[derive(Debug)]
pub struct Poll {
    interval: Duration,
    deadline: Duration,
    next: Duration,
}

impl Poll {
    /// `expires_in` and `interval` come from the code answer. The first poll
    /// also waits one interval.
    pub fn new(started: Duration, expires_in: u64, interval: u64) -> Self {
        let interval = Duration::from_secs(interval.max(MIN_INTERVAL));
        Self {
            interval,
            deadline: started + Duration::from_secs(expires_in),
            next: started + interval,
        }
    }

    /// The earliest time of the next poll.
    pub fn next_at(&self) -> Duration {
        self.next
    }

    /// The codes expired: no poll can work now.
    pub fn expired(&self, now: Duration) -> bool {
        now >= self.deadline
    }

    /// Read the answer to a poll that was sent at `now`.
    pub fn answer(&mut self, now: Duration, status: u16, body: &str) -> Step {
        if let Ok(e) = serde_json::from_str::<ErrorAnswer>(body) {
            match e.error.as_str() {
                "authorization_pending" => {}
                "slow_down" => {
                    let more = self.interval + Duration::from_secs(SLOW_DOWN);
                    let given = Duration::from_secs(e.interval.unwrap_or(0));
                    self.interval = more.max(given);
                }
                other => return Step::Stop(auth_error(other)),
            }
            if self.expired(now) {
                return Step::Stop(AuthError::Expired);
            }
            self.next = now + self.interval;
            return Step::Wait;
        }
        if status != 200 {
            return Step::Stop(AuthError::Server(status));
        }
        match serde_json::from_str::<TokenAnswer>(body) {
            Ok(t) if !t.access_token.is_empty() => Step::Token(AccessToken(t.access_token)),
            _ => Step::Stop(AuthError::Unavailable(
                "the answer has no access token".into(),
            )),
        }
    }
}

/// The signed-in user of a token.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GithubUser {
    pub id: u64,
    pub login: String,
}

/// Read the answer of `GET /user`.
pub fn parse_user(body: &str) -> Result<GithubUser, serde_json::Error> {
    serde_json::from_str(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn pending() -> &'static str {
        r#"{"error":"authorization_pending","error_description":"wait"}"#
    }

    #[test]
    fn the_code_request_sends_only_the_client_id_and_scope() {
        assert_eq!(
            code_request(),
            [("client_id", "Ov23liBGUKD7uxCyZjoA"), ("scope", "repo")]
        );
        let e = Endpoints::production();
        assert_eq!(e.device_code_url(), "https://github.com/login/device/code");
        assert_eq!(e.token_url(), "https://github.com/login/oauth/access_token");
        assert_eq!(e.user_url(), "https://api.github.com/user");
        assert_eq!(
            token_request("dc-1"),
            [
                ("client_id", "Ov23liBGUKD7uxCyZjoA"),
                ("device_code", "dc-1"),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ]
        );
        let local = Endpoints::at("http://127.0.0.1:9/", "http://127.0.0.1:9/api");
        assert_eq!(
            local.device_code_url(),
            "http://127.0.0.1:9/login/device/code"
        );
        assert_eq!(local.user_url(), "http://127.0.0.1:9/api/user");
    }

    #[test]
    fn the_code_answer_is_read_and_a_missing_interval_is_five_seconds() {
        let c = parse_device_code(
            200,
            r#"{"device_code":"dc-secret","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":7}"#,
        )
        .unwrap();
        assert_eq!(
            (
                c.device_code(),
                c.user_code.as_str(),
                c.verification_uri.as_str(),
                c.expires_in,
                c.interval
            ),
            (
                "dc-secret",
                "WDJB-MJHT",
                "https://github.com/login/device",
                900,
                7
            )
        );
        let c = parse_device_code(
            200,
            r#"{"device_code":"d","user_code":"U","verification_uri":"https://github.com/login/device","expires_in":900,"interval":0}"#,
        )
        .unwrap();
        assert_eq!(c.interval, 5);
        assert_eq!(
            parse_device_code(200, r#"{"error":"device_flow_disabled"}"#).unwrap_err(),
            AuthError::Disabled
        );
        assert_eq!(
            parse_device_code(404, "Not Found").unwrap_err(),
            AuthError::Server(404)
        );
        assert!(matches!(
            parse_device_code(200, "<html>").unwrap_err(),
            AuthError::Unavailable(_)
        ));
    }

    #[test]
    fn pending_waits_the_interval() {
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        assert_eq!(p.next_at(), 5 * S, "the first poll waits the interval too");
        assert_eq!(p.answer(6 * S, 200, pending()), Step::Wait);
        assert_eq!(p.next_at(), 11 * S);
    }

    #[test]
    fn slow_down_adds_five_seconds_or_uses_the_given_interval() {
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        assert_eq!(p.answer(5 * S, 200, r#"{"error":"slow_down"}"#), Step::Wait);
        assert_eq!(p.next_at(), 15 * S, "5 + 5 seconds");
        assert_eq!(
            p.answer(15 * S, 200, r#"{"error":"slow_down","interval":20}"#),
            Step::Wait
        );
        assert_eq!(p.next_at(), 35 * S, "the interval that GitHub gives");
        // A given interval that is shorter than 5 more seconds is not used.
        assert_eq!(
            p.answer(35 * S, 200, r#"{"error":"slow_down","interval":3}"#),
            Step::Wait
        );
        assert_eq!(p.next_at(), 60 * S);
        // A pending answer keeps the longer interval.
        assert_eq!(p.answer(60 * S, 200, pending()), Step::Wait);
        assert_eq!(p.next_at(), 85 * S);
    }

    #[test]
    fn expiry_by_clock_or_expired_token_stops() {
        let mut p = Poll::new(Duration::ZERO, 10, 5);
        assert!(!p.expired(9 * S));
        assert!(p.expired(10 * S));
        assert_eq!(
            p.answer(10 * S, 200, pending()),
            Step::Stop(AuthError::Expired)
        );
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        assert_eq!(
            p.answer(5 * S, 200, r#"{"error":"expired_token"}"#),
            Step::Stop(AuthError::Expired)
        );
    }

    #[test]
    fn access_denied_and_device_flow_disabled_are_plain_errors() {
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        assert_eq!(
            p.answer(5 * S, 200, r#"{"error":"access_denied"}"#),
            Step::Stop(AuthError::Denied)
        );
        assert_eq!(
            p.answer(5 * S, 200, r#"{"error":"device_flow_disabled"}"#),
            Step::Stop(AuthError::Disabled)
        );
        assert_eq!(
            p.answer(5 * S, 200, r#"{"error":"incorrect_device_code"}"#),
            Step::Stop(AuthError::Rejected("incorrect_device_code".into()))
        );
        // An error code that is not a plain word is not shown as it is.
        assert_eq!(
            p.answer(5 * S, 200, r#"{"error":"<b>x</b>"}"#),
            Step::Stop(AuthError::Rejected("unknown".into()))
        );
        assert_eq!(
            p.answer(5 * S, 502, "bad gateway"),
            Step::Stop(AuthError::Server(502))
        );
        assert!(matches!(
            p.answer(5 * S, 200, "not json"),
            Step::Stop(AuthError::Unavailable(_))
        ));
    }

    #[test]
    fn a_token_answer_with_refresh_fields_is_accepted_and_the_refresh_is_ignored() {
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        let body = r#"{"access_token":"gho_fake","token_type":"bearer","scope":"repo",
            "expires_in":28800,"refresh_token":"ghr_fake","refresh_token_expires_in":15897600}"#;
        match p.answer(5 * S, 200, body) {
            Step::Token(t) => assert_eq!(t.secret(), "gho_fake"),
            other => panic!("expected a token, got {other:?}"),
        }
        let body = r#"{"access_token":"","token_type":"bearer"}"#;
        assert!(matches!(
            p.answer(5 * S, 200, body),
            Step::Stop(AuthError::Unavailable(_))
        ));
    }

    #[test]
    fn the_user_answer_gives_id_and_login() {
        let u = parse_user(r#"{"login":"octocat","id":583231,"type":"User"}"#).unwrap();
        assert_eq!(
            u,
            GithubUser {
                id: 583231,
                login: "octocat".into()
            }
        );
        assert!(parse_user(r#"{"login":"x"}"#).is_err());
        assert_eq!(
            api_headers(),
            [
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", "2022-11-28"),
            ]
        );
    }

    #[test]
    fn debug_output_has_no_token() {
        let mut p = Poll::new(Duration::ZERO, 900, 5);
        let step = p.answer(5 * S, 200, r#"{"access_token":"gho_secret_token"}"#);
        let text = format!("{step:?}");
        assert!(!text.contains("gho_secret_token"), "{text}");
        let c = parse_device_code(
            200,
            r#"{"device_code":"dc-secret-value","user_code":"U","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}"#,
        )
        .unwrap();
        let text = format!("{c:?}");
        assert!(!text.contains("dc-secret-value"), "{text}");
        assert!(text.contains("U"), "{text}");
    }
}
