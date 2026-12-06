//! The discussions of the open pull request: GitHub (G-03) and OneDev (O-03).
//!
//! GitHub: Rust reads the review comments (REST) and the review threads
//! (GraphQL) with the token of the selected GitHub account, places each thread
//! on the open comparison and gives the page a list. The page gets no token and
//! no REST ID: a write names a thread by the `node_id` of its first comment,
//! and Rust takes the IDs that the write needs from its own last read.
//!
//! OneDev: Rust reads the code comments and their replies with the token of
//! the server and places them the same way. It only reads: a OneDev read keeps
//! no read for a write, so a write is refused.
//!
//! The token goes only to the transport.
//!
//! This module logs nothing, as `github.rs`.

use crate::github_pulls::{BAD_REPOSITORY, call_message, get_ok, holds_token, session};
use crate::remote::{PullRequestRef, connect, is_full_commit_id};
use crate::sessions::{Db, db_path};
use diffy_providers::credentials::CredentialStore;
use diffy_providers::github::threads;
use diffy_providers::github_auth::{Endpoints, api_headers};
use diffy_providers::github_limits::check_answer;
use diffy_providers::github_pulls::{CallError, Repository, is_github};
use diffy_providers::github_threads::{
    AnswerError, ReadError, ThreadNode, parse_set_resolved, parse_thread_node, read_comments,
    read_threads, reply_body, reply_found, reply_problem, reply_url, set_resolved_request,
    thread_request,
};
use diffy_providers::onedev_threads::read_discussions;
use diffy_providers::transport::Transport;
use diffy_providers::{Actions, Discussion};
use diffy_review::placement::{
    NoCommit, OpenPair, Placement, Position, ThreadSide, Unplaced, place,
};
use diffy_storage::github_accounts::{self, GithubAccount};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

const ONLY_GITHUB: &str = "this is not a GitHub pull request";

/// The comparison that is open: the repository and its two commits.
#[derive(Clone, Debug)]
pub struct OpenComparison {
    pub root: PathBuf,
    pub base: String,
    pub head: String,
    /// The old path of each renamed file, by its new path.
    pub renamed_from: HashMap<String, String>,
}

/// One comment, as the page shows it: plain text.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CommentDto {
    pub author: String,
    pub body: String,
}

/// One discussion, as the page shows it. It has no token, no REST ID and no
/// GraphQL thread ID.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DiscussionDto {
    /// GitHub: the `node_id` of the first comment, and a write names the
    /// thread by it. OneDev: the ID of the code comment.
    pub id: String,
    pub path: String,
    /// `lines`, `file` or `listed`.
    pub placement: &'static str,
    /// `base` or `head`, for `lines` only.
    pub side: Option<&'static str>,
    /// The first and the last line, 1-based: where the discussion is shown,
    /// or for a listed one, where the provider says it was.
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    /// Why a listed discussion has no lines here.
    pub reason: Option<String>,
    /// The lines were on another commit, and were moved to the open head.
    pub moved: bool,
    pub resolved: bool,
    pub outdated: bool,
    /// The provider gave the state of the thread. When not, it has no action.
    pub state_known: bool,
    pub can_reply: bool,
    pub can_resolve: bool,
    pub can_reopen: bool,
    pub comments: Vec<CommentDto>,
}

/// The discussions of a pull request, with what a write names.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DiscussionsDto {
    /// `github` or `onedev`. Diffy writes only to GitHub discussions.
    pub provider: &'static str,
    /// The account that read them: the GitHub login, which a write uses, or
    /// the OneDev user name of the server.
    pub account: String,
    /// The pull request, for example `github.com/octo-org/app #5` or
    /// `https://onedev.example/team/app #5`.
    pub target: String,
    /// The list was cut: GitHub has more than the 3,000 review comments that
    /// were read, or OneDev has more than the 300 code comments that were read.
    pub comments_capped: bool,
    /// GitHub has more than the 3,000 review threads that were read. Always
    /// false for OneDev.
    pub threads_capped: bool,
    /// OneDev code comments that Diffy cannot read, and does not show: a
    /// comment with no ID, a field that is missing or of another type, a mark
    /// or a range that it cannot use, or a reply that it cannot read. Always 0
    /// for GitHub.
    pub unreadable: u32,
    pub discussions: Vec<DiscussionDto>,
}

/// What a write needs of one thread. It stays in Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) thread_id: Option<String>,
    pub(crate) root_rest_id: u64,
    /// The highest REST ID of the comments of the thread in the read. GitHub
    /// comment IDs only grow, so a reply that this read did not have has a
    /// higher ID. A lost reply is confirmed only by such a comment.
    pub(crate) max_comment_id: u64,
    pub(crate) actions: Actions,
    pub(crate) path: String,
    pub(crate) where_text: String,
}

/// The last read of one pull request by one account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRead {
    pub(crate) project: String,
    pub(crate) number: u64,
    pub(crate) user_id: u64,
    /// The comparison that the threads were placed on. A write after it
    /// changed is refused.
    pub(crate) base: String,
    pub(crate) head: String,
    pub(crate) entries: HashMap<String, Entry>,
}

/// The number of the newest read that started, and the read kept for the
/// writes.
#[derive(Default)]
struct Kept {
    started: u64,
    last: Option<LastRead>,
}

/// The last read, kept for the writes. Reads can overlap, because Refresh
/// stays on while a read runs. Each read gets a number when it starts, and
/// only the answer of the newest read that started is kept. So an older read
/// that finishes last cannot replace a newer read.
#[derive(Default)]
pub struct Discussions(Mutex<Kept>);

impl Discussions {
    /// Start a read and return its number. The kept read is dropped: a write
    /// while this read runs, or after it fails, has no read to check against
    /// and is refused.
    pub(crate) fn start(&self) -> u64 {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.started += 1;
        kept.last = None;
        kept.started
    }

    /// Keep the answer of read `number` if no newer read started. Returns
    /// `true` when the answer is kept.
    pub(crate) fn finish(&self, number: u64, last: LastRead) -> bool {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if kept.started != number {
            return false;
        }
        kept.last = Some(last);
        true
    }

    /// The kept read that the writes check against.
    pub(crate) fn last(&self) -> Option<LastRead> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last
            .clone()
    }
}

/// The text of an answer that Diffy cannot use. It never holds the token.
pub(crate) fn answer_message(e: AnswerError, account: &GithubAccount, token: &str) -> String {
    match e {
        AnswerError::Api(e) => {
            let leaks = match &e {
                CallError::Forbidden(Some(m)) | CallError::Query(Some(m)) => holds_token(m, token),
                _ => false,
            };
            call_message(e, account, leaks)
        }
        AnswerError::Bad => "the answer of GitHub is not what Diffy can read".to_owned(),
    }
}

/// What a read error says.
pub(crate) fn read_message(e: ReadError<String>, account: &GithubAccount, token: &str) -> String {
    match e {
        ReadError::Call(text) => text,
        ReadError::Answer(e) => answer_message(e, account, token),
    }
}

/// One GraphQL request with the token and the GitHub headers. A 401 marks the
/// account signed out. Any other status than 200 is an error. `Err(None)`
/// means that no answer came, so the request may or may not have run.
pub(crate) fn post_graphql(
    conn: &Connection,
    account: &GithubAccount,
    token: &str,
    endpoints: &Endpoints,
    body: &str,
    transport: &dyn Transport,
) -> Result<String, Option<String>> {
    let scope = crate::github_limits::scope(conn);
    crate::github_limits::refuse(
        &scope,
        account.user_id,
        &account.login,
        crate::github_limits::now(),
    )
    .map_err(Some)?;
    let r = transport
        .post_json_with_headers(&endpoints.graphql_url(), token, body, &api_headers())
        .map_err(|_| None)?;
    if r.status >= 500 {
        return Err(None);
    }
    crate::github_pulls::answer_ok(conn, &scope, account, token, &r).map_err(Some)?;
    Ok(r.body)
}

/// A request that got no answer, in a read: nothing was written.
pub(crate) fn no_answer(why: Option<String>) -> String {
    why.unwrap_or_else(|| {
        "GitHub could not be reached, or it gave no usable answer: try again".to_owned()
    })
}

/// The text of a commit for the person: its first 12 digits.
fn short(commit: &str) -> String {
    commit.chars().take(12).collect()
}

fn reason_text(reason: Unplaced, commit: &str, line: Option<u32>) -> String {
    let c = short(commit);
    match reason {
        Unplaced::Outdated => match line {
            Some(l) => format!("outdated on GitHub: it was at line {l} of commit {c}"),
            None => format!("outdated on GitHub: it was on commit {c}"),
        },
        Unplaced::CommitMissing => format!(
            "the commit {c} of this discussion is not in the open repository: fetch it to see the lines"
        ),
        Unplaced::FileMissing => format!("the file is not in commit {c}"),
        Unplaced::NotOnBase => {
            "the base side of this comparison has no file under this path".to_owned()
        }
        Unplaced::LinesChanged => format!("the lines changed after commit {c}"),
        Unplaced::PastEnd => "the lines are past the end of the file".to_owned(),
        Unplaced::BaseOfAnotherCommit => {
            format!("it is on the base side of commit {c}, which is not the open head")
        }
        Unplaced::OtherBase => {
            format!(
                "it is on the base side of a comparison with base {c}, which is not the open base"
            )
        }
    }
}

/// Where a discussion is, in words, for the target of a write.
fn where_text(path: &str, lines: Option<(u32, u32)>) -> String {
    match lines {
        Some((s, e)) if s == e => format!("{path} line {s}"),
        Some((s, e)) => format!("{path} lines {s} to {e}"),
        None => path.to_owned(),
    }
}

