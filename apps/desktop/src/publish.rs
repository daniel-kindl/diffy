//! Publishing the findings of a pull request's review to OneDev (O-04). Two
//! steps, and only the second writes:
//!
//! 1. **Preview** reads the pull request, checks that the open comparison is
//!    the comparison of that pull request, and lists the findings that would be
//!    sent, each with whether it goes as an inline comment or as a pull request
//!    comment. It sends nothing. It gives a fresh attempt ID.
//! 2. **Publish** sends the findings that the person chose, with that attempt
//!    ID. A retry uses the same ID, so the comments that the first try made are
//!    found by their marker and not made again (ADR 0003).
//!
//! The comparison of two revisions has its own review, keyed by its two
//! commits, and a finding there is anchored on the head commit. So the review
//! that is open is the review of the pull request only when the open
//! comparison is the pull request's own: the merge base of its target head and
//! its head, and its head. Anything else is refused before a request is sent.

use crate::remote::{PullRequestRef, resolve_in, revisions_in_repo};
use crate::sessions::{Db, db_path};
use diffy_comparison::{Snapshot, Source};
use diffy_providers::Outcome;
use diffy_providers::onedev::{
    CredentialStore, InstanceUrl, ReviewStatus, Transport, reviewer_status,
};
use diffy_providers::onedev_publish::{
    CompareTarget, Earlier, Publication, code_comment_body, publish_findings_with, refusal,
};
use diffy_providers::onedev_review::{ReviewAction, ReviewOutcome, send_review};
use diffy_remote::{KeyringStore, UreqTransport};
use diffy_review::{Category, Finding, Severity};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

/// The comparison of two revisions that is open: where the repository is, and
/// the two full commit ids.
#[derive(Clone, Debug)]
pub struct OpenComparison {
    pub root: PathBuf,
    pub base: String,
    pub head: String,
}

/// What a stored publication ID is kept under: a SHA-256 of what identifies the
/// review and the pull request (the repository, the two commits of the
/// comparison, the server, the project without regard to case, and the number).
/// It is only a key and it is not the ID. It is a fixed text hashed with a fixed
/// algorithm, so it does not change when Diffy is updated: a changed key would
/// lose the stored ID, and the findings that were published would be posted again.
pub(crate) fn publication_key(
    current: &OpenComparison,
    server: &str,
    project: &str,
    number: u64,
) -> String {
    let root = current
        .root
        .canonicalize()
        .unwrap_or_else(|_| current.root.clone());
    let text = format!(
        "diffy-publication-v1\0{}\0{}\0{}\0{server}\0{}\0{number}",
        root.display(),
        current.base,
        current.head,
        project.to_ascii_lowercase()
    );
    Snapshot::new(Source::File("publication".into()), text.into_bytes())
        .id()
        .to_hex()
}

/// A new random publication ID: `r` and 24 hex digits, so it is safe in a
/// marker. It is random, and not derived from the review, on purpose: finding
/// IDs start at 1 in every review, so two reviews with the same publication ID
/// (two people on the same pull request and the same path in a container, or a
/// review database that was rebuilt) would take the findings of each other for
/// their own, and a finding would be reported as published and never sent. A
/// random ID can only fail the other way, as a duplicate that a person sees.
/// It mixes the time, the process, a counter and the random seeds of the
/// standard library, so two machines do not make the same one.
fn new_publication_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut text = format!(
        "diffy-publication-id\0{nanos}\0{}\0{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u8(0);
        text.push_str(&format!("\0{:x}", h.finish()));
    }
    let id = Snapshot::new(Source::File("publication".into()), text.into_bytes()).id();
    format!("r{}", &id.to_hex()[..24])
}

/// What the preview uses where it needs a publication ID: it writes nothing and
/// stores no ID, and this has the length of one, which decides whether a long
/// text fits as an inline comment.
pub(crate) const PREVIEW_ID: &str = "r000000000000000000000000";

/// The stored publication ID of this review on this pull request, made now if
/// there is none. It is stored before anything is sent, so a call that dies in
/// the middle finds the same ID when it is tried again.
pub(crate) fn publication_id(
    db: &Path,
    current: &OpenComparison,
    server: &str,
    project: &str,
    number: u64,
) -> Result<String, String> {
    let conn = diffy_storage::open(db).map_err(|e| e.to_string())?;
    diffy_storage::publications::get_or_create(
        &conn,
        &publication_key(current, server, project, number),
        new_publication_id,
    )
    .map_err(|e| e.to_string())
}

/// An earlier review of the same pull request that has a copy of a carried
/// finding and that published: the finding ID in that review, the key of its
/// publication ID ([`publication_key`]) and that ID.
pub(crate) struct EarlierCopy {
    pub finding: u64,
    pub key: String,
    pub attempt: String,
}

/// The earlier reviews that can have published the carried finding `f` (D6):
/// its origin, and each other review in the same folder that has a copy of
/// it, from the app database, which also holds the review sessions. Each
/// review has its own finding ID and its own publication ID. The open review
/// is left out, and so is a review with no publication ID: it never
/// published. A publication ID is only read, never made. `key_of` gives the
/// key of the publication ID of a review. Empty for a finding that was not
/// carried.
pub(crate) fn earlier_copies(
    conn: &rusqlite::Connection,
    f: &Finding,
    current: &OpenComparison,
    key_of: impl Fn(&OpenComparison) -> String,
) -> Vec<EarlierCopy> {
    use diffy_review::carry::origin_of;
    let Some(key) = f.carried_from.as_deref() else {
        return Vec::new();
    };
    let Some(origin) = origin_of(key) else {
        return Vec::new();
    };
    // The origin itself, and each copy of it in a review of the database.
    let mut copies: Vec<(String, String, u64)> =
        vec![(origin.base.clone(), origin.head.clone(), origin.finding.0)];
    for (review, fid) in diffy_storage::review_store::carried_copies(conn, key).unwrap_or_default()
    {
        if let Some(o) = origin_of(&format!("{review}#{fid}"))
            && o.root == origin.root
        {
            copies.push((o.base, o.head, fid));
        }
    }
    let mut out = Vec::new();
    for (base, head, finding) in copies {
        if base == current.base && head == current.head {
            continue; // the open review: its own attempt is looked at first
        }
        let earlier = OpenComparison {
            root: origin.root.clone().into(),
            base,
            head,
        };
        let key = key_of(&earlier);
        let Ok(Some(attempt)) = diffy_storage::publications::get(conn, &key) else {
            continue; // that review never published
        };
        out.push(EarlierCopy {
            finding,
            key,
            attempt,
        });
    }
    out
}

/// The publications that are running, by server, project and pull request. A
/// second call for the same pull request, such as a double click, is refused
/// while the first runs: both would read the comments before either wrote, and
/// both would post. The guard is released when the call ends, also by an error.
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub(crate) struct Running(String);

