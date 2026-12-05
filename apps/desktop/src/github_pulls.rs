//! List and open GitHub pull requests (G-02).
//!
//! The calls use the token of the selected GitHub account (G-01). The token
//! comes from the OS credential store and goes only to the transport. It is
//! never in an answer to the page, in an error text, in a log or in SQLite.
//! An account that is signed out sends nothing: the person signs in again or
//! selects another account in Servers. A 401 marks the account signed out.
//!
//! This module logs nothing, as `github.rs`.

use crate::github_limits as limits;
use crate::remote::{
    ListPullRequests, ParsedPullRequest, PullRequestDto, PullRequestRef, PullRequestRevisions,
    connect, revisions_in_repo,
};
use diffy_providers::RevisionPoints;
use diffy_providers::credentials::{CredentialKey, CredentialStore};
use diffy_providers::github_auth::{Endpoints, api_headers};
use diffy_providers::github_limits::check_answer;
use diffy_providers::github_pulls::{
    CallError, ListState, Repository, fetch_hint, list_url, parse_pull_request_url,
    pull_requests_from_json, pull_url, revision_points,
};
use diffy_providers::transport::{Response, Transport};
use diffy_storage::github_accounts::{self, GithubAccount};
use rusqlite::Connection;
use std::path::Path;

pub(crate) const NO_ACCOUNT: &str =
    "no GitHub account is selected: sign in to GitHub or select an account in Servers";

pub(crate) const BAD_REPOSITORY: &str =
    "type the GitHub repository as owner/repository, for example octo-org/app";

/// Read a pasted GitHub pull request address. It sends nothing and reads no
/// token. `None` when it is not a GitHub pull request address.
pub fn parse_url(address: &str) -> Option<ParsedPullRequest> {
    parse_pull_request_url(address).map(|p| ParsedPullRequest {
        url: p.instance,
        project: p.repository,
        number: p.number,
    })
}

/// The selected account and its token. A signed-out account, or one with no
/// token in the store, gives an error and nothing is sent. An account with
/// no token is marked signed out, as the check of G-01 does.
pub(crate) fn session(
    conn: &Connection,
    store: &dyn CredentialStore,
) -> Result<(GithubAccount, String), String> {
    let account = github_accounts::list(conn)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|a| a.selected)
        .ok_or(NO_ACCOUNT)?;
    if !account.signed_in {
        return Err(format!(
            "the GitHub account {} is signed out: sign in to GitHub again or select another account in Servers",
            account.login
        ));
    }
    let token = store
        .load(&CredentialKey::github(account.user_id))
        .map_err(|_| {
            "the credential store of this system is not available, so Diffy cannot read the GitHub token"
                .to_owned()
        })?;
    match token {
        Some(token) => Ok((account, token)),
        None => {
            // The person must hear about the missing token also when the
            // mark cannot be saved.
            let _ = github_accounts::set_status(conn, account.user_id, &account.login, false);
            Err(format!(
                "the GitHub account {} has no token in the credential store: sign in to GitHub again in Servers",
                account.login
            ))
        }
    }
}

/// Whether `text` holds the token or a piece of 8 or more of its characters.
/// A shorter token counts as a whole.
pub(crate) fn holds_token(text: &str, token: &str) -> bool {
    let (text, token) = (text.as_bytes(), token.as_bytes());
    let n = token.len().min(8);
    n > 0
        && token
            .windows(n)
            .any(|piece| text.windows(n).any(|t| t == piece))
}