/// Place one discussion on the open comparison. `base` is the base commit
/// that the provider compared against, when it gives one (OneDev).
/// `base_path` is the path of the file on the base side, when the provider
/// gives it (OneDev). Otherwise it is the old path of a renamed file, or
/// `d.path`.
fn dto(
    d: &Discussion,
    base: Option<&str>,
    base_path: Option<&str>,
    open: &OpenComparison,
    repo: Option<&diffy_git::Repo>,
) -> DiscussionDto {
    let side = match d.side {
        diffy_providers::Side::Base => ThreadSide::Base,
        diffy_providers::Side::Head => ThreadSide::Head,
    };
    let position = Position {
        path: &d.path,
        base_path: base_path
            .or_else(|| open.renamed_from.get(&d.path).map(String::as_str))
            .unwrap_or(&d.path),
        commit: &d.revision.head,
        base,
        side,
        lines: d.lines.clone(),
        outdated: d.outdated,
    };
    let read = |commit: &str, path: &str| -> Result<Option<Vec<u8>>, NoCommit> {
        // Only a full commit ID is read: a name such as HEAD is not a commit
        // that GitHub gave.
        let repo = repo.ok_or(NoCommit)?;
        if !is_full_commit_id(commit) {
            return Err(NoCommit);
        }
        repo.read_file(commit, path).map_err(|_| NoCommit)
    };
    let placement = place(
        &position,
        OpenPair {
            base: &open.base,
            head: &open.head,
        },
        &read,
    );
    let original = d.lines.as_ref().map(|l| (l.start + 1, l.end));
    let (kind, side, lines, reason, moved) = match placement {
        Placement::Lines { side, lines, moved } => (
            "lines",
            Some(match side {
                ThreadSide::Base => "base",
                ThreadSide::Head => "head",
            }),
            Some((lines.start + 1, lines.end)),
            None,
            moved,
        ),
        Placement::File => ("file", None, None, None, false),
        Placement::Listed(why) => (
            "listed",
            None,
            original,
            Some(reason_text(
                why,
                if why == Unplaced::OtherBase {
                    &d.revision.base
                } else {
                    &d.revision.head
                },
                original.map(|l| l.1),
            )),
            false,
        ),
    };
    DiscussionDto {
        id: d.remote_id.clone(),
        path: d.path.clone(),
        placement: kind,
        side,
        start_line: lines.map(|l| l.0),
        end_line: lines.map(|l| l.1),
        reason,
        moved,
        resolved: d.resolved,
        outdated: d.outdated,
        state_known: d.state_known,
        can_reply: d.actions.reply,
        can_resolve: d.actions.resolve,
        can_reopen: d.actions.reopen,
        comments: d
            .comments
            .iter()
            .map(|c| CommentDto {
                author: c.author.clone(),
                body: c.body.clone(),
            })
            .collect(),
    }
}

/// Read the discussions of a GitHub pull request and place them on the open
/// comparison, which must be the comparison of that pull request.
pub fn load_in(
    db: &Path,
    open: &OpenComparison,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<(DiscussionsDto, LastRead), String> {
    if !is_github(&input.url) {
        return Err(ONLY_GITHUB.to_owned());
    }
    let repository = Repository::parse(&input.project).ok_or(BAD_REPOSITORY)?;
    // The lines are placed on the open comparison: it must be this pull
    // request's own, or the lines would point to other code.
    let own =
        crate::github_pulls::revisions_in(db, &open.root, input, transport, store, endpoints)?;
    if own.base != open.base || own.head != open.head {
        return Err(format!(
            "the open comparison is not the comparison of pull request #{} now: open the pull request again, or open its new commits",
            input.number
        ));
    }
    let conn = connect(db)?;
    let (account, token) = session(&conn, store)?;
    let comments = read_comments(endpoints, &repository, input.number, |url| {
        get_ok(&conn, &account, &token, url, transport)
    })
    .map_err(|e| read_message(e, &account, &token))?;
    let states = read_threads(&repository, input.number, |body| {
        post_graphql(&conn, &account, &token, endpoints, body, transport).map_err(no_answer)
    })
    .map_err(|e| read_message(e, &account, &token))?;
    let map: HashMap<String, _> = states
        .items
        .into_iter()
        .filter_map(|t| t.first_comment.map(|c| (c, t.state)))
        .collect();
    let list = threads(&comments.items, &map);
    let repo = diffy_git::Repo::discover(&open.root).ok();
    let mut entries = HashMap::new();
    let mut discussions = Vec::new();
    for t in &list {
        let d = dto(&t.discussion, None, None, open, repo.as_ref());
        let lines = d.start_line.zip(d.end_line);
        entries.insert(
            d.id.clone(),
            Entry {
                thread_id: t.thread_id.clone(),
                root_rest_id: t.root_rest_id,
                max_comment_id: t.max_comment_id,
                actions: t.discussion.actions,
                path: d.path.clone(),
                where_text: where_text(&d.path, lines),
            },
        );
        discussions.push(d);
    }
    Ok((
        DiscussionsDto {
            provider: "github",
            account: account.login.clone(),
            target: format!("github.com/{} #{}", repository.path(), input.number),
            comments_capped: comments.capped,
            threads_capped: states.capped,
            unreadable: 0,
            discussions,
        },
        LastRead {
            project: repository.path(),
            number: input.number,
            user_id: account.user_id,
            base: open.base.clone(),
            head: open.head.clone(),
            entries,
        },
    ))
}

/// Read the code comments of a OneDev pull request and their replies, and
/// place them on the open comparison, which must be the comparison of that
/// pull request (O-03). It sends no write and keeps no read for a write:
/// Diffy has no OneDev discussion write. A OneDev hunk can differ from a
/// canonical hunk (each code comment uses `IGNORE_TRAILING`), so the lines
/// are placed by the file, never by a hunk.
pub fn load_onedev_in(
    db: &Path,
    open: &OpenComparison,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<DiscussionsDto, String> {
    if is_github(&input.url) {
        return Err("this is a GitHub pull request, not a OneDev one".to_owned());
    }
    let resolved = crate::remote::resolve_in(db, input, false, transport, store)?;
    let own = crate::remote::revisions_in_repo(
        &open.root,
        &resolved.points.head,
        &resolved.points.target_head,
        "target",
        None,
    )?;
    if own.base != open.base || own.head != open.head {
        return Err(format!(
            "the open comparison is not the comparison of pull request #{} now: open the pull request again, or open its new commits",
            input.number
        ));
    }
    let conn = connect(db)?;
    let account = diffy_storage::instances::list(&conn)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|i| i.url == resolved.instance.as_str())
        .map(|i| i.user_name)
        .unwrap_or_default();
    let read = read_discussions(&resolved.instance, resolved.pull_request_id, |url| {
        crate::remote::get_ok(&conn, &resolved.instance, url, &resolved.token, transport)
    })?;
    let repo = diffy_git::Repo::discover(&open.root).ok();
    let discussions = read
        .discussions
        .iter()
        .map(|d| match d.side {
            // OneDev puts the old path on a base-side mark
            // (`BlobChange.getMark`, v17.2.4). The page names a file by its
            // new path, so the discussion gets the new path of a renamed
            // file, and the mark path stays the path of the base file.
            diffy_providers::Side::Base => {
                let new_path = open
                    .renamed_from
                    .iter()
                    .find(|(_, old)| **old == d.path)
                    .map_or(&d.path, |(new, _)| new);
                let shown = Discussion {
                    path: new_path.clone(),
                    ..d.clone()
                };
                dto(
                    &shown,
                    Some(&d.revision.base),
                    Some(&d.path),
                    open,
                    repo.as_ref(),
                )
            }
            diffy_providers::Side::Head => {
                dto(d, Some(&d.revision.base), None, open, repo.as_ref())
            }
        })
        .collect();
    Ok(DiscussionsDto {
        provider: "onedev",
        account,
        target: format!(
            "{}/{} #{}",
            resolved.instance.as_str().trim_end_matches('/'),
            input.project,
            input.number
        ),
        comments_capped: read.capped,
        threads_capped: false,
        unreadable: read.unreadable,
        discussions,
    })
}

/// The repository and the two commits of the open comparison. Only a
/// comparison of two revisions can be a pull request's.
fn open_comparison(app: &tauri::AppHandle) -> Result<OpenComparison, String> {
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
    Ok(OpenComparison {
        root: r.root.clone(),
        base: revisions.base.clone(),
        head: revisions.head.clone(),
        renamed_from: revisions.renamed_from.clone(),
    })
}

// GitHub, the credential store and the repository are read on a blocking
// thread. The repository lock is released before the first request.
#[tauri::command]
pub async fn pull_request_discussions(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: PullRequestRef,
) -> Result<DiscussionsDto, String> {
    use tauri::Manager;
    let path = db_path(&db)?;
    // The kept read is dropped first. Only the answer of the newest read is
    // kept, also when an older read finishes last.
    let number = app.state::<Discussions>().start();
    tauri::async_runtime::spawn_blocking(move || {
        let open = open_comparison(&app)?;
        let store = native_store()?;
        let transport = diffy_remote::UreqTransport::new();
        if !is_github(&input.url) {
            // No read is kept: a write to a OneDev discussion is refused.
            return load_onedev_in(&path, &open, &input, &transport, &store);
        }
        let (dto, last) = load_in(
            &path,
            &open,
            &input,
            &transport,
            &store,
            &Endpoints::production(),
        )?;
        app.state::<Discussions>().finish(number, last);
        Ok(dto)
    })
    .await
    .map_err(|_| "the read of the discussions stopped".to_owned())?
}

/// A reply to a discussion of the last read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyInput {
    pub pull_request: PullRequestRef,
    /// The `node_id` of the first comment, as the last read gave it.
    pub id: String,
    pub text: String,
}

/// Resolve (`true`) or reopen (`false`) a discussion of the last read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveInput {
    pub pull_request: PullRequestRef,
    pub id: String,
    pub resolved: bool,
}

/// What a write did.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WriteDto {
    /// `done`, `already` (nothing was sent) or `confirmed` (the answer was
    /// lost, and a read shows the change).
    pub outcome: &'static str,
    pub message: String,
}

/// The actions that are running, by thread. A second action on the same
/// thread, such as a double click, is refused while the first runs: both
/// would read before either wrote. The guard is released when the action
/// ends, also by an error.
static RUNNING: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

struct Running(String);

/// The key of a thread in [`RUNNING`]: the database, the pull request and the
/// thread. The database is in the key so that two tests do not share a key.
fn running_key(db: &Path, project: &str, number: u64, id: &str) -> String {
    format!("{}|{project}|{number}|{id}", db.display())
}

