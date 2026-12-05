//! GitHub pull requests: the address, the list and one pull request (G-02).
//!
//! These are the rules only. They read no token and send nothing: the
//! desktop app sends the requests through a
//! [`Transport`](crate::transport::Transport). The calls and the fields come
//! from the GitHub REST docs, API version 2022-11-28:
//! <https://docs.github.com/en/rest/pulls/pulls>. The test fixtures are
//! written from those docs, not recorded.
//!
//! A GitHub pull request uses the neutral key of a pull request: the URL
//! `https://github.com`, the project `<owner>/<repo>` and the number. GitHub
//! ignores the case of the owner and the repository names, so Diffy keeps
//! them in lower case: one pull request has one key.

use crate::github_auth::Endpoints;
use crate::{PullRequest, PullRequestRef, RevisionPoints};
use serde::Deserialize;

/// The server URL of GitHub in a pull request key.
pub const GITHUB_URL: &str = "https://github.com";

/// The most pull requests that one call asks for (`per_page`, at most 100).
pub const PAGE_SIZE: u32 = 100;

/// The largest number that the page holds exactly (2^53 - 1).
pub const JS_SAFE_NUMBER: u64 = 9_007_199_254_740_991;

/// The longest text from GitHub that an error keeps, in characters.
pub const MESSAGE_CAP: usize = 200;

/// Whether a server URL names GitHub. Only `https://github.com` does, in any
/// case and with or without a trailing `/`.
pub fn is_github(url: &str) -> bool {
    url.trim()
        .trim_end_matches('/')
        .eq_ignore_ascii_case(GITHUB_URL)
}

/// An owner and a repository name, in lower case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    owner: String,
    name: String,
}

impl Repository {
    /// Read `owner/repo`. The owner has 1 to 39 letters, digits and `-`. The
    /// name has 1 to 100 letters, digits, `.`, `_` and `-`, and is not `.` or
    /// `..`. Spaces around are removed.
    pub fn parse(text: &str) -> Option<Self> {
        let (owner, name) = text.trim().split_once('/')?;
        let owner_ok = (1..=39).contains(&owner.len())
            && owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let name_ok = (1..=100).contains(&name.len())
            && name != "."
            && name != ".."
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        (owner_ok && name_ok).then(|| Self {
            owner: owner.to_ascii_lowercase(),
            name: name.to_ascii_lowercase(),
        })
    }

    /// The owner, in lower case.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// The repository name, in lower case.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// `owner/repo`, the project of the pull request key.
    pub fn path(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

/// Read a GitHub pull request address:
/// `https://github.com/<owner>/<repo>/pull/<number>`. A trailing `/`, a sub
/// page (`/files`, `/commits` or `/checks`), a query and a fragment are
/// accepted. Any other host or shape is refused. It sends nothing.
pub fn parse_pull_request_url(address: &str) -> Option<PullRequestRef> {
    let address = address.trim();
    let scheme = address.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &address[8..];
    // The query and the fragment do not change which pull request it is.
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = rest.split_once('/')?;
    if !host.eq_ignore_ascii_case("github.com") {
        return None;
    }
    let path = path.strip_suffix('/').unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let (owner, name, number) = match parts.as_slice() {
        [owner, name, "pull", number] => (owner, name, number),
        [owner, name, "pull", number, "files" | "commits" | "checks"] => (owner, name, number),
        _ => return None,
    };
    let repository = Repository::parse(&format!("{owner}/{name}"))?;
    let number = pull_number(number)?;
    Some(PullRequestRef {
        instance: GITHUB_URL.to_owned(),
        repository: repository.path(),
        number,
    })
}

/// A pull request number: digits only, 1 to [`JS_SAFE_NUMBER`].
fn pull_number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse()
        .ok()
        .filter(|n| (1..=JS_SAFE_NUMBER).contains(n))
}

/// Which pull requests the list asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListState {
    Open,
    All,
}

/// The URL of one page of the pull requests of a repository, newest first.
/// `offset` must be a multiple of [`PAGE_SIZE`]: page = offset / 100 + 1.
pub fn list_url(
    endpoints: &Endpoints,
    repository: &Repository,
    state: ListState,
    offset: u32,
) -> Option<String> {
    if !offset.is_multiple_of(PAGE_SIZE) {
        return None;
    }
    let state = match state {
        ListState::Open => "open",
        ListState::All => "all",
    };
    let page = offset / PAGE_SIZE + 1;
    Some(endpoints.api_url(&format!(
        "repos/{}/pulls?state={state}&sort=created&direction=desc&per_page={PAGE_SIZE}&page={page}",
        repository.path()
    )))
}

