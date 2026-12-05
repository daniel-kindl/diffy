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
use crate::github_pulls::holds_token;
use crate::github_pulls::{BAD_REPOSITORY, get_ok, session};
use crate::publish::{
    ChosenFinding, PREVIEW_ID, Running, category_word, digest_of, publication_id, severity_word,
};
use crate::remote::{PullRequestRef, connect, revisions_in_repo};
use crate::sessions::{Db, db_path};
use diffy_comparison::canonical::canonical_hunks;
use diffy_providers::credentials::CredentialStore;
use diffy_providers::github_auth::{Endpoints, api_headers};
use diffy_providers::github_pulls::{
    GITHUB_URL, Repository, fetch_hint, is_github, pull_url, revision_points,
};
use diffy_providers::github_review::{
    Answer, BodyReason, Chosen, DiffHunk, Event, FileDiff, Found, Place, ReviewSide, create_url,
    find_marker, place, pull_author_id, read_answer, read_reviews, review_request,
};
use diffy_providers::github_threads::{ReadError, read_comments};
use diffy_providers::transport::Transport;
use diffy_review::Finding;
use diffy_storage::github_accounts::{self, GithubAccount};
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
    /// `unsupported`, `failed`, or `unknown` (the answer was lost).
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

const UNKNOWN: &str = "the result is unknown: GitHub gave no clear answer, and the review can be on GitHub. Publish again and Diffy checks first. Diffy does not send it again by itself";

/// Publish the chosen findings as one GitHub review. The order of the steps
/// is the safety (ADR 0003):
///
/// 1. Everything that can be checked without GitHub is checked first: the
///    event, the findings and their digests, the head and the account of the
///    preview. A wrong request sends nothing.
/// 2. The attempt ID is stored before the first request.
/// 3. The review comments and the reviews are read. A failed or capped read
///    sends nothing. A finding whose marker is there once is `already`; more
///    than once is `failed`, for a person to look at.
/// 4. The pull request is read again just before the send. A new head, or
///    an own pull request with Approve or Request changes, sends nothing.
/// 5. One create call. A lost answer is `unknown` for each finding in it,
///    and it is never sent again by itself.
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
    if input.findings.is_empty() {
        return Err("choose at least one finding to publish".to_owned());
    }
    let mut chosen: Vec<&Finding> = Vec::new();
    for c in &input.findings {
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
    if input.head != open.head {
        return Err(
            "the open comparison changed after the preview: preview again. Nothing was sent"
                .to_owned(),
        );
    }
    let c = check(db, &input.url, &input.project, store)?;
    if !c.account.login.eq_ignore_ascii_case(&input.account) {
        return Err(format!(
            "the selected GitHub account is {} now, not {}: preview again. Nothing was sent",
            c.account.login, input.account
        ));
    }
    let number = input.number;
    let project = c.repository.path();
    let _running = running(db, &project, number)
        .ok_or("a Publish to this pull request is running: wait for it to end")?;
    let key = crate::publish::OpenComparison {
        root: open.root.clone(),
        base: open.base.clone(),
        head: open.head.clone(),
    };
    let attempt = publication_id(db, &key, GITHUB_URL, &project, number)?;

    // The markers, before anything is sent.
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
    let mut results = Vec::new();
    let mut to_send: Vec<&Finding> = Vec::new();
    for f in chosen {
        let id = f.id.0;
        match find_marker(&comments.items, &reviews.items, c.account.user_id, id, &attempt) {
            Found::Missing => to_send.push(f),
            Found::Once { review_id } => results.push(item(
                id,
                "already",
                Some(review_id),
                Some("it is on GitHub already: it was not sent again".into()),
            )),
            Found::OtherAccount(n) => results.push(item(
                id,
                "failed",
                None,
                Some(format!(
                    "{n} comments or reviews by another GitHub account have the marker of this finding, maybe from an earlier Publish with that account: a person must look. It was not sent"
                )),
            )),
            Found::Many(n) => results.push(item(
                id,
                "failed",
                None,
                Some(format!(
                    "{n} comments or reviews on GitHub have the marker of this finding: a person must look"
                )),
            )),
        }
    }
    let done = |mut results: Vec<ReviewResultItem>, sent: bool, signed_out: bool| {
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
        })
    };
    if to_send.is_empty() {
        return done(results, false, false);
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
            return done(results, false, false);
        }
    };
    if pull.head != input.head {
        not_sent(&mut results, &to_send, &new_commits(number));
        return done(results, false, false);
    }
    if event != Event::Comment && pull.author == Some(c.account.user_id) {
        not_sent(
            &mut results,
            &to_send,
            "GitHub does not let you approve or request changes on your own pull request: choose Comment",
        );
        return done(results, false, false);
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
        return done(results, false, false);
    }
    let url = create_url(endpoints, &c.repository, number)
        .ok_or("the number of the pull request is not valid")?;
    let answer = match transport.post_json_with_headers(
        &url,
        &c.token,
        &built.request.to_string(),
        &api_headers(),
    ) {
        Err(_) => Answer::Unknown("no answer came".into()),
        Ok(r) => read_answer(r.status, &r.body, !holds_token(&r.body, &c.token)),
    };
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
    done(results, true, signed_out)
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
        assert_eq!(order.len(), 4);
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
        // A third finding goes in a new review with the same attempt ID.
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
