//! Read the review threads of a GitHub pull request, and the rules of a reply,
//! a resolve and a reopen (G-03).
//!
//! These are the rules only. The desktop app sends the requests through a
//! [`Transport`](crate::transport::Transport). The calls and the fields come
//! from the GitHub docs, API version 2022-11-28:
//! - REST review comments: <https://docs.github.com/en/rest/pulls/comments>.
//! - GraphQL `PullRequestReviewThread`, `resolveReviewThread` and
//!   `unresolveReviewThread`: <https://docs.github.com/en/graphql/reference>.
//!
//! The query text is fixed. The owner, the name, the number, the cursor and
//! the thread ID go only in `variables`, never in the query text.

use crate::github::{RestComment, ThreadState, parse_review_comments};
use crate::github_auth::Endpoints;
use crate::github_pulls::{CallError, JS_SAFE_NUMBER, MESSAGE_CAP, Repository};
use crate::{Actions, MARKER_START};
use serde::Deserialize;
use serde_json::json;

/// The most items that one page asks for.
pub const PAGE_SIZE: u32 = 100;
/// The most pages that one read asks for: 3,000 comments or threads.
pub const PAGE_CAP: u32 = 30;
/// The longest reply that Diffy sends, in characters.
pub const MAX_REPLY_CHARS: usize = 65_536;

/// What a read gave. `capped`: it stopped at [`PAGE_CAP`] and more exist.
#[derive(Debug, PartialEq, Eq)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub capped: bool,
}

/// Why an answer of GitHub cannot be used.
#[derive(Debug, PartialEq, Eq)]
pub enum AnswerError {
    /// GitHub gave an error, also with the status 200 (GraphQL).
    Api(CallError),
    /// The answer is not what GitHub sends.
    Bad,
}

/// Why a read stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError<E> {
    /// The request failed: the error of the caller.
    Call(E),
    Answer(AnswerError),
}

/// The URL of one page of the review comments of a pull request.
pub fn comments_url(
    endpoints: &Endpoints,
    repository: &Repository,
    number: u64,
    page: u32,
) -> Option<String> {
    ((1..=JS_SAFE_NUMBER).contains(&number) && page >= 1).then(|| {
        endpoints.api_url(&format!(
            "repos/{}/pulls/{number}/comments?per_page={PAGE_SIZE}&page={page}",
            repository.path()
        ))
    })
}

/// Read every review comment, page by page, until a page has fewer than
/// [`PAGE_SIZE`] comments or [`PAGE_CAP`] pages were read. After a full last
/// page it asks for one more page, only to know whether more exist. `get` sends one GET
/// and gives the body of an answer with the status 200.
pub fn read_comments<E>(
    endpoints: &Endpoints,
    repository: &Repository,
    number: u64,
    get: impl FnMut(&str) -> Result<String, E>,
) -> Result<Paged<RestComment>, ReadError<E>> {
    read_pages(
        |page| comments_url(endpoints, repository, number, page),
        |body| parse_review_comments(body).ok(),
        get,
    )
}

/// Read a REST list page by page, as [`read_comments`] says. `url` gives the
/// URL of a page (from 1), and `parse` reads one page.
pub(crate) fn read_pages<T, E>(
    url: impl Fn(u32) -> Option<String>,
    parse: impl Fn(&str) -> Option<Vec<T>>,
    mut get: impl FnMut(&str) -> Result<String, E>,
) -> Result<Paged<T>, ReadError<E>> {
    let mut page_of = |page: u32| -> Result<Vec<T>, ReadError<E>> {
        let url = url(page).ok_or(ReadError::Answer(AnswerError::Bad))?;
        let body = get(&url).map_err(ReadError::Call)?;
        parse(&body).ok_or(ReadError::Answer(AnswerError::Bad))
    };
    let mut items = Vec::new();
    for page in 1..=PAGE_CAP {
        let list = page_of(page)?;
        let full = list.len() >= PAGE_SIZE as usize;
        items.extend(list);
        if !full {
            return Ok(Paged {
                items,
                capped: false,
            });
        }
    }
    // Only to know whether more exist: the items of this page are not kept.
    let more = page_of(PAGE_CAP + 1)?;
    Ok(Paged {
        items,
        capped: !more.is_empty(),
    })
}