/// The URL of one pull request.
pub fn pull_url(endpoints: &Endpoints, repository: &Repository, number: u64) -> Option<String> {
    (1..=JS_SAFE_NUMBER)
        .contains(&number)
        .then(|| endpoints.api_url(&format!("repos/{}/pulls/{number}", repository.path())))
}

/// The fields of a pull request in the list.
#[derive(Deserialize)]
struct ListedJson {
    number: u64,
    title: String,
    state: String,
}

#[derive(Deserialize)]
struct CommitJson {
    sha: String,
}

/// The fields of one pull request that give its commits.
#[derive(Deserialize)]
struct PullJson {
    head: CommitJson,
    base: CommitJson,
}

/// Read one page of the list. Only `state: open` is open.
pub fn pull_requests_from_json(
    json: &str,
    repository: &Repository,
) -> Result<Vec<PullRequest>, serde_json::Error> {
    let list: Vec<ListedJson> = serde_json::from_str(json)?;
    Ok(list
        .into_iter()
        .map(|p| PullRequest {
            reference: PullRequestRef {
                instance: GITHUB_URL.to_owned(),
                repository: repository.path(),
                number: p.number,
            },
            title: p.title,
            open: p.state == "open",
        })
        .collect())
}

/// Read one pull request: `head.sha` and `base.sha`. The head of a pull
/// request from a fork is in the fork, and GitHub also keeps it in
/// `refs/pull/<number>/head` of the base repository. `head.repo` is `null`
/// when the fork was deleted; Diffy does not read it.
pub fn revision_points(json: &str) -> Result<RevisionPoints, serde_json::Error> {
    let p: PullJson = serde_json::from_str(json)?;
    Ok(RevisionPoints {
        head: p.head.sha,
        target_head: p.base.sha,
    })
}

/// Why a GitHub call did not give an answer that Diffy can use. No variant
/// holds a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// 401: the token does not work now.
    Unauthorized,
    /// 404: no such repository or pull request, or the account cannot see it.
    NotFound,
    /// 403 or 429 about the rate limit.
    RateLimited,
    /// A 403 with an `X-GitHub-SSO` header: the organization uses single
    /// sign-on, and the token is not authorized for it.
    SingleSignOn,
    /// Another 403, with GitHub's message (capped, plain text) if it has one.
    Forbidden(Option<String>),
    /// 301: the repository moved. Diffy does not follow a redirect.
    Moved,
    /// Another GraphQL error, with GitHub's message (capped, plain text) if
    /// it has one.
    Query(Option<String>),
    /// Another status.
    Status(u16),
}

/// Read the status of an answer. 200 is `Ok`.
pub fn check_status(status: u16, body: &str) -> Result<(), CallError> {
    let message = || server_message(body);
    let rate_limit = || message().is_some_and(|m| m.to_ascii_lowercase().contains("rate limit"));
    match status {
        200 => Ok(()),
        401 => Err(CallError::Unauthorized),
        404 => Err(CallError::NotFound),
        429 => Err(CallError::RateLimited),
        403 if rate_limit() => Err(CallError::RateLimited),
        403 => Err(CallError::Forbidden(message())),
        301 => Err(CallError::Moved),
        other => Err(CallError::Status(other)),
    }
}

#[derive(Deserialize)]
struct MessageJson {
    message: String,
}

/// The `message` of an error answer as plain text: control characters become
/// spaces, the spaces around go, and a long text is cut to [`MESSAGE_CAP`]
/// characters with `…` at the end. An empty message is `None`.
fn server_message(body: &str) -> Option<String> {
    let m: MessageJson = serde_json::from_str(body).ok()?;
    let plain: String = m
        .message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let plain = plain.trim();
    if plain.is_empty() {
        return None;
    }
    if plain.chars().count() <= MESSAGE_CAP {
        return Some(plain.to_owned());
    }
    let mut cut: String = plain.chars().take(MESSAGE_CAP - 1).collect();
    cut.push('…');
    Some(cut)
}

