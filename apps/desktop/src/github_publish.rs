//! Draft and publish a GitHub review (G-04). Two steps, and only the second
//! writes:
//!
//! 1. **Preview** reads the pull request with the token of the selected
//!    GitHub account, checks that the open comparison is its own, and says
//!    where each finding would go: an inline comment, or a section of the
//!    review body. It sends nothing.
//! 2. **Publish** reads the markers that are on GitHub, reads the pull request
//!    again, and then sends one create call with the event that the person
//!    chose (Q33, ADR 0003). A lost answer is unknown, and Diffy never sends
//!    it again by itself: the next Publish reads the markers first.
//!
//! The token goes only to the transport. It is never in an answer to the
//! page, in an error text, in a log or in SQLite. This module logs nothing,
//! as `github.rs`.

use crate::discussions::OpenComparison;
use crate::discussions::read_message;
use crate::github_limits as limits;
use crate::github_pulls::{BAD_REPOSITORY, call_message, get_ok, holds_token, session};
use crate::publish::{
    ChosenFinding, PREVIEW_ID, Running, category_word, digest_of, publication_id, severity_word,
};
use crate::remote::{PullRequestRef, connect, revisions_in_repo};
use crate::sessions::{Db, db_path};
use diffy_comparison::canonical::canonical_hunks;
use diffy_providers::credentials::CredentialStore;
use diffy_providers::github::RestComment;
use diffy_providers::github_auth::{Endpoints, api_headers};
use diffy_providers::github_limits::{check_answer, wait_words};
use diffy_providers::github_pulls::CallError;
use diffy_providers::github_pulls::{
    GITHUB_URL, Repository, fetch_hint, is_github, pull_url, revision_points,
};
use diffy_providers::github_review::{
    Answer, BodyReason, Chosen, DiffHunk, Event, FileDiff, Found, Place, RestReview, ReviewSide,
    create_url, find_marker, place, pull_author_id, read_answer, read_reviews, review_request,
};
use diffy_providers::github_threads::{ReadError, read_comments};
use diffy_providers::transport::{Response, Transport};
use diffy_review::Finding;
use diffy_review::carry::origin_of;
use diffy_storage::github_accounts::{self, GithubAccount};
use diffy_storage::{publications, review_store};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

const ONLY_GITHUB: &str = "this is not a GitHub pull request: use Publish findings for OneDev";

/// One finding, as the preview shows it.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewFinding {
    pub id: u64,
    pub path: String,
    /// The lines as a person counts them, from 1 and with the last included.
    pub start_line: u32,
    pub end_line: u32,
    pub severity: &'static str,
    pub category: &'static str,
    pub notes: String,
    /// Publish sends it back: a finding that changed since is refused.
    pub digest: String,
    /// `inline`, `body`, or `unsupported` (Publish would refuse it).
    pub place: &'static str,
    /// Where it goes, in words.
    pub place_text: String,
    /// It was carried from the review of earlier commits. The page leaves it
    /// unchosen: the earlier review can have published it.
    pub carried: bool,
    /// A carried finding that stayed on the earlier commits.
    pub outdated: bool,
}

/// What the dialog shows before anything is sent.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewPreviewDto {
    /// The login of the account that publishes.
    pub account: String,
    /// For example `github.com/octo-org/app #5`.
    pub target: String,
    pub url: String,
    pub project: String,
    pub number: u64,
    /// The head commit that the review is for.
    pub head: String,
    pub short_head: String,
    /// The account is the author of the pull request: only a comment.
    pub own_pull_request: bool,
    /// The events that the dialog offers: `comment`, `request_changes`,
    /// `approve`. None is chosen at first.
    pub events: Vec<&'static str>,
    pub findings: Vec<ReviewFinding>,
    /// Resolved findings are not published.
    pub resolved_skipped: usize,
}

/// The first 12 digits of a commit, for the person.
fn short(commit: &str) -> String {
    commit.chars().take(12).collect()
}

/// What the pull request is now, read from GitHub.
pub(crate) struct PullNow {
    pub(crate) head: String,
    pub(crate) author: Option<u64>,
}

/// Read the pull request and check that the open comparison is its own: the
/// merge base of its base and head, and its head. A head that moved is
/// "new commits".
pub(crate) fn read_pull(
    c: &Checked,
    number: u64,
    open: &OpenComparison,
    transport: &dyn Transport,
    endpoints: &Endpoints,
) -> Result<PullNow, String> {
    let url = pull_url(endpoints, &c.repository, number)
        .ok_or("the number of the pull request is not valid")?;
    let body = get_ok(&c.conn, &c.account, &c.token, &url, transport)?;
    let points = revision_points(&body)
        .map_err(|_| "the answer of GitHub has no head and base commit".to_owned())?;
    if points.head != open.head {
        return Err(new_commits(number));
    }
    let own = revisions_in_repo(
        &open.root,
        &points.head,
        &points.target_head,
        "base",
        Some(&fetch_hint(number)),
    )?;
    if own.base != open.base || own.head != open.head {
        return Err(format!(
            "the open comparison is not the comparison of pull request #{number} now: open the pull request again, or open its new commits"
        ));
    }
    Ok(PullNow {
        head: points.head,
        author: pull_author_id(&body),
    })
}

pub(crate) fn new_commits(number: u64) -> String {
    format!(
        "pull request #{number} has new commits on GitHub: Check for new commits, then preview again"
    )
}

/// The diff of one file of the open comparison, as the placement needs it.
pub(crate) struct FileInfo {
    hunks: Vec<DiffHunk>,
    base_lines: u32,
    head_lines: u32,
    renamed: bool,
}

impl FileInfo {
    pub(crate) fn as_diff(&self) -> FileDiff<'_> {
        FileDiff {
            hunks: &self.hunks,
            base_lines: self.base_lines,
            head_lines: self.head_lines,
            renamed: self.renamed,
        }
    }
}

