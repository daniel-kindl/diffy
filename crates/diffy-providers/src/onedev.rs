//! OneDev instances and tokens (O-01, Q86).
//!
//! This module holds the rules only. The network and the OS credential store
//! sit behind the [`Transport`] and [`CredentialStore`] traits, so the rules
//! are tested without either. A token is only passed to the store and the
//! transport. It is never in an [`Account`], in a `Debug` output or in an
//! error. A host name must be ASCII (no IDN support yet). The response
//! formats of the two calls are assumptions until O-06 runs against a real
//! server.

use serde::Deserialize;
use std::collections::BTreeMap;

/// A normalised instance URL. One account belongs to one URL.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstanceUrl(String);

#[derive(Debug, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    /// Only `http` and `https` are allowed.
    Scheme,
    NoHost,
    /// A user name, a password, a query or a fragment in the URL.
    Extra,
    /// The host or the port is not valid.
    Host,
}

/// Split `host[:port]`. The host is a name or a bracketed IPv6 address.
fn split_host(authority: &str) -> Result<(String, Option<u16>), UrlError> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']').ok_or(UrlError::Host)?;
        let inner = &rest[..end];
        let after = &rest[end + 1..];
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p),
            None if after.is_empty() => None,
            None => return Err(UrlError::Host),
        };
        let host = inner
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| UrlError::Host)?;
        (format!("[{host}]"), port)
    } else {
        let (h, p) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        // One trailing dot names the same host, so it is removed.
        let h = h.strip_suffix('.').unwrap_or(h);
        let label_ok = |l: &str| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        let all_digits = |l: &str| l.bytes().all(|b| b.is_ascii_digit());
        let labels: Vec<&str> = h.split('.').collect();
        // A last label of digits or `0x` is read as an IPv4 address by a
        // standard URL parser. Only four decimal numbers are accepted.
        let last = labels[labels.len() - 1];
        let numeric = all_digits(last) || last.to_ascii_lowercase().starts_with("0x");
        let ok = labels.iter().all(|l| label_ok(l))
            && (!numeric || (labels.len() == 4 && h.parse::<std::net::Ipv4Addr>().is_ok()));
        if !ok {
            return Err(UrlError::Host);
        }
        (h.to_string(), p)
    };
    let port = match port {
        None => None,
        Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => match p.parse::<u16>() {
            Ok(n) if n != 0 => Some(n),
            _ => return Err(UrlError::Host),
        },
        Some(_) => return Err(UrlError::Host),
    };
    Ok((host, port))
}

