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
use diffy_providers::onedev::{CredentialStore, InstanceUrl, Transport};
use diffy_providers::onedev_publish::{
    CompareTarget, Publication, code_comment_body, publish_findings,
};
use diffy_remote::{KeyringStore, UreqTransport};
use diffy_review::{Category, Finding, Severity};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// The comparison of two revisions that is open: where the repository is, and
/// the two full commit ids.
#[derive(Clone, Debug)]
pub struct OpenComparison {
    pub root: PathBuf,
    pub base: String,
    pub head: String,
}

/// The ID of the publication of this review on this pull request. It is made
/// from what identifies them, not at random: the repository, the two commits of
/// the comparison, the server, the project (without regard to case) and the
/// number. So the same review on the same pull request has the same ID in every
/// window and after a restart, and a finding that an earlier try published is
/// always found by its marker and never posted twice. Another clone of the
/// repository has another review, with finding IDs of its own, and so another
/// ID. It is a SHA-256, so it does not change when Diffy is updated, and it is
/// letters and digits, so it is safe in a marker.
fn attempt_for(current: &OpenComparison, server: &str, project: &str, number: u64) -> String {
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
    let id = Snapshot::new(Source::File("publication".into()), text.into_bytes()).id();
    format!("r{}", &id.to_hex()[..24])
}

/// The publications that are running, by server, project and pull request. A
/// second call for the same pull request, such as a double click, is refused
/// while the first runs: both would read the comments before either wrote, and
/// both would post. The guard is released when the call ends, also by an error.
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

struct Running(String);

impl Running {
    fn take(server: &str, project: &str, number: u64) -> Option<Running> {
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
fn digest_of(f: &Finding) -> String {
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
    /// It goes as an inline comment. When false it goes as a pull request
    /// comment with the path, the lines and the text.
    pub inline: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PreviewDto {
    /// The ID of the publication of this review on this pull request: the same
    /// every time. It is shown, and Rust makes it again when it publishes.
    pub attempt: String,
    pub server: String,
    pub project: String,
    pub number: u64,
    pub base: String,
    pub head: String,
    pub findings: Vec<PreviewFinding>,
    /// Resolved findings are not published.
    pub resolved_skipped: usize,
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

fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Blocker => "blocker",
        Severity::Major => "major",
        Severity::Minor => "minor",
        Severity::Nit => "nit",
    }
}

fn category_word(c: Category) -> &'static str {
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
    )?;
    if theirs.base != current.base || theirs.head != current.head {
        return Err(
            "the open comparison is not the comparison of this pull request: open the pull request with Open first"
                .to_owned(),
        );
    }
    Ok(resolved)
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
    // The attempt first: the length of the marker decides whether a text fits.
    let attempt = attempt_for(
        current,
        resolved.instance.as_str(),
        &input.project,
        input.number,
    );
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
            inline: code_comment_body(&target, f, &attempt).is_some(),
        });
    }
    Ok(PreviewDto {
        attempt,
        server: resolved.instance.as_str().to_owned(),
        project: input.project.clone(),
        number: input.number,
        base: current.base.clone(),
        head: current.head.clone(),
        findings: list,
        resolved_skipped,
    })
}