fn line_count(bytes: &[u8]) -> u32 {
    let n = bytes.split_inclusive(|&b| b == b'\n').count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The diffs of the files of the findings. A file that cannot be read on
/// either side, or that has no change, has no entry: its findings go to the
/// review body.
pub(crate) fn file_diffs(
    open: &OpenComparison,
    findings: &[&Finding],
) -> HashMap<String, FileInfo> {
    let mut out = HashMap::new();
    let Ok(repo) = diffy_git::Repo::discover(&open.root) else {
        return out;
    };
    for f in findings {
        let path = &f.anchor.path;
        if out.contains_key(path) {
            continue;
        }
        let base_path = open.renamed_from.get(path).unwrap_or(path);
        let (Ok(base), Ok(head)) = (
            repo.read_file(&open.base, base_path),
            repo.read_file(&open.head, path),
        ) else {
            continue;
        };
        if base.is_none() && head.is_none() {
            continue;
        }
        let (base, head) = (base.unwrap_or_default(), head.unwrap_or_default());
        let hunks: Vec<DiffHunk> = canonical_hunks(&base, &head)
            .into_iter()
            .map(|h| DiffHunk {
                base: h.base,
                head: h.head,
            })
            .collect();
        if hunks.is_empty() {
            continue;
        }
        out.insert(
            path.clone(),
            FileInfo {
                hunks,
                base_lines: line_count(&base),
                head_lines: line_count(&head),
                renamed: base_path != path,
            },
        );
    }
    out
}

/// Where a finding goes on GitHub.
pub(crate) fn place_of(
    f: &Finding,
    open: &OpenComparison,
    files: &HashMap<String, FileInfo>,
) -> Place {
    let diff = files.get(&f.anchor.path).map(FileInfo::as_diff);
    place(f, &open.base, &open.head, diff.as_ref())
}

fn place_text(p: &Place) -> String {
    match p {
        Place::Inline {
            side,
            start_line,
            line,
        } => {
            let side = match side {
                ReviewSide::Left => "base",
                ReviewSide::Right => "head",
            };
            match start_line {
                Some(s) => format!("inline comment on the {side} side, lines {s} to {line}"),
                None => format!("inline comment on the {side} side, line {line}"),
            }
        }
        Place::Body(reason) => {
            let why = match reason {
                BodyReason::AnotherCommit => "it is on another commit than the open head and base",
                BodyReason::NotInDiff => "its lines are not in the diff that GitHub shows",
                BodyReason::RenamedBase => "it is on the base side of a renamed file",
                BodyReason::NoLines => "it has no line",
            };
            format!("in the review body: {why}")
        }
    }
}

/// The open GitHub pull request, checked: the account, its token and the
/// repository.
pub(crate) struct Checked {
    pub(crate) conn: Connection,
    pub(crate) account: GithubAccount,
    pub(crate) token: String,
    pub(crate) repository: Repository,
}

pub(crate) fn check(
    db: &Path,
    input_url: &str,
    project: &str,
    store: &dyn CredentialStore,
) -> Result<Checked, String> {
    if !is_github(input_url) {
        return Err(ONLY_GITHUB.to_owned());
    }
    let repository = Repository::parse(project).ok_or(BAD_REPOSITORY)?;
    let conn = connect(db)?;
    let (account, token) = session(&conn, store)?;
    Ok(Checked {
        conn,
        account,
        token,
        repository,
    })
}

/// Read the pull request and say what a Publish would send. It sends nothing.
pub fn preview_in(
    db: &Path,
    input: &PullRequestRef,
    findings: &[Finding],
    open: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<ReviewPreviewDto, String> {
    let c = check(db, &input.url, &input.project, store)?;
    let pull = read_pull(&c, input.number, open, transport, endpoints)?;
    let open_findings: Vec<&Finding> = findings.iter().filter(|f| !f.resolved).collect();
    let files = file_diffs(open, &open_findings);
    let list = open_findings
        .iter()
        .map(|f| {
            let p = place_of(f, open, &files);
            // The same build as Publish, with an ID of the same length: a
            // finding that it refuses is named now, and the page leaves it
            // unchosen.
            let alone = review_request(
                &open.head,
                Event::Comment,
                &[Chosen {
                    finding: f,
                    place: p.clone(),
                }],
                PREVIEW_ID,
            );
            let refused = alone.unsupported.into_iter().next().map(|u| u.1);
            ReviewFinding {
                id: f.id.0,
                path: f.anchor.path.clone(),
                start_line: f.anchor.lines.start.saturating_add(1),
                end_line: f
                    .anchor
                    .lines
                    .end
                    .max(f.anchor.lines.start.saturating_add(1)),
                severity: severity_word(f.severity),
                category: category_word(f.category),
                notes: f.notes.clone(),
                digest: digest_of(f),
                place: match (&refused, &p) {
                    (Some(_), _) => "unsupported",
                    (None, Place::Inline { .. }) => "inline",
                    (None, Place::Body(_)) => "body",
                },
                place_text: match &refused {
                    Some(why) => format!("not published: {why}"),
                    None => place_text(&p),
                },
                carried: f.carried_from.is_some(),
                outdated: crate::review::carried_off_head(f, Some(&open.head)),
            }
        })
        .collect();
    let own = pull.author == Some(c.account.user_id);
    Ok(ReviewPreviewDto {
        account: c.account.login.clone(),
        target: format!("github.com/{} #{}", c.repository.path(), input.number),
        url: GITHUB_URL.to_owned(),
        project: c.repository.path(),
        number: input.number,
        short_head: short(&pull.head),
        head: pull.head,
        own_pull_request: own,
        events: if own {
            vec!["comment"]
        } else {
            vec!["comment", "request_changes", "approve"]
        },
        findings: list,
        resolved_skipped: findings.len() - open_findings.len(),
    })
}

/// A Publish: the pull request, the event, and what the preview showed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    pub url: String,
    pub project: String,
    pub number: u64,
    /// `comment`, `request_changes` or `approve`.
    pub event: String,
    /// The head commit that the preview showed.
    pub head: String,
    /// The login of the account that the preview showed.
    pub account: String,
    pub findings: Vec<ChosenFinding>,
}

/// What happened to one finding.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewResultItem {
    pub id: u64,
    /// `published` (sent now), `already` (on GitHub before, not sent),
    /// `unsupported`, `failed`, `unknown` (the answer was lost), or
    /// `waiting` (not sent: an earlier answer was lost, and GitHub can
    /// still show it; try again after the quiet time).
    pub status: &'static str,
    pub review_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewPublishDto {
    pub results: Vec<ReviewResultItem>,
    /// A create call was sent.
    pub sent: bool,
    /// GitHub did not accept the token: the account is signed out now.
    pub signed_out: bool,
    /// In the quiet time after a lost answer: when Publish can send again,
    /// in words, for example `in 2 minutes`.
    pub wait: Option<String>,
    /// A note for the person, for example that the head moved after the send.
    pub note: Option<String>,
}

fn item(
    id: u64,
    status: &'static str,
    review_id: Option<String>,
    reason: Option<String>,
) -> ReviewResultItem {
    ReviewResultItem {
        id,
        status,
        review_id,
        reason,
    }
}

/// The guard of one Publish for a pull request. A second Publish, such as a
/// double click, is refused while the first runs: both would read the
/// markers before either wrote. The database is in the key, as in
/// `discussions.rs`, so two tests do not share a key.
pub(crate) fn running(db: &Path, project: &str, number: u64) -> Option<Running> {
    Running::take(&format!("{}|{GITHUB_URL}", db.display()), project, number)
}

const UNKNOWN: &str = "the result is unknown: GitHub gave no clear answer, and the review can be on GitHub. Publish again or Check GitHub, and Diffy checks first. Diffy does not send it again by itself";

/// The quiet time after a create call that got no clear answer, in seconds.
/// GitHub can end a slow request with a server error and still make the
/// review (see "Troubleshooting the REST API" in the GitHub docs), so the
/// review can show some time after the answer was lost. In this time a
/// Publish reads the markers and sends nothing that it did not find.
pub(crate) const QUIET_SECS: u64 = 120;

/// Check the chosen findings against the open review: each one exists, is
/// not resolved, and has the digest of the preview. A finding named twice
/// counts once. The open head must be the head of the preview.
fn chosen_findings<'a>(
    wanted: &[ChosenFinding],
    findings: &'a [Finding],
    head: &str,
    open: &OpenComparison,
) -> Result<Vec<&'a Finding>, String> {
    if wanted.is_empty() {
        return Err("choose at least one finding to publish".to_owned());
    }
    let mut chosen: Vec<&Finding> = Vec::new();
    for c in wanted {
        let id = c.id;
        if chosen.iter().any(|f| f.id.0 == id) {
            continue; // a finding that is named twice is sent once
        }
        let f = findings
            .iter()
            .find(|f| f.id.0 == id)
            .ok_or_else(|| format!("there is no finding {id} in this review"))?;
        if f.resolved {
            return Err(format!(
                "finding {id} is resolved, and a resolved finding is not published"
            ));
        }
        if digest_of(f) != c.digest {
            return Err(format!(
                "finding {id} changed after the preview: preview again"
            ));
        }
        chosen.push(f);
    }
    if head != open.head {
        return Err(
            "the open comparison changed after the preview: preview again. Nothing was sent"
                .to_owned(),
        );
    }
    Ok(chosen)
}

/// The account of the preview must still be the selected account.
fn same_account(c: &Checked, login: &str) -> Result<(), String> {
    if c.account.login.eq_ignore_ascii_case(login) {
        return Ok(());
    }
    Err(format!(
        "the selected GitHub account is {} now, not {login}: preview again. Nothing was sent",
        c.account.login
    ))
}

/// The key of the stored publication of the open review on this pull request.
fn key_of(open: &OpenComparison, project: &str, number: u64) -> String {
    crate::publish::publication_key(
        &crate::publish::OpenComparison {
            root: open.root.clone(),
            base: open.base.clone(),
            head: open.head.clone(),
        },
        GITHUB_URL,
        project,
        number,
    )
}

/// What is on GitHub: every review comment and every review. A failed or
/// capped read gives an error, and the caller sends nothing.
fn read_markers(
    c: &Checked,
    number: u64,
    transport: &dyn Transport,
    endpoints: &Endpoints,
) -> Result<(Vec<RestComment>, Vec<RestReview>), String> {
    let get = |url: &str| get_ok(&c.conn, &c.account, &c.token, url, transport);
    let nothing = |what: &str, e: ReadError<String>| {
        format!(
            "the {what} of the pull request could not be read, so Diffy cannot know what is on GitHub: {}. Nothing was sent",
            read_message(e, &c.account, &c.token)
        )
    };
    let comments = read_comments(endpoints, &c.repository, number, get)
        .map_err(|e| nothing("review comments", e))?;
    let reviews =
        read_reviews(endpoints, &c.repository, number, get).map_err(|e| nothing("reviews", e))?;
    if comments.capped || reviews.capped {
        return Err(
            "the pull request has more review comments or reviews than Diffy reads (3,000), so Diffy cannot know what is on GitHub. Nothing was sent"
                .to_owned(),
        );
    }
    Ok((comments.items, reviews.items))
}

/// The time left of a quiet time that started at `at`, or `None` after it.
fn quiet_until(at: Option<u64>, now: u64) -> Option<u64> {
    at.map(|t| t.saturating_add(QUIET_SECS))
        .filter(|&u| u > now)
}

/// What a marker check reads: the markers, the account, and the pull request.
struct Lookup<'a> {
    markers: &'a (Vec<RestComment>, Vec<RestReview>),
    c: &'a Checked,
    project: &'a str,
    number: u64,
    open: &'a OpenComparison,
    now: u64,
}

/// What the markers say about one finding. `None`: it is not on GitHub, so
/// it can be sent.
///
/// A carried finding (D6) keeps the key of the first finding of its chain.
/// Each review of the chain has its own copy, with its own finding ID. So the
/// finding is also looked for in every other review of this pull request in
/// the same folder that has the origin or a copy of it: under that review's
/// attempt ID and that review's own finding ID. An attempt ID is only read,
/// never made. A marker found there means that the earlier review published
/// it, and it is not sent again. When such a review got no clear answer and
/// is in its quiet time, the finding waits. The reviews are read from the
/// app database, which also holds the review sessions.
fn on_github(look: &Lookup<'_>, f: &Finding, attempt: Option<&str>) -> Option<ReviewResultItem> {
    let Lookup {
        markers,
        c,
        project,
        number,
        open,
        now,
    } = *look;
    let id = f.id.0;
    let (comments, reviews) = markers;
    let user = c.account.user_id;
    let found = |fid: u64, attempt: &str, earlier: bool| -> Option<ReviewResultItem> {
        let whose = if earlier {
            " by the review of earlier commits of this pull request"
        } else {
            ""
        };
        match find_marker(comments, reviews, user, fid, attempt) {
            Found::Missing => None,
            Found::Once { review_id } => Some(item(
                id,
                "already",
                Some(review_id),
                Some(format!(
                    "it is on GitHub already{whose}: it was not sent again"
                )),
            )),
            Found::OtherAccount(n) => Some(item(
                id,
                "failed",
                None,
                Some(format!(
                    "{n} comments or reviews by another GitHub account have the marker of this finding{whose}, maybe from an earlier Publish with that account: a person must look. It was not sent"
                )),
            )),
            Found::Many(n) => Some(item(
                id,
                "failed",
                None,
                Some(format!(
                    "{n} comments or reviews on GitHub have the marker of this finding{whose}: a person must look"
                )),
            )),
        }
    };
    if let Some(r) = attempt.and_then(|a| found(id, a, false)) {
        return Some(r);
    }
    let key = f.carried_from.as_deref()?;
    let origin = origin_of(key)?;
    // The origin itself, and each copy of it in a review of the database.
    let mut copies: Vec<(String, String, u64)> =
        vec![(origin.base.clone(), origin.head.clone(), origin.finding.0)];
    for (review, fid) in review_store::carried_copies(&c.conn, key).unwrap_or_default() {
        if let Some(o) = origin_of(&format!("{review}#{fid}"))
            && o.root == origin.root
        {
            copies.push((o.base, o.head, fid));
        }
    }
    let mut waiting: Option<u64> = None;
    for (base, head, fid) in copies {
        if base == open.base && head == open.head {
            continue; // this review: its own attempt was looked at above
        }
        let earlier = OpenComparison {
            root: origin.root.clone().into(),
            base,
            head,
            renamed_from: HashMap::new(),
        };
        let pkey = key_of(&earlier, project, number);
        let Some(attempt) = publications::get(&c.conn, &pkey).ok().flatten() else {
            continue; // that review never published
        };
        if let Some(r) = found(fid, &attempt, true) {
            return Some(r);
        }
        let since = publications::unknown_since(&c.conn, &pkey).ok().flatten();
        if let Some(until) = quiet_until(since, now) {
            waiting = Some(waiting.map_or(until, |w| w.max(until)));
        }
    }
    waiting.map(|until| {
        item(
            id,
            "waiting",
            None,
            Some(format!(
                "a review of earlier commits of this pull request got no clear answer from GitHub, and it can still show this finding: it was not sent. Publish again {}",
                wait_words(until, now)
            )),
        )
    })
}