/// The query of one page of review threads. Only the first comment of each
/// thread is asked for: its ID links the thread to the REST comments.
pub const THREADS_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!, $cursor: String) { repository(owner: $owner, name: $name) { pullRequest(number: $number) { reviewThreads(first: 100, after: $cursor) { pageInfo { hasNextPage endCursor } nodes { id isResolved viewerCanReply viewerCanResolve viewerCanUnresolve comments(first: 1) { nodes { id } } } } } } }";

/// The body of the request for one page of review threads.
pub fn threads_request(repository: &Repository, number: u64, cursor: Option<&str>) -> String {
    json!({
        "query": THREADS_QUERY,
        "variables": {
            "owner": repository.owner(),
            "name": repository.name(),
            "number": number,
            "cursor": cursor,
        }
    })
    .to_string()
}

/// One thread from GraphQL: its state, and the ID of its first comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    /// The ID of the first comment: the REST `node_id`. `None` for a thread
    /// with no comment that the account can see.
    pub first_comment: Option<String>,
    pub state: ThreadState,
}

/// One page of threads, and the cursor of the next page.
#[derive(Debug, PartialEq, Eq)]
pub struct ThreadsPage {
    pub threads: Vec<ThreadInfo>,
    pub next: Option<String>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    data: Option<serde_json::Value>,
    #[serde(default)]
    errors: Option<Vec<GraphqlError>>,
}

/// A text from GitHub as plain text: control characters become spaces, the
/// spaces around go, and a long text is cut to [`MESSAGE_CAP`] characters.
fn plain(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= MESSAGE_CAP {
        return Some(text.to_owned());
    }
    let mut cut: String = text.chars().take(MESSAGE_CAP - 1).collect();
    cut.push('…');
    Some(cut)
}