impl Running {
    pub(crate) fn take(server: &str, project: &str, number: u64) -> Option<Running> {
        // OneDev matches a project path without regard to case.
        let key = format!("{server}|{}|{number}", project.to_ascii_lowercase());
        let mut set = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        // Lazy: `then_some(Running(key))` would build the value, and drop it,
        // while `set` is still locked, and its `Drop` locks the same mutex.
        set.insert(key.clone()).then(|| Running(key))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

/// A short fingerprint of what a finding says and where it points. The preview
/// gives it, and publish refuses a finding whose fingerprint changed, so the
/// text that goes out is the text that the person saw. It detects a change; it
/// is not a secret and not a defence against an attacker.
pub(crate) fn digest_of(f: &Finding) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f.id.0.hash(&mut h);
    f.anchor.path.hash(&mut h);
    f.anchor.revision.hash(&mut h);
    f.anchor.lines.start.hash(&mut h);
    f.anchor.lines.end.hash(&mut h);
    f.anchor.text.hash(&mut h);
    severity_word(f.severity).hash(&mut h);
    category_word(f.category).hash(&mut h);
    f.notes.hash(&mut h);
    format!("{:016x}", h.finish())
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PreviewFinding {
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
    /// Publish tries it as an inline comment first. OneDev decides at send time
    /// if it can place it: a line outside its diff hunks goes as a pull request
    /// comment (Q70), so true is not a promise. When false it goes as a pull
    /// request comment with the path, the lines and the text.
    pub inline: bool,
    /// Why Publish would refuse it, or `None`. The page names the reason and
    /// leaves the finding unchosen.
    pub refused: Option<String>,
    /// The finding was carried from the review of earlier commits (O-05). It has
    /// a new ID and the new review has a new publication ID. Publish also looks
    /// for the copy of each earlier review of the pull request in this database
    /// ([`earlier_copies`]), but a copy published from another database is not
    /// found. The page leaves it unchosen, so it is not posted twice by accident.
    pub carried: bool,
    /// A carried finding that stayed on the earlier commits: its lines changed or
    /// its file is gone. The same rule as the findings list.
    pub outdated: bool,
}

/// What the user may do about the review of the pull request itself (Q71).
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewDto {
    /// The dialog offers Approve and Request changes only when this is true.
    pub can_review: bool,
    /// `pending`, `approved`, `requested_changes`, or `none` when the user is
    /// not a reviewer or the reviews could not be read.
    pub status: &'static str,
    /// Why there is no approve and no request changes.
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PreviewDto {
    pub server: String,
    pub project: String,
    pub number: u64,
    pub base: String,
    pub head: String,
    pub findings: Vec<PreviewFinding>,
    /// Resolved findings are not published.
    pub resolved_skipped: usize,
    pub review: ReviewDto,
}

/// A finding that the person chose, with the digest that the preview gave.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenFinding {
    pub id: u64,
    pub digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublishInput {
    pub url: String,
    pub project: String,
    pub number: u64,
    pub findings: Vec<ChosenFinding>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ResultDto {
    pub id: u64,
    /// `published`, `unsupported` or `failed`.
    pub status: &'static str,
    pub remote_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PublishResultDto {
    pub results: Vec<ResultDto>,
    /// The server refused the token: add a new token, then publish again.
    pub token_refused: bool,
}

pub(crate) fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Blocker => "blocker",
        Severity::Major => "major",
        Severity::Minor => "minor",
        Severity::Nit => "nit",
    }
}

pub(crate) fn category_word(c: Category) -> &'static str {
    match c {
        Category::Correctness => "correctness",
        Category::Security => "security",
        Category::Performance => "performance",
        Category::Design => "design",
        Category::Tests => "tests",
        Category::Docs => "docs",
        Category::Style => "style",
    }
}

/// The server's answer about the pull request, checked against the comparison
/// that is open.
fn resolve_checked(
    db: &Path,
    input: &PullRequestRef,
    current: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<crate::remote::Resolved, String> {
    let resolved = resolve_in(db, input, true, transport, store)?;
    let theirs = revisions_in_repo(
        &current.root,
        &resolved.points.head,
        &resolved.points.target_head,
        "target",
        None,
    )?;
    if theirs.base != current.base || theirs.head != current.head {
        return Err(
            "the open comparison is not the comparison of this pull request: open the pull request with Open first"
                .to_owned(),
        );
    }
    Ok(resolved)
}

/// Refuse a GitHub pull request in these OneDev commands. A GitHub review goes
/// through `github_publish.rs`. This check runs before anything is read, stored
/// or sent.
fn refuse_github(url: &str) -> Result<(), String> {
    if diffy_providers::github_pulls::is_github(url) {
        return Err(
            "this command works for OneDev only: a GitHub pull request is published as a GitHub review"
                .to_owned(),
        );
    }
    Ok(())
}

/// Read the pull request and list what would be sent. It sends nothing.
pub fn preview_in(
    db: &Path,
    input: &PullRequestRef,
    findings: &[Finding],
    current: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<PreviewDto, String> {
    refuse_github(&input.url)?;
    let resolved = resolve_checked(db, input, current, transport, store)?;
    let project_id = resolved
        .project_id
        .ok_or("the server did not say which project the pull request is in")?;
    let target = CompareTarget {
        project_id,
        pull_request_id: resolved.pull_request_id,
        old_commit: &current.base,
        new_commit: &current.head,
    };
    let mut list = Vec::new();
    let mut resolved_skipped = 0;
    for f in findings {
        if f.resolved {
            resolved_skipped += 1;
            continue;
        }
        list.push(PreviewFinding {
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
            inline: code_comment_body(&target, f, PREVIEW_ID).is_some(),
            refused: refusal(f, PREVIEW_ID),
            carried: f.carried_from.is_some(),
            outdated: crate::review::carried_off_head(f, Some(&current.head)),
        });
    }
    let review = review_state(&resolved, transport);
    Ok(PreviewDto {
        server: resolved.instance.as_str().to_owned(),
        project: input.project.clone(),
        number: input.number,
        base: current.base.clone(),
        head: current.head.clone(),
        findings: list,
        resolved_skipped,
        review,
    })
}

fn no_review(reason: impl Into<String>) -> ReviewDto {
    ReviewDto {
        can_review: false,
        status: "none",
        reason: Some(reason.into()),
    }
}

/// Read the reviewers (a read: it sends nothing) and say what the user may do
/// (Q71). A user who is not a reviewer gets comments only, and Diffy never adds
/// them as a reviewer. A failure to read is a reason, not an error of the preview.
fn review_state(r: &crate::remote::Resolved, transport: &dyn Transport) -> ReviewDto {
    let Some(user_id) = r.user_id else {
        return no_review("the server did not say who you are: comments only");
    };
    let url = r
        .instance
        .api_path(&format!("pulls/{}/reviews", r.pull_request_id));
    match transport.get(&url, &r.token) {
        Err(e) => no_review(format!(
            "the reviewers could not be read ({e}): comments only"
        )),
        Ok(resp) if resp.status != 200 => no_review(format!(
            "the reviewers could not be read (the server answered with the status {}): comments only",
            resp.status
        )),
        Ok(resp) => match reviewer_status(&resp.body, user_id) {
            Err(_) => no_review("the reviewers could not be read: comments only"),
            Ok(None) => no_review(
                "you are not a reviewer of this pull request, so there is no approve and no request changes. Diffy does not add you as a reviewer",
            ),
            Ok(Some(ReviewStatus::Other)) => no_review(
                "your review status is not one that Diffy knows, so there is no approve and no request changes",
            ),
            Ok(Some(s)) => ReviewDto {
                can_review: true,
                status: match s {
                    ReviewStatus::Approved => "approved",
                    ReviewStatus::RequestedForChanges => "requested_changes",
                    _ => "pending",
                },
                reason: None,
            },
        },
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    pub url: String,
    pub project: String,
    pub number: u64,
    /// `approve` or `request_changes`.
    pub action: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReviewResultDto {
    /// `done`, `already_done`, `not_reviewer`, `token_refused` or `failed`.
    pub status: &'static str,
    pub reason: Option<String>,
}

/// Approve the pull request, or request changes. It acts only on the pull
/// request whose own comparison is open (what you reviewed is what you approve),
/// reads the reviews first, and confirms with a read after (see
/// `onedev_review`). A second call for the same pull request is refused while
/// one runs.
pub fn review_in(
    db: &Path,
    input: &ReviewInput,
    current: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<ReviewResultDto, String> {
    refuse_github(&input.url)?;
    let action = match input.action.as_str() {
        "approve" => ReviewAction::Approve,
        "request_changes" => ReviewAction::RequestChanges,
        _ => return Err("the action is not known".to_owned()),
    };
    let server = InstanceUrl::parse(&input.url)
        .map_err(|_| "the address of the server is not valid".to_owned())?;
    let _running = Running::take(server.as_str(), &input.project, input.number)
        .ok_or("an action on this pull request is running: wait for it to end")?;
    let pull = PullRequestRef {
        url: input.url.clone(),
        project: input.project.clone(),
        number: input.number,
    };
    let resolved = resolve_checked(db, &pull, current, transport, store)?;
    let user_id = resolved
        .user_id
        .ok_or("the server did not say who the signed-in user is")?;
    let outcome = send_review(
        &resolved.instance,
        &resolved.token,
        user_id,
        resolved.pull_request_id,
        action,
        transport,
    );
    Ok(match outcome {
        ReviewOutcome::Done => ReviewResultDto {
            status: "done",
            reason: None,
        },
        ReviewOutcome::AlreadyDone => ReviewResultDto {
            status: "already_done",
            reason: Some(
                "you already have this status on the pull request: nothing was sent".into(),
            ),
        },
        ReviewOutcome::NotReviewer => ReviewResultDto {
            status: "not_reviewer",
            reason: Some("you are not a reviewer of this pull request: nothing was sent".into()),
        },
        ReviewOutcome::TokenRefused => ReviewResultDto {
            status: "token_refused",
            reason: Some("the server refused the token: add a new token in Servers".into()),
        },
        ReviewOutcome::Failed { reason } => ReviewResultDto {
            status: "failed",
            reason: Some(reason),
        },
    })
}

const ALREADY_EARLIER: &str = "it is on OneDev already by a review of earlier commits of this pull request: it was not sent again";

/// The copies of each chosen carried finding in the earlier reviews of the
/// pull request ([`earlier_copies`]), with a reason to wait when one of
/// those reviews got no clear answer less than the quiet time
/// ([`crate::github_publish::QUIET_SECS`]) before `now`.
fn earlier_of(
    conn: &rusqlite::Connection,
    chosen: &[Finding],
    current: &OpenComparison,
    key_of: &dyn Fn(&OpenComparison) -> String,
    now: u64,
) -> Vec<Earlier> {
    use crate::github_publish::quiet_until;
    use diffy_storage::publications::unknown_since;
    chosen
        .iter()
        .filter(|f| f.carried_from.is_some())
        .map(|f| {
            let copies = earlier_copies(conn, f, current, key_of);
            let until = copies
                .iter()
                .filter_map(|e| quiet_until(unknown_since(conn, &e.key).ok().flatten(), now))
                .max();
            Earlier {
                finding: f.id.0,
                copies: copies.into_iter().map(|e| (e.finding, e.attempt)).collect(),
                wait: until.map(|u| {
                    format!(
                        "a review of earlier commits of this pull request got no clear answer from OneDev, and it can still show this finding: it was not sent. Publish again {}",
                        diffy_providers::github_limits::wait_words(u, now)
                    )
                }),
            }
        })
        .collect()
}

/// Send the findings that the person chose. Everything that can be checked
/// without the server is checked first, so a wrong request sends nothing.
///
/// A carried finding (D6) is also looked for under each earlier review of
/// the pull request that has a copy of it ([`earlier_copies`]). Found means
/// that it is not sent: it is `published`, with a reason that says so. When
/// such a review got no clear answer and is in its quiet time, the finding
/// is `failed` with a reason to publish again later, and it is not sent. A
/// create call with no clear answer stores its time for this. The stored
/// time ends with its quiet time; a later Publish of the same review does
/// not wait for it and does not clear it.
pub fn publish_in(
    db: &Path,
    input: &PublishInput,
    findings: &[Finding],
    current: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<PublishResultDto, String> {
    refuse_github(&input.url)?;
    if input.findings.is_empty() {
        return Err("choose at least one finding to publish".to_owned());
    }
    let mut chosen: Vec<Finding> = Vec::new();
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
        chosen.push(f.clone());
    }
    // One publication at a time for a pull request. Everything above only
    // reads local state; the guard covers the requests.
    let server = InstanceUrl::parse(&input.url)
        .map_err(|_| "the address of the server is not valid".to_owned())?;
    let _running = Running::take(server.as_str(), &input.project, input.number)
        .ok_or("another action on this pull request is running: wait for it to end")?;
    // The stored ID, made now when there is none, before any request.
    let attempt = publication_id(db, current, server.as_str(), &input.project, input.number)?;
    let key_of =
        |r: &OpenComparison| publication_key(r, server.as_str(), &input.project, input.number);
    let conn = diffy_storage::open(db).map_err(|e| e.to_string())?;
    let earlier = earlier_of(
        &conn,
        &chosen,
        current,
        &key_of,
        crate::github_limits::now(),
    );
    let pull = PullRequestRef {
        url: input.url.clone(),
        project: input.project.clone(),
        number: input.number,
    };
    let resolved = resolve_checked(db, &pull, current, transport, store)?;
    let project_id = resolved
        .project_id
        .ok_or("the server did not say which project the pull request is in")?;
    let user_id = resolved
        .user_id
        .ok_or("the server did not say who the signed-in user is")?;
    let publication = Publication {
        instance: &resolved.instance,
        token: &resolved.token,
        target: CompareTarget {
            project_id,
            pull_request_id: resolved.pull_request_id,
            old_commit: &current.base,
            new_commit: &current.head,
        },
        user_id,
        attempt: &attempt,
    };
    let done = publish_findings_with(&publication, &chosen, &earlier, transport)?;
    if done.unknown {
        // If this cannot be stored, a later review reads the markers first
        // and does not wait.
        let _ = diffy_storage::publications::set_unknown(
            &conn,
            &key_of(current),
            crate::github_limits::now(),
        );
    }
    let results = done
        .results
        .into_iter()
        .map(|(id, outcome)| match outcome {
            Outcome::Published { remote_id } => ResultDto {
                id,
                status: "published",
                remote_id: Some(remote_id),
                reason: done
                    .earlier
                    .contains(&id)
                    .then(|| ALREADY_EARLIER.to_owned()),
            },
            Outcome::Unsupported { reason } => ResultDto {
                id,
                status: "unsupported",
                remote_id: None,
                reason: Some(reason),
            },
            Outcome::Failed { reason } => ResultDto {
                id,
                status: "failed",
                remote_id: None,
                reason: Some(reason),
            },
        })
        .collect();
    Ok(PublishResultDto {
        results,
        token_refused: done.token_refused,
    })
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
    let current = OpenComparison {
        root: r.root.clone(),
        base: revisions.base.clone(),
        head: revisions.head.clone(),
    };
    Ok((crate::review::session_findings(r)?, current))
}

// The server, the repository and the review database are read on a blocking
// thread. The repository lock is released before the first request.
#[tauri::command]
pub async fn preview_onedev_publication(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: PullRequestRef,
) -> Result<PreviewDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (findings, current) = snapshot(&app)?;
        let store = KeyringStore::native()
            .map_err(|e| format!("the credential store is not available: {e:?}"))?;
        preview_in(
            &path,
            &input,
            &findings,
            &current,
            &UreqTransport::new(),
            &store,
        )
    })
    .await
    .map_err(|_| "the preview stopped".to_owned())?
}

#[tauri::command]
pub async fn review_onedev_pull_request(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: ReviewInput,
) -> Result<ReviewResultDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (_findings, current) = snapshot(&app)?;
        let store = KeyringStore::native()
            .map_err(|e| format!("the credential store is not available: {e:?}"))?;
        review_in(&path, &input, &current, &UreqTransport::new(), &store)
    })
    .await
    .map_err(|_| "the action stopped".to_owned())?
}

#[tauri::command]
pub async fn publish_to_onedev(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: PublishInput,
) -> Result<PublishResultDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (findings, current) = snapshot(&app)?;
        let store = KeyringStore::native()
            .map_err(|e| format!("the credential store is not available: {e:?}"))?;
        publish_in(
            &path,
            &input,
            &findings,
            &current,
            &UreqTransport::new(),
            &store,
        )
    })
    .await
    .map_err(|_| "the publication stopped".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::AddInstance;
    use diffy_providers::onedev::Response;
    use diffy_providers::onedev::marker;
    use diffy_review::{Anchor, FindingId};
    use serde_json::Value;
    use std::cell::{Cell, RefCell};

    /// A OneDev that remembers the comments that it was sent, so a retry can be
    /// tried against what the first try made.
    struct Server {
        head: String,
        target: String,
        code: RefCell<Vec<(u64, String)>>,
        pr: RefCell<Vec<(u64, String)>>,
        next_id: Cell<u64>,
        /// The inline create answers 406 "cannot place" while this is on.
        placement_406: Cell<bool>,
        /// Every POST fails as if the connection died, from the moment this is on.
        dead: Cell<bool>,
        /// The status of user 2 (the signed-in user) in the reviews, or none.
        reviewer: RefCell<Option<&'static str>>,
        /// The reviews list answers 500, as when the server cannot read it.
        reviews_down: Cell<bool>,
        /// The inline create answers 401 from this POST on (counted from 0).
        refuse_from: Cell<Option<usize>>,
        posts: RefCell<Vec<(String, Value)>>,
        gets: RefCell<Vec<String>>,
    }

    impl Server {
        fn new(head: &str, target: &str) -> Self {
            Self {
                head: head.into(),
                target: target.into(),
                code: RefCell::default(),
                pr: RefCell::default(),
                next_id: Cell::new(100),
                placement_406: Cell::new(false),
                dead: Cell::new(false),
                reviewer: RefCell::new(Some("PENDING")),
                reviews_down: Cell::new(false),
                refuse_from: Cell::new(None),
                posts: RefCell::default(),
                gets: RefCell::default(),
            }
        }
        fn list(items: &[(u64, String)]) -> String {
            let v: Vec<Value> = items
                .iter()
                .map(|(id, c)| serde_json::json!({"id": id, "content": c}))
                .collect();
            serde_json::to_string(&v).unwrap()
        }
    }

    impl Transport for Server {
        fn get(&self, url: &str, _token: &str) -> Result<Response, String> {
            self.gets.borrow_mut().push(url.into());
            let body = if url.ends_with("/server/version") {
                "\"17.2.4\"".to_owned()
            } else if url.ends_with("/users/me") {
                r#"{"id":2,"name":"ada"}"#.to_owned()
            } else if url.contains("~api/pulls?query=") {
                r#"[{"id":74,"number":5,"status":"OPEN","title":"T","targetProjectId":8}]"#
                    .to_owned()
            } else if url.ends_with("/pulls/74/updates") {
                format!(
                    r#"[{{"id":1,"headCommitHash":"{}","targetHeadCommitHash":"{}"}}]"#,
                    self.head, self.target
                )
            } else if url.ends_with("/pulls/74/code-comments") {
                Self::list(&self.code.borrow())
            } else if url.ends_with("/pulls/74/comments") {
                Self::list(&self.pr.borrow())
            } else if url.ends_with("/pulls/74/reviews") {
                if self.reviews_down.get() {
                    return Ok(Response::new(500, "boom"));
                }
                match *self.reviewer.borrow() {
                    Some(st) => format!(r#"[{{"userId":2,"status":"{st}"}}]"#),
                    None => r#"[{"userId":9,"status":"APPROVED"}]"#.to_owned(),
                }
            } else {
                panic!("unexpected GET {url}");
            };
            Ok(Response::new(200, body))
        }

        fn post_json(&self, url: &str, _token: &str, body: &str) -> Result<Response, String> {
            let n = self.posts.borrow().len();
            if url.ends_with("/approve") || url.ends_with("/request-for-changes") {
                self.posts
                    .borrow_mut()
                    .push((url.into(), Value::String(body.into())));
                *self.reviewer.borrow_mut() = Some(if url.ends_with("/approve") {
                    "APPROVED"
                } else {
                    "REQUESTED_FOR_CHANGES"
                });
                return Ok(Response::new(200, String::new()));
            }
            let json: Value = serde_json::from_str(body).unwrap();
            self.posts.borrow_mut().push((url.into(), json.clone()));
            if self.dead.get() {
                return Err("connection reset".into());
            }
            let inline = url.ends_with("/~api/code-comments");
            if inline && self.refuse_from.get().is_some_and(|from| n >= from) {
                return Ok(Response::new(401, String::new()));
            }
            if inline && self.placement_406.get() {
                return Ok(Response::new(
                    406,
                    "Comment range must be within a diff hunk",
                ));
            }
            let id = self.next_id.get();
            self.next_id.set(id + 1);
            let content = json["content"].as_str().unwrap().to_owned();
            if inline {
                self.code.borrow_mut().push((id, content));
            } else {
                self.pr.borrow_mut().push((id, content));
            }
            Ok(Response::new(200, id.to_string()))
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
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

    /// The in-flight guard is process-wide and these tests share one server,
    /// project and pull request number, so they run one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    struct World {
        _serial: std::sync::MutexGuard<'static, ()>,
        _repo: tempfile::TempDir,
        _data: tempfile::TempDir,
        db: PathBuf,
        store: KeyringStore,
        server: Server,
        current: OpenComparison,
        head: String,
    }

    /// A repository with a root, a topic branch (the head) and a main branch
    /// (the target), a saved server and a OneDev that knows the pull request.
    fn world() -> World {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let repo = tempfile::tempdir().unwrap();
        let d = repo.path();
        git(d, &["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), "one\ntwo\n").unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "root"]);
        let root = git(d, &["rev-parse", "HEAD"]);
        git(d, &["checkout", "-q", "-b", "topic"]);
        std::fs::write(d.join("t.txt"), "topic\n").unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "topic"]);
        let head = git(d, &["rev-parse", "HEAD"]);
        git(d, &["checkout", "-q", "main"]);
        std::fs::write(d.join("m.txt"), "main\n").unwrap();
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "main"]);
        let target = git(d, &["rev-parse", "HEAD"]);
        let data = tempfile::tempdir().unwrap();
        let db = data.path().join("diffy.db");
        let server = Server::new(&head, &target);
        let store = KeyringStore::with_store(keyring_core::mock::Store::new().unwrap());
        crate::remote::add_in(
            &db,
            &AddInstance {
                url: "https://h.example".into(),
                token: "tok-1".into(),
                accept_plain_http: false,
            },
            &server,
            &store,
        )
        .unwrap();
        server.gets.borrow_mut().clear();
        let current = OpenComparison {
            root: d.to_path_buf(),
            base: root,
            head: head.clone(),
        };
        World {
            _serial: serial,
            _repo: repo,
            _data: data,
            db,
            store,
            server,
            current,
            head,
        }
    }

    fn finding(id: u64, revision: &str, resolved: bool) -> Finding {
        Finding {
            id: FindingId(id),
            anchor: Anchor {
                path: format!("f{id}.rs"),
                revision: revision.into(),
                lines: 0..2,
                text: Some("a\nb".into()),
            },
            severity: Severity::Major,
            category: Category::Security,
            notes: format!("note {id}"),
            resolved,
            carried_from: None,
        }
    }

    fn pull() -> PullRequestRef {
        PullRequestRef {
            url: "https://H.example/".into(),
            project: "team/app".into(),
            number: 5,
        }
    }

    /// The input of a publish, with the digests that a preview would have given.
    fn input(ids: &[u64], findings: &[Finding]) -> PublishInput {
        PublishInput {
            url: "https://h.example".into(),
            project: "team/app".into(),
            number: 5,
            findings: ids
                .iter()
                .map(|id| ChosenFinding {
                    id: *id,
                    digest: findings
                        .iter()
                        .find(|f| f.id.0 == *id)
                        .map(digest_of)
                        .unwrap_or_default(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_preview_marks_a_finding_that_was_carried_from_earlier_commits() {
        let w = world();
        let mut carried = finding(8, &w.head, false);
        carried.carried_from = Some("/r@a..b#3".into());
        let mut outdated = finding(9, "an-older-commit", false);
        outdated.carried_from = Some("/r@a..b#4".into());
        let findings = [finding(7, &w.head, false), carried, outdated];
        let p = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        let shown: Vec<(u64, bool, bool)> = p
            .findings
            .iter()
            .map(|f| (f.id, f.carried, f.outdated))
            .collect();
        assert_eq!(
            shown,
            vec![(7, false, false), (8, true, false), (9, true, true)]
        );
    }

    #[test]
    fn a_preview_sends_nothing_and_says_how_each_finding_would_go() {
        let w = world();
        let findings = [
            finding(7, &w.head, false),
            finding(8, "some-other-commit", false),
            finding(9, &w.head, true),
        ];
        let p = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        assert!(
            w.server.posts.borrow().is_empty(),
            "a preview writes nothing"
        );
        assert_eq!(
            (p.server.as_str(), p.project.as_str(), p.number),
            ("https://h.example", "team/app", 5)
        );
        assert_eq!(
            (p.base.as_str(), p.head.as_str()),
            (w.current.base.as_str(), w.head.as_str())
        );
        let shown: Vec<(u64, bool)> = p.findings.iter().map(|f| (f.id, f.inline)).collect();
        assert_eq!(
            shown,
            vec![(7, true), (8, false)],
            "finding 8 is on another commit: a pull request comment"
        );
        assert_eq!(p.resolved_skipped, 1);
        assert_eq!((p.findings[0].start_line, p.findings[0].end_line), (1, 2));
        // A preview writes nothing: no publication ID is stored by it.
        let conn = diffy_storage::open(&w.db).unwrap();
        let key = publication_key(&w.current, "https://h.example", "team/app", 5);
        assert_eq!(diffy_storage::publications::get(&conn, &key).unwrap(), None);
        // The key (what a stored ID is kept under) is made from what identifies the
        // review and the pull request, and it is only a key.
        let k = |c: &OpenComparison, server: &str, project: &str, number: u64| {
            publication_key(c, server, project, number)
        };
        assert_eq!(
            key,
            k(&w.current, "https://h.example", "Team/App", 5),
            "OneDev ignores the case of a project path"
        );
        assert_ne!(
            key,
            k(&w.current, "https://h.example", "team/app", 6),
            "another pull request"
        );
        assert_ne!(
            key,
            k(&w.current, "https://h.example", "team/other", 5),
            "another project"
        );
        assert_ne!(
            key,
            k(&w.current, "https://other.example", "team/app", 5),
            "another server"
        );
        let other_head = OpenComparison {
            head: "f".repeat(40),
            ..w.current.clone()
        };
        assert_ne!(
            key,
            k(&other_head, "https://h.example", "team/app", 5),
            "another comparison"
        );
        let other_clone = OpenComparison {
            root: PathBuf::from("/somewhere/else"),
            ..w.current.clone()
        };
        assert_ne!(
            key,
            k(&other_clone, "https://h.example", "team/app", 5),
            "another clone has another review"
        );
        // A fixed value, computed outside this code (Python hashlib). A key that
        // changed with an update would lose the stored IDs, and the findings that
        // were published would be posted again.
        let fixed = OpenComparison {
            root: PathBuf::from("/nonexistent/repo"),
            base: "b".repeat(40),
            head: "h".repeat(40),
        };
        assert_eq!(
            k(&fixed, "https://h.example", "team/app", 5),
            "435c1dd0021cdf69ef3f5c04fe05f31898f5cddbbb12753d62232883b625079b",
            "the key is stable"
        );
    }

    #[test]
    fn the_preview_names_a_note_that_leaves_a_code_block_open_and_publish_refuses_it() {
        let w = world();
        // Finding 7 is a line comment and finding 8 a body comment (another
        // commit). After U+00A0 a closing fence is text, so the block is open.
        let mut line = finding(7, &w.head, false);
        line.notes = "```suggestion\nlet x = 1;\n```".into();
        let mut body = finding(8, "some-other-commit", false);
        body.notes = "Use this:\n```\nlet x = 1;\n```\u{a0}\nmore".into();
        let fine = finding(9, &w.head, false);
        let findings = [line, body, fine];
        let p = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        let refused: Vec<(u64, bool)> = p
            .findings
            .iter()
            .map(|f| {
                let why = f.refused.as_deref().unwrap_or_default();
                (f.id, why.contains("code block"))
            })
            .collect();
        assert_eq!(refused, vec![(7, true), (8, true), (9, false)]);
        assert_eq!(p.findings[2].refused, None);
        // Publish refuses both and sends nothing for them.
        let done = publish_in(
            &w.db,
            &input(&[7, 8], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        let statuses: Vec<(u64, &str)> = done.results.iter().map(|r| (r.id, r.status)).collect();
        assert_eq!(statuses, vec![(7, "unsupported"), (8, "unsupported")]);
        assert!(w.server.posts.borrow().is_empty());
    }

    #[test]
    fn only_the_pull_requests_own_comparison_can_be_previewed_or_published() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        // The open comparison has another head (here: the base itself).
        let other = OpenComparison {
            head: w.current.base.clone(),
            ..w.current.clone()
        };
        for e in [
            preview_in(&w.db, &pull(), &findings, &other, &w.server, &w.store).unwrap_err(),
            publish_in(
                &w.db,
                &input(&[7], &findings),
                &findings,
                &other,
                &w.server,
                &w.store,
            )
            .unwrap_err(),
        ] {
            assert!(e.contains("open the pull request with Open first"), "{e}");
        }
        assert!(w.server.posts.borrow().is_empty());
    }

    #[test]
    fn publishing_sends_the_chosen_findings_and_a_later_publish_of_the_same_review_sends_nothing_new()
     {
        let w = world();
        let findings = [
            finding(7, &w.head, false),
            finding(8, "some-other-commit", false),
            finding(9, &w.head, false),
        ];
        let first = publish_in(
            &w.db,
            &input(&[7, 8], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert!(!first.token_refused);
        let ids: Vec<(u64, &str)> = first.results.iter().map(|r| (r.id, r.status)).collect();
        assert_eq!(ids, vec![(7, "published"), (8, "published")]);
        assert_eq!(w.server.posts.borrow().len(), 2, "finding 9 was not chosen");
        let urls: Vec<String> = w
            .server
            .posts
            .borrow()
            .iter()
            .map(|(u, _)| u.clone())
            .collect();
        assert_eq!(urls[0], "https://h.example/~api/code-comments");
        assert_eq!(urls[1], "https://h.example/~api/pull-request-comments");
        assert_eq!(
            w.server.posts.borrow()[1].1["userId"],
            2,
            "the signed-in user"
        );
        assert_eq!(
            w.server.posts.borrow()[0].1["projectId"],
            8,
            "the target project"
        );

        // Publishing again, as after a lost answer: the stored ID is the same, so nothing is made twice.
        let retry = publish_in(
            &w.db,
            &input(&[7, 8], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(
            w.server.posts.borrow().len(),
            2,
            "a retry finds the markers and sends nothing"
        );
        let a: Vec<_> = first.results.iter().map(|x| x.remote_id.clone()).collect();
        let b: Vec<_> = retry.results.iter().map(|x| x.remote_id.clone()).collect();
        assert_eq!(a, b, "the same comments, found again");
        // The retry may also add a finding that was left out.
        publish_in(
            &w.db,
            &input(&[7, 8, 9], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 3, "only finding 9 is new");
        // The ID is stored per review and pull request, so it is the same in every
        // window and after a restart: publishing a finding again finds its marker
        // and sends nothing.
        publish_in(
            &w.db,
            &input(&[7, 8, 9], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 3, "nothing is posted twice");
        // A comment that was deleted on the server is found missing, and it is posted again.
        w.server.code.borrow_mut().clear();
        w.server.pr.borrow_mut().clear();
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(
            w.server.posts.borrow().len(),
            4,
            "a comment that is gone is made again"
        );
    }

    #[test]
    fn a_request_that_is_wrong_sends_nothing_and_does_not_even_ask_the_server() {
        let w = world();
        let findings = [finding(7, &w.head, false), finding(9, &w.head, true)];
        for bad in [
            input(&[], &findings),      // nothing chosen
            input(&[7, 99], &findings), // a finding that is not in the review
            input(&[9], &findings),     // a resolved finding
        ] {
            assert!(publish_in(&w.db, &bad, &findings, &w.current, &w.server, &w.store).is_err());
        }
        assert!(
            w.server.gets.borrow().is_empty(),
            "no request at all: {:?}",
            w.server.gets.borrow()
        );
        assert!(w.server.posts.borrow().is_empty());
        // A finding that is named twice is sent once.
        publish_in(
            &w.db,
            &input(&[7, 7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 1);
    }

    #[test]
    fn publish_refuses_a_github_pull_request() {
        let w = world();
        let meta_rows = |w: &World| -> i64 {
            diffy_storage::open(&w.db)
                .unwrap()
                .query_row("SELECT count(*) FROM app_meta", [], |r| r.get(0))
                .unwrap()
        };
        let before = meta_rows(&w);
        let findings = [finding(7, &w.head, false)];
        let github = |url: &str| PullRequestRef {
            url: url.into(),
            project: "octo-org/app".into(),
            number: 5,
        };
        let mut publish = input(&[7], &findings);
        publish.url = "https://github.com".into();
        let mut review = review_input("approve");
        review.url = "https://GitHub.com/".into();
        let errors = [
            preview_in(
                &w.db,
                &github("https://github.com"),
                &findings,
                &w.current,
                &w.server,
                &w.store,
            )
            .unwrap_err(),
            publish_in(&w.db, &publish, &findings, &w.current, &w.server, &w.store).unwrap_err(),
            review_in(&w.db, &review, &w.current, &w.server, &w.store).unwrap_err(),
        ];
        for e in errors {
            assert!(e.contains("GitHub") && e.contains("OneDev only"), "{e}");
        }
        assert!(w.server.gets.borrow().is_empty());
        assert!(w.server.posts.borrow().is_empty());
        // No publication ID is stored for GitHub.
        assert_eq!(meta_rows(&w), before);
    }

    #[test]
    fn a_refused_token_keeps_what_was_published_and_a_placement_refusal_falls_back() {
        let w = world();
        let findings = [
            finding(7, &w.head, false),
            finding(8, &w.head, false),
            finding(9, &w.head, false),
        ];
        w.server.refuse_from.set(Some(1));
        let r = publish_in(
            &w.db,
            &input(&[7, 8, 9], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert!(r.token_refused);
        let st: Vec<&str> = r.results.iter().map(|x| x.status).collect();
        assert_eq!(
            st,
            vec!["published", "failed", "failed"],
            "7 stays published; 8 was refused; 9 was not sent"
        );
        assert!(r.results[1].reason.as_deref().unwrap().contains("401"));
        assert!(
            !format!("{r:?}").contains("tok-1"),
            "no token in the result"
        );

        // The first world holds the lock of these tests: let it go before the second.
        drop(w);
        let w = world();
        w.server.placement_406.set(true);
        // This world has its own head commit, so its finding is built here.
        let findings = [finding(7, &w.head, false)];
        let r = publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.results[0].status, "published");
        let urls: Vec<String> = w
            .server
            .posts
            .borrow()
            .iter()
            .map(|(u, _)| u.clone())
            .collect();
        assert_eq!(
            urls,
            vec![
                "https://h.example/~api/code-comments",
                "https://h.example/~api/pull-request-comments"
            ],
            "the inline comment was refused, then the pull request comment"
        );
    }

    #[test]
    fn a_second_publication_to_the_same_pull_request_is_refused_while_one_runs() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        // A publication is running: another call for the same pull request, with
        // another case in the project path, sends nothing and asks nothing.
        let running = Running::take("https://h.example", "Team/App", 5).unwrap();
        let e = publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap_err();
        assert!(e.contains("is running"), "{e}");
        assert!(w.server.gets.borrow().is_empty() && w.server.posts.borrow().is_empty());
        assert!(
            Running::take("https://h.example", "team/app", 5).is_none(),
            "the same key"
        );
        assert!(
            Running::take("https://h.example", "team/app", 6).is_some(),
            "another pull request is free"
        );
        drop(running);
        // It is released at the end of a call, also by an error: a request that
        // got as far as the guard and failed, and a good one, both leave it free.
        let other = OpenComparison {
            head: w.current.base.clone(),
            ..w.current.clone()
        };
        assert!(
            publish_in(
                &w.db,
                &input(&[7], &findings),
                &findings,
                &other,
                &w.server,
                &w.store
            )
            .is_err()
        );
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert!(
            Running::take("https://h.example", "team/app", 5).is_some(),
            "free again"
        );
    }

    #[test]
    fn a_finding_that_changed_after_the_preview_is_refused() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        let p = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        let chosen = |digest: &str| PublishInput {
            url: "https://h.example".into(),
            project: "team/app".into(),
            number: 5,
            findings: vec![ChosenFinding {
                id: 7,
                digest: digest.into(),
            }],
        };
        // The text, the lines or the severity changed: the digest differs.
        let mut edited = finding(7, &w.head, false);
        edited.notes = "something else".into();
        let mut moved = finding(7, &w.head, false);
        moved.anchor.lines = 5..6;
        let mut serious = finding(7, &w.head, false);
        serious.severity = Severity::Blocker;
        for changed in [edited, moved, serious] {
            let e = publish_in(
                &w.db,
                &chosen(&p.findings[0].digest),
                &[changed],
                &w.current,
                &w.server,
                &w.store,
            )
            .unwrap_err();
            assert!(e.contains("changed after the preview"), "{e}");
        }
        assert!(w.server.posts.borrow().is_empty());
        // The same finding publishes with the digest of the preview.
        publish_in(
            &w.db,
            &chosen(&p.findings[0].digest),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 1);
    }

    #[test]
    fn the_preview_says_inline_by_the_real_attempt_id_and_not_a_shorter_one() {
        let w = world();
        // A note at the limit: with a short attempt ID it fits, and with a real one it does not.
        let target = CompareTarget {
            project_id: 8,
            pull_request_id: 74,
            old_commit: &w.current.base,
            new_commit: &w.head,
        };
        let mut f = finding(7, &w.head, false);
        let real = new_publication_id();
        assert_eq!(
            PREVIEW_ID.len(),
            real.len(),
            "the placeholder has the length of a real ID"
        );
        let mut found = false;
        for len in 99_900..100_100 {
            f.notes = "x".repeat(len);
            if code_comment_body(&target, &f, "p").is_some()
                && code_comment_body(&target, &f, &real).is_none()
            {
                found = true;
                break;
            }
        }
        assert!(
            found,
            "a note length that fits with a short ID and not with a real one"
        );
        let p = preview_in(
            &w.db,
            &pull(),
            &[f.clone()],
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(
            p.findings[0].inline,
            code_comment_body(&target, &f, PREVIEW_ID).is_some()
        );
        assert!(
            !p.findings[0].inline,
            "this note does not fit as an inline comment with a real attempt ID"
        );
    }

    fn review_input(action: &str) -> ReviewInput {
        ReviewInput {
            url: "https://h.example".into(),
            project: "team/app".into(),
            number: 5,
            action: action.into(),
        }
    }

    #[test]
    fn the_preview_says_whether_the_user_may_approve_or_request_changes() {
        let w = world();
        let p = |w: &World| {
            preview_in(&w.db, &pull(), &[], &w.current, &w.server, &w.store)
                .unwrap()
                .review
        };
        let r = p(&w);
        assert_eq!((r.can_review, r.status, r.reason), (true, "pending", None));
        *w.server.reviewer.borrow_mut() = Some("APPROVED");
        assert_eq!(p(&w).status, "approved");
        *w.server.reviewer.borrow_mut() = Some("REQUESTED_FOR_CHANGES");
        assert_eq!(p(&w).status, "requested_changes");
        // Not a reviewer: comments only, and the reason says that Diffy does not add the user.
        *w.server.reviewer.borrow_mut() = None;
        let r = p(&w);
        assert!(!r.can_review && r.status == "none");
        assert!(r.reason.unwrap().contains("does not add you as a reviewer"));
        *w.server.reviewer.borrow_mut() = Some("EXCLUDED");
        assert!(
            !p(&w).can_review,
            "a status that Q49 did not record is comments only"
        );
        assert!(
            w.server.posts.borrow().is_empty(),
            "a preview writes nothing"
        );
    }

    #[test]
    fn unreadable_reviews_give_a_reason_and_the_preview_still_works() {
        let w = world();
        w.server.reviews_down.set(true);
        let p = preview_in(&w.db, &pull(), &[], &w.current, &w.server, &w.store).unwrap();
        assert!(!p.review.can_review && p.review.status == "none");
        let reason = p.review.reason.unwrap();
        assert!(
            reason.contains("could not be read") && reason.contains("500"),
            "{reason}"
        );
        assert!(w.server.posts.borrow().is_empty());
        // And an action does not send when the reviews cannot be read.
        let r = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "failed");
        assert!(w.server.posts.borrow().is_empty());
    }

    #[test]
    fn a_second_action_on_the_same_pull_request_is_refused_while_one_runs() {
        let w = world();
        let running = Running::take("https://h.example", "Team/App", 5).unwrap();
        let e = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap_err();
        assert!(e.contains("is running"), "{e}");
        assert!(
            w.server.gets.borrow().is_empty() && w.server.posts.borrow().is_empty(),
            "asks no one, sends nothing"
        );
        drop(running);
        // Released: the same call goes through.
        let r = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "done");
    }

    #[test]
    fn a_reviewer_approves_once_and_a_second_press_sends_nothing() {
        let w = world();
        let r = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "done");
        assert_eq!(w.server.posts.borrow().len(), 1);
        assert!(
            w.server.posts.borrow()[0]
                .0
                .ends_with("/~api/pulls/74/approve")
        );
        let r = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "already_done");
        assert_eq!(
            w.server.posts.borrow().len(),
            1,
            "a repeated approve would add a second activity entry"
        );
        let r = review_in(
            &w.db,
            &review_input("request_changes"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "done");
        assert!(
            w.server.posts.borrow()[1]
                .0
                .ends_with("/pulls/74/request-for-changes")
        );
    }

    #[test]
    fn a_user_who_is_not_a_reviewer_sends_nothing_and_a_bad_request_asks_no_one() {
        let w = world();
        *w.server.reviewer.borrow_mut() = None;
        let r = review_in(
            &w.db,
            &review_input("approve"),
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.status, "not_reviewer");
        assert!(w.server.posts.borrow().is_empty());
        let gets = w.server.gets.borrow().len();
        assert!(
            review_in(
                &w.db,
                &review_input("merge"),
                &w.current,
                &w.server,
                &w.store
            )
            .is_err()
        );
        assert_eq!(
            w.server.gets.borrow().len(),
            gets,
            "an unknown action asks no one"
        );
    }

    #[test]
    fn a_review_action_needs_the_pull_requests_own_comparison() {
        let w = world();
        let other = OpenComparison {
            head: "f".repeat(40),
            ..w.current.clone()
        };
        let e =
            review_in(&w.db, &review_input("approve"), &other, &w.server, &w.store).unwrap_err();
        assert!(e.contains("not the comparison of this pull request"), "{e}");
        assert!(
            w.server.posts.borrow().is_empty(),
            "you approve what you reviewed"
        );
    }

    #[test]
    fn a_new_publication_id_is_letters_and_digits_safe_in_a_marker_and_never_repeats() {
        let ids: Vec<String> = (0..2000).map(|_| new_publication_id()).collect();
        let unique: std::collections::HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "2000 IDs, no two alike");
        for id in &ids {
            assert!(id.starts_with('r') && id.len() == 25, "{id}");
            assert!(id[1..].bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
            assert!(marker("0", id).is_some());
        }
    }

    /// The `a=` of the marker of a posted comment.
    fn attempt_of(content: &str) -> String {
        let tail = content.lines().last().unwrap();
        tail.split(" a=")
            .nth(1)
            .unwrap()
            .trim_end_matches(" -->")
            .to_owned()
    }

    #[test]
    fn the_id_is_stored_before_the_first_request_and_a_retry_uses_it() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        let conn = diffy_storage::open(&w.db).unwrap();
        let key = publication_key(&w.current, "https://h.example", "team/app", 5);
        // The connection dies on the first POST: the result is unknown.
        w.server.dead.set(true);
        let r = publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(r.results[0].status, "failed");
        let stored = diffy_storage::publications::get(&conn, &key)
            .unwrap()
            .expect("stored before the request");
        let first = w.server.posts.borrow()[0].1["content"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            attempt_of(&first),
            stored,
            "the comment that may have been made has the stored ID"
        );
        // The app is started again and the person publishes again: the same ID, so
        // what did arrive is found and what did not is sent, and nothing is twice.
        w.server.dead.set(false);
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        let second = w.server.posts.borrow().last().unwrap().1["content"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(attempt_of(&second), stored);
        assert_eq!(
            diffy_storage::publications::get(&conn, &key)
                .unwrap()
                .as_deref(),
            Some(stored.as_str())
        );
    }

    #[test]
    fn two_reviews_that_look_alike_do_not_take_each_others_findings_for_their_own() {
        // Two people (or two containers) review the same pull request at the same
        // commits from the same path. Finding IDs start at 1 in each review, so
        // both have a finding 7. With one shared publication ID the second finding
        // would be taken for the first one and never sent.
        let w = world();
        let findings = [finding(7, &w.head, false)];
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 1);
        let other_data = tempfile::tempdir().unwrap();
        let other_db = other_data.path().join("diffy.db");
        crate::remote::add_in(
            &other_db,
            &AddInstance {
                url: "https://h.example".into(),
                token: "tok-1".into(),
                accept_plain_http: false,
            },
            &w.server,
            &w.store,
        )
        .unwrap();
        publish_in(
            &other_db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(
            w.server.posts.borrow().len(),
            2,
            "the second review's finding 7 is sent, not taken for the first one's"
        );
        let ids: Vec<String> = w
            .server
            .posts
            .borrow()
            .iter()
            .map(|(_, b)| attempt_of(b["content"].as_str().unwrap()))
            .collect();
        assert_ne!(ids[0], ids[1], "each review has its own publication ID");
    }

    #[test]
    fn a_rebuilt_database_posts_a_finding_again_and_never_loses_it() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 1);
        // The review database is deleted. The IDs start again: a duplicate on the
        // server that a person can see, and not a finding that is silently skipped.
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", w.db.display()));
        }
        crate::remote::add_in(
            &w.db,
            &AddInstance {
                url: "https://h.example".into(),
                token: "tok-1".into(),
                accept_plain_http: false,
            },
            &w.server,
            &w.store,
        )
        .unwrap();
        publish_in(
            &w.db,
            &input(&[7], &findings),
            &findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap();
        assert_eq!(w.server.posts.borrow().len(), 2, "posted again, not lost");
    }

    const H1: &str = "1111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222";

    /// The review ID of `base..head` in the folder of the world.
    fn review_of(w: &World, head: &str) -> String {
        let root = w.current.root.canonicalize().unwrap();
        format!("{}@{}..{head}", root.display(), w.current.base)
    }

    /// The key of the publication ID of the review of `base..head`.
    fn pkey(w: &World, head: &str) -> String {
        let review = OpenComparison {
            root: w.current.root.clone(),
            base: w.current.base.clone(),
            head: head.to_owned(),
        };
        publication_key(&review, "https://h.example", "team/app", 5)
    }

    /// The publication ID of the review of `base..head`, made now.
    fn attempt_at(w: &World, head: &str, id: &str) -> String {
        let conn = diffy_storage::open(&w.db).unwrap();
        diffy_storage::publications::get_or_create(&conn, &pkey(w, head), || id.to_owned()).unwrap()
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
        let mut f = finding(id, &w.head, false);
        f.carried_from = Some(format!("{}#1", review_of(w, H1)));
        f
    }

    /// Three heads: finding 1 on H1, carried to H2 as finding 2, and to the
    /// open head as finding 3.
    fn three_heads(w: &World) -> Vec<Finding> {
        save_review(w, H1, vec![finding(1, H1, false)]);
        save_review(w, H2, vec![from_h1(w, 2)]);
        vec![from_h1(w, 3)]
    }

    /// An inline comment on the server with the marker of `finding` and `attempt`.
    fn on_server(w: &World, id: u64, finding: u64, attempt: &str) {
        let m = marker(&finding.to_string(), attempt).unwrap();
        w.server
            .code
            .borrow_mut()
            .push((id, format!("**major** security: x\n\n{m}")));
    }

    fn publish_ids(w: &World, ids: &[u64], findings: &[Finding]) -> PublishResultDto {
        publish_in(
            &w.db,
            &input(ids, findings),
            findings,
            &w.current,
            &w.server,
            &w.store,
        )
        .unwrap()
    }

    const A1: &str = "r111111111111111111111111";
    const A2: &str = "r222222222222222222222222";

    #[test]
    fn a_finding_published_on_a_middle_head_is_not_sent_on_onedev() {
        let w = world();
        let f = three_heads(&w);
        // H1 never published. H2 published finding 2.
        attempt_at(&w, H2, A2);
        on_server(&w, 900, 2, A2);
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(r.results.len(), 1);
        let one = &r.results[0];
        assert_eq!(
            (one.id, one.status, one.remote_id.as_deref()),
            (3, "published", Some("900"))
        );
        let why = one.reason.as_deref().unwrap_or_default();
        assert!(why.contains("earlier commits"), "{why}");
        assert!(w.server.posts.borrow().is_empty(), "nothing is sent");
        let conn = diffy_storage::open(&w.db).unwrap();
        assert_eq!(
            diffy_storage::publications::get(&conn, &pkey(&w, H1)).unwrap(),
            None,
            "an earlier ID is read, never made"
        );
    }

    #[test]
    fn a_carried_finding_published_by_its_origin_is_not_sent_on_onedev() {
        let w = world();
        // Only the origin review is in the database: no copy in between.
        save_review(&w, H1, vec![finding(1, H1, false)]);
        let f = vec![from_h1(&w, 3), finding(4, &w.head, false)];
        attempt_at(&w, H1, A1);
        on_server(&w, 900, 1, A1);
        let r = publish_ids(&w, &[3, 4], &f);
        let st: Vec<(u64, &str)> = r.results.iter().map(|r| (r.id, r.status)).collect();
        assert_eq!(st, [(3, "published"), (4, "published")]);
        let posts = w.server.posts.borrow();
        assert_eq!(posts.len(), 1, "only the fresh finding is sent");
        assert!(attempt_of(posts[0].1["content"].as_str().unwrap()) != A1);
        assert!(posts[0].1["content"].as_str().unwrap().contains("f=4 "));
    }

    #[test]
    fn an_earlier_attempt_without_the_finding_does_not_hide_it_on_onedev() {
        let w = world();
        let f = three_heads(&w);
        // H1 and H2 have attempts, but neither published this finding: H1 has
        // the marker of another finding, and the marker of finding 3 is under
        // another attempt.
        attempt_at(&w, H1, A1);
        attempt_at(&w, H2, A2);
        on_server(&w, 899, 7, A1);
        on_server(&w, 898, 3, A1);
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(r.results[0].status, "published");
        assert_eq!(r.results[0].reason, None);
        assert_eq!(w.server.posts.borrow().len(), 1, "it is sent");
    }

    #[test]
    fn a_middle_head_in_its_quiet_time_makes_the_finding_wait_on_onedev() {
        let w = world();
        let f = three_heads(&w);
        attempt_at(&w, H2, A2);
        let conn = diffy_storage::open(&w.db).unwrap();
        let now = crate::github_limits::now();
        diffy_storage::publications::set_unknown(&conn, &pkey(&w, H2), now).unwrap();
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(r.results[0].status, "failed");
        let why = r.results[0].reason.as_deref().unwrap_or_default();
        assert!(
            why.contains("earlier commits") && why.contains("not sent"),
            "{why}"
        );
        assert!(w.server.posts.borrow().is_empty(), "nothing is sent");
        // After the quiet time, a missing marker means send.
        let past = now - crate::github_publish::QUIET_SECS - 1;
        diffy_storage::publications::set_unknown(&conn, &pkey(&w, H2), past).unwrap();
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(r.results[0].status, "published");
        assert_eq!(w.server.posts.borrow().len(), 1);
    }

    #[test]
    fn the_open_review_does_not_wait_for_its_own_lost_answer_on_onedev() {
        let w = world();
        // The open review is in the database with a carried finding, so it is
        // one of the copies of that finding.
        save_review(&w, H1, vec![finding(1, H1, false)]);
        let f = vec![from_h1(&w, 3)];
        save_review(&w, &w.head, f.clone());
        // The first Publish gets no clear answer: its time is stored.
        w.server.dead.set(true);
        assert_eq!(publish_ids(&w, &[3], &f).results[0].status, "failed");
        let conn = diffy_storage::open(&w.db).unwrap();
        let since = diffy_storage::publications::unknown_since(&conn, &pkey(&w, &w.head));
        assert!(since.unwrap().is_some(), "the lost answer is stored");
        // Publish again at once: the open review does not wait for itself.
        w.server.dead.set(false);
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(
            (r.results[0].status, r.results[0].reason.as_deref()),
            ("published", None)
        );
        assert_eq!(
            w.server.posts.borrow().len(),
            2,
            "the lost try and this one"
        );
        // A third Publish finds its own marker and sends nothing.
        let r = publish_ids(&w, &[3], &f);
        assert_eq!(
            (r.results[0].status, r.results[0].reason.as_deref()),
            ("published", None)
        );
        assert_eq!(w.server.posts.borrow().len(), 2, "nothing is sent twice");
    }

    #[test]
    fn a_lost_answer_on_onedev_stores_its_time() {
        let w = world();
        let findings = [finding(7, &w.head, false)];
        let conn = diffy_storage::open(&w.db).unwrap();
        let key = pkey(&w, &w.head);
        let before = crate::github_limits::now();
        w.server.dead.set(true);
        publish_ids(&w, &[7], &findings);
        let at = diffy_storage::publications::unknown_since(&conn, &key)
            .unwrap()
            .expect("the time of the lost answer is stored");
        assert!(at >= before);
        // A later clear answer does not remove it: it ends with its quiet time.
        w.server.dead.set(false);
        publish_ids(&w, &[7], &findings);
        assert_eq!(
            diffy_storage::publications::unknown_since(&conn, &key).unwrap(),
            Some(at)
        );
    }
}