/// The text for the person. It never holds the token: when the answer of
/// GitHub holds a piece of it, the message of GitHub is not shown.
pub(crate) fn call_message(e: CallError, account: &GithubAccount, leaks: bool) -> String {
    let login = &account.login;
    match e {
        CallError::Unauthorized => {
            format!("GitHub did not accept the token of {login} (401): sign in to GitHub again in Servers")
        }
        CallError::NotFound => format!(
            "GitHub found no such repository or pull request, or the account {login} cannot see it (404)"
        ),
        CallError::RateLimited => {
            "the GitHub rate limit is reached: wait some minutes, then try again".to_owned()
        }
        CallError::SingleSignOn => format!(
            "the organization uses single sign-on (SAML), and the token of {login} is not authorized for it (403): authorize the token for the organization on GitHub, or sign in again, then try again"
        ),
        CallError::Forbidden(Some(m)) if !leaks => {
            format!("GitHub refused the request (403): {m}")
        }
        CallError::Forbidden(_) => "GitHub refused the request (403)".to_owned(),
        CallError::Moved => {
            "the repository moved on GitHub (301): type its new owner/repository. Diffy does not follow the move"
                .to_owned()
        }
        CallError::Query(Some(m)) if !leaks => format!("GitHub refused the query: {m}"),
        CallError::Query(_) => "GitHub refused the query".to_owned(),
        CallError::Status(status) => format!("GitHub answered with the status {status}"),
    }
}

/// One GET with the token and the GitHub headers. A 401 marks the account
/// signed out.
pub(crate) fn get_ok(
    conn: &Connection,
    account: &GithubAccount,
    token: &str,
    url: &str,
    transport: &dyn Transport,
) -> Result<String, String> {
    let scope = limits::scope(conn);
    limits::refuse(&scope, account.user_id, &account.login, limits::now())?;
    let r = transport
        .get_with_headers(url, token, &api_headers())
        .map_err(|why| format!("GitHub could not be reached: {why}"))?;
    answer_ok(conn, &scope, account, token, &r)?;
    Ok(r.body)
}

/// Read an answer: record a rate limit in the gate, mark the account signed
/// out on a 401, and give the text of an error. A rate limit says when the
/// person can try again.
pub(crate) fn answer_ok(
    conn: &Connection,
    scope: &str,
    account: &GithubAccount,
    token: &str,
    r: &Response,
) -> Result<(), String> {
    let now = limits::now();
    limits::record(scope, account.user_id, r, now);
    if let Err(e) = check_answer(r) {
        if e == CallError::Unauthorized {
            let _ = github_accounts::set_status(conn, account.user_id, &account.login, false);
        }
        if e == CallError::RateLimited
            && let Some(until) = limits::blocked_until(scope, account.user_id, now)
        {
            return Err(limits::limited(&account.login, until, now));
        }
        // The whole answer is checked, not the cut message.
        return Err(call_message(e, account, holds_token(&r.body, token)));
    }
    Ok(())
}