/// Publish the chosen findings as one GitHub review. The order of the steps
/// is the safety (ADR 0003):
///
/// 1. Everything that can be checked without GitHub is checked first: the
///    event, the findings and their digests, the head and the account of the
///    preview. A wrong request sends nothing. A rate-limited account sends
///    nothing.
/// 2. The attempt ID is stored before the first request.
/// 3. The review comments and the reviews are read. A failed or capped read
///    sends nothing. A finding whose marker is there once is `already`; more
///    than once is `failed`, for a person to look at. A carried finding is
///    also looked for in each earlier review of the pull request that has
///    it (see [`on_github`]).
/// 4. After a create call with no clear answer, a quiet time of
///    [`QUIET_SECS`] follows. In it, a finding with no marker is `waiting`
///    and nothing is sent. After it, the finding is sent again with the
///    same attempt ID.
/// 5. The pull request is read again just before the send. A new head, a
///    moved base, or an own pull request with Approve or Request changes,
///    sends nothing.
/// 6. One create call. A lost answer is `unknown` for each finding in it, its
///    time is stored, and it is never sent again by itself.
/// 7. The pull request is read once more. A head that moved after the send
///    gives a note: the comments may show as outdated.
pub fn publish_in(
    db: &Path,
    input: &ReviewInput,
    findings: &[Finding],
    open: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<ReviewPublishDto, String> {
    let event = Event::parse(&input.event)
        .ok_or("the event is not known: choose Comment, Request changes or Approve")?;
    let chosen = chosen_findings(&input.findings, findings, &input.head, open)?;
    let c = check(db, &input.url, &input.project, store)?;
    same_account(&c, &input.account)?;
    let number = input.number;
    let project = c.repository.path();
    let _running = running(db, &project, number)
        .ok_or("a Publish to this pull request is running: wait for it to end")?;
    let scope = limits::scope(&c.conn);
    limits::refuse(&scope, c.account.user_id, &c.account.login, limits::now())?;
    let key = crate::publish::OpenComparison {
        root: open.root.clone(),
        base: open.base.clone(),
        head: open.head.clone(),
    };
    let attempt = publication_id(db, &key, GITHUB_URL, &project, number)?;
    let pkey = key_of(open, &project, number);

    // The markers, before anything is sent.
    let markers = read_markers(&c, number, transport, endpoints)?;
    let now = limits::now();
    let mut results = Vec::new();
    let mut to_send: Vec<&Finding> = Vec::new();
    let look = Lookup {
        markers: &markers,
        c: &c,
        project: &project,
        number,
        open,
        now,
    };
    for f in chosen {
        match on_github(&look, f, Some(&attempt)) {
            Some(r) => results.push(r),
            None => to_send.push(f),
        }
    }
    let done = |mut results: Vec<ReviewResultItem>,
                sent: bool,
                signed_out: bool,
                wait: Option<String>,
                note: Option<String>| {
        // In the order of the input.
        results.sort_by_key(|r| {
            input
                .findings
                .iter()
                .position(|c| c.id == r.id)
                .unwrap_or(usize::MAX)
        });
        Ok(ReviewPublishDto {
            results,
            sent,
            signed_out,
            wait,
            note,
        })
    };
    let since = publications::unknown_since(&c.conn, &pkey).ok().flatten();
    let quiet = quiet_until(since, now);
    if to_send.is_empty() {
        if since.is_some() && quiet.is_none() {
            let _ = publications::clear_unknown(&c.conn, &pkey);
        }
        return done(results, false, false, None, None);
    }
    if let Some(until) = quiet {
        let wait = wait_words(until, now);
        for f in &to_send {
            results.push(item(
                f.id.0,
                "waiting",
                None,
                Some(format!(
                    "the last Publish got no clear answer from GitHub, and the review can still show on GitHub: it was not sent. Publish again {wait}, or Check GitHub"
                )),
            ));
        }
        return done(results, false, false, Some(wait), None);
    }

    // The pull request, just before the send.
    let not_sent = |results: &mut Vec<ReviewResultItem>, list: &[&Finding], why: &str| {
        for f in list {
            results.push(item(
                f.id.0,
                "failed",
                None,
                Some(format!("not sent: {why}")),
            ));
        }
    };
    let pull = match read_pull(&c, number, open, transport, endpoints) {
        Ok(p) => p,
        Err(why) => {
            not_sent(&mut results, &to_send, &why);
            return done(results, false, false, None, None);
        }
    };
    if pull.head != input.head {
        not_sent(&mut results, &to_send, &new_commits(number));
        return done(results, false, false, None, None);
    }
    if event != Event::Comment && pull.author == Some(c.account.user_id) {
        not_sent(
            &mut results,
            &to_send,
            "GitHub does not let you approve or request changes on your own pull request: choose Comment",
        );
        return done(results, false, false, None, None);
    }

    let files = file_diffs(open, &to_send);
    let list: Vec<Chosen<'_>> = to_send
        .iter()
        .map(|f| Chosen {
            finding: f,
            place: place_of(f, open, &files),
        })
        .collect();
    let built = review_request(&input.head, event, &list, &attempt);
    for (id, reason) in built.unsupported {
        results.push(item(id, "unsupported", None, Some(reason)));
    }
    if built.sent.is_empty() {
        return done(results, false, false, None, None);
    }
    let url = create_url(endpoints, &c.repository, number)
        .ok_or("the number of the pull request is not valid")?;
    // A limit that came during the reads: send nothing.
    if let Err(why) = limits::refuse(&scope, c.account.user_id, &c.account.login, limits::now()) {
        not_sent(&mut results, &to_send, &why);
        return done(results, false, false, None, None);
    }
    let answer = match transport.post_json_with_headers(
        &url,
        &c.token,
        &built.request.to_string(),
        &api_headers(),
    ) {
        Err(_) => Answer::Unknown("no answer came".into()),
        Ok(r) => create_answer(&c, &scope, &r),
    };
    match &answer {
        Answer::Unknown(_) => {
            // If this cannot be stored, the next Publish still reads the
            // markers first, with no quiet time.
            let _ = publications::set_unknown(&c.conn, &pkey, limits::now());
        }
        _ => {
            let _ = publications::clear_unknown(&c.conn, &pkey);
        }
    }
    let mut signed_out = false;
    for id in built.sent {
        results.push(match &answer {
            Answer::Created { review_id } => item(id, "published", Some(review_id.to_string()), None),
            Answer::Refused(why) => item(id, "failed", None, Some(why.clone())),
            Answer::SignedOut => {
                signed_out = true;
                item(
                    id,
                    "failed",
                    None,
                    Some(format!(
                        "GitHub did not accept the token of {} (401): sign in to GitHub again in Servers. Nothing of the review was published",
                        c.account.login
                    )),
                )
            }
            Answer::Unknown(why) => item(id, "unknown", None, Some(format!("{UNKNOWN} ({why})"))),
        });
    }
    if signed_out {
        let _ = github_accounts::set_status(&c.conn, c.account.user_id, &c.account.login, false);
    }
    let note = match answer {
        Answer::Created { .. } => pushed_after(&c, number, &input.head, transport, endpoints),
        _ => None,
    };
    done(results, true, signed_out, None, note)
}

/// Read the answer of the create call with its headers. A rate limit blocks
/// the account and says when to try again; a single sign-on 403 says so.
fn create_answer(c: &Checked, scope: &str, r: &Response) -> Answer {
    let now = limits::now();
    limits::record(scope, c.account.user_id, r, now);
    match check_answer(r) {
        Err(CallError::SingleSignOn) => Answer::Refused(format!(
            "{}. Nothing of the review was published",
            call_message(CallError::SingleSignOn, &c.account, false)
        )),
        Err(CallError::RateLimited) => match limits::blocked_until(scope, c.account.user_id, now) {
            Some(until) => Answer::Refused(format!(
                "{}. Nothing of the review was published",
                limits::limited(&c.account.login, until, now)
            )),
            None => read_answer(r.status, &r.body, !holds_token(&r.body, &c.token)),
        },
        _ => read_answer(r.status, &r.body, !holds_token(&r.body, &c.token)),
    }
}

/// After a review was made: a note when the head of the pull request moved
/// since the send. A read that fails gives no note.
fn pushed_after(
    c: &Checked,
    number: u64,
    head: &str,
    transport: &dyn Transport,
    endpoints: &Endpoints,
) -> Option<String> {
    let url = pull_url(endpoints, &c.repository, number)?;
    let body = get_ok(&c.conn, &c.account, &c.token, &url, transport).ok()?;
    let now = revision_points(&body).ok()?;
    (now.head != head).then(|| {
        format!(
            "pull request #{number} got new commits after the review was sent: its comments may show as outdated on GitHub. Check for new commits to see them"
        )
    })
}

/// A Check GitHub: the pull request and what the preview showed. It has no
/// event, because it sends nothing.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileInput {
    pub url: String,
    pub project: String,
    pub number: u64,
    pub head: String,
    pub account: String,
    pub findings: Vec<ChosenFinding>,
}