/// The command that fetches the head of a pull request into the open
/// repository. The person types the name of the remote that points to GitHub.
pub fn fetch_hint(number: u64) -> String {
    format!("git fetch <github remote> pull/{number}/head")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = include_str!("../tests/fixtures/github/list-page.json");
    const FORK: &str = include_str!("../tests/fixtures/github/fork-pull.json");
    const NOT_FOUND: &str = include_str!("../tests/fixtures/github/not-found.json");
    const RATE_LIMIT: &str = include_str!("../tests/fixtures/github/rate-limit.json");
    const MOVED: &str = include_str!("../tests/fixtures/github/moved.json");

    fn repo(text: &str) -> Repository {
        Repository::parse(text).unwrap()
    }

    fn parsed(address: &str) -> Option<(String, String, u64)> {
        parse_pull_request_url(address).map(|p| (p.instance, p.repository, p.number))
    }

    #[test]
    fn a_pull_request_url_gives_owner_repo_and_number() {
        assert_eq!(
            parsed("https://github.com/octo-org/app/pull/12"),
            Some(("https://github.com".into(), "octo-org/app".into(), 12))
        );
        assert_eq!(
            parsed("  https://github.com/a/b.c_d-e/pull/9007199254740991  "),
            Some((
                "https://github.com".into(),
                "a/b.c_d-e".into(),
                JS_SAFE_NUMBER
            ))
        );
    }

    #[test]
    fn a_sub_page_query_and_fragment_are_accepted() {
        for address in [
            "https://github.com/o/r/pull/5/",
            "https://github.com/o/r/pull/5/files",
            "https://github.com/o/r/pull/5/commits/",
            "https://github.com/o/r/pull/5/checks",
            "https://github.com/o/r/pull/5?w=1",
            "https://github.com/o/r/pull/5#discussion_r1",
            "https://github.com/o/r/pull/5/files?diff=split#diff-abc",
            "HTTPS://GitHub.com/o/r/pull/5",
        ] {
            assert_eq!(
                parsed(address),
                Some(("https://github.com".into(), "o/r".into(), 5)),
                "{address}"
            );
        }
    }

    #[test]
    fn another_host_a_bad_name_or_number_is_refused() {
        for address in [
            "",
            "github.com/o/r/pull/5",
            "http://github.com/o/r/pull/5",
            "https://www.github.com/o/r/pull/5",
            "https://github.com.evil.example/o/r/pull/5",
            "https://evil.example/github.com/o/r/pull/5",
            "https://user@github.com/o/r/pull/5",
            "https://github.com:443/o/r/pull/5",
            "https://github.com/o/r/pulls/5",
            "https://github.com/o/r/pull/5/changes",
            "https://github.com/o/r/pull/5/files/x",
            "https://github.com/o/r/issues/5",
            "https://github.com/o/r/pull/0",
            "https://github.com/o/r/pull/-1",
            "https://github.com/o/r/pull/+5",
            "https://github.com/o/r/pull/5a",
            "https://github.com/o/r/pull/9007199254740992",
            "https://github.com/o/r/pull/99999999999999999999999",
            "https://github.com/o/r/pull/",
            "https://github.com/o/pull/5",
            "https://github.com//r/pull/5",
            "https://github.com/o/./pull/5",
            "https://github.com/o/../pull/5",
            "https://github.com/o_x/r/pull/5",
            "https://github.com/o/r%2Fx/pull/5",
            "https://github.com/o/r x/pull/5",
            "https://github.com/x/y/z/pull/5",
            &format!("https://github.com/{}/r/pull/5", "a".repeat(40)),
            &format!("https://github.com/o/{}/pull/5", "a".repeat(101)),
        ] {
            assert_eq!(parsed(address), None, "{address}");
        }
        // The longest names are accepted.
        let long = format!(
            "https://github.com/{}/{}/pull/1",
            "a".repeat(39),
            "b".repeat(100)
        );
        assert!(parsed(&long).is_some());
    }

    #[test]
    fn names_are_lowercased() {
        assert_eq!(
            parsed("https://github.com/Octo-Org/My.App/pull/3"),
            Some(("https://github.com".into(), "octo-org/my.app".into(), 3))
        );
        assert_eq!(repo(" Octo-Org/App ").path(), "octo-org/app");
        for bad in [
            "", "o", "o/", "/r", "o/r/x", "o/.", "o/..", "o_x/r", "o/r?x",
        ] {
            assert_eq!(Repository::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_https_github_com_is_github() {
        assert!(is_github("https://github.com"));
        assert!(is_github("https://GitHub.com/"));
        for other in [
            "http://github.com",
            "https://github.com/o",
            "https://api.github.com",
            "https://h.example",
            "",
        ] {
            assert!(!is_github(other), "{other}");
        }
    }

    #[test]
    fn the_list_url_has_state_sort_and_page() {
        let e = Endpoints::production();
        assert_eq!(
            list_url(&e, &repo("o/r"), ListState::Open, 0).as_deref(),
            Some(
                "https://api.github.com/repos/o/r/pulls?state=open&sort=created&direction=desc&per_page=100&page=1"
            )
        );
        assert_eq!(
            list_url(&e, &repo("o/r"), ListState::All, 200).as_deref(),
            Some(
                "https://api.github.com/repos/o/r/pulls?state=all&sort=created&direction=desc&per_page=100&page=3"
            )
        );
        // An offset that is not at the start of a page is refused.
        assert_eq!(list_url(&e, &repo("o/r"), ListState::All, 50), None);
        let local = Endpoints::at("http://127.0.0.1:9", "http://127.0.0.1:9/api/");
        assert_eq!(
            pull_url(&local, &repo("o/r"), 7).as_deref(),
            Some("http://127.0.0.1:9/api/repos/o/r/pulls/7")
        );
        assert_eq!(pull_url(&e, &repo("o/r"), 0), None);
        assert_eq!(pull_url(&e, &repo("o/r"), JS_SAFE_NUMBER + 1), None);
    }

    #[test]
    fn a_page_from_the_docs_maps_to_neutral_pull_requests() {
        let list = pull_requests_from_json(LIST, &repo("Octo-Org/App")).unwrap();
        let shown: Vec<(&str, &str, u64, &str, bool)> = list
            .iter()
            .map(|p| {
                (
                    p.reference.instance.as_str(),
                    p.reference.repository.as_str(),
                    p.reference.number,
                    p.title.as_str(),
                    p.open,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "https://github.com",
                    "octo-org/app",
                    12,
                    "Add the <b>parser</b>",
                    true
                ),
                ("https://github.com", "octo-org/app", 9, "Old work", false),
            ]
        );
        assert!(pull_requests_from_json("{}", &repo("o/r")).is_err());
    }

    #[test]
    fn a_fork_pull_request_gives_head_and_base_sha() {
        assert_eq!(
            revision_points(FORK).unwrap(),
            RevisionPoints {
                head: "3".repeat(40),
                target_head: "4".repeat(40),
            }
        );
    }

    #[test]
    fn a_null_head_repo_is_accepted() {
        let json = FORK.replace(
            r#""repo": { "id": 555, "full_name": "forker/app", "fork": true }"#,
            r#""repo": null"#,
        );
        assert!(json.contains(r#""repo": null"#));
        assert_eq!(revision_points(&json).unwrap().head, "3".repeat(40));
        assert!(revision_points(r#"{"number":1,"head":{}}"#).is_err());
    }

    #[test]
    fn each_status_maps_to_its_error() {
        assert_eq!(check_status(200, LIST), Ok(()));
        assert_eq!(check_status(401, "{}"), Err(CallError::Unauthorized));
        assert_eq!(check_status(404, NOT_FOUND), Err(CallError::NotFound));
        assert_eq!(check_status(403, RATE_LIMIT), Err(CallError::RateLimited));
        assert_eq!(
            check_status(
                403,
                r#"{"message":"You have exceeded a secondary rate limit."}"#
            ),
            Err(CallError::RateLimited)
        );
        assert_eq!(check_status(429, "{}"), Err(CallError::RateLimited));
        assert_eq!(
            check_status(
                403,
                r#"{"message":"Resource not accessible by integration"}"#
            ),
            Err(CallError::Forbidden(Some(
                "Resource not accessible by integration".into()
            )))
        );
        assert_eq!(check_status(403, "<html>"), Err(CallError::Forbidden(None)));
        assert_eq!(check_status(301, MOVED), Err(CallError::Moved));
        assert_eq!(check_status(502, "bad"), Err(CallError::Status(502)));
        assert_eq!(check_status(204, ""), Err(CallError::Status(204)));
    }

    #[test]
    fn a_long_server_message_is_capped() {
        let long = format!(
            r#"{{"message":"{}\u0007\n{}"}}"#,
            "a".repeat(150),
            "b".repeat(150)
        );
        let Err(CallError::Forbidden(Some(text))) = check_status(403, &long) else {
            panic!("expected a message");
        };
        assert_eq!(text.chars().count(), MESSAGE_CAP);
        assert!(text.ends_with('…'), "{text}");
        assert!(!text.chars().any(char::is_control), "{text:?}");
        // An empty message is no message.
        assert_eq!(
            check_status(403, r#"{"message":"  "}"#),
            Err(CallError::Forbidden(None))
        );
    }

    #[test]
    fn the_fetch_hint_names_the_pull_ref() {
        assert_eq!(fetch_hint(42), "git fetch <github remote> pull/42/head");
    }
}