/// List one page of the pull requests of a GitHub repository.
pub fn list_in(
    db: &Path,
    input: &ListPullRequests,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<Vec<PullRequestDto>, String> {
    let repository = Repository::parse(&input.project).ok_or(BAD_REPOSITORY)?;
    let state = if input.open_only {
        ListState::Open
    } else {
        ListState::All
    };
    let url = list_url(endpoints, &repository, state, input.offset)
        .ok_or("the page of the list is not valid")?;
    let conn = connect(db)?;
    let (account, token) = session(&conn, store)?;
    let body = get_ok(&conn, &account, &token, &url, transport)?;
    let list = pull_requests_from_json(&body, &repository)
        .map_err(|_| "the answer of GitHub is not a list of pull requests".to_owned())?;
    Ok(list
        .into_iter()
        .map(|p| PullRequestDto {
            number: p.reference.number,
            title: p.title,
            open: p.open,
        })
        .collect())
}

/// Ask GitHub for the head and the base commit of one pull request.
pub fn points_in(
    db: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<RevisionPoints, String> {
    let repository = Repository::parse(&input.project).ok_or(BAD_REPOSITORY)?;
    let url = pull_url(endpoints, &repository, input.number)
        .ok_or("the number of the pull request is not valid")?;
    let conn = connect(db)?;
    let (account, token) = session(&conn, store)?;
    let body = get_ok(&conn, &account, &token, &url, transport)?;
    revision_points(&body)
        .map_err(|_| "the answer of GitHub has no head and base commit".to_owned())
}

/// The comparison of a GitHub pull request in the open repository: the merge
/// base of the base commit and the head, and the head. A missing commit names
/// the command that fetches the head of the pull request.
pub fn revisions_in(
    db: &Path,
    root: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<PullRequestRevisions, String> {
    let points = points_in(db, input, transport, store, endpoints)?;
    revisions_in_repo(
        root,
        &points.head,
        &points.target_head,
        "base",
        Some(&fetch_hint(input.number)),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use diffy_remote::KeyringStore;
    use diffy_storage::github_accounts;
    use std::sync::Mutex;

    pub(crate) const TOKEN: &str = "gho_fake_token_for_pull_tests";
    const USER: u64 = 583231;

    /// The URL, the token and the headers of one GET.
    type Get = (String, String, Vec<(String, String)>);

    /// GitHub as a script: one answer for each URL part, in the order given.
    /// It keeps the URL, the token and the headers of each GET.
    pub(crate) struct FakeGithub {
        answers: Vec<(String, u16, String)>,
        /// The headers of every answer.
        headers: Vec<(String, String)>,
        pub(crate) gets: Mutex<Vec<Get>>,
    }

    impl FakeGithub {
        pub(crate) fn new(answers: &[(&str, u16, &str)]) -> Self {
            Self {
                answers: answers
                    .iter()
                    .map(|(u, s, b)| ((*u).to_owned(), *s, (*b).to_owned()))
                    .collect(),
                headers: Vec::new(),
                gets: Mutex::new(Vec::new()),
            }
        }

        /// Every answer has these headers too.
        pub(crate) fn with_headers(mut self, headers: &[(&str, &str)]) -> Self {
            self.headers = headers
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect();
            self
        }

        fn urls(&self) -> Vec<String> {
            self.gets
                .lock()
                .unwrap()
                .iter()
                .map(|g| g.0.clone())
                .collect()
        }
    }

    impl Transport for FakeGithub {
        fn get(&self, _: &str, _: &str) -> Result<Response, String> {
            Err("a GitHub call must send the GitHub headers".into())
        }

        fn get_with_headers(
            &self,
            url: &str,
            token: &str,
            headers: &[(&str, &str)],
        ) -> Result<Response, String> {
            self.gets.lock().unwrap().push((
                url.to_owned(),
                token.to_owned(),
                headers
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                    .collect(),
            ));
            let (_, status, body) = self
                .answers
                .iter()
                .find(|(part, _, _)| url.contains(part.as_str()))
                .ok_or_else(|| format!("no answer for {url}"))?;
            Ok(self
                .headers
                .iter()
                .fold(Response::new(*status, body.clone()), |r, (n, v)| {
                    r.with_header(n, v)
                }))
        }
    }

    pub(crate) fn store() -> KeyringStore {
        KeyringStore::with_store(keyring_core::mock::Store::new().unwrap())
    }

    fn db() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("diffy.db");
        (dir, path)
    }

    /// A signed-in, selected account `octocat` with its token in the store.
    pub(crate) fn signed_in(path: &Path, s: &dyn CredentialStore) {
        let mut conn = diffy_storage::open(path).unwrap();
        github_accounts::sign_in(&mut conn, USER, "octocat").unwrap();
        s.save(&CredentialKey::github(USER), TOKEN).unwrap();
    }

    fn list_input(project: &str, open_only: bool, offset: u32) -> ListPullRequests {
        ListPullRequests {
            url: "https://github.com".into(),
            project: project.into(),
            open_only,
            offset,
        }
    }

    fn pr(project: &str, number: u64) -> PullRequestRef {
        PullRequestRef {
            url: "https://github.com".into(),
            project: project.into(),
            number,
        }
    }

    fn account(path: &Path) -> github_accounts::GithubAccount {
        github_accounts::get(&diffy_storage::open(path).unwrap(), USER)
            .unwrap()
            .unwrap()
    }

    const PAGE: &str = r#"[{"number":12,"title":"Add <b>it</b>","state":"open"},
        {"number":9,"title":"Old","state":"closed"}]"#;

    fn pull(head: &str, base: &str) -> String {
        format!(r#"{{"number":7,"head":{{"sha":"{head}","repo":null}},"base":{{"sha":"{base}"}}}}"#)
    }

    #[test]
    fn a_pasted_github_address_is_read_with_no_request() {
        assert_eq!(
            parse_url(" https://github.com/Octo-Org/App/pull/12/files#x "),
            Some(ParsedPullRequest {
                url: "https://github.com".into(),
                project: "octo-org/app".into(),
                number: 12,
            })
        );
        assert_eq!(parse_url("https://h.example/team/app/~pulls/1"), None);
    }

    #[test]
    fn the_list_asks_with_the_selected_accounts_token_and_github_headers() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let fake = FakeGithub::new(&[("/repos/octo-org/app/pulls?", 200, PAGE)]);
        let list = list_in(
            &path,
            &list_input(" Octo-Org/App ", true, 100),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap();
        assert_eq!(
            list,
            [
                PullRequestDto {
                    number: 12,
                    title: "Add <b>it</b>".into(),
                    open: true
                },
                PullRequestDto {
                    number: 9,
                    title: "Old".into(),
                    open: false
                },
            ]
        );
        let gets = fake.gets.lock().unwrap();
        assert_eq!(gets.len(), 1);
        let (url, token, headers) = &gets[0];
        assert_eq!(
            url,
            "https://api.github.com/repos/octo-org/app/pulls?state=open&sort=created&direction=desc&per_page=100&page=2"
        );
        assert_eq!(token, TOKEN);
        assert_eq!(
            headers,
            &[
                (
                    "Accept".to_owned(),
                    "application/vnd.github+json".to_owned()
                ),
                ("X-GitHub-Api-Version".to_owned(), "2022-11-28".to_owned()),
            ]
        );
    }

    #[test]
    fn no_account_or_a_signed_out_account_sends_nothing() {
        let (_d, path) = db();
        let s = store();
        let fake = FakeGithub::new(&[("/pulls", 200, PAGE)]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(
            e.contains("sign in to GitHub") && e.contains("Servers"),
            "{e}"
        );
        signed_in(&path, &s);
        let conn = diffy_storage::open(&path).unwrap();
        github_accounts::set_status(&conn, USER, "octocat", false).unwrap();
        let e = points_in(&path, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("octocat is signed out"), "{e}");
        // Another account that is signed in but not selected is not used.
        let mut conn = diffy_storage::open(&path).unwrap();
        github_accounts::sign_in(&mut conn, 2, "other").unwrap();
        github_accounts::select(&mut conn, USER).unwrap();
        assert!(
            list_in(
                &path,
                &list_input("o/r", true, 0),
                &fake,
                &s,
                &Endpoints::production()
            )
            .is_err()
        );
        // A bad name, a bad offset or a bad number sends nothing either.
        github_accounts::select(&mut conn, 2).unwrap();
        s.save(&CredentialKey::github(2), TOKEN).unwrap();
        for (project, offset) in [("o", 0), ("o/r/x", 0), ("o_x/r", 0), ("o/r", 50)] {
            let e = list_in(
                &path,
                &list_input(project, false, offset),
                &fake,
                &s,
                &Endpoints::production(),
            )
            .unwrap_err();
            assert!(e.contains("owner/repository") || e.contains("page"), "{e}");
        }
        assert!(points_in(&path, &pr("o/r", 0), &fake, &s, &Endpoints::production()).is_err());
        assert!(fake.urls().is_empty(), "{:?}", fake.urls());
    }

    #[test]
    fn a_missing_token_signs_the_account_out_and_sends_nothing() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        s.delete(&CredentialKey::github(USER)).unwrap();
        let fake = FakeGithub::new(&[("/pulls", 200, PAGE)]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.contains("no token") && e.contains("sign in"), "{e}");
        assert!(!account(&path).signed_in);
        assert!(fake.urls().is_empty());
    }

    #[test]
    fn a_401_marks_the_account_signed_out_and_a_new_sign_in_lists_again() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let refused = FakeGithub::new(&[("/pulls", 401, r#"{"message":"Bad credentials"}"#)]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &refused,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(
            e.contains("401") && e.contains("sign in to GitHub again"),
            "{e}"
        );
        assert!(!account(&path).signed_in);
        // Signed out: the next list sends nothing.
        let ok = FakeGithub::new(&[("/pulls", 200, PAGE)]);
        assert!(
            list_in(
                &path,
                &list_input("o/r", true, 0),
                &ok,
                &s,
                &Endpoints::production()
            )
            .is_err()
        );
        assert!(ok.urls().is_empty());
        // A new sign-in signs the account in, and the list works again.
        signed_in(&path, &s);
        assert_eq!(
            list_in(
                &path,
                &list_input("o/r", true, 0),
                &ok,
                &s,
                &Endpoints::production()
            )
            .unwrap()
            .len(),
            2
        );
        assert!(account(&path).signed_in);
    }

    #[test]
    fn a_404_says_the_account_may_not_see_the_repository() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let fake = FakeGithub::new(&[("/pulls/7", 404, r#"{"message":"Not Found"}"#)]);
        let e = points_in(&path, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(
            e.contains("404") && e.contains("octocat cannot see it"),
            "{e}"
        );
        assert!(
            account(&path).signed_in,
            "a 404 does not sign the account out"
        );
    }

    #[test]
    fn each_other_status_has_a_plain_message() {
        let s = store();
        for (status, body, want) in [
            (
                403,
                r#"{"message":"API rate limit exceeded"}"#,
                "rate limit",
            ),
            (429, "{}", "rate limit"),
            (
                403,
                r#"{"message":"Must have admin rights"}"#,
                "Must have admin rights",
            ),
            (403, "<html>", "refused the request (403)"),
            (301, r#"{"message":"Moved Permanently"}"#, "moved"),
            (500, "", "status 500"),
            (200, "not json", "not a list"),
        ] {
            // A database for each case: a rate limit blocks the account.
            let (_d, path) = db();
            signed_in(&path, &s);
            let fake = FakeGithub::new(&[("/pulls", status, body)]);
            let e = list_in(
                &path,
                &list_input("o/r", true, 0),
                &fake,
                &s,
                &Endpoints::production(),
            )
            .unwrap_err();
            assert!(e.contains(want), "{status}: {e}");
            assert!(account(&path).signed_in, "{status}");
        }
        let (_d, path) = db();
        signed_in(&path, &s);
        let fake = FakeGithub::new(&[("/pulls/7", 200, r#"{"number":7}"#)]);
        let e = points_in(&path, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("head and base"), "{e}");
        let fake = FakeGithub::new(&[]);
        let e = points_in(&path, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("GitHub could not be reached"), "{e}");
    }

    #[test]
    fn a_blocked_account_sends_no_request_and_says_in_how_many_minutes() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let reset = (crate::github_limits::now() + 600).to_string();
        let limited = FakeGithub::new(&[(
            "/pulls",
            403,
            r#"{"message":"API rate limit exceeded for user ID 1."}"#,
        )])
        .with_headers(&[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", reset.as_str()),
        ]);
        let input = list_input("o/r", true, 0);
        let e = list_in(&path, &input, &limited, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("try again in 10 minutes"), "{e}");
        assert!(e.contains("does not try again by itself"), "{e}");
        assert_eq!(limited.urls().len(), 1);
        // The next call sends nothing while the block lasts.
        let fine = FakeGithub::new(&[("/pulls", 200, "[]")]);
        let e = list_in(&path, &input, &fine, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("try again in"), "{e}");
        assert!(fine.urls().is_empty(), "no request while blocked");
        // Check for new commits says the same, and sends nothing.
        let e = points_in(&path, &pr("o/r", 7), &fine, &s, &Endpoints::production()).unwrap_err();
        assert!(e.contains("try again in"), "{e}");
        assert!(fine.urls().is_empty());
        // Another database (another account scope) is not blocked.
        let (_d2, other) = db();
        signed_in(&other, &s);
        assert!(list_in(&other, &input, &fine, &s, &Endpoints::production()).is_ok());
    }

    #[test]
    fn an_sso_403_from_github_asks_for_single_sign_on() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let fake = FakeGithub::new(&[(
            "/pulls",
            403,
            r#"{"message":"Resource protected by organization SAML enforcement."}"#,
        )])
        .with_headers(&[(
            "x-github-sso",
            "required; url=https://github.com/orgs/o/sso?authorization_request=X",
        )]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.contains("single sign-on"), "{e}");
        assert!(
            !e.contains("authorization_request"),
            "the URL is not shown: {e}"
        );
    }

    #[test]
    fn single_sign_on_and_a_404_are_said_in_plain_words() {
        let a = GithubAccount {
            user_id: USER,
            login: "octocat".into(),
            selected: true,
            signed_in: true,
        };
        let sso = call_message(CallError::SingleSignOn, &a, false);
        assert!(sso.contains("single sign-on"), "{sso}");
        assert!(sso.contains("authorize"), "{sso}");
        let missing = call_message(CallError::NotFound, &a, false);
        assert!(missing.contains("cannot see it"), "{missing}");
    }

    #[test]
    fn no_error_text_holds_the_token() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        // A server that echoes the token in its message is not trusted either.
        let echo = format!(r#"{{"message":"token {TOKEN} refused"}}"#);
        for (status, body) in [
            (401, "{}"),
            (403, echo.as_str()),
            (404, "{}"),
            (301, "{}"),
            (502, "{}"),
            (200, "x"),
        ] {
            let fake = FakeGithub::new(&[("/pulls", status, body)]);
            let e = list_in(
                &path,
                &list_input("o/r", true, 0),
                &fake,
                &s,
                &Endpoints::production(),
            )
            .unwrap_err();
            assert!(!e.contains(TOKEN), "{status}: {e}");
            signed_in(&path, &s);
            let e =
                points_in(&path, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
            assert!(!e.contains(TOKEN), "{status}: {e}");
            signed_in(&path, &s);
        }
        let raw = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains(TOKEN));
    }

    #[test]
    fn a_token_near_the_cut_of_a_long_message_is_not_shown() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let body = format!(r#"{{"message":"{} {TOKEN} more"}}"#, "a".repeat(190));
        let fake = FakeGithub::new(&[("/pulls", 403, &body)]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        let piece = |e: &str| {
            TOKEN
                .as_bytes()
                .windows(8)
                .any(|w| e.as_bytes().windows(8).any(|x| x == w))
        };
        assert!(!piece(&e), "{e}");
        assert_eq!(e, "GitHub refused the request (403)");
        // A message that holds no piece of the token is shown.
        let fake = FakeGithub::new(&[("/pulls", 403, r#"{"message":"Must have admin rights"}"#)]);
        let e = list_in(
            &path,
            &list_input("o/r", true, 0),
            &fake,
            &s,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.ends_with("Must have admin rights"), "{e}");
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn the_points_become_the_merge_base_and_the_head() {
        let (_d, path) = db();
        let s = store();
        signed_in(&path, &s);
        let repo = tempfile::tempdir().unwrap();
        let p = repo.path();
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "one\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "root"]);
        let root = git(p, &["rev-parse", "HEAD"]);
        git(p, &["checkout", "-q", "-b", "topic"]);
        std::fs::write(p.join("t.txt"), "topic\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "topic"]);
        let head = git(p, &["rev-parse", "HEAD"]);
        git(p, &["checkout", "-q", "main"]);
        std::fs::write(p.join("m.txt"), "main\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "main"]);
        let base = git(p, &["rev-parse", "HEAD"]);
        let body = pull(&head, &base);
        let fake = FakeGithub::new(&[("/repos/o/r/pulls/7", 200, &body)]);
        let r = revisions_in(&path, p, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap();
        assert_eq!(
            r,
            PullRequestRevisions {
                base: root,
                head: head.clone()
            },
            "the merge base, not base.sha"
        );
        // A fork head that is not fetched names the pull ref to fetch.
        let gone = "3".repeat(40);
        let body = pull(&gone, &base);
        let fake = FakeGithub::new(&[("/repos/o/r/pulls/7", 200, &body)]);
        let e =
            revisions_in(&path, p, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(
            e.contains("head commit")
                && e.contains("git fetch <github remote> pull/7/head")
                && e.contains("never writes"),
            "{e}"
        );
        // A missing base commit is named as GitHub names it.
        let body = pull(&head, &gone);
        let fake = FakeGithub::new(&[("/repos/o/r/pulls/7", 200, &body)]);
        let e =
            revisions_in(&path, p, &pr("o/r", 7), &fake, &s, &Endpoints::production()).unwrap_err();
        assert!(
            e.contains("the base commit") && !e.contains("target"),
            "{e}"
        );
    }
}