/// What Check GitHub found.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReconcileDto {
    /// For each finding: `already` (on GitHub), `missing` (not on GitHub),
    /// `waiting` (not on GitHub yet, and an earlier review can still show
    /// it) or `failed` (a person must look).
    pub results: Vec<ReviewResultItem>,
    /// A create call of this review got no clear answer, and it is not
    /// cleared yet.
    pub unknown: bool,
    /// In the quiet time, with a finding that is not on GitHub: when Publish
    /// can send it, in words.
    pub wait: Option<String>,
}

/// Check GitHub (D8): read the markers and say what is on GitHub. It never
/// writes to GitHub: the transport that it uses can only read. It makes no
/// attempt ID. When the quiet time is over and every finding is found, it
/// clears the unknown state.
pub fn reconcile_in(
    db: &Path,
    input: &ReconcileInput,
    findings: &[Finding],
    open: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<ReconcileDto, String> {
    let read_only = ReadOnly(transport);
    let chosen = chosen_findings(&input.findings, findings, &input.head, open)?;
    let c = check(db, &input.url, &input.project, store)?;
    same_account(&c, &input.account)?;
    let number = input.number;
    let project = c.repository.path();
    let pkey = key_of(open, &project, number);
    let attempt = publications::get(&c.conn, &pkey).map_err(|e| e.to_string())?;
    let markers = read_markers(&c, number, &read_only, endpoints)?;
    let now = limits::now();
    let look = Lookup {
        markers: &markers,
        c: &c,
        project: &project,
        number,
        open,
        now,
    };
    let mut results: Vec<ReviewResultItem> = chosen
        .iter()
        .map(|f| {
            on_github(&look, f, attempt.as_deref())
                .unwrap_or_else(|| item(f.id.0, "missing", None, None))
        })
        .collect();
    results.sort_by_key(|r| {
        input
            .findings
            .iter()
            .position(|c| c.id == r.id)
            .unwrap_or(usize::MAX)
    });
    let since = publications::unknown_since(&c.conn, &pkey).ok().flatten();
    let quiet = quiet_until(since, now);
    let missing = results.iter().any(|r| r.status == "missing");
    let mut unknown = since.is_some();
    if unknown && quiet.is_none() && !missing {
        unknown = publications::clear_unknown(&c.conn, &pkey).is_err();
    }
    Ok(ReconcileDto {
        results,
        unknown,
        wait: quiet.filter(|_| missing).map(|u| wait_words(u, now)),
    })
}

/// A transport that can only read: each write is refused by the defaults of
/// [`Transport`]. Check GitHub uses it, so it cannot post by mistake.
struct ReadOnly<'a>(&'a dyn Transport);

impl Transport for ReadOnly<'_> {
    fn get(&self, url: &str, token: &str) -> Result<Response, String> {
        self.0.get(url, token)
    }

    fn get_with_headers(
        &self,
        url: &str,
        token: &str,
        headers: &[(&str, &str)],
    ) -> Result<Response, String> {
        self.0.get_with_headers(url, token, headers)
    }
}

/// The review and the comparison that are open. Only a comparison of two
/// revisions can be a pull request's review.
fn snapshot(app: &tauri::AppHandle) -> Result<(Vec<Finding>, OpenComparison), String> {
    use tauri::Manager;
    let state = app.state::<crate::ipc::Repository>();
    let guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let r = guard
        .as_ref()
        .ok_or("no repository is open: open the repository that holds the pull request first")?;
    let revisions = r
        .revisions
        .as_ref()
        .ok_or("open the pull request first: it opens as a comparison of two revisions")?;
    let open = OpenComparison {
        root: r.root.clone(),
        base: revisions.base.clone(),
        head: revisions.head.clone(),
        renamed_from: revisions.renamed_from.clone(),
    };
    Ok((crate::review::session_findings(r)?, open))
}

fn native_store() -> Result<diffy_remote::KeyringStore, String> {
    diffy_remote::KeyringStore::native().map_err(|_| {
        "the credential store of this system is not available, so Diffy cannot read the GitHub token"
            .to_owned()
    })
}

// GitHub, the credential store and the repository are read on a blocking
// thread. The repository lock is released before the first request.
#[tauri::command]
pub async fn preview_github_review(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: PullRequestRef,
) -> Result<ReviewPreviewDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (findings, open) = snapshot(&app)?;
        preview_in(
            &path,
            &input,
            &findings,
            &open,
            &diffy_remote::UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the preview stopped".to_owned())?
}

#[tauri::command]
pub async fn publish_github_review(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: ReviewInput,
) -> Result<ReviewPublishDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (findings, open) = snapshot(&app)?;
        publish_in(
            &path,
            &input,
            &findings,
            &open,
            &diffy_remote::UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| {
        "the Publish stopped: the review can be on GitHub. Publish again and Diffy checks first"
            .to_owned()
    })?
}