impl Running {
    fn take(id: &str) -> Option<Running> {
        let mut set = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        // Lazy, as in `publish.rs`: the value must not drop while `set` is locked.
        set.insert(id.to_owned()).then(|| Running(id.to_owned()))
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

const STALE: &str =
    "this discussion is not in the last read of this pull request: refresh the discussions first";

const BUSY: &str = "an action on this discussion is running: wait for it to end";

/// What a write checked before it sends: the account, its token, the
/// repository and the thread of the last read.
struct Target {
    conn: Connection,
    account: GithubAccount,
    token: String,
    repository: Repository,
    entry: Entry,
    /// For example `github.com/octo-org/app #5, src/a.rs line 12`.
    text: String,
}

/// Check a write against the last read. It sends nothing.
fn target(
    db: &Path,
    last: Option<&LastRead>,
    pull_request: &PullRequestRef,
    id: &str,
    open: &OpenComparison,
    store: &dyn CredentialStore,
) -> Result<Target, String> {
    if !is_github(&pull_request.url) {
        return Err(ONLY_GITHUB.to_owned());
    }
    let repository = Repository::parse(&pull_request.project).ok_or(BAD_REPOSITORY)?;
    let conn = connect(db)?;
    let (account, token) = session(&conn, store)?;
    let entry = last
        .filter(|l| {
            l.project == repository.path()
                && l.number == pull_request.number
                && l.user_id == account.user_id
                && open.base == l.base
                && open.head == l.head
        })
        .and_then(|l| l.entries.get(id))
        .cloned()
        .ok_or(STALE)?;
    let text = format!(
        "github.com/{} #{}, {}",
        repository.path(),
        pull_request.number,
        entry.where_text
    );
    Ok(Target {
        conn,
        account,
        token,
        repository,
        entry,
        text,
    })
}

fn not_allowed(account: &GithubAccount, action: &str) -> String {
    format!(
        "GitHub does not let {} {action} this discussion. Nothing was sent",
        account.login
    )
}

/// Reply to the first comment of a thread of the last read. It posts once. A
/// lost answer is checked with a read of the comments, and the reply is never
/// sent again by itself.
pub fn reply_in(
    db: &Path,
    last: Option<&LastRead>,
    open: &OpenComparison,
    input: &ReplyInput,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<WriteDto, String> {
    let t = target(db, last, &input.pull_request, &input.id, open, store)?;
    if let Some(problem) = reply_problem(&input.text) {
        return Err(problem);
    }
    if !t.entry.actions.reply {
        return Err(not_allowed(&t.account, "reply to"));
    }
    let number = input.pull_request.number;
    let key = running_key(db, &t.repository.path(), number, &input.id);
    let _running = Running::take(&key).ok_or(BUSY)?;
    let url = reply_url(endpoints, &t.repository, number, t.entry.root_rest_id)
        .ok_or("the number of the pull request is not valid")?;
    let scope = crate::github_limits::scope(&t.conn);
    crate::github_limits::refuse(
        &scope,
        t.account.user_id,
        &t.account.login,
        crate::github_limits::now(),
    )?;
    let sent =
        transport.post_json_with_headers(&url, &t.token, &reply_body(&input.text), &api_headers());
    if let Ok(r) = &sent {
        crate::github_limits::record(&scope, t.account.user_id, r, crate::github_limits::now());
    }
    match sent {
        Ok(r) if (200..300).contains(&r.status) => Ok(WriteDto {
            outcome: "done",
            message: format!("Replied as {} on {}.", t.account.login, t.text),
        }),
        Ok(r) if r.status < 500 => {
            let e = check_answer(&r)
                .err()
                .unwrap_or(CallError::Status(r.status));
            if e == CallError::Unauthorized {
                let _ = github_accounts::set_status(
                    &t.conn,
                    t.account.user_id,
                    &t.account.login,
                    false,
                );
            }
            Err(call_message(e, &t.account, holds_token(&r.body, &t.token)))
        }
        // No answer, or a server error: the reply may be on GitHub. A read
        // decides, and nothing is sent again.
        _ => {
            let read = read_comments(endpoints, &t.repository, number, |url| {
                get_ok(&t.conn, &t.account, &t.token, url, transport)
            });
            match read {
                Ok(c)
                    if reply_found(
                        &c.items,
                        t.entry.root_rest_id,
                        t.entry.max_comment_id,
                        &t.account.login,
                        &input.text,
                    ) =>
                {
                    Ok(WriteDto {
                        outcome: "confirmed",
                        message: format!(
                            "GitHub gave no answer, but a read shows the reply as {} on {}.",
                            t.account.login, t.text
                        ),
                    })
                }
                Ok(_) => Err(format!(
                    "GitHub gave no answer, and a read does not show the reply on {}. Diffy did not send it again: refresh the discussions, then send it again if it is not there",
                    t.text
                )),
                Err(e) => Err(format!(
                    "GitHub gave no answer, and the read that checks it failed: {}. Diffy did not send the reply again: check the pull request on GitHub",
                    read_message(e, &t.account, &t.token)
                )),
            }
        }
    }
}

/// Read one thread with GraphQL. `Err(None)`: no answer came.
fn read_node(
    t: &Target,
    thread_id: &str,
    endpoints: &Endpoints,
    transport: &dyn Transport,
) -> Result<ThreadNode, Option<String>> {
    let body = post_graphql(
        &t.conn,
        &t.account,
        &t.token,
        endpoints,
        &thread_request(thread_id),
        transport,
    )?;
    parse_thread_node(&body).map_err(|e| Some(answer_message(e, &t.account, &t.token)))
}

/// Resolve or reopen a thread of the last read. It reads the thread first: a
/// thread of another pull request is refused, and a thread that is already in
/// the wanted state sends nothing. A lost answer is checked with the same
/// read, and the change is never sent again by itself.
pub fn set_resolved_in(
    db: &Path,
    last: Option<&LastRead>,
    open: &OpenComparison,
    input: &ResolveInput,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    endpoints: &Endpoints,
) -> Result<WriteDto, String> {
    let t = target(db, last, &input.pull_request, &input.id, open, store)?;
    let want = input.resolved;
    let (verb, done, state) = if want {
        ("resolve", "Resolved", "resolved")
    } else {
        ("reopen", "Reopened", "open")
    };
    let allowed = if want {
        t.entry.actions.resolve
    } else {
        t.entry.actions.reopen
    };
    let thread_id = match (&t.entry.thread_id, allowed) {
        (Some(id), true) => id.clone(),
        _ => return Err(not_allowed(&t.account, verb)),
    };
    let key = running_key(
        db,
        &t.repository.path(),
        input.pull_request.number,
        &input.id,
    );
    let _running = Running::take(&key).ok_or(BUSY)?;
    let before = read_node(&t, &thread_id, endpoints, transport).map_err(no_answer)?;
    if before.thread_id != thread_id
        || before.repository != t.repository.path()
        || before.number != input.pull_request.number
    {
        return Err(format!(
            "GitHub says that this thread is not in pull request #{}. Nothing was sent",
            input.pull_request.number
        ));
    }
    if before.resolved == want {
        return Ok(WriteDto {
            outcome: "already",
            message: format!(
                "The discussion is already {state} on GitHub ({}). Nothing was sent.",
                t.text
            ),
        });
    }
    if !(if want {
        before.can_resolve
    } else {
        before.can_unresolve
    }) {
        return Err(not_allowed(&t.account, verb));
    }
    let sent = post_graphql(
        &t.conn,
        &t.account,
        &t.token,
        endpoints,
        &set_resolved_request(&thread_id, want),
        transport,
    );
    let done = || {
        Ok(WriteDto {
            outcome: "done",
            message: format!("{done} as {} on {}.", t.account.login, t.text),
        })
    };
    match sent {
        Ok(body) => match parse_set_resolved(&body) {
            Ok(now) if now == want => done(),
            Ok(_) => Err(format!(
                "GitHub answered, but the discussion is not {state} on {}",
                t.text
            )),
            Err(e) => Err(answer_message(e, &t.account, &t.token)),
        },
        Err(Some(why)) => Err(why),
        Err(None) => match read_node(&t, &thread_id, endpoints, transport) {
            Ok(now) if now.resolved == want => Ok(WriteDto {
                outcome: "confirmed",
                message: format!(
                    "GitHub gave no answer, but a read shows the discussion {state} on {}.",
                    t.text
                ),
            }),
            Ok(_) => Err(format!(
                "GitHub gave no answer, and a read shows that the discussion is not {state} on {}. Diffy did not send it again: try again if you still want to {verb} it",
                t.text
            )),
            Err(why) => Err(format!(
                "GitHub gave no answer, and the read that checks it failed: {}. Diffy did not send it again: check the pull request on GitHub",
                no_answer(why)
            )),
        },
    }
}

/// The last read that the writes check against.
fn kept(app: &tauri::AppHandle) -> Option<LastRead> {
    use tauri::Manager;
    app.state::<Discussions>().last()
}

fn native_store() -> Result<diffy_remote::KeyringStore, String> {
    diffy_remote::KeyringStore::native().map_err(|_| {
        "the credential store of this system is not available, so Diffy cannot read the GitHub token"
            .to_owned()
    })
}

// A write to GitHub runs on a blocking thread, as the read does.
#[tauri::command]
pub async fn reply_to_discussion(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: ReplyInput,
) -> Result<WriteDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let last = kept(&app);
        let open = open_comparison(&app)?;
        reply_in(
            &path,
            last.as_ref(),
            &open,
            &input,
            &diffy_remote::UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| {
        "the reply stopped: refresh the discussions to see if it is on GitHub".to_owned()
    })?
}

#[tauri::command]
pub async fn set_discussion_resolved(
    app: tauri::AppHandle,
    db: tauri::State<'_, Db>,
    input: ResolveInput,
) -> Result<WriteDto, String> {
    let path = db_path(&db)?;
    tauri::async_runtime::spawn_blocking(move || {
        let last = kept(&app);
        let open = open_comparison(&app)?;
        set_resolved_in(
            &path,
            last.as_ref(),
            &open,
            &input,
            &diffy_remote::UreqTransport::new(),
            &native_store()?,
            &Endpoints::production(),
        )
    })
    .await
    .map_err(|_| "the action stopped: refresh the discussions to see its state".to_owned())?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::github_pulls::tests::{TOKEN, signed_in, store};
    use diffy_providers::credentials::CredentialKey;
    use diffy_providers::transport::Response;
    use diffy_remote::KeyringStore;

    const COMMENTS: &str =
        include_str!("../../../crates/diffy-providers/tests/fixtures/github/review-comments.json");
    const PAGE_1: &str = include_str!(
        "../../../crates/diffy-providers/tests/fixtures/github/review-threads-page-1.json"
    );
    const PAGE_2: &str = include_str!(
        "../../../crates/diffy-providers/tests/fixtures/github/review-threads-page-2.json"
    );

    /// One request: the method, the URL, the token, the headers and the body.
    #[derive(Clone, Debug)]
    pub(crate) struct Call {
        pub(crate) method: &'static str,
        pub(crate) url: String,
        pub(crate) token: String,
        pub(crate) headers: Vec<(String, String)>,
        pub(crate) body: String,
    }

    /// The answer to a request: a status and a body, or no answer.
    pub(crate) type Answer = Option<(u16, String)>;

    /// GitHub as a script. A GET is answered by the first URL part that it
    /// holds. A POST is answered by the first body part that it holds, and
    /// each POST answer is used once when `once` is set, so a test sees what
    /// a second POST would get.
    pub(crate) struct Github {
        pub(crate) gets: Vec<(String, Answer)>,
        pub(crate) posts: Mutex<Vec<(String, Answer)>>,
        pub(crate) calls: Mutex<Vec<Call>>,
        /// The GET answers after the first POST, before `gets`: GitHub as it
        /// is after a write, for example a push that came after it.
        pub(crate) later: Vec<(String, Answer)>,
        /// Headers of the GET answers, by URL part.
        pub(crate) headers: Vec<(String, String, String)>,
    }

    impl Github {
        pub(crate) fn new(gets: &[(&str, u16, &str)], posts: &[(&str, Answer)]) -> Self {
            Self {
                gets: gets
                    .iter()
                    .map(|(u, s, b)| ((*u).to_owned(), Some((*s, (*b).to_owned()))))
                    .collect(),
                posts: Mutex::new(
                    posts
                        .iter()
                        .map(|(p, a)| ((*p).to_owned(), a.clone()))
                        .collect(),
                ),
                calls: Mutex::new(Vec::new()),
                later: Vec::new(),
                headers: Vec::new(),
            }
        }

        /// A GET answer for a URL that ends with `part` has this header too.
        pub(crate) fn with_header(mut self, part: &str, name: &str, value: &str) -> Self {
            self.headers
                .push((part.to_owned(), name.to_owned(), value.to_owned()));
            self
        }

        pub(crate) fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }

        fn record(
            &self,
            method: &'static str,
            url: &str,
            token: &str,
            headers: &[(&str, &str)],
            body: &str,
        ) {
            self.calls.lock().unwrap().push(Call {
                method,
                url: url.to_owned(),
                token: token.to_owned(),
                headers: headers
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                    .collect(),
                body: body.to_owned(),
            });
        }

        fn reply(answer: &Answer) -> Result<Response, String> {
            match answer {
                Some((status, body)) => Ok(Response::new(*status, body.clone())),
                None => Err("the connection was reset".into()),
            }
        }
    }

    impl Transport for Github {
        fn get(&self, _: &str, _: &str) -> Result<Response, String> {
            Err("a GitHub call must send the GitHub headers".into())
        }

        fn get_with_headers(
            &self,
            url: &str,
            token: &str,
            headers: &[(&str, &str)],
        ) -> Result<Response, String> {
            let posted = self.calls().iter().any(|c| c.method == "POST");
            self.record("GET", url, token, headers, "");
            let later = self.later.iter().filter(|_| posted);
            let (_, answer) = later
                .chain(self.gets.iter())
                .find(|(part, _)| url.contains(part.as_str()))
                .ok_or_else(|| format!("no answer for {url}"))?;
            let r = Self::reply(answer)?;
            Ok(self
                .headers
                .iter()
                .filter(|(part, _, _)| url.ends_with(part.as_str()))
                .fold(r, |r, (_, n, v)| r.with_header(n, v)))
        }

        fn post_json_with_headers(
            &self,
            url: &str,
            token: &str,
            body: &str,
            headers: &[(&str, &str)],
        ) -> Result<Response, String> {
            self.record("POST", url, token, headers, body);
            let mut posts = self.posts.lock().unwrap();
            let i = posts
                .iter()
                .position(|(part, _)| url.contains(part.as_str()) || body.contains(part.as_str()))
                .ok_or_else(|| format!("no answer for a POST to {url}"))?;
            // The last answer for a part stays, so a read can be repeated.
            let same = posts.iter().filter(|(p, _)| *p == posts[i].0).count();
            let answer = if same > 1 {
                posts.remove(i).1
            } else {
                posts[i].1.clone()
            };
            Self::reply(&answer)
        }
    }

    pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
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

    /// A repository with a pull request: the merge base, an older head and
    /// the head. The database has a signed-in account with its token.
    pub(crate) struct World {
        pub(crate) _dir: tempfile::TempDir,
        pub(crate) db: PathBuf,
        pub(crate) store: KeyringStore,
        pub(crate) open: OpenComparison,
        pub(crate) old: String,
        pub(crate) target: String,
    }

    pub(crate) fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("repo");
        std::fs::create_dir(&p).unwrap();
        git(&p, &["init", "-q", "-b", "main"]);
        let a: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        std::fs::write(p.join("a.rs"), &a).unwrap();
        std::fs::write(p.join("b.rs"), "one\ntwo\nthree\nfour\n").unwrap();
        std::fs::create_dir(p.join("src")).unwrap();
        std::fs::write(p.join("src/a.rs"), &a).unwrap();
        std::fs::write(p.join("src/b.rs"), "one\ntwo\nthree\nfour\n").unwrap();
        git(&p, &["add", "."]);
        git(&p, &["commit", "-q", "-m", "root"]);
        let root = git(&p, &["rev-parse", "HEAD"]);
        git(&p, &["checkout", "-q", "-b", "topic"]);
        std::fs::write(p.join("src/a.rs"), format!("{a}line 21\n")).unwrap();
        git(&p, &["add", "."]);
        git(&p, &["commit", "-q", "-m", "old head"]);
        let old = git(&p, &["rev-parse", "HEAD"]);
        // The new head adds a line at the top: the old lines move down by one.
        std::fs::write(p.join("src/a.rs"), format!("new top\n{a}line 21\n")).unwrap();
        git(&p, &["add", "."]);
        git(&p, &["commit", "-q", "-m", "head"]);
        let head = git(&p, &["rev-parse", "HEAD"]);
        git(&p, &["checkout", "-q", "main"]);
        std::fs::write(p.join("m.txt"), "main\n").unwrap();
        git(&p, &["add", "."]);
        git(&p, &["commit", "-q", "-m", "main"]);
        let target = git(&p, &["rev-parse", "HEAD"]);
        let db = dir.path().join("diffy.db");
        let s = store();
        signed_in(&db, &s);
        World {
            _dir: dir,
            db,
            store: s,
            open: OpenComparison {
                root: p,
                base: root,
                head,
                renamed_from: HashMap::new(),
            },
            old,
            target,
        }
    }

