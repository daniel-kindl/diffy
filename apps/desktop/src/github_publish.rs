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
use crate::github_pulls::{BAD_REPOSITORY, get_ok, session};
use crate::publish::{category_word, digest_of, severity_word};
use crate::remote::{PullRequestRef, connect, revisions_in_repo};
use crate::sessions::{Db, db_path};
use diffy_comparison::canonical::canonical_hunks;
use diffy_providers::credentials::CredentialStore;
use diffy_providers::github_auth::Endpoints;
use diffy_providers::github_pulls::{Repository, fetch_hint, is_github, pull_url, revision_points};
use diffy_providers::github_review::{
    BodyReason, DiffHunk, FileDiff, Place, ReviewSide, place, pull_author_id,
};
use diffy_providers::transport::Transport;
use diffy_review::Finding;
use diffy_storage::github_accounts::GithubAccount;
use rusqlite::Connection;
use serde::Serialize;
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
    /// `inline` or `body`.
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
                place: if matches!(p, Place::Inline { .. }) {
                    "inline"
                } else {
                    "body"
                },
                place_text: place_text(&p),
                carried: f.carried_from.is_some(),
                outdated: crate::review::carried_off_head(f, Some(&open.head)),
            }
        })
        .collect();
    let own = pull.author == Some(c.account.user_id);
    Ok(ReviewPreviewDto {
        account: c.account.login.clone(),
        target: format!("github.com/{} #{}", c.repository.path(), input.number),
        url: diffy_providers::github_pulls::GITHUB_URL.to_owned(),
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
}
