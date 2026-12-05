//! The discussions of the open GitHub pull request (G-03).
//!
//! Rust reads the review comments (REST) and the review threads (GraphQL)
//! with the token of the selected GitHub account, places each thread on the
//! open comparison and gives the page a list. The token goes only to the
//! transport. The page gets no token and no REST ID: a write names a thread by
//! the `node_id` of its first comment, and Rust takes the IDs that the write
//! needs from its own last read.
//!
//! Only GitHub is read now. A OneDev reader comes with O-03 (#149).
//!
//! This module logs nothing, as `github.rs`.

use crate::github_pulls::{BAD_REPOSITORY, call_message, get_ok, holds_token, session};
use crate::remote::{PullRequestRef, connect, is_full_commit_id};
use crate::sessions::{Db, db_path};
use diffy_providers::Actions;
use diffy_providers::credentials::CredentialStore;
use diffy_providers::github::{GithubThread, threads};
use diffy_providers::github_auth::{Endpoints, api_headers};
use diffy_providers::github_pulls::{CallError, Repository, check_status, is_github};
use diffy_providers::github_threads::{AnswerError, ReadError, read_comments, read_threads};
use diffy_providers::transport::Transport;
use diffy_review::placement::{
    NoCommit, OpenPair, Placement, Position, ThreadSide, Unplaced, place,
};
use diffy_storage::github_accounts::{self, GithubAccount};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const ONLY_GITHUB: &str = "Diffy reads discussions only from GitHub pull requests for now";

/// The comparison that is open: the repository and its two commits.
#[derive(Clone, Debug)]
pub struct OpenComparison {
    pub root: PathBuf,
    pub base: String,
    pub head: String,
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
    /// The `node_id` of the first comment. A write names the thread by it.
    pub id: String,
    pub path: String,
    /// `lines`, `file` or `listed`.
    pub placement: &'static str,
    /// `base` or `head`, for `lines` only.
    pub side: Option<&'static str>,
    /// The first and the last line, 1-based: where the discussion is shown,
    /// or for a listed one, where GitHub says it was.
    pub start_line: Option<u32>,
    pub end_line: Option<u32>,
    /// Why a listed discussion has no lines here.
    pub reason: Option<String>,
    /// The lines were on another commit, and were moved to the open head.
    pub moved: bool,
    pub resolved: bool,
    pub outdated: bool,
    /// GitHub gave the state of the thread. When not, it has no action.
    pub state_known: bool,
    pub can_reply: bool,
    pub can_resolve: bool,
    pub can_reopen: bool,
    pub comments: Vec<CommentDto>,
}

/// The discussions of a pull request, with what a write names.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DiscussionsDto {
    /// The login of the account that read them, and that a write uses.
    pub account: String,
    /// The pull request, for example `github.com/octo-org/app #5`.
    pub target: String,
    /// Only the first 3,000 comments or threads were read.
    pub capped: bool,
    pub discussions: Vec<DiscussionDto>,
}

/// What a write needs of one thread. It stays in Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) thread_id: Option<String>,
    pub(crate) root_rest_id: u64,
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
    pub(crate) entries: HashMap<String, Entry>,
}

/// The last read, kept for the writes.
#[derive(Default)]
pub struct Discussions(pub Mutex<Option<LastRead>>);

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
    let r = transport
        .post_json_with_headers(&endpoints.graphql_url(), token, body, &api_headers())
        .map_err(|_| None)?;
    if r.status >= 500 {
        return Err(None);
    }
    if let Err(e) = check_status(r.status, &r.body) {
        if e == CallError::Unauthorized {
            let _ = github_accounts::set_status(conn, account.user_id, &account.login, false);
        }
        return Err(Some(call_message(e, account, holds_token(&r.body, token))));
    }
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
        Unplaced::LinesChanged => format!("the lines changed after commit {c}"),
        Unplaced::PastEnd => "the lines are past the end of the file".to_owned(),
        Unplaced::BaseOfAnotherCommit => {
            format!("it is on the base side of commit {c}, which is not the open head")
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

fn dto(t: &GithubThread, open: &OpenComparison, repo: Option<&diffy_git::Repo>) -> DiscussionDto {
    let d = &t.discussion;
    let side = match d.side {
        diffy_providers::Side::Base => ThreadSide::Base,
        diffy_providers::Side::Head => ThreadSide::Head,
    };
    let position = Position {
        path: &d.path,
        commit: &d.revision.head,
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
            Some(reason_text(why, &d.revision.head, original.map(|l| l.1))),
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
        let d = dto(t, open, repo.as_ref());
        let lines = d.start_line.zip(d.end_line);
        entries.insert(
            d.id.clone(),
            Entry {
                thread_id: t.thread_id.clone(),
                root_rest_id: t.root_rest_id,
                actions: t.discussion.actions,
                path: d.path.clone(),
                where_text: where_text(&d.path, lines),
            },
        );
        discussions.push(d);
    }
    Ok((
        DiscussionsDto {
            account: account.login.clone(),
            target: format!("github.com/{} #{}", repository.path(), input.number),
            capped: comments.capped || states.capped,
            discussions,
        },
        LastRead {
            project: repository.path(),
            number: input.number,
            user_id: account.user_id,
            entries,
        },
    ))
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
    tauri::async_runtime::spawn_blocking(move || {
        let open = open_comparison(&app)?;
        let store = diffy_remote::KeyringStore::native().map_err(|_| {
            "the credential store of this system is not available, so Diffy cannot read the GitHub token"
                .to_owned()
        })?;
        let (dto, last) = load_in(
            &path,
            &open,
            &input,
            &diffy_remote::UreqTransport::new(),
            &store,
            &Endpoints::production(),
        )?;
        if let Ok(mut kept) = app.state::<Discussions>().0.lock() {
            *kept = Some(last);
        }
        Ok(dto)
    })
    .await
    .map_err(|_| "the read of the discussions stopped".to_owned())?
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
            }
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
                Some((status, body)) => Ok(Response {
                    status: *status,
                    body: body.clone(),
                }),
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
            self.record("GET", url, token, headers, "");
            let (_, answer) = self
                .gets
                .iter()
                .find(|(part, _)| url.contains(part.as_str()))
                .ok_or_else(|| format!("no answer for {url}"))?;
            Self::reply(answer)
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
        assert!(!d.capped);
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
    fn a_onedev_url_is_refused_until_o03() {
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
        // A comments page that is not a list.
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
}