/// Send the findings that the person chose. Everything that can be checked
/// without the server is checked first, so a wrong request sends nothing.
pub fn publish_in(
    db: &Path,
    input: &PublishInput,
    findings: &[Finding],
    current: &OpenComparison,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<PublishResultDto, String> {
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
    let attempt = attempt_for(current, server.as_str(), &input.project, input.number);
    let _running = Running::take(server.as_str(), &input.project, input.number)
        .ok_or("a publication to this pull request is running: wait for it to end")?;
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
    let done = publish_findings(&publication, &chosen, transport)?;
    let results = done
        .results
        .into_iter()
        .map(|(id, outcome)| match outcome {
            Outcome::Published { remote_id } => ResultDto {
                id,
                status: "published",
                remote_id: Some(remote_id),
                reason: None,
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
            } else {
                panic!("unexpected GET {url}");
            };
            Ok(Response { status: 200, body })
        }

        fn post_json(&self, url: &str, _token: &str, body: &str) -> Result<Response, String> {
            let n = self.posts.borrow().len();
            let json: Value = serde_json::from_str(body).unwrap();
            self.posts.borrow_mut().push((url.into(), json.clone()));
            let inline = url.ends_with("/~api/code-comments");
            if inline && self.refuse_from.get().is_some_and(|from| n >= from) {
                return Ok(Response {
                    status: 401,
                    body: String::new(),
                });
            }
            if inline && self.placement_406.get() {
                return Ok(Response {
                    status: 406,
                    body: "Comment range must be within a diff hunk".into(),
                });
            }
            let id = self.next_id.get();
            self.next_id.set(id + 1);
            let content = json["content"].as_str().unwrap().to_owned();
            if inline {
                self.code.borrow_mut().push((id, content));
            } else {
                self.pr.borrow_mut().push((id, content));
            }
            Ok(Response {
                status: 200,
                body: id.to_string(),
            })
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
        assert!(
            marker("0", &p.attempt).is_some(),
            "safe in a marker: {}",
            p.attempt
        );
        // The ID is made from what identifies the review and the pull request:
        // the same every time, and another for another pull request, project,
        // server, comparison or clone.
        let again = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        assert_eq!(
            p.attempt, again.attempt,
            "a second preview is the same publication"
        );
        let a = |c: &OpenComparison, server: &str, project: &str, number: u64| {
            attempt_for(c, server, project, number)
        };
        let base = a(&w.current, "https://h.example", "team/app", 5);
        assert_eq!(base, p.attempt);
        assert_eq!(
            base,
            a(&w.current, "https://h.example", "Team/App", 5),
            "OneDev ignores the case of a project path"
        );
        assert_ne!(
            base,
            a(&w.current, "https://h.example", "team/app", 6),
            "another pull request"
        );
        assert_ne!(
            base,
            a(&w.current, "https://h.example", "team/other", 5),
            "another project"
        );
        assert_ne!(
            base,
            a(&w.current, "https://other.example", "team/app", 5),
            "another server"
        );
        let other_head = OpenComparison {
            head: "f".repeat(40),
            ..w.current.clone()
        };
        assert_ne!(
            base,
            a(&other_head, "https://h.example", "team/app", 5),
            "another comparison"
        );
        let other_clone = OpenComparison {
            root: PathBuf::from("/somewhere/else"),
            ..w.current.clone()
        };
        assert_ne!(
            base,
            a(&other_clone, "https://h.example", "team/app", 5),
            "another clone has another review"
        );
        // A fixed value: it must not change when Diffy is updated, or an update would post everything again.
        let fixed = OpenComparison {
            root: PathBuf::from("/nonexistent/repo"),
            base: "b".repeat(40),
            head: "h".repeat(40),
        };
        assert_eq!(
            a(&fixed, "https://h.example", "team/app", 5),
            "r435c1dd0021cdf69ef3f5c04".to_owned(),
            "the derived ID is stable"
        );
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

        // The same attempt again, as after a lost answer: nothing is made twice.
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
        // The ID is made from the review and the pull request, so it is the same
        // in every window and after a restart: publishing a finding again, even
        // from a preview made later, finds its marker and sends nothing. (This is
        // also the only way a finding that was published and is on the server
        // is never posted twice.)
        let later = preview_in(&w.db, &pull(), &findings, &w.current, &w.server, &w.store).unwrap();
        assert_eq!(
            later.attempt,
            attempt_for(&w.current, "https://h.example", "team/app", 5)
        );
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
        let real = attempt_for(&w.current, "https://h.example", "team/app", 5);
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
            code_comment_body(&target, &f, &p.attempt).is_some()
        );
        assert!(
            !p.findings[0].inline,
            "this note does not fit as an inline comment with a real attempt ID"
        );
    }

    #[test]
    fn the_publication_id_is_letters_and_digits_and_safe_in_a_marker() {
        let w = world();
        let id = attempt_for(&w.current, "https://h.example", "team/app", 5);
        assert!(id.starts_with('r') && id.len() == 25, "{id}");
        assert!(id[1..].bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert!(marker("0", &id).is_some());
    }
}