    pub(crate) fn pr() -> PullRequestRef {
        PullRequestRef {
            url: "https://github.com".into(),
            project: "Octo-Org/App".into(),
            number: 5,
        }
    }

    pub(crate) fn pull(w: &World) -> String {
        format!(
            r#"{{"number":5,"head":{{"sha":"{}"}},"base":{{"sha":"{}"}}}}"#,
            w.open.head, w.target
        )
    }

    /// The fixture comments with the commits of the world: the head for the
    /// current comments, the older head for the original ones.
    pub(crate) fn comments(w: &World) -> String {
        COMMENTS
            .replace(&"a".repeat(40), &w.open.head)
            .replace(&"0".repeat(40), &w.old)
    }

    /// GitHub with the pull request, its comments and its threads.
    pub(crate) fn github(w: &World, more_posts: &[(&str, Answer)]) -> Github {
        let pull = pull(w);
        let comments = comments(w);
        let mut posts: Vec<(&str, Answer)> = more_posts.to_vec();
        posts.push(("Y3Vyc29yOnYyOpK0", Some((200, PAGE_2.into()))));
        posts.push(("reviewThreads", Some((200, PAGE_1.into()))));
        Github::new(
            &[
                ("/repos/octo-org/app/pulls/5/comments", 200, &comments),
                ("/repos/octo-org/app/pulls/5", 200, &pull),
            ],
            &posts,
        )
    }

    pub(crate) fn load(w: &World, g: &Github) -> Result<(DiscussionsDto, LastRead), String> {
        load_in(&w.db, &w.open, &pr(), g, &w.store, &Endpoints::production())
    }