/// The `data` of a GraphQL answer. An `errors` array is an error, also with
/// the status 200: GitHub answers a query error with 200.
pub fn graphql_data(json: &str) -> Result<serde_json::Value, AnswerError> {
    let e: Envelope = serde_json::from_str(json).map_err(|_| AnswerError::Bad)?;
    if let Some(first) = e.errors.as_ref().and_then(|list| list.first()) {
        let message = plain(&first.message);
        return Err(AnswerError::Api(match first.kind.as_deref() {
            Some("RATE_LIMITED") => CallError::RateLimited,
            Some("NOT_FOUND") => CallError::NotFound,
            Some("FORBIDDEN") => CallError::Forbidden(message),
            _ => CallError::Query(message),
        }));
    }
    e.data.filter(|d| !d.is_null()).ok_or(AnswerError::Bad)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfoJson {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct IdJson {
    id: String,
}

#[derive(Deserialize)]
struct CommentsJson {
    nodes: Vec<IdJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadJson {
    id: String,
    is_resolved: bool,
    viewer_can_reply: bool,
    viewer_can_resolve: bool,
    viewer_can_unresolve: bool,
    comments: CommentsJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadsJson {
    page_info: PageInfoJson,
    nodes: Vec<ThreadJson>,
}

impl ThreadJson {
    fn state(&self) -> ThreadState {
        ThreadState {
            thread_id: self.id.clone(),
            resolved: self.is_resolved,
            actions: Actions {
                reply: self.viewer_can_reply,
                resolve: self.viewer_can_resolve,
                reopen: self.viewer_can_unresolve,
            },
        }
    }
}

/// Read one page of threads. A missing pull request is `NotFound`.
pub fn parse_threads_page(json: &str) -> Result<ThreadsPage, AnswerError> {
    let data = graphql_data(json)?;
    let threads = data
        .pointer("/repository/pullRequest/reviewThreads")
        .filter(|v| !v.is_null())
        .ok_or(AnswerError::Api(CallError::NotFound))?;
    let t: ThreadsJson = serde_json::from_value(threads.clone()).map_err(|_| AnswerError::Bad)?;
    let next = t
        .page_info
        .has_next_page
        .then_some(t.page_info.end_cursor)
        .flatten();
    Ok(ThreadsPage {
        threads: t
            .nodes
            .iter()
            .map(|n| ThreadInfo {
                first_comment: n.comments.nodes.first().map(|c| c.id.clone()),
                state: n.state(),
            })
            .collect(),
        next,
    })
}

/// Read every review thread, page by page, following the end cursor, until
/// the last page or [`PAGE_CAP`] pages. `post` sends one GraphQL request body
/// and gives the body of an answer with the status 200.
pub fn read_threads<E>(
    repository: &Repository,
    number: u64,
    mut post: impl FnMut(&str) -> Result<String, E>,
) -> Result<Paged<ThreadInfo>, ReadError<E>> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGE_CAP {
        let body = post(&threads_request(repository, number, cursor.as_deref()))
            .map_err(ReadError::Call)?;
        let page = parse_threads_page(&body).map_err(ReadError::Answer)?;
        items.extend(page.threads);
        match page.next {
            Some(next) => cursor = Some(next),
            None => {
                return Ok(Paged {
                    items,
                    capped: false,
                });
            }
        }
    }
    Ok(Paged {
        items,
        capped: true,
    })
}

/// The query that reads one thread by its ID, with the pull request that it
/// belongs to. Resolve and reopen read first, and a lost answer is confirmed
/// with the same read.
pub const THREAD_QUERY: &str = "query($id: ID!) { node(id: $id) { ... on PullRequestReviewThread { id isResolved viewerCanResolve viewerCanUnresolve pullRequest { number repository { nameWithOwner } } } } }";

pub fn thread_request(thread_id: &str) -> String {
    json!({ "query": THREAD_QUERY, "variables": { "id": thread_id } }).to_string()
}

/// One thread as the node read gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadNode {
    pub thread_id: String,
    pub resolved: bool,
    pub can_resolve: bool,
    pub can_unresolve: bool,
    /// `owner/repo`, in lower case.
    pub repository: String,
    pub number: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoJson {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct PullJson {
    number: u64,
    repository: RepoJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeJson {
    id: String,
    is_resolved: bool,
    viewer_can_resolve: bool,
    viewer_can_unresolve: bool,
    pull_request: PullJson,
}

/// Read the answer of [`thread_request`]. A node that is not a thread, or no
/// node, is `NotFound`.
pub fn parse_thread_node(json: &str) -> Result<ThreadNode, AnswerError> {
    let data = graphql_data(json)?;
    let node = data
        .get("node")
        .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
        .ok_or(AnswerError::Api(CallError::NotFound))?;
    let n: NodeJson = serde_json::from_value(node.clone()).map_err(|_| AnswerError::Bad)?;
    Ok(ThreadNode {
        thread_id: n.id,
        resolved: n.is_resolved,
        can_resolve: n.viewer_can_resolve,
        can_unresolve: n.viewer_can_unresolve,
        repository: n
            .pull_request
            .repository
            .name_with_owner
            .to_ascii_lowercase(),
        number: n.pull_request.number,
    })
}

const RESOLVE: &str = "mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { thread { id isResolved } } }";
const UNRESOLVE: &str = "mutation($id: ID!) { unresolveReviewThread(input: {threadId: $id}) { thread { id isResolved } } }";

/// The body of the mutation that resolves (`true`) or reopens (`false`) a
/// thread. The thread ID is a variable.
pub fn set_resolved_request(thread_id: &str, resolved: bool) -> String {
    let query = if resolved { RESOLVE } else { UNRESOLVE };
    json!({ "query": query, "variables": { "id": thread_id } }).to_string()
}

/// Read the answer of the mutation: whether the thread is resolved now.
pub fn parse_set_resolved(json: &str) -> Result<bool, AnswerError> {
    let data = graphql_data(json)?;
    [
        "/resolveReviewThread/thread/isResolved",
        "/unresolveReviewThread/thread/isResolved",
    ]
    .iter()
    .find_map(|p| data.pointer(p).and_then(serde_json::Value::as_bool))
    .ok_or(AnswerError::Bad)
}

/// The URL that a reply goes to. GitHub takes a reply to the first comment of
/// a thread only: a reply to a reply is not supported.
pub fn reply_url(
    endpoints: &Endpoints,
    repository: &Repository,
    number: u64,
    root_comment: u64,
) -> Option<String> {
    (1..=JS_SAFE_NUMBER).contains(&number).then(|| {
        endpoints.api_url(&format!(
            "repos/{}/pulls/{number}/comments/{root_comment}/replies",
            repository.path()
        ))
    })
}

pub fn reply_body(text: &str) -> String {
    json!({ "body": text }).to_string()
}

/// Why a reply cannot go: it is empty, too long, or holds a Diffy marker.
pub fn reply_problem(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some("type a reply first".into());
    }
    let n = text.chars().count();
    if n > MAX_REPLY_CHARS {
        return Some(format!(
            "the reply has {n} characters, and GitHub takes at most {MAX_REPLY_CHARS}"
        ));
    }
    if text.contains(MARKER_START) {
        return Some(
            "the reply holds a Diffy marker (<!-- diffy:), which is kept for published findings: remove it"
                .into(),
        );
    }
    None
}

/// Whether the comments hold a new reply to `root_comment` by `login` with
/// this text. A lost answer to a reply is confirmed with it. Only a comment
/// with an ID above `known_max` counts: GitHub comment IDs only grow, so an
/// older reply with the same text, which the last read had, does not confirm
/// a lost one. GitHub can keep line ends as `\r\n`, and the spaces at the end
/// do not count.
pub fn reply_found(
    comments: &[RestComment],
    root_comment: u64,
    known_max: u64,
    login: &str,
    text: &str,
) -> bool {
    let norm = |t: &str| t.replace("\r\n", "\n").trim_end().to_owned();
    let want = norm(text);
    comments.iter().any(|c| {
        c.id > known_max
            && c.in_reply_to_id == Some(root_comment)
            && c.author().eq_ignore_ascii_case(login)
            && norm(&c.body) == want
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMENTS: &str = include_str!("../tests/fixtures/github/review-comments.json");
    const PAGE_1: &str = include_str!("../tests/fixtures/github/review-threads-page-1.json");
    const PAGE_2: &str = include_str!("../tests/fixtures/github/review-threads-page-2.json");
    const ERRORS: &str = include_str!("../tests/fixtures/github/graphql-errors.json");
    const RATE: &str = include_str!("../tests/fixtures/github/graphql-rate-limited.json");

    fn repo() -> Repository {
        Repository::parse("Octo-Org/App").unwrap()
    }

    /// A page of `n` comments, each its own thread.
    fn page_of(n: usize, from: usize) -> String {
        let items: Vec<String> = (from..from + n)
            .map(|i| {
                format!(
                    r#"{{"id":{i},"node_id":"n{i}","path":"p","commit_id":"h","line":1,"body":"b"}}"#
                )
            })
            .collect();
        format!("[{}]", items.join(","))
    }

    #[test]
    fn the_comments_url_has_per_page_and_page() {
        let e = Endpoints::production();
        assert_eq!(
            comments_url(&e, &repo(), 5, 2).as_deref(),
            Some("https://api.github.com/repos/octo-org/app/pulls/5/comments?per_page=100&page=2")
        );
        assert_eq!(comments_url(&e, &repo(), 0, 1), None);
        assert_eq!(comments_url(&e, &repo(), 5, 0), None);
        assert_eq!(comments_url(&e, &repo(), JS_SAFE_NUMBER + 1, 1), None);
    }

    #[test]
    fn reading_stops_at_a_short_page() {
        let mut urls = Vec::new();
        let read = read_comments(&Endpoints::production(), &repo(), 5, |url| {
            urls.push(url.to_owned());
            Ok::<_, String>(if urls.len() == 1 {
                page_of(100, 0)
            } else {
                page_of(3, 100)
            })
        })
        .unwrap();
        assert_eq!((read.items.len(), read.capped), (103, false));
        assert_eq!(urls.len(), 2);
        assert!(urls[1].ends_with("&page=2"), "{}", urls[1]);
        // The fixture is one short page.
        let read = read_comments(&Endpoints::production(), &repo(), 5, |_| {
            Ok::<_, String>(COMMENTS.into())
        })
        .unwrap();
        assert_eq!(read.items.len(), 7);
    }

    #[test]
    fn reading_stops_at_the_page_cap_and_says_so() {
        let mut n = 0;
        let read = read_comments(&Endpoints::production(), &repo(), 5, |_| {
            n += 1;
            Ok::<_, String>(page_of(100, n * 100))
        })
        .unwrap();
        // One more page is asked for, only to know whether more exist.
        assert_eq!(n, PAGE_CAP as usize + 1);
        assert_eq!((read.items.len(), read.capped), (3000, true));
        // Exactly 3,000 comments: the next page is empty, so nothing is capped.
        let mut n = 0;
        let read = read_comments(&Endpoints::production(), &repo(), 5, |_| {
            n += 1;
            Ok::<_, String>(if n <= PAGE_CAP as usize {
                page_of(100, n * 100)
            } else {
                "[]".to_owned()
            })
        })
        .unwrap();
        assert_eq!((read.items.len(), read.capped), (3000, false));
    }

    #[test]
    fn a_failed_page_or_a_bad_answer_stops_the_read() {
        let e = read_comments(&Endpoints::production(), &repo(), 5, |_| Err("down"));
        assert_eq!(e.unwrap_err(), ReadError::Call("down"));
        let e = read_comments(&Endpoints::production(), &repo(), 5, |_| {
            Ok::<_, String>("{}".into())
        });
        assert_eq!(e.unwrap_err(), ReadError::Answer(AnswerError::Bad));
        let e = read_comments(&Endpoints::production(), &repo(), 0, |_| {
            Ok::<_, String>("[]".into())
        });
        assert_eq!(e.unwrap_err(), ReadError::Answer(AnswerError::Bad));
    }

    #[test]
    fn the_query_sends_owner_name_number_and_cursor_as_variables() {
        let body = threads_request(&repo(), 5, Some("Y3Vy\"x"));
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["query"], THREADS_QUERY);
        assert_eq!(
            v["variables"],
            json!({"owner": "octo-org", "name": "app", "number": 5, "cursor": "Y3Vy\"x"})
        );
        for text in ["octo-org", "Y3Vy"] {
            assert!(!THREADS_QUERY.contains(text));
        }
        let first: serde_json::Value =
            serde_json::from_str(&threads_request(&repo(), 5, None)).unwrap();
        assert!(first["variables"]["cursor"].is_null());
        // The thread read and the mutations take the ID as a variable too.
        for (body, query) in [
            (thread_request("PRRT_x"), THREAD_QUERY),
            (set_resolved_request("PRRT_x", true), RESOLVE),
            (set_resolved_request("PRRT_x", false), UNRESOLVE),
        ] {
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["query"], query);
            assert_eq!(v["variables"], json!({"id": "PRRT_x"}));
            assert!(!query.contains("PRRT_x"));
        }
    }

    #[test]
    fn threads_follow_the_end_cursor() {
        let mut bodies = Vec::new();
        let read = read_threads(&repo(), 5, |body| {
            bodies.push(body.to_owned());
            Ok::<_, String>(if bodies.len() == 1 { PAGE_1 } else { PAGE_2 }.into())
        })
        .unwrap();
        assert_eq!(bodies.len(), 2);
        let second: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
        assert_eq!(second["variables"]["cursor"], "Y3Vyc29yOnYyOpK0");
        assert!(!read.capped);
        assert_eq!(read.items.len(), 6);
        assert_eq!(
            read.items[0].first_comment.as_deref(),
            Some("PRRC_kwDOAroot10")
        );
        assert_eq!(read.items[0].state.thread_id, "PRRT_kwDOAthread10");
        assert_eq!(
            read.items[5].first_comment, None,
            "a thread with no comment"
        );
        // A page that always has a next page stops at the cap.
        let mut n = 0;
        let read = read_threads(&repo(), 5, |_| {
            n += 1;
            Ok::<_, String>(PAGE_1.into())
        })
        .unwrap();
        assert_eq!((n, read.capped), (PAGE_CAP as usize, true));
        // A failed request stops the read.
        assert_eq!(
            read_threads(&repo(), 5, |_| Err(7)).unwrap_err(),
            ReadError::Call(7)
        );
    }

    #[test]
    fn viewer_flags_become_the_actions() {
        let page = parse_threads_page(PAGE_1).unwrap();
        let resolved = &page.threads[1].state;
        assert!(resolved.resolved);
        assert_eq!(
            resolved.actions,
            Actions {
                reply: true,
                resolve: false,
                reopen: true
            }
        );
        assert_eq!(page.threads[2].state.actions, Actions::default());
        assert_eq!(page.next.as_deref(), Some("Y3Vyc29yOnYyOpK0"));
        assert_eq!(parse_threads_page(PAGE_2).unwrap().next, None);
    }

    #[test]
    fn errors_with_status_200_are_an_error() {
        assert_eq!(
            parse_threads_page(ERRORS),
            Err(AnswerError::Api(CallError::NotFound))
        );
        let other = r#"{"errors":[{"type":"INTERNAL","message":"Something\nwent wrong"}]}"#;
        assert_eq!(
            graphql_data(other),
            Err(AnswerError::Api(CallError::Query(Some(
                "Something went wrong".into()
            ))))
        );
        let forbidden = r#"{"errors":[{"type":"FORBIDDEN","message":"Resource not accessible by integration"}]}"#;
        assert_eq!(
            graphql_data(forbidden),
            Err(AnswerError::Api(CallError::Forbidden(Some(
                "Resource not accessible by integration".into()
            ))))
        );
        let long = format!(r#"{{"errors":[{{"message":"{}"}}]}}"#, "x".repeat(300));
        let Err(AnswerError::Api(CallError::Query(Some(m)))) = graphql_data(&long) else {
            panic!("a capped message");
        };
        assert_eq!(m.chars().count(), MESSAGE_CAP);
        assert_eq!(
            graphql_data(r#"{"errors":[{"message":" "}]}"#),
            Err(AnswerError::Api(CallError::Query(None)))
        );
        // No data and no error, bad JSON, or a page of another shape.
        for bad in ["{}", r#"{"data":null}"#, "<html>"] {
            assert_eq!(graphql_data(bad), Err(AnswerError::Bad), "{bad}");
        }
        assert_eq!(
            parse_threads_page(r#"{"data":{"repository":{"pullRequest":null}}}"#),
            Err(AnswerError::Api(CallError::NotFound))
        );
        assert_eq!(
            parse_threads_page(
                r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":1}}}}}"#
            ),
            Err(AnswerError::Bad)
        );
        assert_eq!(
            read_threads(&repo(), 5, |_| Ok::<_, String>(ERRORS.into())).unwrap_err(),
            ReadError::Answer(AnswerError::Api(CallError::NotFound))
        );
    }

    #[test]
    fn rate_limited_maps_to_the_rate_limit_message() {
        assert_eq!(
            parse_threads_page(RATE),
            Err(AnswerError::Api(CallError::RateLimited))
        );
    }

    #[test]
    fn a_thread_node_names_its_pull_request() {
        let json = r#"{"data":{"node":{"id":"PRRT_x","isResolved":true,
          "viewerCanResolve":false,"viewerCanUnresolve":true,
          "pullRequest":{"number":5,"repository":{"nameWithOwner":"Octo-Org/App"}}}}}"#;
        assert_eq!(
            parse_thread_node(json).unwrap(),
            ThreadNode {
                thread_id: "PRRT_x".into(),
                resolved: true,
                can_resolve: false,
                can_unresolve: true,
                repository: "octo-org/app".into(),
                number: 5,
            }
        );
        // No node, or a node of another type (an empty object), is not found.
        for json in [r#"{"data":{"node":null}}"#, r#"{"data":{"node":{}}}"#] {
            assert_eq!(
                parse_thread_node(json),
                Err(AnswerError::Api(CallError::NotFound))
            );
        }
        assert_eq!(
            parse_thread_node(r#"{"data":{"node":{"id":1}}}"#),
            Err(AnswerError::Bad)
        );
    }

    #[test]
    fn a_mutation_answer_gives_the_new_state() {
        let r = r#"{"data":{"resolveReviewThread":{"thread":{"id":"T","isResolved":true}}}}"#;
        let u = r#"{"data":{"unresolveReviewThread":{"thread":{"id":"T","isResolved":false}}}}"#;
        assert_eq!(parse_set_resolved(r), Ok(true));
        assert_eq!(parse_set_resolved(u), Ok(false));
        assert_eq!(parse_set_resolved(r#"{"data":{}}"#), Err(AnswerError::Bad));
        assert_eq!(
            parse_set_resolved(RATE),
            Err(AnswerError::Api(CallError::RateLimited))
        );
    }

    #[test]
    fn a_reply_goes_to_the_first_comment_and_is_checked() {
        assert_eq!(
            reply_url(&Endpoints::production(), &repo(), 5, 10).as_deref(),
            Some("https://api.github.com/repos/octo-org/app/pulls/5/comments/10/replies")
        );
        assert_eq!(reply_url(&Endpoints::production(), &repo(), 0, 10), None);
        let v: serde_json::Value = serde_json::from_str(&reply_body("a \"b\"\n")).unwrap();
        assert_eq!(v, json!({"body": "a \"b\"\n"}));
        assert!(reply_problem(" \n").unwrap().contains("type a reply"));
        assert!(reply_problem(&"x".repeat(MAX_REPLY_CHARS)).is_none());
        let long = reply_problem(&"é".repeat(MAX_REPLY_CHARS + 1)).unwrap();
        assert!(long.contains("65536"), "{long}");
        assert!(
            reply_problem("ok\n<!-- diffy:f=1 a=r1 -->")
                .unwrap()
                .contains("marker")
        );
        assert!(reply_problem("Thanks, fixed.").is_none());
    }

    #[test]
    fn a_posted_reply_is_found_by_its_author_and_text() {
        let json = r#"[
          {"id": 10, "node_id": "a", "path": "p", "commit_id": "h", "line": 1, "body": "Q", "user": {"login": "alice"}},
          {"id": 12, "node_id": "b", "path": "p", "commit_id": "h", "line": 1, "in_reply_to_id": 10,
           "body": "Done.\r\nThanks. ", "user": {"login": "Octocat"}}
        ]"#;
        let c = parse_review_comments(json).unwrap();
        assert!(reply_found(&c, 10, 11, "octocat", "Done.\nThanks."));
        assert!(!reply_found(&c, 10, 11, "alice", "Done.\nThanks."));
        assert!(!reply_found(&c, 10, 11, "octocat", "Done."));
        assert!(!reply_found(&c, 11, 11, "octocat", "Done.\nThanks."));
        // A reply that the last read had already is not a new one.
        assert!(!reply_found(&c, 10, 12, "octocat", "Done.\nThanks."));
    }
}