/// Check GitHub: read the markers and say what is on GitHub. It never posts.
#[tauri::command]
pub async fn reconcile_github_review(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: ReconcileInput,
) -> Result<ReconcileDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (findings, open) = snapshot(&app)?;
        reconcile_in(
            &path,
            &input,
            &findings,
            &open,
            &diffy_remote::UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the check of GitHub stopped: nothing was sent".to_owned())?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::discussions::tests::{Github, World, git, pr, pull, world};
    use crate::github_pulls::tests::TOKEN;
    use diffy_review::{Anchor, Category, FindingId, Severity};
    use diffy_storage::github_accounts;

    pub(crate) fn finding(
        w: &World,
        id: u64,
        base_side: bool,
        lines: std::ops::Range<u32>,
    ) -> Finding {
        Finding {
            id: FindingId(id),
            anchor: Anchor {
                path: "src/a.rs".into(),
                revision: if base_side {
                    w.open.base.clone()
                } else {
                    w.open.head.clone()
                },
                lines,
                text: Some("line 1".into()),
            },
            severity: Severity::Major,
            category: Category::Correctness,
            notes: format!("note {id}"),
            resolved: false,
            carried_from: None,
        }
    }

    /// The findings of the world: inline on the head, in the body, inline on
    /// the base, and a resolved one.
    pub(crate) fn findings(w: &World) -> Vec<Finding> {
        let mut resolved = finding(w, 4, false, 1..2);
        resolved.resolved = true;
        vec![
            finding(w, 1, false, 1..3),
            finding(w, 2, false, 10..11),
            finding(w, 3, true, 0..1),
            resolved,
        ]
    }

    /// GitHub with the pull request only.
    pub(crate) fn github_pull(w: &World, pull_json: &str) -> Github {
        let _ = w;
        Github::new(&[("/repos/octo-org/app/pulls/5", 200, pull_json)], &[])
    }

    pub(crate) fn preview(
        w: &World,
        g: &Github,
        f: &[Finding],
    ) -> Result<ReviewPreviewDto, String> {
        preview_in(
            &w.db,
            &pr(),
            f,
            &w.open,
            g,
            &w.store,
            &Endpoints::production(),
        )
    }

    #[test]
    fn a_preview_sends_nothing_and_says_where_each_finding_goes() {
        let w = world();
        let g = github_pull(&w, &pull(&w));
        let f = findings(&w);
        let p = preview(&w, &g, &f).unwrap();
        assert!(g.calls().iter().all(|c| c.method == "GET"), "a read only");
        assert_eq!(g.calls().len(), 1);
        assert_eq!(p.account, "octocat");
        assert_eq!(p.target, "github.com/octo-org/app #5");
        assert_eq!(p.head, w.open.head);
        assert_eq!(p.short_head, &w.open.head[..12]);
        assert!(!p.own_pull_request);
        assert_eq!(p.events, ["comment", "request_changes", "approve"]);
        assert_eq!(p.resolved_skipped, 1);
        let shown: Vec<(u64, &str, &str)> = p
            .findings
            .iter()
            .map(|f| (f.id, f.place, f.place_text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (1, "inline", "inline comment on the head side, lines 2 to 3"),
                (
                    2,
                    "body",
                    "in the review body: its lines are not in the diff that GitHub shows"
                ),
                (3, "inline", "inline comment on the base side, line 1"),
            ]
        );
        assert_eq!(p.findings[0].digest, digest_of(&f[0]));
    }

    #[test]
    fn a_finding_that_cannot_go_is_named_in_the_preview() {
        let w = world();
        let mut marked = finding(&w, 1, false, 1..3);
        marked.notes = "see <!-- diffy:f=9 a=x -->".into();
        let mut fence = finding(&w, 2, false, 10..11);
        fence.notes = "```suggestion\nlet x = 1;\n```".into();
        let fine = finding(&w, 3, true, 0..1);
        let p = preview(&w, &github_pull(&w, &pull(&w)), &[marked, fence, fine]).unwrap();
        let shown: Vec<(u64, &str)> = p.findings.iter().map(|f| (f.id, f.place)).collect();
        assert_eq!(
            shown,
            [(1, "unsupported"), (2, "unsupported"), (3, "inline")]
        );
        assert!(
            p.findings[0].place_text.starts_with("not published: "),
            "{}",
            p.findings[0].place_text
        );
        assert!(p.findings[0].place_text.contains("marker"));
        assert!(p.findings[1].place_text.contains("code block"));
    }

    #[test]
    fn your_own_pull_request_offers_only_comment() {
        let w = world();
        let json = pull(&w).replacen('{', r#"{"user":{"login":"octocat","id":583231},"#, 1);
        let g = github_pull(&w, &json);
        let p = preview(&w, &g, &findings(&w)).unwrap();
        assert!(p.own_pull_request);
        assert_eq!(p.events, ["comment"]);
        // Another author: all three.
        let json = pull(&w).replacen('{', r#"{"user":{"login":"alice","id":1},"#, 1);
        let p = preview(&w, &github_pull(&w, &json), &findings(&w)).unwrap();
        assert_eq!(p.events.len(), 3);
    }

    #[test]
    fn carried_and_outdated_findings_are_marked() {
        let w = world();
        let mut carried = finding(&w, 1, false, 1..2);
        carried.carried_from = Some("earlier".into());
        let mut outdated = finding(&w, 2, false, 1..2);
        outdated.carried_from = Some("earlier".into());
        outdated.anchor.revision = w.old.clone();
        let p = preview(&w, &github_pull(&w, &pull(&w)), &[carried, outdated]).unwrap();
        assert!(p.findings[0].carried && !p.findings[0].outdated);
        assert!(p.findings[1].carried && p.findings[1].outdated);
        assert_eq!(
            p.findings[1].place, "body",
            "an older commit goes to the body"
        );
    }

    #[test]
    fn only_the_pull_requests_own_comparison_is_previewed() {
        let w = world();
        // GitHub's base is the merge base itself: the open base still matches.
        let other_base = pull(&w).replace(&w.target, &w.old);
        let e = preview(&w, &github_pull(&w, &other_base), &findings(&w)).unwrap_err();
        assert!(e.contains("not the comparison of pull request #5"), "{e}");
        // A OneDev server or a bad project sends nothing.
        let g = github_pull(&w, &pull(&w));
        let mut onedev = pr();
        onedev.url = "https://onedev.example".into();
        let e = preview_in(
            &w.db,
            &onedev,
            &[],
            &w.open,
            &g,
            &w.store,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.contains("not a GitHub pull request"), "{e}");
        let mut bad = pr();
        bad.project = "no".into();
        assert!(
            preview_in(
                &w.db,
                &bad,
                &[],
                &w.open,
                &g,
                &w.store,
                &Endpoints::production()
            )
            .is_err()
        );
        assert!(g.calls().is_empty());
    }

    #[test]
    fn a_moved_head_is_refused() {
        let w = world();
        let moved = pull(&w).replace(&w.open.head, &w.old);
        let e = preview(&w, &github_pull(&w, &moved), &findings(&w)).unwrap_err();
        assert!(e.contains("new commits"), "{e}");
    }

    #[test]
    fn no_account_sends_nothing() {
        let w = world();
        let conn = diffy_storage::open(&w.db).unwrap();
        github_accounts::delete(&conn, 583231).unwrap();
        let g = github_pull(&w, &pull(&w));
        let e = preview(&w, &g, &findings(&w)).unwrap_err();
        assert!(e.contains("no GitHub account"), "{e}");
        assert!(g.calls().is_empty());
    }

    #[test]
    fn the_dto_has_no_token() {
        let w = world();
        let g = github_pull(&w, &pull(&w));
        let p = preview(&w, &g, &findings(&w)).unwrap();
        let text = serde_json::to_string(&p).unwrap();
        assert!(!text.contains(TOKEN), "{text}");
        assert!(g.calls().iter().all(|c| c.token == TOKEN));
        let _ = git;
    }

    // ---- Publish ----

    use crate::discussions::tests::Answer;

    pub(crate) fn input(w: &World, event: &str, f: &[Finding], ids: &[u64]) -> ReviewInput {
        ReviewInput {
            url: "https://github.com".into(),
            project: "Octo-Org/App".into(),
            number: 5,
            event: event.into(),
            head: w.open.head.clone(),
            account: "octocat".into(),
            findings: ids
                .iter()
                .map(|id| ChosenFinding {
                    id: *id,
                    digest: f
                        .iter()
                        .find(|x| x.id.0 == *id)
                        .map(digest_of)
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }

    const CREATED: &str = include_str!(
        "../../../crates/diffy-providers/tests/fixtures/github/create-review-200.json"
    );
    const LINE_422: &str = include_str!(
        "../../../crates/diffy-providers/tests/fixtures/github/create-review-422-line.json"
    );

    /// GitHub with no review yet, the pull request, and this answer to the
    /// create call.
    pub(crate) fn github_for(w: &World, comments: &str, reviews: &str, answer: Answer) -> Github {
        Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, comments),
                ("/repos/octo-org/app/pulls/5/reviews", 200, reviews),
                ("/repos/octo-org/app/pulls/5", 200, &pull(w)),
            ],
            &[("/repos/octo-org/app/pulls/5/reviews", answer)],
        )
    }

    fn publish(
        w: &World,
        g: &Github,
        f: &[Finding],
        i: &ReviewInput,
    ) -> Result<ReviewPublishDto, String> {
        publish_in(&w.db, i, f, &w.open, g, &w.store, &Endpoints::production())
    }

    fn posts(g: &Github) -> Vec<crate::discussions::tests::Call> {
        g.calls()
            .into_iter()
            .filter(|c| c.method == "POST")
            .collect()
    }

    fn statuses(d: &ReviewPublishDto) -> Vec<(u64, &str)> {
        d.results.iter().map(|r| (r.id, r.status)).collect()
    }

    #[test]
    fn one_post_with_the_chosen_event_and_the_open_head() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "request_changes", &f, &[1, 2, 3])).unwrap();
        assert!(d.sent && !d.signed_out);
        assert_eq!(
            statuses(&d),
            [(1, "published"), (2, "published"), (3, "published")]
        );
        assert!(
            d.results
                .iter()
                .all(|r| r.review_id.as_deref() == Some("80"))
        );
        let p = posts(&g);
        assert_eq!(p.len(), 1, "one create call");
        assert_eq!(
            p[0].url,
            "https://api.github.com/repos/octo-org/app/pulls/5/reviews"
        );
        assert_eq!(p[0].token, TOKEN);
        assert!(
            p[0].headers
                .contains(&("X-GitHub-Api-Version".into(), "2022-11-28".into()))
        );
        let body: serde_json::Value = serde_json::from_str(&p[0].body).unwrap();
        assert_eq!(body["commit_id"], w.open.head);
        assert_eq!(body["event"], "REQUEST_CHANGES");
        assert_eq!(body["comments"].as_array().unwrap().len(), 2);
        assert_eq!(body["comments"][1]["side"], "LEFT");
        assert!(
            body["body"]
                .as_str()
                .unwrap()
                .starts_with("Review from Diffy: 3 findings.")
        );
        // The markers were read before the create call, and the pull request
        // just before it.
        let order: Vec<String> = g
            .calls()
            .iter()
            .map(|c| format!("{} {}", c.method, c.url))
            .collect();
        assert!(order[0].contains("/comments?"), "{order:?}");
        assert!(order[1].contains("/reviews?"), "{order:?}");
        assert!(order[2].ends_with("/pulls/5"), "{order:?}");
        assert!(order[3].starts_with("POST"), "{order:?}");
        // After the send, the head is read once more for the outdated note.
        assert!(
            order[4].starts_with("GET") && order[4].ends_with("/pulls/5"),
            "{order:?}"
        );
        assert_eq!(order.len(), 5);
        assert_eq!(d.note, None);
    }

    fn attempt_in(body: &str) -> String {
        let start = body.find(" a=").unwrap() + 3;
        body[start..start + 25].to_owned()
    }

    #[test]
    fn the_attempt_id_is_stored_first_and_a_retry_reuses_it() {
        let w = world();
        let f = findings(&w);
        // The answer is lost.
        let g = github_for(&w, "[]", "[]", None);
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        assert_eq!(statuses(&d), [(1, "unknown"), (2, "unknown")]);
        let sent: serde_json::Value = serde_json::from_str(&posts(&g)[0].body).unwrap();
        let comment = sent["comments"][0]["body"].as_str().unwrap().to_owned();
        let review = sent["body"].as_str().unwrap().to_owned();
        let attempt = attempt_in(&comment);
        assert_eq!(attempt, attempt_in(&review));
        // The review did arrive: the next Publish finds both and sends nothing.
        let comments = serde_json::json!([{
            "id": 900, "node_id": "n900", "path": "src/a.rs", "commit_id": w.open.head,
            "line": 3, "pull_request_review_id": 81, "body": comment,
            "user": {"login": "octocat", "id": 583231}
        }])
        .to_string();
        let reviews = serde_json::json!([{
            "id": 81, "body": review, "user": {"login": "octocat", "id": 583231}
        }])
        .to_string();
        let g2 = github_for(&w, &comments, &reviews, Some((200, CREATED.into())));
        let d = publish(&w, &g2, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        assert_eq!(statuses(&d), [(1, "already"), (2, "already")]);
        assert!(
            d.results
                .iter()
                .all(|r| r.review_id.as_deref() == Some("81"))
        );
        assert!(posts(&g2).is_empty() && !d.sent);
        // A third finding goes in a new review with the same attempt ID,
        // after the quiet time of the lost answer.
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let g3 = github_for(&w, &comments, &reviews, Some((200, CREATED.into())));
        let d = publish(&w, &g3, &f, &input(&w, "comment", &f, &[1, 2, 3])).unwrap();
        assert_eq!(
            statuses(&d),
            [(1, "already"), (2, "already"), (3, "published")]
        );
        let p = posts(&g3);
        assert_eq!(p.len(), 1);
        assert_eq!(attempt_in(&p[0].body), attempt);
        assert!(!p[0].body.contains("f=1 "), "finding 1 is not sent again");
    }

    #[test]
    fn marked_findings_are_not_sent_and_all_marked_sends_nothing() {
        let w = world();
        let f = findings(&w);
        // A finding found twice needs a person, and the others still go.
        let g = github_for(&w, "[]", "[]", None);
        publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&posts(&g)[0].body).unwrap();
        let comment = sent["comments"][0]["body"].as_str().unwrap().to_owned();
        let one = serde_json::json!({
            "id": 900, "node_id": "n900", "path": "src/a.rs", "commit_id": w.open.head,
            "line": 3, "pull_request_review_id": 81, "body": comment,
            "user": {"login": "octocat", "id": 583231}
        });
        let two = serde_json::json!([one, one]).to_string();
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let g = github_for(&w, &two, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 3])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed"), (3, "published")]);
        assert!(
            d.results[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("a person must look")
        );
        let body = &posts(&g)[0].body;
        assert!(!body.contains("f=1 "), "{body}");
        // All found: nothing is sent, not even the event.
        let g = github_for(
            &w,
            &serde_json::json!([one]).to_string(),
            "[]",
            Some((200, CREATED.into())),
        );
        let d = publish(&w, &g, &f, &input(&w, "approve", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "already")]);
        assert!(!d.sent && posts(&g).is_empty());
    }

    #[test]
    fn a_marker_of_another_account_is_not_sent_again() {
        let w = world();
        let f = findings(&w);
        // Account octocat publishes, and the answer is lost.
        let g = github_for(&w, "[]", "[]", None);
        publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&posts(&g)[0].body).unwrap();
        let comment = sent["comments"][0]["body"].as_str().unwrap().to_owned();
        let review = sent["body"].as_str().unwrap().to_owned();
        // The person selects another account and publishes again.
        {
            let mut conn = diffy_storage::open(&w.db).unwrap();
            github_accounts::sign_in(&mut conn, 2, "hubot").unwrap();
            w.store
                .save(
                    &diffy_providers::credentials::CredentialKey::github(2),
                    "gho_other_fake",
                )
                .unwrap();
        }
        let comments = serde_json::json!([{
            "id": 900, "node_id": "n900", "path": "src/a.rs", "commit_id": w.open.head,
            "line": 3, "pull_request_review_id": 81, "body": comment,
            "user": {"login": "octocat", "id": 583231}
        }])
        .to_string();
        let reviews = serde_json::json!([{
            "id": 81, "body": review, "user": {"login": "octocat", "id": 583231}
        }])
        .to_string();
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let g2 = github_for(&w, &comments, &reviews, Some((200, CREATED.into())));
        let mut i = input(&w, "comment", &f, &[1, 2, 3]);
        i.account = "hubot".into();
        let d = publish(&w, &g2, &f, &i).unwrap();
        assert_eq!(
            statuses(&d),
            [(1, "failed"), (2, "failed"), (3, "published")]
        );
        assert!(
            d.results[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("a person must look")
        );
        let p = posts(&g2);
        assert_eq!(p.len(), 1);
        assert!(
            !p[0].body.contains("f=1 ") && !p[0].body.contains("f=2 "),
            "{}",
            p[0].body
        );
    }

    #[test]
    fn unreadable_lists_send_nothing() {
        let w = world();
        let f = findings(&w);
        let full: String = format!(
            "[{}]",
            (0..100)
                .map(|i| format!(r#"{{"id":{i},"body":""}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        for (comments, reviews) in [
            ("<html>", "[]"),
            ("[]", "{}"),
            // Every page is full: the read stops at the cap and more exist.
            ("[]", full.as_str()),
        ] {
            let g = github_for(&w, comments, reviews, Some((200, CREATED.into())));
            let e = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap_err();
            assert!(e.contains("Nothing was sent"), "{e}");
            assert!(posts(&g).is_empty());
        }
        let g = Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 502, "bad"),
                ("/repos/octo-org/app/pulls/5", 200, &pull(&w)),
            ],
            &[],
        );
        let e = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap_err();
        assert!(e.contains("Nothing was sent"), "{e}");
    }

    #[test]
    fn a_head_that_moved_after_the_preview_sends_nothing() {
        let w = world();
        let f = findings(&w);
        // The preview showed another head than the one that is open now.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let mut i = input(&w, "comment", &f, &[1]);
        i.head = w.old.clone();
        let e = publish(&w, &g, &f, &i).unwrap_err();
        assert!(e.contains("preview again"), "{e}");
        assert!(g.calls().is_empty());
        // GitHub has a new head now.
        let moved = pull(&w).replace(&w.open.head, &w.old);
        let g = Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, "[]"),
                ("/repos/octo-org/app/pulls/5/reviews", 200, "[]"),
                ("/repos/octo-org/app/pulls/5", 200, &moved),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        assert!(
            d.results[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("new commits")
        );
        assert!(posts(&g).is_empty() && !d.sent);
    }

    #[test]
    fn a_lost_answer_is_unknown_and_never_resent() {
        let w = world();
        let f = findings(&w);
        for answer in [
            None,
            Some((502, String::new())),
            Some((200, "<html>".to_owned())),
        ] {
            // Each try comes after the quiet time of the try before it.
            set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
            let g = github_for(&w, "[]", "[]", answer);
            let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
            assert_eq!(statuses(&d), [(1, "unknown"), (2, "unknown")]);
            assert!(
                d.results[0]
                    .reason
                    .as_deref()
                    .unwrap()
                    .contains("Diffy checks first")
            );
            assert_eq!(posts(&g).len(), 1, "never sent again by itself");
            assert!(d.sent);
        }
    }

    #[test]
    fn a_second_publish_while_one_runs_is_refused() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let held = running(&w.db, "octo-org/app", 5).unwrap();
        let e = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap_err();
        assert!(e.contains("running"), "{e}");
        assert!(g.calls().is_empty());
        drop(held);
        assert!(publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).is_ok());
    }

    #[test]
    fn a_changed_finding_is_refused() {
        let w = world();
        let f = findings(&w);
        let i = input(&w, "comment", &f, &[1]);
        let mut changed = f.clone();
        changed[0].notes = "other words".into();
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let e = publish(&w, &g, &changed, &i).unwrap_err();
        assert!(e.contains("changed after the preview"), "{e}");
        // A resolved, an unknown and no finding are refused too.
        for ids in [&[4u64][..], &[99], &[]] {
            assert!(
                publish(&w, &g, &f, &input(&w, "comment", &f, ids)).is_err(),
                "{ids:?}"
            );
        }
        assert!(g.calls().is_empty());
    }

    #[test]
    fn a_bad_event_or_another_account_sends_nothing() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        for event in ["", "PENDING", "COMMENT", "dismiss"] {
            let e = publish(&w, &g, &f, &input(&w, event, &f, &[1])).unwrap_err();
            assert!(e.contains("event"), "{e}");
        }
        let mut other = input(&w, "comment", &f, &[1]);
        other.account = "hubot".into();
        let e = publish(&w, &g, &f, &other).unwrap_err();
        assert!(e.contains("account"), "{e}");
        assert!(g.calls().is_empty());
        // Your own pull request: Approve and Request changes send nothing.
        let own = pull(&w).replacen('{', r#"{"user":{"login":"octocat","id":583231},"#, 1);
        let g = Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, "[]"),
                ("/repos/octo-org/app/pulls/5/reviews", 200, "[]"),
                ("/repos/octo-org/app/pulls/5", 200, &own),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let d = publish(&w, &g, &f, &input(&w, "approve", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        assert!(
            d.results[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("own pull request")
        );
        assert!(posts(&g).is_empty());
    }

    #[test]
    fn a_422_keeps_githubs_words_and_nothing_is_published() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", Some((422, LINE_422.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed"), (2, "failed")]);
        let reason = d.results[0].reason.as_deref().unwrap();
        assert!(reason.contains("line could not be resolved"), "{reason}");
        assert!(
            reason.contains("Nothing of the review was published"),
            "{reason}"
        );
        // GitHub's words that hold a piece of the token are not shown.
        let leak = format!(r#"{{"message":"bad {TOKEN}"}}"#);
        let g = github_for(&w, "[]", "[]", Some((422, leak)));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert!(!serde_json::to_string(&d).unwrap().contains(&TOKEN[..8]));
    }

    #[test]
    fn a_401_marks_the_account_signed_out() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", Some((401, "{}".into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert!(d.signed_out);
        assert_eq!(statuses(&d), [(1, "failed")]);
        let conn = diffy_storage::open(&w.db).unwrap();
        let a = github_accounts::list(&conn).unwrap();
        assert!(!a[0].signed_in);
        // Signed out: the next Publish sends nothing.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        assert!(publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).is_err());
        assert!(g.calls().is_empty());
    }

    // ---- Sync and reconcile (G-05) ----

    /// The stored key of the publication of the review of `base..head`.
    fn pkey(w: &World, head: &str) -> String {
        crate::publish::publication_key(
            &crate::publish::OpenComparison {
                root: w.open.root.clone(),
                base: w.open.base.clone(),
                head: head.to_owned(),
            },
            GITHUB_URL,
            "octo-org/app",
            5,
        )
    }

    fn unknown_at(w: &World) -> Option<u64> {
        let conn = diffy_storage::open(&w.db).unwrap();
        diffy_storage::publications::unknown_since(&conn, &pkey(w, &w.open.head)).unwrap()
    }

    fn set_unknown(w: &World, head: &str, at: u64) {
        let conn = diffy_storage::open(&w.db).unwrap();
        diffy_storage::publications::set_unknown(&conn, &pkey(w, head), at).unwrap();
    }

    /// The stored attempt ID of the review of `base..head`, made now if none.
    fn attempt_of(w: &World, head: &str) -> String {
        let conn = diffy_storage::open(&w.db).unwrap();
        diffy_storage::publications::get_or_create(&conn, &pkey(w, head), || {
            format!("r{}", "b".repeat(24))
        })
        .unwrap()
    }

    /// A review comment by octocat with the marker of `fid` and `attempt`.
    fn marked(w: &World, id: u64, fid: u64, attempt: &str, review: u64) -> serde_json::Value {
        let body = diffy_providers::marker::with_marker("note", &fid.to_string(), attempt).unwrap();
        serde_json::json!({
            "id": id, "node_id": format!("n{id}"), "path": "src/a.rs",
            "commit_id": w.open.head, "line": 3, "pull_request_review_id": review,
            "body": body, "user": {"login": "octocat", "id": 583231}
        })
    }

    fn now() -> u64 {
        crate::github_limits::now()
    }

    #[test]
    fn a_lost_answer_is_stored_as_unknown_with_its_time() {
        let w = world();
        let f = findings(&w);
        assert_eq!(unknown_at(&w), None);
        let before = now();
        let g = github_for(&w, "[]", "[]", None);
        publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        let at = unknown_at(&w).expect("the unknown is stored");
        assert!(at >= before && at <= now(), "{at}");
        // A clear answer clears it.
        set_unknown(&w, &w.open.head, now() - 500);
        let g = github_for(&w, "[]", "[]", Some((422, LINE_422.into())));
        publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(unknown_at(&w), None);
    }

    #[test]
    fn publish_again_in_the_quiet_time_sends_nothing_and_says_when() {
        let w = world();
        let f = findings(&w);
        let g = github_for(&w, "[]", "[]", None);
        publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        // The markers are not there yet: nothing is sent in the quiet time.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        assert_eq!(statuses(&d), [(1, "waiting"), (2, "waiting")]);
        assert!(!d.sent && posts(&g).is_empty());
        assert_eq!(d.wait.as_deref(), Some("in 2 minutes"));
        let why = d.results[0].reason.as_deref().unwrap();
        assert!(why.contains("Publish again in 2 minutes"), "{why}");
        assert!(unknown_at(&w).is_some(), "the unknown stays");
    }

    #[test]
    fn a_found_marker_marks_published_and_clears_the_unknown() {
        let w = world();
        let f = findings(&w);
        let attempt = attempt_of(&w, &w.open.head);
        set_unknown(&w, &w.open.head, now());
        let comments = serde_json::json!([marked(&w, 900, 1, &attempt, 81)]).to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "already")]);
        assert!(posts(&g).is_empty());
        // In the quiet time the unknown stays: the lost review can hold
        // other findings that do not show yet.
        assert!(unknown_at(&w).is_some());
        // After it, a Publish that finds every marker clears it.
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "already")]);
        assert_eq!(unknown_at(&w), None);
    }

    #[test]
    fn after_the_quiet_time_one_review_is_sent_with_the_same_attempt_id() {
        let w = world();
        let f = findings(&w);
        let attempt = attempt_of(&w, &w.open.head);
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 2])).unwrap();
        assert_eq!(statuses(&d), [(1, "published"), (2, "published")]);
        let p = posts(&g);
        assert_eq!(p.len(), 1);
        assert_eq!(attempt_in(&p[0].body), attempt);
        assert_eq!(unknown_at(&w), None, "a clear answer clears it");
    }

    #[test]
    fn a_marker_found_twice_sends_nothing_also_after_an_unknown() {
        let w = world();
        let f = findings(&w);
        let attempt = attempt_of(&w, &w.open.head);
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let one = marked(&w, 900, 1, &attempt, 81);
        let two = marked(&w, 901, 1, &attempt, 82);
        let comments = serde_json::json!([one, two]).to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        assert!(
            d.results[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("a person must look")
        );
        assert!(posts(&g).is_empty());
    }

    fn reconcile_input(w: &World, f: &[Finding], ids: &[u64]) -> ReconcileInput {
        let i = input(w, "comment", f, ids);
        ReconcileInput {
            url: i.url,
            project: i.project,
            number: i.number,
            head: i.head,
            account: i.account,
            findings: i.findings,
        }
    }

    fn reconcile(
        w: &World,
        g: &Github,
        f: &[Finding],
        ids: &[u64],
    ) -> Result<ReconcileDto, String> {
        reconcile_in(
            &w.db,
            &reconcile_input(w, f, ids),
            f,
            &w.open,
            g,
            &w.store,
            &Endpoints::production(),
        )
    }

    #[test]
    fn check_github_never_posts() {
        let w = world();
        let f = findings(&w);
        // No Publish yet: nothing is on GitHub, and no attempt ID is made.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = reconcile(&w, &g, &f, &[1, 2]).unwrap();
        assert_eq!(statuses_of(&d.results), [(1, "missing"), (2, "missing")]);
        assert!(posts(&g).is_empty());
        let conn = diffy_storage::open(&w.db).unwrap();
        assert_eq!(
            diffy_storage::publications::get(&conn, &pkey(&w, &w.open.head)).unwrap(),
            None,
            "a check makes no attempt ID"
        );
        // After a lost answer: one marker is there, one is not yet.
        let attempt = attempt_of(&w, &w.open.head);
        set_unknown(&w, &w.open.head, now());
        let comments = serde_json::json!([marked(&w, 900, 1, &attempt, 81)]).to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = reconcile(&w, &g, &f, &[1, 2]).unwrap();
        assert_eq!(statuses_of(&d.results), [(1, "already"), (2, "missing")]);
        assert!(d.unknown);
        assert_eq!(d.wait.as_deref(), Some("in 2 minutes"));
        assert!(posts(&g).is_empty());
        assert!(g.calls().iter().all(|c| c.method == "GET"));
        // All found after the quiet time: the unknown is cleared.
        set_unknown(&w, &w.open.head, now() - QUIET_SECS - 1);
        let comments = serde_json::json!([
            marked(&w, 900, 1, &attempt, 81),
            marked(&w, 901, 2, &attempt, 81)
        ])
        .to_string();
        let g = github_for(&w, &comments, "[]", None);
        let d = reconcile(&w, &g, &f, &[1, 2]).unwrap();
        assert_eq!(statuses_of(&d.results), [(1, "already"), (2, "already")]);
        assert!(!d.unknown && d.wait.is_none());
        assert_eq!(unknown_at(&w), None);
    }

    fn statuses_of(r: &[ReviewResultItem]) -> Vec<(u64, &str)> {
        r.iter().map(|r| (r.id, r.status)).collect()
    }

    #[test]
    fn a_marker_on_page_three_is_found() {
        let w = world();
        let f = findings(&w);
        let attempt = attempt_of(&w, &w.open.head);
        let page = |from: u64| -> String {
            let list: Vec<serde_json::Value> = (from..from + 100)
                .map(|i| {
                    serde_json::json!({"id": i, "node_id": format!("n{i}"), "path": "p",
                    "commit_id": "c", "line": 1, "body": "x"})
                })
                .collect();
            serde_json::Value::Array(list).to_string()
        };
        let third = serde_json::json!([marked(&w, 900, 1, &attempt, 81)]).to_string();
        let (p1, p2) = (page(1), page(101));
        let g = Github::new(
            &[
                ("/pulls/5/comments?per_page=100&page=1", 200, &p1),
                ("/pulls/5/comments?per_page=100&page=2", 200, &p2),
                ("/pulls/5/comments?per_page=100&page=3", 200, &third),
                ("/repos/octo-org/app/pulls/5/reviews", 200, "[]"),
                ("/repos/octo-org/app/pulls/5", 200, &pull(&w)),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "already")]);
        assert!(posts(&g).is_empty());
    }

    /// A finding carried from the review of `base..old` with the ID `origin`.
    fn carried(w: &World, id: u64, origin: u64) -> Finding {
        let root = w.open.root.canonicalize().unwrap();
        let mut c = finding(w, id, false, 1..3);
        c.carried_from = Some(format!(
            "{}@{}..{}#{origin}",
            root.display(),
            w.open.base,
            w.old
        ));
        c
    }

    #[test]
    fn a_carried_finding_published_on_an_earlier_head_is_not_sent_again() {
        let w = world();
        let c = carried(&w, 7, 2);
        let fresh = finding(&w, 1, false, 1..3);
        let f = vec![fresh, c];
        let earlier = attempt_of(&w, &w.old);
        let comments = serde_json::json!([marked(&w, 900, 2, &earlier, 70)]).to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1, 7])).unwrap();
        assert_eq!(statuses(&d), [(1, "published"), (7, "already")]);
        assert!(
            d.results[1]
                .reason
                .as_deref()
                .unwrap()
                .contains("earlier commits"),
            "{:?}",
            d.results[1].reason
        );
        let body = &posts(&g)[0].body;
        assert!(!body.contains("f=7 "), "{body}");
        // With no attempt on the earlier head, the carried finding is sent.
        let w = world();
        let f = vec![carried(&w, 7, 2)];
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[7])).unwrap();
        assert_eq!(statuses(&d), [(7, "published")]);
        let conn = diffy_storage::open(&w.db).unwrap();
        assert_eq!(
            diffy_storage::publications::get(&conn, &pkey(&w, &w.old)).unwrap(),
            None,
            "the origin's ID is read, never made"
        );
    }

    #[test]
    fn a_carried_finding_whose_origin_is_unknown_waits() {
        let w = world();
        let f = vec![carried(&w, 7, 2), finding(&w, 1, false, 1..3)];
        attempt_of(&w, &w.old);
        set_unknown(&w, &w.old, now());
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[7, 1])).unwrap();
        assert_eq!(statuses(&d), [(7, "waiting"), (1, "published")]);
        let why = d.results[0].reason.as_deref().unwrap();
        assert!(why.contains("earlier commits"), "{why}");
        assert!(!posts(&g)[0].body.contains("f=7 "));
        // After the quiet time of the origin, a missing marker means send.
        set_unknown(&w, &w.old, now() - QUIET_SECS - 1);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[7])).unwrap();
        assert_eq!(statuses(&d), [(7, "published")]);
    }

    const H1: &str = "1111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222";

    /// The review ID of `base..head` in the folder of the world.
    fn review_of(w: &World, head: &str) -> String {
        let root = w.open.root.canonicalize().unwrap();
        format!("{}@{}..{head}", root.display(), w.open.base)
    }

    /// Store the review of `base..head` with these findings, as the app does.
    fn save_review(w: &World, head: &str, findings: Vec<Finding>) {
        let mut conn = diffy_storage::open(&w.db).unwrap();
        let next = findings.iter().map(|f| f.id.0).max().unwrap_or(0) + 1;
        let s = diffy_review::ReviewSession::from_parts(diffy_review::SessionParts {
            repository: diffy_review::RepositoryId(review_of(w, head)),
            baseline: diffy_review::Baseline::Head,
            source: diffy_review::SourceState {
                head_revision: head.to_owned(),
            },
            files: Default::default(),
            findings,
            next_finding_id: next,
            checkpoints: Vec::new(),
        });
        diffy_storage::review_store::save(&mut conn, &s).unwrap();
    }

    /// Finding `id` of a review, carried from finding 1 of the review of `base..H1`.
    fn from_h1(w: &World, id: u64) -> Finding {
        let mut f = finding(w, id, false, 1..3);
        f.carried_from = Some(format!("{}#1", review_of(w, H1)));
        f
    }

    /// Three heads: finding 1 on H1, carried to H2 as finding 2, and to the
    /// open head as finding 3.
    fn three_heads(w: &World) -> Vec<Finding> {
        save_review(w, H1, vec![finding(w, 1, false, 1..3)]);
        save_review(w, H2, vec![from_h1(w, 2)]);
        vec![from_h1(w, 3)]
    }

    #[test]
    fn a_finding_published_on_a_middle_head_is_not_sent_again() {
        let w = world();
        let f = three_heads(&w);
        // H1 never published. H2 published finding 2.
        let a2 = attempt_of(&w, H2);
        let comments = serde_json::json!([marked(&w, 900, 2, &a2, 70)]).to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[3])).unwrap();
        assert_eq!(statuses(&d), [(3, "already")]);
        assert!(posts(&g).is_empty());
        let conn = diffy_storage::open(&w.db).unwrap();
        assert_eq!(
            diffy_storage::publications::get(&conn, &pkey(&w, H1)).unwrap(),
            None,
            "an earlier ID is read, never made"
        );
    }

    #[test]
    fn an_earlier_attempt_without_the_finding_does_not_hide_a_later_one() {
        let w = world();
        let f = three_heads(&w);
        // H1 has an attempt, but finding 1 was not in it. H2 published finding 2.
        let a1 = attempt_of(&w, H1);
        let a2 = {
            let conn = diffy_storage::open(&w.db).unwrap();
            diffy_storage::publications::get_or_create(&conn, &pkey(&w, H2), || {
                format!("r{}", "c".repeat(24))
            })
            .unwrap()
        };
        assert_ne!(a1, a2);
        let comments =
            serde_json::json!([marked(&w, 899, 7, &a1, 60), marked(&w, 900, 2, &a2, 70)])
                .to_string();
        let g = github_for(&w, &comments, "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[3])).unwrap();
        assert_eq!(statuses(&d), [(3, "already")]);
        assert!(posts(&g).is_empty());
        // Check GitHub says the same.
        let r = reconcile(&w, &g, &f, &[3]).unwrap();
        assert_eq!(statuses_of(&r.results), [(3, "already")]);
    }

    #[test]
    fn a_middle_head_in_its_quiet_time_makes_the_finding_wait() {
        let w = world();
        let f = three_heads(&w);
        attempt_of(&w, H2);
        set_unknown(&w, H2, now());
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[3])).unwrap();
        assert_eq!(statuses(&d), [(3, "waiting")]);
        assert!(posts(&g).is_empty());
        // After the quiet time, a missing marker means send.
        set_unknown(&w, H2, now() - QUIET_SECS - 1);
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[3])).unwrap();
        assert_eq!(statuses(&d), [(3, "published")]);
    }

    #[test]
    fn a_push_between_preview_and_publish_sends_nothing() {
        let w = world();
        let f = findings(&w);
        // A push or a force push: GitHub has another head.
        let moved = pull(&w).replace(&w.open.head, &w.old);
        let g = Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, "[]"),
                ("/repos/octo-org/app/pulls/5/reviews", 200, "[]"),
                ("/repos/octo-org/app/pulls/5", 200, &moved),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        assert!(posts(&g).is_empty());
    }

    #[test]
    fn a_base_branch_push_sends_nothing() {
        let w = world();
        let f = findings(&w);
        // The base branch moved, so the merge base is another commit now.
        let other_base = pull(&w).replace(&w.target, &w.old);
        let g = Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, "[]"),
                ("/repos/octo-org/app/pulls/5/reviews", 200, "[]"),
                ("/repos/octo-org/app/pulls/5", 200, &other_base),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        let why = d.results[0].reason.as_deref().unwrap();
        assert!(
            why.contains("not the comparison of pull request #5"),
            "{why}"
        );
        assert!(posts(&g).is_empty());
    }

    #[test]
    fn a_push_after_the_post_says_the_comments_may_show_as_outdated() {
        let w = world();
        let f = findings(&w);
        let mut g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let moved = pull(&w).replace(&w.open.head, &w.old);
        g.later = vec![("/repos/octo-org/app/pulls/5".into(), Some((200, moved)))];
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "published")]);
        let note = d.note.as_deref().unwrap();
        assert!(note.contains("may show as outdated"), "{note}");
        // No push after it: no note.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(d.note, None);
    }

    #[test]
    fn a_rate_limit_during_the_marker_read_sends_nothing() {
        let w = world();
        let f = findings(&w);
        let g = Github::new(
            &[
                (
                    "/repos/octo-org/app/pulls/5/comments",
                    403,
                    r#"{"message":"You have exceeded a secondary rate limit."}"#,
                ),
                ("/repos/octo-org/app/pulls/5", 200, &pull(&w)),
            ],
            &[(
                "/repos/octo-org/app/pulls/5/reviews",
                Some((200, CREATED.into())),
            )],
        );
        let e = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap_err();
        assert!(
            e.contains("try again in 1 minute") && e.contains("Nothing was sent"),
            "{e}"
        );
        assert!(posts(&g).is_empty());
        // The account is blocked: the next Publish sends no request at all.
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())));
        let e = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap_err();
        assert!(e.contains("try again in"), "{e}");
        assert!(g.calls().is_empty());
    }

    #[test]
    fn a_limit_on_the_last_read_before_the_send_posts_nothing() {
        let w = world();
        let f = findings(&w);
        // The pull request answers 200, but nothing is left of the limit.
        let reset = (now() + 300).to_string();
        let g = github_for(&w, "[]", "[]", Some((200, CREATED.into())))
            .with_header("/repos/octo-org/app/pulls/5", "x-ratelimit-remaining", "0")
            .with_header("/repos/octo-org/app/pulls/5", "x-ratelimit-reset", &reset);
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        let why = d.results[0].reason.as_deref().unwrap();
        assert!(why.contains("try again in 5 minutes"), "{why}");
        assert!(posts(&g).is_empty() && !d.sent);
        assert_eq!(
            unknown_at(&w),
            None,
            "nothing was sent, so nothing is unknown"
        );
    }

    #[test]
    fn a_403_publishes_nothing_and_keeps_githubs_words() {
        let w = world();
        let f = findings(&w);
        let g = github_for(
            &w,
            "[]",
            "[]",
            Some((
                403,
                r#"{"message":"Resource not accessible by personal access token"}"#.into(),
            )),
        );
        let d = publish(&w, &g, &f, &input(&w, "comment", &f, &[1])).unwrap();
        assert_eq!(statuses(&d), [(1, "failed")]);
        let why = d.results[0].reason.as_deref().unwrap();
        assert!(
            why.contains("Resource not accessible by personal access token"),
            "{why}"
        );
        assert!(why.contains("Nothing of the review was published"), "{why}");
        assert_eq!(unknown_at(&w), None);
    }

    #[test]
    fn an_sso_or_rate_limited_create_answer_is_refused_in_plain_words() {
        let w = world();
        let c = check(&w.db, "https://github.com", "octo-org/app", &w.store).unwrap();
        let scope = limits::scope(&c.conn);
        let sso = Response::new(403, r#"{"message":"SAML"}"#).with_header(
            "x-github-sso",
            "required; url=https://github.com/orgs/o/sso",
        );
        let diffy_providers::github_review::Answer::Refused(text) = create_answer(&c, &scope, &sso)
        else {
            panic!("refused");
        };
        assert!(text.contains("single sign-on"), "{text}");
        assert!(!text.contains("orgs/o/sso"), "{text}");
        assert!(
            text.ends_with("Nothing of the review was published"),
            "{text}"
        );
        let reset = (now() + 300).to_string();
        let limited = Response::new(403, "{}")
            .with_header("x-ratelimit-remaining", "0")
            .with_header("x-ratelimit-reset", &reset);
        let diffy_providers::github_review::Answer::Refused(text) =
            create_answer(&c, &scope, &limited)
        else {
            panic!("refused");
        };
        assert!(text.contains("try again in 5 minutes"), "{text}");
        assert!(limits::blocked_until(&scope, 583231, now()).is_some());
    }

    #[test]
    fn a_check_input_takes_no_event() {
        let json = r#"{"url":"https://github.com","project":"o/r","number":5,"head":"h","account":"a","findings":[]}"#;
        assert!(serde_json::from_str::<ReconcileInput>(json).is_ok());
        let with_event = json.replacen('{', r#"{"event":"approve","#, 1);
        assert!(serde_json::from_str::<ReconcileInput>(&with_event).is_err());
    }

    #[test]
    fn the_capability_file_grants_no_new_permission() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(
            capability["permissions"],
            serde_json::json!(["core:event:allow-listen", "core:event:allow-unlisten"])
        );
    }
}