impl InstanceUrl {
    pub fn parse(input: &str) -> Result<Self, UrlError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(UrlError::Empty);
        }
        let (scheme, rest) = input.split_once("://").ok_or(UrlError::Scheme)?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(UrlError::Scheme);
        }
        if rest.contains(['?', '#']) {
            return Err(UrlError::Extra);
        }
        let (host, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        if host.contains('@') {
            return Err(UrlError::Extra);
        }
        if host.is_empty() {
            return Err(UrlError::NoHost);
        }
        let (name, port) = split_host(host)?;
        let default = if scheme == "https" { 443 } else { 80 };
        let port = match port {
            Some(p) if p != default => format!(":{p}"),
            _ => String::new(),
        };
        if path.contains(['\\', ' ']) || path.chars().any(char::is_control) {
            return Err(UrlError::Extra);
        }
        let path = path.trim_end_matches('/');
        Ok(Self(format!(
            "{scheme}://{}{port}{path}",
            name.to_ascii_lowercase()
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Plain `http` works only after an explicit warning (Q86).
    pub fn is_plain_http(&self) -> bool {
        self.0.starts_with("http://")
    }

    fn api(&self, path: &str) -> String {
        format!("{}/~api/{path}", self.0)
    }

    /// The URL of an API path of this instance, for example `pulls/74/updates`.
    pub fn api_path(&self, path: &str) -> String {
        self.api(path)
    }
}

pub struct Response {
    pub status: u16,
    pub body: String,
}

/// An HTTP GET with the token. HTTPS checks the certificate against the OS
/// trust store, and an implementation has no option to skip the check. An
/// error string must not contain the token.
pub trait Transport {
    fn get(&self, url: &str, token: &str) -> Result<Response, String>;

    /// An HTTP POST of a JSON body with the token: a write to the server. The
    /// default cannot send, so a transport that only reads (a test fake, or
    /// code that was never given the right to write) cannot publish by chance.
    fn post_json(&self, _url: &str, _token: &str, _body: &str) -> Result<Response, String> {
        Err("this transport cannot write to a server".into())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The credential store is not available (spec section 13).
    Unavailable(String),
}

/// The OS credential store. The key is the instance URL.
pub trait CredentialStore {
    fn save(&self, instance: &InstanceUrl, token: &str) -> Result<(), StoreError>;
    fn load(&self, instance: &InstanceUrl) -> Result<Option<String>, StoreError>;
    fn delete(&self, instance: &InstanceUrl) -> Result<(), StoreError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedIn,
    /// The server answered 401. The token stays stored until it is replaced.
    SignedOut,
}

/// What the dialog shows. It has no token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub instance: InstanceUrl,
    pub version: String,
    pub user: String,
    pub status: Status,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddError {
    Url(UrlError),
    /// The URL is plain `http` and the person did not accept the warning.
    PlainHttpNotAccepted,
    /// The server rejected the token (401). Nothing is stored.
    Unauthorized,
    /// The server answered with another status.
    Server(u16),
    /// The answer is not what OneDev sends, or the network failed.
    Unavailable(String),
    Store(StoreError),
}

#[derive(Deserialize)]
struct Me {
    name: String,
}

#[derive(Default)]
pub struct Accounts {
    list: BTreeMap<InstanceUrl, Account>,
}

impl Accounts {
    pub fn list(&self) -> Vec<&Account> {
        self.list.values().collect()
    }

    /// Check the token with the version call and the user call, then store it.
    /// A second add for the same URL replaces the account (Q86).
    pub fn add(
        &mut self,
        url: &str,
        token: &str,
        accept_plain_http: bool,
        transport: &dyn Transport,
        store: &dyn CredentialStore,
    ) -> Result<&Account, AddError> {
        let instance = InstanceUrl::parse(url).map_err(AddError::Url)?;
        if instance.is_plain_http() && !accept_plain_http {
            return Err(AddError::PlainHttpNotAccepted);
        }
        let fetched = call(transport, &instance.api("server/version"), token)
            .and_then(|v| Ok((v, call(transport, &instance.api("users/me"), token)?)));
        let (version, me) = match fetched {
            Err(AddError::Unauthorized) => {
                // A token that is now rejected signs out an account that exists.
                self.mark_unauthorized(&instance);
                return Err(AddError::Unauthorized);
            }
            other => other?,
        };
        let version = version.body.trim().trim_matches('"').to_string();
        let plausible = !version.is_empty()
            && version.len() <= 64
            && version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-+_".contains(c));
        if !plausible {
            return Err(AddError::Unavailable(
                "the version answer is not a version".into(),
            ));
        }
        let me: Me = serde_json::from_str(&me.body)
            .map_err(|_| AddError::Unavailable("the user answer is not JSON".into()))?;
        store.save(&instance, token).map_err(AddError::Store)?;
        let account = Account {
            instance: instance.clone(),
            version,
            user: me.name,
            status: Status::SignedIn,
        };
        self.list.insert(instance.clone(), account);
        Ok(&self.list[&instance])
    }

    /// Any later call that gets a 401 reports it here. The instance is then
    /// signed out, not removed.
    pub fn mark_unauthorized(&mut self, instance: &InstanceUrl) {
        if let Some(a) = self.list.get_mut(instance) {
            a.status = Status::SignedOut;
        }
    }

    pub fn remove(
        &mut self,
        instance: &InstanceUrl,
        store: &dyn CredentialStore,
    ) -> Result<(), StoreError> {
        store.delete(instance)?;
        self.list.remove(instance);
        Ok(())
    }
}

fn call(t: &dyn Transport, url: &str, token: &str) -> Result<Response, AddError> {
    let r = t.get(url, token).map_err(AddError::Unavailable)?;
    match r.status {
        200 => Ok(r),
        401 => Err(AddError::Unauthorized),
        s => Err(AddError::Server(s)),
    }
}

/// Read a OneDev pull request URL, `<instance>/<project>/~pulls/<number>`
/// (O-02). The instance must be one that the person added, so a URL of another
/// server is never sent a token. A project part of `.`, `..` or with `%` is
/// refused, and so is a sub-page URL such as `.../~pulls/1/changes`: the
/// person pastes the pull request URL itself. The URL shape is an assumption until O-06.
pub fn parse_pull_request_url(
    url: &str,
    instances: &[&InstanceUrl],
) -> Option<crate::PullRequestRef> {
    let url = InstanceUrl::parse(url).ok()?;
    // The longest instance wins, because an instance can have a path prefix.
    let instance = instances
        .iter()
        .filter(|i| {
            url.as_str()
                .strip_prefix(i.as_str())
                .is_some_and(|r| r.starts_with('/'))
        })
        .max_by_key(|i| i.as_str().len())?;
    let rest = &url.as_str()[instance.as_str().len() + 1..];
    let (project, number) = rest.rsplit_once("/~pulls/")?;
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let number: u64 = number.parse().ok().filter(|n| digits && *n > 0)?;
    if project.is_empty()
        || project
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('~') || p == "." || p == ".." || p.contains('%'))
    {
        return None;
    }
    Some(crate::PullRequestRef {
        instance: instance.as_str().to_string(),
        repository: project.to_string(),
        number,
    })
}

/// The fields of `GET /~api/pulls/{id}` that Diffy uses. The names come from
/// the recorded Q49 run on OneDev 17.2.4. The object has no project path, so
/// the caller gives it (the URL of the pull request has it). The object has no
/// head commit field in that record, so the revisions are not read here.
#[derive(Deserialize)]
struct PullJson {
    number: u64,
    title: String,
    status: String,
}

/// Map a pull request object to the neutral type. Only `OPEN` is open.
pub fn pull_request_from_json(
    json: &str,
    instance: &InstanceUrl,
    repository: &str,
) -> Result<crate::PullRequest, serde_json::Error> {
    let p: PullJson = serde_json::from_str(json)?;
    Ok(crate::PullRequest {
        reference: crate::PullRequestRef {
            instance: instance.as_str().to_string(),
            repository: repository.to_string(),
            number: p.number,
        },
        title: p.title,
        open: p.status == "OPEN",
    })
}

/// The status of one reviewer of a pull request (Q71).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewStatus {
    Pending,
    Approved,
    RequestedForChanges,
    /// A status that the Q49 run did not record. It is not known to allow a
    /// review action, so Diffy offers comments only.
    Other,
}

impl ReviewStatus {
    /// Whether the publish dialog offers approve and request changes (Q71).
    pub fn can_review(self) -> bool {
        self != ReviewStatus::Other
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewJson {
    user_id: u64,
    status: String,
}

/// Read `GET /~api/pulls/{id}/reviews` (the fields come from the recorded Q49
/// run) and give the status of one user. `None` means that the user is not a
/// reviewer, so the publish dialog offers comments only (Q71).
pub fn reviewer_status(
    json: &str,
    user_id: u64,
) -> Result<Option<ReviewStatus>, serde_json::Error> {
    let reviews: Vec<ReviewJson> = serde_json::from_str(json)?;
    Ok(reviews
        .iter()
        .find(|r| r.user_id == user_id)
        .map(|r| match r.status.as_str() {
            "PENDING" => ReviewStatus::Pending,
            "APPROVED" => ReviewStatus::Approved,
            "REQUESTED_FOR_CHANGES" => ReviewStatus::RequestedForChanges,
            _ => ReviewStatus::Other,
        }))
}

/// The hidden marker at the end of each published comment (ADR 0003, Q34):
/// `<!-- diffy:f=<finding-id> a=<attempt-id> -->`. The IDs are local. An ID
/// with a character outside `A-Z a-z 0-9 _ -` is refused, so a marker never
/// holds a path, a token or text that could end the comment early.
pub fn marker(finding: &str, attempt: &str) -> Option<String> {
    let ok = |id: &str| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    (ok(finding) && ok(attempt)).then(|| format!("<!-- diffy:f={finding} a={attempt} -->"))
}

/// A comment body with its marker on a line of its own at the end.
pub fn with_marker(body: &str, finding: &str, attempt: &str) -> Option<String> {
    let marker = marker(finding, attempt)?;
    let body = body.trim_end();
    // A comment that is only a marker says nothing, so it is refused.
    (!body.is_empty()).then(|| format!("{body}\n\n{marker}"))
}

/// How many of the given comment contents have this marker as the whole last
/// line. A retry reads the comments first: 0 means send, 1 means it was
/// published, and more than 1 means a duplicate that needs a person. A missing
/// marker is an unknown result, not a failure (ADR 0003).
pub fn count_marked<'a>(
    contents: impl IntoIterator<Item = &'a str>,
    finding: &str,
    attempt: &str,
) -> Option<usize> {
    let marker = marker(finding, attempt)?;
    Some(
        contents
            .into_iter()
            // The marker must be the whole last line, as `with_marker` writes
            // it. A quote (`> <!-- ... -->`) or text before it does not count.
            .filter(|c| c.trim_end().lines().next_back() == Some(marker.as_str()))
            .count(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RangeJson {
    from_row: u32,
    to_row: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MarkJson {
    commit_hash: String,
    path: String,
    range: RangeJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompareJson {
    old_commit_hash: String,
    new_commit_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodeCommentJson {
    id: u64,
    content: String,
    user_id: u64,
    resolved: bool,
    mark: MarkJson,
    compare_context: CompareJson,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyJson {
    id: u64,
    content: String,
    user_id: u64,
}

/// Map a OneDev code comment and its replies to a neutral discussion (O-03).
/// The fields come from the recorded Q49 run on OneDev 17.2.4. A row is a
/// 0-based line index and the range includes its last row: OneDev's
/// `Mark.mapTo` looks the rows up in a map keyed by list index
/// (`DiffUtils.mapLines`, v17.2.4). The neutral range is 0-based and half
/// open, so `toRow` becomes `toRow + 1`. The comment is on the head side when
/// its commit is the new commit of the compare context, and on the base side
/// when it is the old commit. Any other commit, a range that ends before it
/// starts and a row that cannot be ended are errors.
/// OneDev gives the user as an ID only, so the author is `user <id>`. The
/// record has no outdated flag, so `outdated` is false here.
pub fn discussion_from_json(
    comment: &str,
    replies: &str,
) -> Result<crate::Discussion, serde_json::Error> {
    let c: CodeCommentJson = serde_json::from_str(comment)?;
    let mut replies: Vec<ReplyJson> = serde_json::from_str(replies)?;
    // The API gives no order (`getReplies()` has no `@OrderBy`), so sort by ID,
    // which grows with time, as the GitHub mapping does.
    replies.sort_by_key(|r| r.id);
    use serde::de::Error;
    let (from, to) = (c.mark.range.from_row, c.mark.range.to_row);
    let end = to.checked_add(1).filter(|_| to >= from);
    let lines = end
        .map(|end| from..end)
        .ok_or_else(|| serde_json::Error::custom("the comment range is not valid"))?;
    let side = if c.mark.commit_hash == c.compare_context.new_commit_hash {
        crate::Side::Head
    } else if c.mark.commit_hash == c.compare_context.old_commit_hash {
        crate::Side::Base
    } else {
        // OneDev maps such a mark with its own rules (`Mark.permanentize`).
        return Err(serde_json::Error::custom(
            "the comment commit is neither compare commit",
        ));
    };
    let comments = std::iter::once((c.id, c.user_id, c.content))
        .chain(replies.into_iter().map(|r| (r.id, r.user_id, r.content)))
        .map(|(id, user, body)| crate::Comment {
            remote_id: id.to_string(),
            author: format!("user {user}"),
            body,
        })
        .collect();
    Ok(crate::Discussion {
        remote_id: c.id.to_string(),
        path: c.mark.path,
        revision: crate::Revision {
            base: c.compare_context.old_commit_hash,
            head: c.compare_context.new_commit_hash,
        },
        lines,
        side,
        resolved: c.resolved,
        outdated: false,
        comments,
    })
}

/// The URL that finds the ID of a pull request from its number (O-02).
/// OneDev's pull request calls take the internal ID, not the number
/// (`PullRequestResource`, v17.2.4). The query is the bare reference
/// `<project>#<n>`: the grammar has a `Reference` token for it
/// (`PullRequestQuery.g4`), and `ReferenceCriteria` matches the project by
/// its path (the match ignores case) and the number. The form `"Number" is "<project>#<n>"` from the help
/// text of the resource does NOT work on this version: `NumberCriteria` reads
/// the value with `Long.parseLong`, so it answers 406, and it has no project.
/// The project path must fit the token: letters, digits, `_`, `-`, `.` and `/`,
/// starting and ending with a letter, a digit or `_`, and plain (no empty
/// segment). OneDev allows a project name that ends in `-` or `.`, but the
/// token cannot match it, so such a project cannot be looked up (Diffy refuses
/// exactly what the grammar refuses). A project that does not exist answers
/// 400 (`ValidationException`, "Reference project not found").
pub fn number_lookup_url(instance: &InstanceUrl, repository: &str, number: u64) -> Option<String> {
    // A number is a positive Java `long`, so Diffy refuses 0 and a larger one.
    if number == 0 || number > i64::MAX as u64 || !reference_project_path(repository) {
        return None;
    }
    let query = format!("{repository}#{number}");
    Some(instance.api(&format!(
        "pulls?query={}&offset=0&count=1",
        percent_encode(&query)
    )))
}

/// A project path that fits the `Reference` token of the query grammar:
/// `[a-zA-Z0-9_]([a-zA-Z0-9_\-/.]*[a-zA-Z0-9_])?`, and plain.
fn reference_project_path(path: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (Some(first), Some(last)) = (path.chars().next(), path.chars().next_back()) else {
        return false;
    };
    word(first)
        && word(last)
        && path
            .chars()
            .all(|c| word(c) || matches!(c, '-' | '/' | '.'))
        && plain_project_path(path)
}

/// Percent-encode a query value: every byte that is not unreserved.
fn percent_encode(text: &str) -> String {
    let mut enc = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                enc.push(b as char)
            }
            _ => enc.push_str(&format!("%{b:02X}")),
        }
    }
    enc
}

/// A project path that OneDev matches as itself and nothing more. The matcher
/// of OneDev (`PathMatcher` in `theonedev/commons`) reads `*` and `?` as
/// wildcards, reads a trailing `/` as `/**` (all projects below), and trims the
/// segments and drops empty ones. So a path is plain only when it has no `*`,
/// no `?`, no quote, backslash or `#`, no control character, no leading or
/// trailing `/`, no empty segment and no segment with a space at an end.
fn plain_project_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['"', '#', '\\', '*', '?'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|seg| !seg.is_empty() && seg == seg.trim())
}

/// Which pull requests of a project the list asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListState {
    /// Only the open ones (the `open` keyword of the query language).
    Open,
    All,
}

/// The most pull requests that one call may ask for. OneDev refuses a larger
/// `count` from a user who is not an administrator (`RestConstants`, v17.2.4).
pub const MAX_PAGE_SIZE: u32 = 100;

/// The URL of one page of the pull requests whose target is a project (O-02).
/// The query is `[open and ]"Target Project" is "<path>" order by "Submit Date"
/// desc`. The grammar (`PullRequestQuery.g4`) and the field names
/// (`PullRequest.java`) are from OneDev v17.2.4. The value of `Target Project`
/// is matched as a path with wildcards (`TargetProjectCriteria`), so a path
/// that is not a plain project path is refused: it would list the pull
/// requests of other projects (see [`plain_project_path`]). The match ignores
/// case. `count` is 1 to [`MAX_PAGE_SIZE`], and `offset` is at most
/// `i32::MAX`. The query has not been run on a server (O-06).
pub fn list_url(
    instance: &InstanceUrl,
    repository: &str,
    state: ListState,
    offset: u32,
    count: u32,
) -> Option<String> {
    // `offset` is a Java `int` on the server.
    if count == 0
        || count > MAX_PAGE_SIZE
        || offset > i32::MAX as u32
        || !plain_project_path(repository)
    {
        return None;
    }
    let open = if state == ListState::Open {
        "open and "
    } else {
        ""
    };
    let query =
        format!("{open}\"Target Project\" is \"{repository}\" order by \"Submit Date\" desc");
    Some(instance.api(&format!(
        "pulls?query={}&offset={offset}&count={count}",
        percent_encode(&query)
    )))
}

/// Read the answer of [`list_url`]: pull request objects. The caller gives the
/// instance and the project path, as the objects have only the project ID.
pub fn pull_requests_from_json(
    json: &str,
    instance: &InstanceUrl,
    repository: &str,
) -> Result<Vec<crate::PullRequest>, serde_json::Error> {
    let list: Vec<PullJson> = serde_json::from_str(json)?;
    Ok(list
        .into_iter()
        .map(|p| crate::PullRequest {
            reference: crate::PullRequestRef {
                instance: instance.as_str().to_string(),
                repository: repository.to_string(),
                number: p.number,
            },
            title: p.title,
            open: p.status == "OPEN",
        })
        .collect())
}

/// The URL of the updates of a pull request, by its internal ID (O-02).
pub fn updates_url(instance: &InstanceUrl, id: u64) -> String {
    instance.api(&format!("pulls/{id}/updates"))
}

/// A pull request as the publication needs it: its internal ID and the ID of
/// its target project (the project that a comment belongs to).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PullRequestTarget {
    pub id: u64,
    pub project_id: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetJson {
    id: u64,
    number: u64,
    target_project_id: u64,
}

/// Read the answer of [`number_lookup_url`] for the ID and the target project
/// of the pull request with this number (`targetProjectId` is a field of the
/// recorded Q49 object). `None` means that no entry has this number.
pub fn pull_request_target(
    json: &str,
    number: u64,
) -> Result<Option<PullRequestTarget>, serde_json::Error> {
    let list: Vec<TargetJson> = serde_json::from_str(json)?;
    Ok(list
        .iter()
        .find(|p| p.number == number)
        .map(|p| PullRequestTarget {
            id: p.id,
            project_id: p.target_project_id,
        }))
}

#[derive(Deserialize)]
struct UserIdJson {
    id: u64,
}

/// The ID of the user in the answer of `GET /~api/users/me` (the Q49 record has
/// `id` and `name`). A comment of a user needs it (`PullRequestCommentResource`).
pub fn user_id(json: &str) -> Result<u64, serde_json::Error> {
    Ok(serde_json::from_str::<UserIdJson>(json)?.id)
}

#[derive(Deserialize)]
struct IdJson {
    id: u64,
    number: u64,
}

/// Read the answer of [`number_lookup_url`]: a list of pull requests with
/// `id` and `number`. `None` means that no entry has this number.
pub fn pull_request_id(json: &str, number: u64) -> Result<Option<u64>, serde_json::Error> {
    let list: Vec<IdJson> = serde_json::from_str(json)?;
    Ok(list.iter().find(|p| p.number == number).map(|p| p.id))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateJson {
    head_commit_hash: String,
    target_head_commit_hash: String,
}

/// The two commits that define the current revision of a pull request.
/// The base to compare is the merge base of these two, which the caller
/// computes with Git (`diffy-git`): `baseCommitHash` of the pull request
/// object is set once, when the pull request opens, so it is stale after the
/// target branch moves. OneDev's own diff uses the merge base of the target
/// head and the head (`DefaultPullRequestService.getComparisonBase`,
/// v17.2.4), so inline comments fall in OneDev's hunks only with that base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionPoints {
    pub head: String,
    pub target_head: String,
}

/// Read `GET /~api/pulls/{id}/updates` (O-02) and give the points of the
/// latest update. The updates are sorted by entity ID, oldest first
/// (`PullRequest.getSortedUpdates` and `AbstractEntity.compareTo`), and
/// OneDev's own `getLatestUpdate` takes the last one. The field names come
/// from the `PullRequestUpdate` entity, not from a recorded answer, so O-06
/// (#152) confirms them. A pull request with no update is an error.
pub fn revision_points(updates: &str) -> Result<RevisionPoints, serde_json::Error> {
    use serde::de::Error;
    let updates: Vec<UpdateJson> = serde_json::from_str(updates)?;
    let latest = updates
        .into_iter()
        .next_back()
        .ok_or_else(|| serde_json::Error::custom("the pull request has no update"))?;
    Ok(RevisionPoints {
        head: latest.head_commit_hash,
        target_head: latest.target_head_commit_hash,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        version_status: u16,
        me_status: u16,
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn ok() -> Self {
            Self {
                version_status: 200,
                me_status: 200,
                ..Default::default()
            }
        }
    }

    impl Transport for Fake {
        fn get(&self, url: &str, token: &str) -> Result<Response, String> {
            self.calls.borrow_mut().push(format!("{url} {token}"));
            if url.ends_with("/server/version") {
                Ok(Response {
                    status: self.version_status,
                    body: "\"11.0.0\"\n".into(),
                })
            } else {
                Ok(Response {
                    status: self.me_status,
                    body: r#"{"id":1,"name":"ada"}"#.into(),
                })
            }
        }
    }

    #[derive(Default)]
    struct Mem {
        map: RefCell<BTreeMap<InstanceUrl, String>>,
        broken: bool,
    }

    impl CredentialStore for Mem {
        fn save(&self, i: &InstanceUrl, t: &str) -> Result<(), StoreError> {
            if self.broken {
                return Err(StoreError::Unavailable("no keyring".into()));
            }
            self.map.borrow_mut().insert(i.clone(), t.into());
            Ok(())
        }
        fn load(&self, i: &InstanceUrl) -> Result<Option<String>, StoreError> {
            Ok(self.map.borrow().get(i).cloned())
        }
        fn delete(&self, i: &InstanceUrl) -> Result<(), StoreError> {
            self.map.borrow_mut().remove(i);
            Ok(())
        }
    }

    #[test]
    fn a_url_is_normalised() {
        let u = InstanceUrl::parse("  HTTPS://Code.Example.com/od/ ").unwrap();
        assert_eq!(u.as_str(), "https://code.example.com/od");
        assert!(!u.is_plain_http());
        assert!(InstanceUrl::parse("http://h").unwrap().is_plain_http());
    }

    #[test]
    fn a_bad_url_is_refused() {
        let e = |s| InstanceUrl::parse(s).unwrap_err();
        assert_eq!(e(" "), UrlError::Empty);
        assert_eq!(e("ftp://h"), UrlError::Scheme);
        assert_eq!(e("h.example.com"), UrlError::Scheme);
        assert_eq!(e("https:///x"), UrlError::NoHost);
        assert_eq!(e("https://u:p@h"), UrlError::Extra);
        assert_eq!(e("https://h/?a=1"), UrlError::Extra);
        assert_eq!(e("https://h/#f"), UrlError::Extra);
    }

    #[test]
    fn the_host_and_the_port_are_checked_and_the_default_port_is_dropped() {
        let n = |s| InstanceUrl::parse(s).unwrap().as_str().to_string();
        assert_eq!(n("https://H:443/"), "https://h");
        assert_eq!(n("http://h:80"), "http://h");
        assert_eq!(n("https://h."), "https://h");
        assert_eq!(n("https://[0:0::1]"), n("https://[::1]"));
        assert_eq!(n("https://10.0.0.1:8443"), "https://10.0.0.1:8443");
        assert_eq!(n("https://h:8443/od"), "https://h:8443/od");
        assert_eq!(n("https://[::1]:8443/"), "https://[::1]:8443");
        for bad in [
            "https://[::1",
            "https://h:abc",
            "https://h:",
            "https://:443",
            "https://h h/x",
            "https://h\\.evil.com",
            "https://h:0",
            "https://h:70000",
            "https://[]",
            "https://[::1]x",
            "https://h/a b",
            "https://[:]",
            "https://[:::::]",
            "https://[1:2:3:4:5:6:7:8:9]",
            "https://127.1",
            "https://1.2.3",
            "https://0x7f.0.0.1",
            "https://h.123",
            "https://..",
            "https://-",
            "https://.h",
            "https://_x-",
            "https://999.999.999.999",
        ] {
            assert!(InstanceUrl::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_version_answer_that_is_not_a_version_is_refused() {
        struct Html;
        impl Transport for Html {
            fn get(&self, _: &str, _: &str) -> Result<Response, String> {
                Ok(Response {
                    status: 200,
                    body: "<html>login</html>".into(),
                })
            }
        }
        let mut accounts = Accounts::default();
        let r = accounts.add("https://h", "t", false, &Html, &Mem::default());
        assert!(matches!(r.unwrap_err(), AddError::Unavailable(_)));
    }

    #[test]
    fn a_401_from_the_version_call_stores_nothing_and_signs_out_a_known_account() {
        let (s, mut accounts) = (Mem::default(), Accounts::default());
        accounts
            .add("https://h", "good", false, &Fake::ok(), &s)
            .unwrap();
        let t = Fake {
            version_status: 401,
            me_status: 200,
            ..Default::default()
        };
        let r = accounts.add("https://h", "bad", false, &t, &s);
        assert_eq!(r.unwrap_err(), AddError::Unauthorized);
        assert_eq!(accounts.list()[0].status, Status::SignedOut);
        let key = InstanceUrl::parse("https://h").unwrap();
        assert_eq!(s.load(&key).unwrap().as_deref(), Some("good"));
    }

    #[test]
    fn add_checks_both_calls_and_stores_the_token_only_in_the_store() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        let a = accounts
            .add("https://h.example/", "tok", false, &t, &s)
            .unwrap();
        assert_eq!((a.version.as_str(), a.user.as_str()), ("11.0.0", "ada"));
        assert_eq!(a.status, Status::SignedIn);
        assert!(!format!("{a:?}").contains("tok"));
        assert_eq!(
            t.calls.borrow().as_slice(),
            [
                "https://h.example/~api/server/version tok",
                "https://h.example/~api/users/me tok"
            ]
        );
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap().as_deref(), Some("tok"));
    }

    #[test]
    fn plain_http_needs_the_warning_accepted() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        let r = accounts.add("http://h", "tok", false, &t, &s);
        assert_eq!(r.unwrap_err(), AddError::PlainHttpNotAccepted);
        assert!(t.calls.borrow().is_empty(), "no request before the OK");
        assert!(accounts.add("http://h", "tok", true, &t, &s).is_ok());
    }

    #[test]
    fn a_401_stores_nothing_and_adds_nothing() {
        let t = Fake {
            me_status: 401,
            version_status: 200,
            ..Default::default()
        };
        let (s, mut accounts) = (Mem::default(), Accounts::default());
        let r = accounts.add("https://h", "bad", false, &t, &s);
        assert_eq!(r.unwrap_err(), AddError::Unauthorized);
        assert!(s.map.borrow().is_empty() && accounts.list().is_empty());
    }

    #[test]
    fn another_status_and_an_unavailable_store_are_errors() {
        let t = Fake {
            version_status: 500,
            ..Default::default()
        };
        let mut accounts = Accounts::default();
        let r = accounts.add("https://h", "t", false, &t, &Mem::default());
        assert_eq!(r.unwrap_err(), AddError::Server(500));
        let broken = Mem {
            broken: true,
            ..Default::default()
        };
        let r = accounts.add("https://h", "t", false, &Fake::ok(), &broken);
        assert!(matches!(r.unwrap_err(), AddError::Store(_)));
        assert!(accounts.list().is_empty());
    }

    #[test]
    fn one_account_for_each_url_and_any_number_of_instances() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        accounts.add("https://a", "1", false, &t, &s).unwrap();
        accounts.add("https://A/", "2", false, &t, &s).unwrap();
        accounts.add("https://b", "3", false, &t, &s).unwrap();
        assert_eq!(accounts.list().len(), 2);
        let a = InstanceUrl::parse("https://a").unwrap();
        assert_eq!(s.load(&a).unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn a_401_later_signs_the_instance_out_and_remove_deletes_the_token() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        accounts.add("https://a", "1", false, &t, &s).unwrap();
        let a = InstanceUrl::parse("https://a").unwrap();
        accounts.mark_unauthorized(&a);
        assert_eq!(accounts.list()[0].status, Status::SignedOut);
        accounts.remove(&a, &s).unwrap();
        assert!(accounts.list().is_empty() && s.load(&a).unwrap().is_none());
    }

    #[test]
    fn a_pull_request_url_is_read_for_a_known_instance_only() {
        let a = InstanceUrl::parse("https://h.example").unwrap();
        let b = InstanceUrl::parse("https://h.example/od").unwrap();
        let known = [&a, &b];
        let p =
            parse_pull_request_url("https://H.example:443/team/app/~pulls/12/", &known).unwrap();
        assert_eq!(
            (p.instance.as_str(), p.repository.as_str(), p.number),
            ("https://h.example", "team/app", 12)
        );
        let p = parse_pull_request_url("https://h.example/od/team/app/~pulls/3", &known).unwrap();
        assert_eq!(
            (p.instance.as_str(), p.repository.as_str()),
            ("https://h.example/od", "team/app")
        );
        for bad in [
            "https://other.example/team/app/~pulls/12",
            "https://h.example/team/app/~pulls/0",
            "https://h.example/team/app/~pulls/x",
            "https://h.example/team/app/~pulls/",
            "https://h.example/~pulls/1",
            "https://h.example/team/app/~issues/1",
            "https://h.example/team//app/~pulls/1",
            "https://h.examplex/team/app/~pulls/1",
            "https://h.example/../~pulls/1",
            "https://h.example/team/./app/~pulls/1",
            "https://h.example/%2e%2e/app/~pulls/1",
            "https://h.example/a%2Fb/~pulls/1",
            "https://h.example/team/app/~pulls/1/changes",
            "not a url",
        ] {
            assert!(parse_pull_request_url(bad, &known).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_recorded_pull_request_object_maps_to_the_neutral_type() {
        // Shape of the Q49 record (OneDev 17.2.4), with extra fields.
        let json = r#"{"id":74,"number":5,"status":"OPEN","title":"Q49 run",
            "baseCommitHash":"87a4ad59","sourceBranch":"b","submitterId":1}"#;
        let i = InstanceUrl::parse("https://h.example").unwrap();
        let p = pull_request_from_json(json, &i, "team/app").unwrap();
        assert_eq!(p.reference.number, 5);
        assert_eq!(p.reference.repository, "team/app");
        assert_eq!(p.reference.instance, "https://h.example");
        assert_eq!(p.title, "Q49 run");
        assert!(p.open);
        for closed in ["MERGED", "DISCARDED", ""] {
            let json = json.replace("OPEN", closed);
            assert!(!pull_request_from_json(&json, &i, "team/app").unwrap().open);
        }
        assert!(pull_request_from_json("{}", &i, "x").is_err());
    }

    #[test]
    fn the_reviews_tell_whether_a_user_is_a_reviewer() {
        // Shape of the Q49 record: requestId, status, statusDate, userId.
        let json = r#"[
            {"requestId":74,"userId":2,"status":"PENDING","statusDate":"d"},
            {"requestId":74,"userId":3,"status":"APPROVED","statusDate":"d"},
            {"requestId":74,"userId":4,"status":"REQUESTED_FOR_CHANGES","statusDate":"d"},
            {"requestId":74,"userId":5,"status":"EXCLUDED","statusDate":"d"}]"#;
        let s = |id| reviewer_status(json, id).unwrap();
        assert_eq!(s(2), Some(ReviewStatus::Pending));
        assert_eq!(s(3), Some(ReviewStatus::Approved));
        assert_eq!(s(4), Some(ReviewStatus::RequestedForChanges));
        assert_eq!(s(5), Some(ReviewStatus::Other));
        assert!(s(2).unwrap().can_review() && s(3).unwrap().can_review());
        assert!(s(4).unwrap().can_review());
        assert!(
            !s(5).unwrap().can_review(),
            "an unknown status: comments only"
        );
        assert_eq!(s(1), None, "the submitter is not a reviewer");
        assert_eq!(reviewer_status("[]", 1).unwrap(), None);
        assert!(reviewer_status("{}", 1).is_err());
    }

    #[test]
    fn a_marker_is_built_for_safe_ids_only_and_found_again() {
        assert_eq!(
            marker("F1", "a23ba812").as_deref(),
            Some("<!-- diffy:f=F1 a=a23ba812 -->"),
            "the format of the Q49 run"
        );
        for bad in ["", "a b", "a-->b", "../x", "a\nb", "tok=1"] {
            assert!(
                marker(bad, "a").is_none() && marker("f", bad).is_none(),
                "{bad:?}"
            );
        }
        let body = with_marker("A note.\n\n", "F1", "a1").unwrap();
        assert_eq!(body, "A note.\n\n<!-- diffy:f=F1 a=a1 -->");
        let others = ["x", "<!-- diffy:f=F1 a=a2 -->", "<!-- diffy:f=F2 a=a1 -->"];
        let all = [body.as_str(), others[0], others[1], others[2]];
        assert_eq!(count_marked(all, "F1", "a1"), Some(1));
        assert_eq!(count_marked(all, "F9", "a1"), Some(0));
        assert_eq!(
            count_marked([body.as_str(), body.as_str()], "F1", "a1"),
            Some(2)
        );
        assert_eq!(count_marked(all, "bad id", "a1"), None);
        let m = marker("F1", "a1").unwrap();
        let quoted = format!("> {m}");
        let inline = format!("see {m}");
        let reply = format!("Re:\n{quoted}\n\nmine");
        assert_eq!(
            count_marked(
                [quoted.as_str(), inline.as_str(), reply.as_str()],
                "F1",
                "a1"
            ),
            Some(0)
        );
        assert_eq!(
            count_marked([m.as_str(), format!("x\n{m}\n").as_str()], "F1", "a1"),
            Some(2)
        );
        assert!(with_marker("", "F1", "a1").is_none() && with_marker(" \n", "F1", "a1").is_none());
    }

    #[test]
    fn a_recorded_code_comment_maps_to_a_discussion() {
        // Shape of the Q49 record (OneDev 17.2.4).
        let comment = r#"{"id":8,"content":"Look.\n\n<!-- diffy:f=F1 a=a1 -->","userId":2,
            "resolved":true,"projectId":8,"replyCount":1,
            "mark":{"commitHash":"e29df","path":"src/lib.rs",
              "range":{"fromRow":9,"fromColumn":-1,"toRow":11,"toColumn":-1,"tabWidth":1}},
            "compareContext":{"oldCommitHash":"87a4a","newCommitHash":"e29df",
              "whitespaceOption":"IGNORE_TRAILING","pullRequestId":74}}"#;
        let replies = r#"[{"id":20,"commentId":8,"content":"A reply.","userId":3}]"#;
        let d = discussion_from_json(comment, replies).unwrap();
        let two =
            r#"[{"id":22,"content":"second","userId":3},{"id":21,"content":"first","userId":3}]"#;
        let ordered = discussion_from_json(comment, two).unwrap();
        let bodies: Vec<_> = ordered.comments.iter().map(|c| c.body.as_str()).collect();
        assert_eq!(
            &bodies[1..],
            ["first", "second"],
            "replies by ID, not API order"
        );
        assert_eq!((d.remote_id.as_str(), d.path.as_str()), ("8", "src/lib.rs"));
        assert_eq!(d.lines, 9..12, "0-based rows 9 to 11, half open");
        assert_eq!(d.side, crate::Side::Head);
        assert!(d.resolved && !d.outdated);
        assert_eq!(
            (d.revision.base.as_str(), d.revision.head.as_str()),
            ("87a4a", "e29df")
        );
        assert_eq!(d.comments.len(), 2);
        assert_eq!(d.comments[1].remote_id, "20");
        assert_eq!(d.comments[1].author, "user 3");
        let base = comment.replace(r#""commitHash":"e29df""#, r#""commitHash":"87a4a""#);
        assert_eq!(
            discussion_from_json(&base, "[]").unwrap().side,
            crate::Side::Base
        );
        let other = comment.replace(r#""commitHash":"e29df""#, r#""commitHash":"zzz""#);
        assert!(discussion_from_json(&other, "[]").is_err());
        let inverted = comment.replace(r#""toRow":11"#, r#""toRow":7"#);
        assert!(discussion_from_json(&inverted, "[]").is_err());
        let max = comment.replace(r#""toRow":11"#, r#""toRow":4294967295"#);
        assert!(discussion_from_json(&max, "[]").is_err());
        let one = comment.replace(r#""toRow":11"#, r#""toRow":9"#);
        assert_eq!(discussion_from_json(&one, "[]").unwrap().lines, 9..10);
        assert!(discussion_from_json("{}", "[]").is_err());
        assert!(discussion_from_json(comment, "{}").is_err());
    }

    #[test]
    fn a_number_is_looked_up_to_the_internal_id() {
        let i = InstanceUrl::parse("https://h.example/od").unwrap();
        assert_eq!(
            number_lookup_url(&i, "team/app", 5).unwrap(),
            "https://h.example/od/~api/pulls?query=team%2Fapp%235&offset=0&count=1",
            "the bare reference, not the Number field"
        );
        for bad in [
            "",
            "a\"b",
            "a#b",
            "a\\b",
            "a\nb",
            "team/",
            "/team",
            "a//b",
            "a b",
            "a/ b",
            "team/app?",
            "team/*",
            "-a",
            "a-",
            ".a",
            "a.",
            "caf\u{e9}",
            "a;b",
        ] {
            assert!(number_lookup_url(&i, bad, 5).is_none(), "{bad:?}");
        }
        assert!(number_lookup_url(&i, "a", 0).is_none());
        assert!(number_lookup_url(&i, "a", i64::MAX as u64 + 1).is_none());
        assert!(number_lookup_url(&i, "a", i64::MAX as u64).is_some());
        for good in ["a", "team/app", "team-1/app.rs", "a_b/c-d/e.f", "A/B"] {
            assert!(number_lookup_url(&i, good, 1).is_some(), "{good:?}");
        }
        // The recorded Q49 object: number 5 has the ID 74.
        let json = r#"[{"id":74,"number":5,"status":"OPEN"}]"#;
        assert_eq!(pull_request_id(json, 5).unwrap(), Some(74));
        assert_eq!(pull_request_id(json, 6).unwrap(), None);
        assert_eq!(pull_request_id("[]", 5).unwrap(), None);
        assert!(pull_request_id("{}", 5).is_err());
    }

    #[test]
    fn the_points_are_the_head_and_the_target_head_of_the_latest_update() {
        let updates = r#"[
            {"id":1,"headCommitHash":"old","targetHeadCommitHash":"t1","date":"d"},
            {"id":2,"headCommitHash":"new","targetHeadCommitHash":"t2","date":"d"}]"#;
        let p = revision_points(updates).unwrap();
        assert_eq!((p.head.as_str(), p.target_head.as_str()), ("new", "t2"));
        assert!(revision_points("[]").is_err(), "no update");
        assert!(revision_points(r#"[{"id":1,"headCommitHash":"h"}]"#).is_err());
        assert!(revision_points(r#"[{"id":1,"targetHeadCommitHash":"t"}]"#).is_err());
        assert!(revision_points("{}").is_err());
    }

    #[test]
    fn a_page_of_pull_requests_is_asked_for_by_project_in_the_documented_query() {
        let i = InstanceUrl::parse("https://h.example/od").unwrap();
        assert_eq!(
            list_url(&i, "team/app", ListState::Open, 0, 100).unwrap(),
            "https://h.example/od/~api/pulls?query=open%20and%20%22Target%20Project%22%20is%20%22team%2Fapp%22%20order%20by%20%22Submit%20Date%22%20desc&offset=0&count=100"
        );
        let all = list_url(&i, "team/app", ListState::All, 200, 1).unwrap();
        assert!(all.contains("query=%22Target%20Project%22%20is"), "{all}");
        assert!(all.ends_with("&offset=200&count=1"), "{all}");
        // A count outside 1 to 100 and a path with a wildcard or a quote are refused.
        assert!(list_url(&i, "team/app", ListState::Open, 0, 0).is_none());
        assert!(list_url(&i, "team/app", ListState::Open, 0, 101).is_none());
        for bad in [
            "", "team/*", "team/ap?", "a\"b", "a#b", "a\\b", "a\nb", "team/", "/team", "a//b",
            "a/ b", "a /b", " a", "a ", "/",
        ] {
            assert!(
                list_url(&i, bad, ListState::Open, 0, 10).is_none(),
                "{bad:?}"
            );
        }
        assert!(list_url(&i, "team/app", ListState::Open, i32::MAX as u32, 1).is_some());
        assert!(list_url(&i, "team/app", ListState::Open, i32::MAX as u32 + 1, 1).is_none());
        // A name with a dot, a dash or a digit is plain.
        assert!(list_url(&i, "team-1/app.rs", ListState::Open, 0, 1).is_some());
    }

    #[test]
    fn a_list_answer_maps_to_neutral_pull_requests_and_only_open_is_open() {
        let json = r#"[
            {"id":74,"number":5,"status":"OPEN","title":"First","baseCommitHash":"a"},
            {"id":75,"number":4,"status":"MERGED","title":"Second"},
            {"id":76,"number":3,"status":"DISCARDED","title":"Third"}]"#;
        let i = InstanceUrl::parse("https://h.example").unwrap();
        let list = pull_requests_from_json(json, &i, "team/app").unwrap();
        let shown: Vec<_> = list.iter().map(|p| (p.reference.number, p.open)).collect();
        assert_eq!(shown, [(5, true), (4, false), (3, false)]);
        assert_eq!(list[0].reference.repository, "team/app");
        assert_eq!(list[0].reference.instance, "https://h.example");
        assert_eq!(list[1].title, "Second");
        assert!(pull_requests_from_json("[]", &i, "x").unwrap().is_empty());
        assert!(pull_requests_from_json("{}", &i, "x").is_err());
        assert!(pull_requests_from_json(r#"[{"number":1}]"#, &i, "x").is_err());
    }

    #[test]
    fn the_updates_of_a_pull_request_are_asked_for_by_its_id() {
        let i = InstanceUrl::parse("https://h.example/od").unwrap();
        assert_eq!(
            updates_url(&i, 74),
            "https://h.example/od/~api/pulls/74/updates"
        );
    }

    #[test]
    fn a_transport_that_only_reads_cannot_write() {
        struct ReadOnly;
        impl Transport for ReadOnly {
            fn get(&self, _: &str, _: &str) -> Result<Response, String> {
                Ok(Response {
                    status: 200,
                    body: String::new(),
                })
            }
        }
        let e = ReadOnly
            .post_json("https://h/x", "tok", "{}")
            .err()
            .unwrap();
        assert!(e.contains("cannot write") && !e.contains("tok"), "{e}");
    }

    #[test]
    fn the_target_project_and_the_user_are_read_from_the_recorded_shapes() {
        // The Q49 object has id 74, number 5 and targetProjectId 8; users/me has id and name.
        let json =
            r#"[{"id":74,"number":5,"status":"OPEN","targetProjectId":8,"sourceProjectId":9}]"#;
        assert_eq!(
            pull_request_target(json, 5).unwrap(),
            Some(PullRequestTarget {
                id: 74,
                project_id: 8
            })
        );
        assert_eq!(pull_request_target(json, 6).unwrap(), None);
        assert!(
            pull_request_target(r#"[{"id":1,"number":5}]"#, 5).is_err(),
            "no target project"
        );
        assert!(pull_request_target("{}", 5).is_err());
        assert_eq!(user_id(r#"{"id":2,"name":"ada"}"#).unwrap(), 2);
        assert!(user_id(r#"{"name":"ada"}"#).is_err());
        assert!(user_id("[]").is_err());
    }
}