    fn find<'a>(d: &'a DiscussionsDto, id: &str) -> &'a DiscussionDto {
        d.discussions.iter().find(|x| x.id == id).unwrap()
    }

    #[test]
    fn the_reads_use_the_selected_accounts_token() {
        let w = world();
        let g = github(&w, &[]);
        let (d, last) = load(&w, &g).unwrap();
        assert_eq!(d.account, "octocat");
        assert_eq!(d.target, "github.com/octo-org/app #5");
        assert!(!d.comments_capped && !d.threads_capped);
        assert_eq!(d.discussions.len(), 6, "seven comments, one is a reply");
        let calls = g.calls();
        let methods: Vec<(&str, &str)> = calls.iter().map(|c| (c.method, c.url.as_str())).collect();
        assert_eq!(
            methods,
            [
                ("GET", "https://api.github.com/repos/octo-org/app/pulls/5"),
                (
                    "GET",
                    "https://api.github.com/repos/octo-org/app/pulls/5/comments?per_page=100&page=1"
                ),
                ("POST", "https://api.github.com/graphql"),
                ("POST", "https://api.github.com/graphql"),
            ]
        );
        let query: serde_json::Value = serde_json::from_str(&calls[2].body).unwrap();
        assert_eq!(query["variables"]["owner"], "octo-org");
        assert_eq!(query["variables"]["number"], 5);
        for c in &calls {
            assert_eq!(c.token, TOKEN);
            assert!(
                c.headers
                    .contains(&("Accept".into(), "application/vnd.github+json".into())),
                "{c:?}"
            );
            assert!(
                c.headers
                    .contains(&("X-GitHub-Api-Version".into(), "2022-11-28".into())),
                "{c:?}"
            );
        }
        assert_eq!((last.project.as_str(), last.number), ("octo-org/app", 5));
        assert_eq!(
            last.entries["PRRC_kwDOAroot10"].thread_id.as_deref(),
            Some("PRRT_kwDOAthread10")
        );
        assert_eq!(last.entries["PRRC_kwDOAroot10"].root_rest_id, 10);
        assert_eq!(
            last.entries["PRRC_kwDOAroot10"].where_text,
            "src/a.rs lines 10 to 12"
        );
    }

    #[test]
    fn no_account_sends_nothing() {
        let w = world();
        let conn = diffy_storage::open(&w.db).unwrap();
        github_accounts::delete(&conn, 583231).unwrap();
        let g = github(&w, &[]);
        let e = load(&w, &g).unwrap_err();
        assert!(e.contains("sign in to GitHub"), "{e}");
        assert!(g.calls().is_empty(), "{:?}", g.calls());
    }

    #[test]
    fn a_401_marks_the_account_signed_out() {
        let w = world();
        let g = github(&w, &[("reviewThreads", Some((401, "{}".into())))]);
        let e = load(&w, &g).unwrap_err();
        assert!(
            e.contains("401") && e.contains("sign in to GitHub again"),
            "{e}"
        );
        let a = github_accounts::get(&diffy_storage::open(&w.db).unwrap(), 583231)
            .unwrap()
            .unwrap();
        assert!(!a.signed_in);
    }

    #[test]
    fn threads_are_placed_on_the_open_comparison() {
        let w = world();
        let (d, _) = load(&w, &github(&w, &[])).unwrap();
        // At the open head, on the head side: at its lines.
        let root = find(&d, "PRRC_kwDOAroot10");
        assert_eq!(
            (root.placement, root.side, root.start_line, root.end_line),
            ("lines", Some("head"), Some(10), Some(12))
        );
        assert_eq!(root.comments.len(), 2);
        assert!(root.can_reply && root.can_resolve && !root.can_reopen);
        // On the base side: at the lines of the merge base.
        let left = find(&d, "PRRC_kwDOAleft20");
        assert_eq!(
            (left.placement, left.side, left.start_line, left.resolved),
            ("lines", Some("base"), Some(3), true)
        );
        // On the whole file: the file is not in the comparison, so it is listed.
        let file = find(&d, "PRRC_kwDOAfile30");
        assert_eq!(file.placement, "listed");
        assert!(file.reason.as_deref().unwrap().contains("not in commit"));
        // Outdated: listed with its original line and commit.
        let old = find(&d, "PRRC_kwDOAold40");
        assert_eq!(old.placement, "listed");
        let why = old.reason.as_deref().unwrap();
        assert!(
            why.starts_with("outdated on GitHub: it was at line 7 of commit "),
            "{why}"
        );
        assert!(why.contains(&w.old[..12]), "{why}");
        // A thread that GraphQL did not list has no action.
        let new = find(&d, "PRRC_kwDOAnew60");
        assert!(!new.state_known && !new.can_reply && !new.can_resolve);
        // A file thread on a file of the comparison is on its file.
        let mut g = github(&w, &[]);
        g.gets[0].1 = Some((200, comments(&w).replace("docs/readme.md", "src/a.rs")));
        let (d, _) = load(&w, &g).unwrap();
        let file = find(&d, "PRRC_kwDOAfile30");
        assert_eq!((file.placement, file.start_line), ("file", None));
    }

    #[test]
    fn a_thread_on_an_older_head_moves_to_the_open_head() {
        let w = world();
        let mut g = github(&w, &[]);
        // The root comment was made on the older head, at lines 10 to 12.
        let json = comments(&w).replacen(
            &format!(r#""commit_id": "{}""#, w.open.head),
            &format!(r#""commit_id": "{}""#, w.old),
            1,
        );
        g.gets[0].1 = Some((200, json.clone()));
        let (d, _) = load(&w, &g).unwrap();
        let root = find(&d, "PRRC_kwDOAroot10");
        assert_eq!(
            (root.placement, root.start_line, root.end_line, root.moved),
            ("lines", Some(11), Some(13), true)
        );
        // A commit that the repository does not have is listed with the reason.
        let gone = "9".repeat(40);
        let json = json.replacen(&w.old, &gone, 1);
        g.gets[0].1 = Some((200, json));
        let (d, _) = load(&w, &g).unwrap();
        let root = find(&d, "PRRC_kwDOAroot10");
        assert_eq!(root.placement, "listed");
        assert!(
            root.reason
                .as_deref()
                .unwrap()
                .contains("not in the open repository")
        );
        assert_eq!((root.start_line, root.end_line), (Some(10), Some(12)));
    }

    #[test]
    fn the_dto_has_no_token_and_no_rest_id() {
        let w = world();
        let (d, _) = load(&w, &github(&w, &[])).unwrap();
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains(TOKEN));
        assert!(!json.contains("PRRT_"), "no thread ID: {json}");
        assert!(
            !json.contains("rest_id") && !json.contains("\"10\""),
            "{json}"
        );
        // Comment text is given as it is, for the page to show as text.
        assert!(json.contains("Why <b>this</b>?"));
    }

    #[test]
    fn the_github_read_refuses_a_onedev_url() {
        let w = world();
        let g = github(&w, &[]);
        let mut input = pr();
        input.url = "https://onedev.example".into();
        let e = load_in(
            &w.db,
            &w.open,
            &input,
            &g,
            &w.store,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert_eq!(e, ONLY_GITHUB);
        assert!(g.calls().is_empty());
        input = pr();
        input.project = "o".into();
        assert!(
            load_in(
                &w.db,
                &w.open,
                &input,
                &g,
                &w.store,
                &Endpoints::production()
            )
            .is_err()
        );
        assert!(g.calls().is_empty());
    }

    #[test]
    fn another_comparison_than_the_pull_requests_reads_no_discussion() {
        let w = world();
        let g = github(&w, &[]);
        let mut open = w.open.clone();
        open.head = w.old.clone();
        let e = load_in(&w.db, &open, &pr(), &g, &w.store, &Endpoints::production()).unwrap_err();
        assert!(e.contains("not the comparison of pull request #5"), "{e}");
        assert_eq!(g.calls().len(), 1, "only the pull request was read");
    }

    #[test]
    fn a_graphql_error_or_a_lost_answer_is_a_plain_message_without_the_token() {
        let w = world();
        let echo = format!(r#"{{"errors":[{{"type":"X","message":"bad {TOKEN}"}}]}}"#);
        for (answer, want) in [
            (
                Some((200, include_str!("../../../crates/diffy-providers/tests/fixtures/github/graphql-rate-limited.json").to_owned())),
                "rate limit",
            ),
            (
                Some((200, r#"{"errors":[{"type":"X","message":"Field is wrong"}]}"#.to_owned())),
                "GitHub refused the query: Field is wrong",
            ),
            (Some((200, echo)), "GitHub refused the query"),
            (Some((200, "{}".to_owned())), "not what Diffy can read"),
            (Some((502, String::new())), "could not be reached"),
            (None, "could not be reached"),
            (Some((403, r#"{"message":"API rate limit exceeded"}"#.to_owned())), "rate limit"),
        ] {
            signed_in(&w.db, &w.store);
            let g = github(&w, &[("reviewThreads", answer)]);
            let e = load(&w, &g).unwrap_err();
            assert!(e.contains(want), "{want}: {e}");
            assert!(!e.contains(TOKEN) && !e.contains("gho_fake"), "{e}");
        }
        // A comments page that is not a list. The 403 above blocked the
        // account (the rate gate), so this reads with a new database.
        let w = world();
        let mut g = github(&w, &[]);
        g.gets[0].1 = Some((200, "{}".into()));
        assert!(
            load(&w, &g)
                .unwrap_err()
                .contains("not what Diffy can read")
        );
    }

    #[test]
    fn a_missing_token_reads_nothing() {
        let w = world();
        w.store.delete(&CredentialKey::github(583231)).unwrap();
        let g = github(&w, &[]);
        assert!(load(&w, &g).unwrap_err().contains("no token"));
        assert!(g.calls().is_empty(), "{:?}", g.calls());
    }

    fn reply(id: &str, text: &str) -> ReplyInput {
        ReplyInput {
            pull_request: pr(),
            id: id.into(),
            text: text.into(),
        }
    }

    fn resolve(id: &str, resolved: bool) -> ResolveInput {
        ResolveInput {
            pull_request: pr(),
            id: id.into(),
            resolved,
        }
    }

    const ROOT: &str = "PRRC_kwDOAroot10";
    const REPLIES: &str = "/pulls/5/comments/10/replies";

    fn node(id: &str, resolved: bool, repo: &str, number: u64) -> String {
        format!(
            r#"{{"data":{{"node":{{"id":"{id}","isResolved":{resolved},"viewerCanResolve":{},"viewerCanUnresolve":{resolved},"pullRequest":{{"number":{number},"repository":{{"nameWithOwner":"{repo}"}}}}}}}}}}"#,
            !resolved
        )
    }

    fn mutation(resolved: bool) -> String {
        let name = if resolved {
            "resolveReviewThread"
        } else {
            "unresolveReviewThread"
        };
        format!(
            r#"{{"data":{{"{name}":{{"thread":{{"id":"PRRT_kwDOAthread10","isResolved":{resolved}}}}}}}}}"#
        )
    }

    /// A world, its last read, and a GitHub that answers `posts` first.
    fn read_then(posts: &[(&str, Answer)]) -> (World, LastRead, Github) {
        let w = world();
        let (_, last) = load(&w, &github(&w, &[])).unwrap();
        let g = github(&w, posts);
        (w, last, g)
    }

    fn posts(g: &Github, part: &str) -> Vec<Call> {
        g.calls()
            .into_iter()
            .filter(|c| c.method == "POST" && (c.url.contains(part) || c.body.contains(part)))
            .collect()
    }

    fn send_reply(
        w: &World,
        last: &LastRead,
        g: &Github,
        input: &ReplyInput,
    ) -> Result<WriteDto, String> {
        reply_in(
            &w.db,
            Some(last),
            &w.open,
            input,
            g,
            &w.store,
            &Endpoints::production(),
        )
    }

    fn send_resolve(
        w: &World,
        last: &LastRead,
        g: &Github,
        input: &ResolveInput,
    ) -> Result<WriteDto, String> {
        set_resolved_in(
            &w.db,
            Some(last),
            &w.open,
            input,
            g,
            &w.store,
            &Endpoints::production(),
        )
    }

    #[test]
    fn a_reply_posts_once_to_the_first_comments_replies_endpoint() {
        let (w, last, g) = read_then(&[(REPLIES, Some((201, r#"{"id":99}"#.into())))]);
        let done = send_reply(&w, &last, &g, &reply(ROOT, "Fixed in the next commit.")).unwrap();
        assert_eq!(done.outcome, "done");
        assert_eq!(
            done.message,
            "Replied as octocat on github.com/octo-org/app #5, src/a.rs lines 10 to 12."
        );
        let sent = posts(&g, REPLIES);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].url,
            "https://api.github.com/repos/octo-org/app/pulls/5/comments/10/replies"
        );
        assert_eq!(sent[0].token, TOKEN);
        let body: serde_json::Value = serde_json::from_str(&sent[0].body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"body": "Fixed in the next commit."})
        );
        assert!(
            sent[0]
                .headers
                .contains(&("Accept".into(), "application/vnd.github+json".into()))
        );
        // Nothing else was read or sent.
        assert_eq!(g.calls().len(), 1);
    }

    #[test]
    fn an_unknown_thread_id_sends_nothing() {
        let (w, last, g) = read_then(&[(REPLIES, Some((201, "{}".into())))]);
        for id in ["PRRC_other", "PRRT_kwDOAthread10", "10", ""] {
            let e = send_reply(&w, &last, &g, &reply(id, "hi")).unwrap_err();
            assert!(e.contains("refresh the discussions"), "{e}");
            let e = send_resolve(&w, &last, &g, &resolve(id, true)).unwrap_err();
            assert!(e.contains("refresh the discussions"), "{e}");
        }
        // No last read, a last read of another pull request or another account.
        let e = reply_in(
            &w.db,
            None,
            &w.open,
            &reply(ROOT, "hi"),
            &g,
            &w.store,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.contains("refresh the discussions"), "{e}");
        let mut other = last.clone();
        other.number = 6;
        assert!(send_reply(&w, &other, &g, &reply(ROOT, "hi")).is_err());
        let mut other = last.clone();
        other.user_id = 2;
        assert!(send_reply(&w, &other, &g, &reply(ROOT, "hi")).is_err());
        let mut input = reply(ROOT, "hi");
        input.pull_request.url = "https://onedev.example".into();
        assert!(send_reply(&w, &last, &g, &input).is_err());
        assert!(g.calls().is_empty(), "{:?}", g.calls());
    }

    #[test]
    fn no_viewer_can_reply_sends_nothing() {
        let (w, last, g) = read_then(&[]);
        let e = send_reply(&w, &last, &g, &reply("PRRC_kwDOAfile30", "hi")).unwrap_err();
        assert!(e.contains("GitHub does not let octocat reply"), "{e}");
        // A thread that GraphQL did not list has no action.
        let e = send_reply(&w, &last, &g, &reply("PRRC_kwDOAnew60", "hi")).unwrap_err();
        assert!(e.contains("does not let octocat reply"), "{e}");
        let e = send_resolve(&w, &last, &g, &resolve("PRRC_kwDOAnew60", true)).unwrap_err();
        assert!(e.contains("does not let octocat resolve"), "{e}");
        let e = send_resolve(&w, &last, &g, &resolve(ROOT, false)).unwrap_err();
        assert!(e.contains("does not let octocat reopen"), "{e}");
        assert!(g.calls().is_empty());
    }

    #[test]
    fn an_empty_or_too_long_reply_sends_nothing() {
        let (w, last, g) = read_then(&[]);
        for text in [
            " ".to_owned(),
            "x".repeat(65_537),
            "a <!-- diffy:f=1 a=r1 -->".to_owned(),
        ] {
            assert!(send_reply(&w, &last, &g, &reply(ROOT, &text)).is_err());
        }
        assert!(g.calls().is_empty());
    }

    #[test]
    fn a_lost_reply_is_confirmed_by_a_read_and_never_resent() {
        // The answer is lost, and the read shows the reply: confirmed.
        let w = world();
        let (_, last) = load(&w, &github(&w, &[])).unwrap();
        let posted = comments(&w).replacen(
            "[",
            r#"[{"id": 99, "node_id": "PRRC_new", "path": "src/a.rs", "commit_id": "h", "line": 12, "in_reply_to_id": 10, "user": {"login": "octocat"}, "body": "Done."},"#,
            1,
        );
        let mut g = github(&w, &[(REPLIES, None)]);
        g.gets[0].1 = Some((200, posted));
        let r = send_reply(&w, &last, &g, &reply(ROOT, "Done.")).unwrap();
        assert_eq!(r.outcome, "confirmed");
        assert!(
            r.message.contains("a read shows the reply"),
            "{}",
            r.message
        );
        assert_eq!(posts(&g, REPLIES).len(), 1, "sent once");
        // The answer is lost, and the read does not show it: an error, and
        // nothing is sent again.
        for lost in [None, Some((502, String::new()))] {
            let g = github(&w, &[(REPLIES, lost)]);
            let e = send_reply(&w, &last, &g, &reply(ROOT, "Done.")).unwrap_err();
            assert!(e.contains("did not send it again"), "{e}");
            assert_eq!(posts(&g, REPLIES).len(), 1);
            assert!(
                g.calls()
                    .iter()
                    .any(|c| c.method == "GET" && c.url.contains("/comments?"))
            );
        }
        // The check read fails too.
        let mut g = github(&w, &[(REPLIES, None)]);
        g.gets[0].1 = Some((500, String::new()));
        let e = send_reply(&w, &last, &g, &reply(ROOT, "Done.")).unwrap_err();
        assert!(e.contains("check the pull request on GitHub"), "{e}");
        assert_eq!(posts(&g, REPLIES).len(), 1);
    }

    #[test]
    fn a_rate_limited_reply_blocks_the_next_write_and_sends_nothing() {
        let (w, last, g) = read_then(&[(
            REPLIES,
            Some((
                429,
                r#"{"message":"You have exceeded a secondary rate limit."}"#.into(),
            )),
        )]);
        let e = send_reply(&w, &last, &g, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("rate limit"), "{e}");
        // The account is blocked now: the next reply sends nothing.
        let again = github(&w, &[(REPLIES, Some((201, r#"{"id":99}"#.into())))]);
        let e = send_reply(&w, &last, &again, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("try again in 1 minute"), "{e}");
        assert!(again.calls().is_empty(), "no request while blocked");
    }

    #[test]
    fn a_refused_reply_says_why_and_a_401_signs_out() {
        let (w, last, g) = read_then(&[(
            REPLIES,
            Some((422, r#"{"message":"Validation Failed"}"#.into())),
        )]);
        let e = send_reply(&w, &last, &g, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("422"), "{e}");
        let g = github(&w, &[(REPLIES, Some((401, "{}".into())))]);
        let e = send_reply(&w, &last, &g, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("401"), "{e}");
        let a = github_accounts::get(&diffy_storage::open(&w.db).unwrap(), 583231)
            .unwrap()
            .unwrap();
        assert!(!a.signed_in);
        assert_eq!(posts(&g, REPLIES).len(), 1);
    }

    #[test]
    fn resolve_reads_first_and_an_already_resolved_thread_sends_nothing() {
        let (w, last, g) = read_then(&[
            (
                "node(id",
                Some((200, node("PRRT_kwDOAthread10", false, "Octo-Org/App", 5))),
            ),
            ("resolveReviewThread", Some((200, mutation(true)))),
        ]);
        let r = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap();
        assert_eq!(r.outcome, "done");
        assert_eq!(
            r.message,
            "Resolved as octocat on github.com/octo-org/app #5, src/a.rs lines 10 to 12."
        );
        let sent = posts(&g, "graphql");
        assert_eq!(sent.len(), 2);
        assert!(sent[0].body.contains("node(id"), "the read comes first");
        assert!(sent[1].body.contains("resolveReviewThread"));
        // Already resolved on GitHub: nothing is sent.
        let g = github(
            &w,
            &[
                (
                    "node(id",
                    Some((200, node("PRRT_kwDOAthread10", true, "octo-org/app", 5))),
                ),
                ("resolveReviewThread", Some((200, mutation(true)))),
            ],
        );
        let r = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap();
        assert_eq!(r.outcome, "already");
        assert!(r.message.contains("already resolved"), "{}", r.message);
        assert_eq!(posts(&g, "ReviewThread(input").len(), 0);
        // Reopen a resolved thread.
        let g = github(
            &w,
            &[
                (
                    "node(id",
                    Some((200, node("PRRT_kwDOAthread20", true, "octo-org/app", 5))),
                ),
                ("unresolveReviewThread", Some((200, mutation(false)))),
            ],
        );
        let r = send_resolve(&w, &last, &g, &resolve("PRRC_kwDOAleft20", false)).unwrap();
        assert_eq!(r.outcome, "done");
        assert!(
            r.message.starts_with("Reopened as octocat"),
            "{}",
            r.message
        );
    }

    #[test]
    fn a_thread_of_another_pull_request_is_refused() {
        for answer in [
            node("PRRT_kwDOAthread10", false, "octo-org/app", 6),
            node("PRRT_kwDOAthread10", false, "octo-org/other", 5),
            node("PRRT_other", false, "octo-org/app", 5),
        ] {
            let (w, last, g) = read_then(&[
                ("node(id", Some((200, answer))),
                ("resolveReviewThread", Some((200, mutation(true)))),
            ]);
            let e = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap_err();
            assert!(e.contains("not in pull request #5"), "{e}");
            assert_eq!(posts(&g, "ReviewThread(input").len(), 0);
        }
    }

    #[test]
    fn the_mutation_takes_the_thread_id_as_a_variable() {
        let (w, last, g) = read_then(&[
            (
                "node(id",
                Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
            ),
            ("resolveReviewThread", Some((200, mutation(true)))),
        ]);
        send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap();
        for c in posts(&g, "graphql") {
            let v: serde_json::Value = serde_json::from_str(&c.body).unwrap();
            assert_eq!(v["variables"]["id"], "PRRT_kwDOAthread10");
            assert!(!v["query"].as_str().unwrap().contains("PRRT_"));
        }
    }

    #[test]
    fn a_lost_mutation_is_confirmed_by_a_node_read() {
        // The answer is lost, and a second read shows the thread resolved.
        let (w, last, g) = read_then(&[
            (
                "node(id",
                Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
            ),
            (
                "node(id",
                Some((200, node("PRRT_kwDOAthread10", true, "octo-org/app", 5))),
            ),
            ("resolveReviewThread", None),
        ]);
        let r = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap();
        assert_eq!(r.outcome, "confirmed");
        assert_eq!(posts(&g, "resolveReviewThread").len(), 1);
        assert_eq!(posts(&g, "node(id").len(), 2);
        // The read shows no change: an error, and nothing is sent again.
        let g = github(
            &w,
            &[
                (
                    "node(id",
                    Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
                ),
                ("resolveReviewThread", Some((503, String::new()))),
            ],
        );
        let e = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap_err();
        assert!(e.contains("did not send it again"), "{e}");
        assert_eq!(posts(&g, "resolveReviewThread").len(), 1);
        // The second read fails too.
        let g = github(
            &w,
            &[
                (
                    "node(id",
                    Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
                ),
                ("node(id", None),
                ("resolveReviewThread", None),
            ],
        );
        let e = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap_err();
        assert!(e.contains("check the pull request on GitHub"), "{e}");
        assert_eq!(posts(&g, "resolveReviewThread").len(), 1);
        // A GraphQL error on the mutation is an answer: it changed nothing.
        let g = github(
            &w,
            &[
                (
                    "node(id",
                    Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
                ),
                (
                    "resolveReviewThread",
                    Some((
                        200,
                        r#"{"errors":[{"type":"FORBIDDEN","message":"No"}]}"#.into(),
                    )),
                ),
            ],
        );
        let e = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap_err();
        assert!(e.contains("403") || e.contains("refused"), "{e}");
        // A failed first read sends no mutation.
        let g = github(
            &w,
            &[
                ("node(id", None),
                ("resolveReviewThread", Some((200, mutation(true)))),
            ],
        );
        assert!(send_resolve(&w, &last, &g, &resolve(ROOT, true)).is_err());
        assert_eq!(posts(&g, "resolveReviewThread").len(), 0);
    }

    #[test]
    fn a_second_action_on_a_thread_waits() {
        let (w, last, g) = read_then(&[
            (REPLIES, Some((201, "{}".into()))),
            (
                "node(id",
                Some((200, node("PRRT_kwDOAthread10", false, "octo-org/app", 5))),
            ),
            ("resolveReviewThread", Some((200, mutation(true)))),
        ]);
        let key = |id: &str| running_key(&w.db, "octo-org/app", 5, id);
        let running = Running::take(&key(ROOT)).unwrap();
        let e = send_reply(&w, &last, &g, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("wait"), "{e}");
        let e = send_resolve(&w, &last, &g, &resolve(ROOT, true)).unwrap_err();
        assert!(e.contains("wait"), "{e}");
        assert!(g.calls().is_empty());
        // Another thread is not held.
        assert!(Running::take(&key("PRRC_kwDOAleft20")).is_some());
        drop(running);
        assert_eq!(
            send_reply(&w, &last, &g, &reply(ROOT, "x"))
                .unwrap()
                .outcome,
            "done"
        );
        // The guard is free again after the action.
        assert!(Running::take(&key(ROOT)).is_some());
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

    #[test]
    fn an_identical_earlier_reply_does_not_confirm_a_lost_reply() {
        // octocat said "Done." before the last read. Today's "Done." is lost:
        // the read shows only the old one, so nothing is confirmed.
        let w = world();
        let earlier = comments(&w).replacen(
            "[",
            r#"[{"id": 12, "node_id": "PRRC_old", "path": "src/a.rs", "commit_id": "h", "line": 12, "in_reply_to_id": 10, "user": {"login": "octocat"}, "body": "Done."},"#,
            1,
        );
        let mut g = github(&w, &[]);
        g.gets[0].1 = Some((200, earlier.clone()));
        let (_, last) = load(&w, &g).unwrap();
        let mut g = github(&w, &[(REPLIES, None)]);
        g.gets[0].1 = Some((200, earlier));
        let e = send_reply(&w, &last, &g, &reply(ROOT, "Done.")).unwrap_err();
        assert!(e.contains("did not send it again"), "{e}");
        assert_eq!(posts(&g, REPLIES).len(), 1);
    }

    #[test]
    fn a_write_after_the_comparison_changed_is_refused() {
        let (w, last, g) = read_then(&[(REPLIES, Some((201, "{}".into())))]);
        let mut moved = last.clone();
        moved.head = w.old.clone();
        let e = send_reply(&w, &moved, &g, &reply(ROOT, "x")).unwrap_err();
        assert!(e.contains("refresh the discussions"), "{e}");
        let mut moved = last.clone();
        moved.base = w.old.clone();
        assert!(send_resolve(&w, &moved, &g, &resolve(ROOT, true)).is_err());
        assert!(g.calls().is_empty(), "{:?}", g.calls());
        // The same comparison is accepted.
        assert_eq!(
            send_reply(&w, &last, &g, &reply(ROOT, "x"))
                .unwrap()
                .outcome,
            "done"
        );
    }

    #[test]
    fn only_the_newest_of_two_overlapping_reads_is_kept() {
        let (w, last, g) = read_then(&[(REPLIES, Some((201, "{}".into())))]);
        // The older read is of the comparison before a new commit.
        let mut stale = last.clone();
        stale.head = w.old.clone();
        let kept = Discussions::default();
        // A first read finishes and is kept.
        let first = kept.start();
        assert!(kept.finish(first, last.clone()));
        assert_eq!(kept.last(), Some(last.clone()));
        let older = kept.start();
        let newer = kept.start();
        // A read that starts drops the kept read, so a write while it runs
        // is refused.
        assert_eq!(kept.last(), None);
        let e = reply_in(
            &w.db,
            kept.last().as_ref(),
            &w.open,
            &reply(ROOT, "x"),
            &g,
            &w.store,
            &Endpoints::production(),
        )
        .unwrap_err();
        assert!(e.contains("refresh the discussions"), "{e}");
        // The newer read finishes first, and the older read finishes last.
        assert!(kept.finish(newer, last.clone()));
        assert!(!kept.finish(older, stale));
        assert_eq!(kept.last(), Some(last));
        // A write still works against the newer read.
        let r = reply_in(
            &w.db,
            kept.last().as_ref(),
            &w.open,
            &reply(ROOT, "x"),
            &g,
            &w.store,
            &Endpoints::production(),
        )
        .unwrap();
        assert_eq!(r.outcome, "done");
        assert_eq!(posts(&g, REPLIES).len(), 1);
    }

    #[test]
    fn an_older_read_is_not_kept_after_a_newer_read_failed() {
        let (_, last, _) = read_then(&[]);
        let kept = Discussions::default();
        let older = kept.start();
        // The newer read starts and fails, so it keeps nothing.
        let _newer = kept.start();
        assert!(!kept.finish(older, last));
        assert_eq!(kept.last(), None);
    }

    #[test]
    fn another_2xx_to_a_reply_is_done() {
        let (w, last, g) = read_then(&[(REPLIES, Some((202, String::new())))]);
        let r = send_reply(&w, &last, &g, &reply(ROOT, "x")).unwrap();
        assert_eq!(r.outcome, "done");
        assert_eq!(posts(&g, REPLIES).len(), 1);
    }

    #[test]
    fn a_base_side_thread_on_a_renamed_file_uses_the_old_path() {
        let mut w = world();
        let mut g = github(&w, &[]);
        g.gets[0].1 = Some((200, comments(&w).replace("src/b.rs", "src/bb.rs")));
        // Without the rename the base has no such path, and the reason says so.
        let (d, _) = load(&w, &g).unwrap();
        let left = find(&d, "PRRC_kwDOAleft20");
        assert_eq!(left.placement, "listed");
        assert_eq!(
            left.reason.as_deref(),
            Some("the base side of this comparison has no file under this path")
        );
        w.open
            .renamed_from
            .insert("src/bb.rs".into(), "src/b.rs".into());
        let (d, _) = load(&w, &g).unwrap();
        let left = find(&d, "PRRC_kwDOAleft20");
        assert_eq!((left.placement, left.side), ("lines", Some("base")));
    }

    /// The OneDev read of discussions (O-03, #149).
    mod onedev {
        use super::{git, *};
        use crate::remote::AddInstance;
        use diffy_providers::transport::Response;
        use std::cell::RefCell;

        /// OneDev as a script: the pull request #5 of `team/app` has the ID
        /// 75. Each GET is recorded with its token.
        struct Server {
            head: String,
            target: String,
            comments: String,
            replies: Vec<(u64, String)>,
            status: u16,
            gets: RefCell<Vec<(String, String)>>,
        }

        impl Transport for Server {
            fn get(&self, url: &str, token: &str) -> Result<Response, String> {
                self.gets.borrow_mut().push((url.into(), token.into()));
                let body = if url.ends_with("/server/version") {
                    "\"17.2.4\"".to_owned()
                } else if url.ends_with("/users/me") {
                    r#"{"id":1,"name":"ada"}"#.to_owned()
                } else if url.contains("~api/pulls?query=") {
                    r#"[{"id":75,"number":5,"status":"OPEN","title":"T","targetProjectId":8}]"#
                        .to_owned()
                } else if url.ends_with("/pulls/75/updates") {
                    format!(
                        r#"[{{"id":1,"headCommitHash":"{}","targetHeadCommitHash":"{}"}}]"#,
                        self.head, self.target
                    )
                } else if url.ends_with("/pulls/75/code-comments") {
                    return Ok(Response::new(self.status, self.comments.clone()));
                } else if let Some((_, r)) = self
                    .replies
                    .iter()
                    .find(|(id, _)| url.ends_with(&format!("/code-comments/{id}/replies")))
                {
                    r.clone()
                } else {
                    return Err(format!("no answer for {url}"));
                };
                Ok(Response::new(200, body))
            }

            fn post_json(&self, url: &str, _: &str, _: &str) -> Result<Response, String> {
                Err(format!("a read must not POST: {url}"))
            }
        }

        /// A code comment of the #149 record shape.
        fn comment(id: u64, mark: &str, old: &str, new: &str, rows: (u32, u32)) -> String {
            format!(
                r#"{{"id":{id},"content":"Comment {id}.","userId":2,"resolved":false,"replyCount":1,
                "mark":{{"commitHash":"{mark}","path":"a.rs",
                  "range":{{"fromRow":{},"fromColumn":-1,"toRow":{},"toColumn":-1,"tabWidth":1}}}},
                "compareContext":{{"oldCommitHash":"{old}","newCommitHash":"{new}",
                  "whitespaceOption":"IGNORE_TRAILING","pullRequestId":75}}}}"#,
                rows.0, rows.1
            )
        }

        const REPLY: &str = r#"[{"id":26,"date":"2026-12-06T11:07:56.706+00:00","content":"A reply.","userId":1,"commentId":10}]"#;

        struct World {
            _repo: tempfile::TempDir,
            _data: tempfile::TempDir,
            db: PathBuf,
            store: KeyringStore,
            open: OpenComparison,
            target: String,
        }

        /// A repository: the root, a topic branch (the head) that changes
        /// only the trailing white space of line 2 of `a.rs`, and a main
        /// branch (the target). A saved OneDev server with the user `ada`.
        fn world() -> World {
            let repo = tempfile::tempdir().unwrap();
            let d = repo.path().to_path_buf();
            let d = d.as_path();
            git(d, &["init", "-q", "-b", "main"]);
            std::fs::write(d.join("a.rs"), "one\ntwo\nthree\nfour\n").unwrap();
            git(d, &["add", "."]);
            git(d, &["commit", "-q", "-m", "root"]);
            let root = git(d, &["rev-parse", "HEAD"]);
            git(d, &["checkout", "-q", "-b", "topic"]);
            std::fs::write(d.join("a.rs"), "one\ntwo  \nthree\nfour\n").unwrap();
            git(d, &["commit", "-q", "-am", "trailing"]);
            let head = git(d, &["rev-parse", "HEAD"]);
            git(d, &["checkout", "-q", "main"]);
            std::fs::write(d.join("m.txt"), "main\n").unwrap();
            git(d, &["add", "."]);
            git(d, &["commit", "-q", "-m", "main"]);
            let target = git(d, &["rev-parse", "HEAD"]);
            let data = tempfile::tempdir().unwrap();
            let db = data.path().join("diffy.db");
            let store = KeyringStore::with_store(keyring_core::mock::Store::new().unwrap());
            let w = World {
                _repo: repo,
                _data: data,
                db,
                store,
                open: OpenComparison {
                    root: d.to_path_buf(),
                    base: root,
                    head,
                    renamed_from: HashMap::new(),
                },
                target,
            };
            crate::remote::add_in(
                &w.db,
                &AddInstance {
                    url: "https://h.example".into(),
                    token: "tok-1".into(),
                    accept_plain_http: false,
                },
                &w.server("[]"),
                &w.store,
            )
            .unwrap();
            w
        }

        impl World {
            fn server(&self, comments: &str) -> Server {
                Server {
                    head: self.open.head.clone(),
                    target: self.target.clone(),
                    comments: comments.to_owned(),
                    replies: vec![(10, REPLY.to_owned())],
                    status: 200,
                    gets: RefCell::default(),
                }
            }

            fn load(&self, s: &Server) -> Result<DiscussionsDto, String> {
                load_onedev_in(&self.db, &self.open, &input(), s, &self.store)
            }
        }

        fn input() -> PullRequestRef {
            PullRequestRef {
                url: "https://h.example".into(),
                project: "team/app".into(),
                number: 5,
            }
        }

        #[test]
        fn a_comment_at_the_open_head_is_at_its_lines_with_its_reply() {
            let w = world();
            let (base, head) = (w.open.base.clone(), w.open.head.clone());
            let s = w.server(&format!("[{}]", comment(10, &head, &base, &head, (1, 2))));
            let d = w.load(&s).unwrap();
            assert_eq!(d.provider, "onedev");
            assert_eq!(d.account, "ada");
            assert_eq!(d.target, "https://h.example/team/app #5");
            assert_eq!((d.unreadable, d.comments_capped), (0, false));
            let x = &d.discussions[0];
            assert_eq!((x.placement, x.side), ("lines", Some("head")));
            assert_eq!((x.start_line, x.end_line), (Some(2), Some(3)));
            assert!(!x.moved);
            let bodies: Vec<_> = x.comments.iter().map(|c| c.body.as_str()).collect();
            assert_eq!(bodies, ["Comment 10.", "A reply."]);
            // No write is offered: Diffy has no OneDev discussion write.
            assert!(!x.can_reply && !x.can_resolve && !x.can_reopen);
            // Every request used the token of the server.
            assert!(s.gets.borrow().iter().all(|(_, t)| t == "tok-1"));
        }

        #[test]
        fn a_line_with_only_a_trailing_white_space_change_is_at_its_lines() {
            // OneDev compares with IGNORE_TRAILING, so its hunk has no change
            // at line 2, and the canonical diff has one. The placement uses
            // the lines of the file, not a hunk, so both sides place it.
            let w = world();
            let (base, head) = (w.open.base.clone(), w.open.head.clone());
            let list = format!(
                "[{},{}]",
                comment(10, &head, &base, &head, (1, 1)),
                comment(11, &base, &base, &head, (1, 1))
                    .replace(r#""replyCount":1"#, r#""replyCount":0"#)
            );
            let d = w.load(&w.server(&list)).unwrap();
            let at: Vec<_> = d
                .discussions
                .iter()
                .map(|x| (x.placement, x.side, x.start_line, x.end_line))
                .collect();
            assert_eq!(
                at,
                [
                    ("lines", Some("head"), Some(2), Some(2)),
                    ("lines", Some("base"), Some(2), Some(2)),
                ]
            );
        }

        #[test]
        fn a_base_side_comment_of_another_base_is_listed() {
            let w = world();
            let head = w.open.head.clone();
            let other = w.target.clone();
            let list = format!(
                "[{}]",
                comment(11, &other, &other, &head, (1, 1))
                    .replace(r#""replyCount":1"#, r#""replyCount":0"#)
            );
            let d = w.load(&w.server(&list)).unwrap();
            let x = &d.discussions[0];
            assert_eq!(x.placement, "listed");
            let short: String = other.chars().take(12).collect();
            assert_eq!(
                x.reason.as_deref(),
                Some(
                    format!("it is on the base side of a comparison with base {short}, which is not the open base")
                        .as_str()
                )
            );
        }

        #[test]
        fn a_base_side_comment_on_a_renamed_file_is_shown_under_the_new_path() {
            // OneDev puts the old path on a base-side mark (`BlobChange.getMark`,
            // v17.2.4). The open comparison knows the rename by the new path.
            let mut w = world();
            let d = w.open.root.clone();
            git(&d, &["checkout", "-q", "topic"]);
            git(&d, &["mv", "a.rs", "b.rs"]);
            git(&d, &["commit", "-q", "-m", "rename"]);
            w.open.head = git(&d, &["rev-parse", "HEAD"]);
            git(&d, &["checkout", "-q", "main"]);
            // A second entry names a.rs as the new path of another file, so a
            // lookup by the mark path would read the wrong base file.
            w.open.renamed_from = HashMap::from([
                ("b.rs".to_owned(), "a.rs".to_owned()),
                ("a.rs".to_owned(), "z.rs".to_owned()),
            ]);
            let (base, head) = (w.open.base.clone(), w.open.head.clone());
            let list = format!(
                "[{}]",
                comment(11, &base, &base, &head, (1, 1))
                    .replace(r#""replyCount":1"#, r#""replyCount":0"#)
            );
            let dto = w.load(&w.server(&list)).unwrap();
            let x = &dto.discussions[0];
            assert_eq!(x.path, "b.rs", "the page opens and marks the new path");
            assert_eq!(
                (x.placement, x.side, x.start_line),
                ("lines", Some("base"), Some(2))
            );
        }

        #[test]
        fn a_base_side_comment_of_an_older_head_on_the_open_base_is_at_its_lines() {
            // The author pushed after the comment, and the target did not
            // move: the old commit is still the open base.
            let w = world();
            let base = w.open.base.clone();
            let older = w.target.clone();
            let list = format!(
                "[{}]",
                comment(11, &base, &base, &older, (1, 1))
                    .replace(r#""replyCount":1"#, r#""replyCount":0"#)
            );
            let d = w.load(&w.server(&list)).unwrap();
            let x = &d.discussions[0];
            assert_eq!(
                (x.placement, x.side, x.start_line, x.end_line),
                ("lines", Some("base"), Some(2), Some(2))
            );
        }

        #[test]
        fn a_comment_that_cannot_be_mapped_is_counted() {
            let w = world();
            let head = w.open.head.clone();
            let list = format!(
                "[{}]",
                comment(
                    12,
                    "ffffffffffffffffffffffffffffffffffffffff",
                    &w.open.base,
                    &head,
                    (1, 1)
                )
                .replace(r#""replyCount":1"#, r#""replyCount":0"#)
            );
            let d = w.load(&w.server(&list)).unwrap();
            assert!(d.discussions.is_empty());
            assert_eq!(d.unreadable, 1);
        }

        #[test]
        fn another_comparison_reads_no_comment() {
            let mut w = world();
            let s = w.server("[]");
            w.open.head = w.open.base.clone();
            let e = w.load(&s).unwrap_err();
            assert!(e.contains("not the comparison of pull request #5"), "{e}");
            assert!(
                s.gets
                    .borrow()
                    .iter()
                    .all(|(u, _)| !u.contains("code-comments")),
                "nothing more is read"
            );
        }

        #[test]
        fn a_401_on_the_comments_signs_the_server_out() {
            let w = world();
            let mut s = w.server("");
            s.status = 401;
            let e = w.load(&s).unwrap_err();
            assert!(e.contains("401"), "{e}");
            assert!(!e.contains("tok-1"));
            let conn = connect(&w.db).unwrap();
            let known = diffy_storage::instances::list(&conn).unwrap();
            assert!(!known[0].signed_in);
        }

        #[test]
        fn a_server_that_was_not_added_gets_no_token() {
            let w = world();
            let s = w.server("[]");
            let mut other = input();
            other.url = "https://evil.example".into();
            let e = load_onedev_in(&w.db, &w.open, &other, &s, &w.store).unwrap_err();
            assert!(e.contains("not added"), "{e}");
            assert!(s.gets.borrow().is_empty());
        }

        #[test]
        fn a_github_address_is_not_read_as_onedev() {
            let w = world();
            let s = w.server("[]");
            let mut gh = input();
            gh.url = "https://github.com".into();
            assert!(load_onedev_in(&w.db, &w.open, &gh, &s, &w.store).is_err());
            assert!(s.gets.borrow().is_empty());
        }
    }
}
