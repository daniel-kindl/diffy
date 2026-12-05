//! GitHub review comments as neutral discussions (G-03).
//!
//! REST lists the review comments of a pull request. A reply has an
//! `in_reply_to_id` that points to the first comment of its thread.
//! GraphQL `pullRequest.reviewThreads` gives the state of each thread and what
//! the signed-in account may do with it. The first comment of a thread has a
//! `node_id` in REST and the same `id` in GraphQL, which links the two (Q48,
//! Q69). This module only maps JSON that was already read. It does no network
//! access. Source: <https://docs.github.com/en/rest/pulls/comments>.

use crate::{Actions, Comment, Discussion, Revision, Side};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Deserialize)]
struct User {
    login: String,
    #[serde(default)]
    id: Option<u64>,
}

/// One review comment of the REST API (the fields that Diffy uses).
#[derive(Debug, Deserialize)]
pub struct RestComment {
    pub id: u64,
    pub node_id: String,
    pub path: String,
    pub commit_id: String,
    #[serde(default)]
    pub original_commit_id: Option<String>,
    /// The line at the current head. `null` when the comment is outdated, and
    /// for a comment on the whole file.
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub original_line: Option<u32>,
    #[serde(default)]
    pub start_line: Option<u32>,
    #[serde(default)]
    pub original_start_line: Option<u32>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub start_side: Option<String>,
    /// `line` or `file`. A `file` comment is on the whole file.
    #[serde(default)]
    pub subject_type: Option<String>,
    #[serde(default)]
    pub in_reply_to_id: Option<u64>,
    /// The review that the comment belongs to.
    #[serde(default)]
    pub pull_request_review_id: Option<u64>,
    user: Option<User>,
    pub body: String,
}

impl RestComment {
    /// The login of the author. A deleted account is `ghost`, as GitHub shows it.
    pub fn author(&self) -> &str {
        self.user.as_ref().map_or("ghost", |u| u.login.as_str())
    }

    /// The account ID of the author. `None` for a deleted account.
    pub fn author_id(&self) -> Option<u64> {
        self.user.as_ref().and_then(|u| u.id)
    }
}

pub fn parse_review_comments(json: &str) -> Result<Vec<RestComment>, serde_json::Error> {
    serde_json::from_str(json)
}

/// The state of one thread from GraphQL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadState {
    /// The GraphQL ID of the thread, which resolve and reopen take.
    pub thread_id: String,
    pub resolved: bool,
    pub actions: Actions,
}

/// A thread with the IDs that a write needs. They stay in Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GithubThread {
    pub discussion: Discussion,
    /// `None` when GraphQL did not list the thread.
    pub thread_id: Option<String>,
    /// The REST ID of the first comment: a reply goes to it.
    pub root_rest_id: u64,
    /// The highest REST ID of the comments of the thread.
    pub max_comment_id: u64,
}

/// Group the comments into threads. `states` maps the `node_id` of a
/// thread's first comment to its state from GraphQL. A thread that GraphQL
/// did not list is open, its state is not known, and it has no action.
/// Threads come in the order of their first comment.
pub fn threads(
    comments: &[RestComment],
    states: &HashMap<String, ThreadState>,
) -> Vec<GithubThread> {
    let by_id: HashMap<u64, &RestComment> = comments.iter().map(|c| (c.id, c)).collect();
    let root_of = |c: &RestComment| -> u64 {
        let mut cur = c;
        // A thread is flat on GitHub, and the guard stops a cycle in bad data.
        for _ in 0..comments.len() {
            match cur.in_reply_to_id.and_then(|id| by_id.get(&id)) {
                Some(parent) => cur = parent,
                None => break,
            }
        }
        cur.id
    };
    let mut groups: BTreeMap<u64, Vec<&RestComment>> = BTreeMap::new();
    for c in comments {
        groups.entry(root_of(c)).or_default().push(c);
    }
    let mut out = Vec::new();
    for (root_id, mut members) in groups {
        members.sort_by_key(|c| c.id);
        let Some(root) = by_id
            .get(&root_id)
            .copied()
            .or_else(|| members.first().copied())
        else {
            continue;
        };
        let state = states.get(&root.node_id);
        out.push(GithubThread {
            discussion: Discussion {
                remote_id: root.node_id.clone(),
                path: root.path.clone(),
                revision: Revision {
                    // The REST comment names one commit. The base is not known here.
                    base: String::new(),
                    head: commit_of(root).to_owned(),
                },
                lines: lines_of(root),
                side: if root.side.as_deref() == Some("LEFT") {
                    Side::Base
                } else {
                    Side::Head
                },
                resolved: state.is_some_and(|s| s.resolved),
                outdated: is_outdated(root),
                state_known: state.is_some(),
                actions: state.map(|s| s.actions).unwrap_or_default(),
                comments: members
                    .iter()
                    .map(|c| Comment {
                        remote_id: c.node_id.clone(),
                        author: c.author().to_owned(),
                        body: c.body.clone(),
                    })
                    .collect(),
            },
            thread_id: state.map(|s| s.thread_id.clone()),
            root_rest_id: root.id,
            max_comment_id: members.iter().map(|c| c.id).max().unwrap_or(root.id),
        });
    }
    out
}

fn is_file(c: &RestComment) -> bool {
    c.subject_type.as_deref() == Some("file")
}

/// A line comment with no line at the current head is outdated. A comment
/// on the whole file has no line and is not outdated.
fn is_outdated(c: &RestComment) -> bool {
    !is_file(c) && c.line.is_none()
}

/// The commit of the lines: the current one, or the original one of an
/// outdated comment.
fn commit_of(c: &RestComment) -> &str {
    if is_outdated(c) {
        c.original_commit_id.as_deref().unwrap_or(&c.commit_id)
    } else {
        &c.commit_id
    }
}

/// The lines of a comment, 0-based with an exclusive end. A range that starts
/// on the other side of the diff keeps only its end line: one range on one
/// side is all that a comparison can show.
fn lines_of(c: &RestComment) -> Option<std::ops::Range<u32>> {
    if is_file(c) {
        return None;
    }
    let (end, start, start_side) = if is_outdated(c) {
        (
            c.original_line,
            c.original_start_line,
            c.start_side.as_deref(),
        )
    } else {
        (c.line, c.start_line, c.start_side.as_deref())
    };
    let end = end.filter(|&e| e >= 1)?;
    let same_side = start_side.is_none_or(|s| Some(s) == c.side.as_deref());
    let start = match start {
        Some(s) if same_side => s.clamp(1, end),
        _ => end,
    };
    Some((start - 1)..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"[
      {"id": 10, "node_id": "PRRC_a", "path": "src/a.rs", "commit_id": "head1",
       "original_commit_id": "orig1", "line": 12, "original_line": 12,
       "start_line": 10, "original_start_line": 10, "side": "RIGHT",
       "in_reply_to_id": null, "user": {"login": "alice"}, "body": "Why?"},
      {"id": 11, "node_id": "PRRC_b", "path": "src/a.rs", "commit_id": "head1",
       "original_commit_id": "orig1", "line": 12, "original_line": 12,
       "side": "RIGHT", "in_reply_to_id": 10, "user": {"login": "bob"}, "body": "Because."},
      {"id": 20, "node_id": "PRRC_c", "path": "old.rs", "commit_id": "head1",
       "original_commit_id": "orig0", "line": null, "original_line": 3,
       "side": "LEFT", "in_reply_to_id": null, "user": null, "body": "Gone"}
    ]"#;

    const FIXTURE: &str = include_str!("../tests/fixtures/github/review-comments.json");

    fn discussions(json: &str, states: &HashMap<String, ThreadState>) -> Vec<Discussion> {
        threads(&parse_review_comments(json).unwrap(), states)
            .into_iter()
            .map(|t| t.discussion)
            .collect()
    }

    fn state(thread: &str, resolved: bool, actions: Actions) -> ThreadState {
        ThreadState {
            thread_id: thread.into(),
            resolved,
            actions,
        }
    }

    #[test]
    fn replies_join_their_thread_and_lines_are_zero_based() {
        let d = discussions(JSON, &HashMap::new());
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].remote_id, "PRRC_a");
        assert_eq!(d[0].lines, Some(9..12));
        assert_eq!(d[0].side, Side::Head);
        assert_eq!(d[0].revision.head, "head1");
        assert_eq!(
            d[0].comments
                .iter()
                .map(|c| c.author.as_str())
                .collect::<Vec<_>>(),
            ["alice", "bob"]
        );
        assert!(!d[0].outdated && !d[0].resolved);
    }

    #[test]
    fn an_outdated_thread_uses_its_original_position_and_commit() {
        let d = discussions(JSON, &HashMap::new());
        assert!(d[1].outdated);
        assert_eq!(d[1].lines, Some(2..3));
        assert_eq!(d[1].revision.head, "orig0");
        assert_eq!(d[1].side, Side::Base);
        assert_eq!(
            d[1].comments[0].author, "ghost",
            "a deleted user has no login"
        );
    }

    #[test]
    fn graphql_marks_a_thread_resolved_by_its_first_comment() {
        let states = HashMap::from([("PRRC_a".to_owned(), state("T1", true, Actions::default()))]);
        let d = discussions(JSON, &states);
        assert!(d[0].resolved);
        assert!(!d[1].resolved);
    }

    #[test]
    fn a_reply_to_an_unknown_comment_starts_its_own_thread_and_a_cycle_ends() {
        let json = r#"[
          {"id": 1, "node_id": "n1", "path": "p", "commit_id": "h", "line": 1, "in_reply_to_id": 99, "body": "x"},
          {"id": 2, "node_id": "n2", "path": "p", "commit_id": "h", "line": 1, "in_reply_to_id": 3, "body": "y"},
          {"id": 3, "node_id": "n3", "path": "p", "commit_id": "h", "line": 1, "in_reply_to_id": 2, "body": "z"}
        ]"#;
        let d = discussions(json, &HashMap::new());
        assert!(!d.is_empty());
        assert_eq!(d.iter().map(|t| t.comments.len()).sum::<usize>(), 3);
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(parse_review_comments("{").is_err());
    }

    #[test]
    fn a_file_comment_is_a_file_thread_not_outdated() {
        let d = discussions(FIXTURE, &HashMap::new());
        let file = d
            .iter()
            .find(|t| t.remote_id == "PRRC_kwDOAfile30")
            .unwrap();
        assert_eq!(file.lines, None);
        assert!(!file.outdated);
        assert_eq!(file.path, "docs/readme.md");
        assert_eq!(file.revision.head, "a".repeat(40));
        // An outdated comment with no original line has no lines either.
        let json = r#"[{"id": 1, "node_id": "n", "path": "p", "commit_id": "h",
          "original_commit_id": "o", "line": null, "original_line": null, "body": "x"}]"#;
        let d = discussions(json, &HashMap::new());
        assert_eq!((d[0].lines.clone(), d[0].outdated), (None, true));
        assert_eq!(d[0].revision.head, "o");
    }

    #[test]
    fn a_range_across_sides_keeps_only_its_end_line() {
        let d = discussions(FIXTURE, &HashMap::new());
        let across = d
            .iter()
            .find(|t| t.remote_id == "PRRC_kwDOAcross50")
            .unwrap();
        assert_eq!(across.lines, Some(4..5));
        assert_eq!(across.side, Side::Head);
        // A range on one side keeps its start.
        let same = d
            .iter()
            .find(|t| t.remote_id == "PRRC_kwDOAroot10")
            .unwrap();
        assert_eq!(same.lines, Some(9..12));
        // A start after the end is cut to the end.
        let json = r#"[{"id": 1, "node_id": "n", "path": "p", "commit_id": "h",
          "line": 3, "start_line": 9, "side": "RIGHT", "start_side": "RIGHT", "body": "x"}]"#;
        assert_eq!(discussions(json, &HashMap::new())[0].lines, Some(2..3));
    }

    #[test]
    fn viewer_flags_become_the_actions() {
        let all = Actions {
            reply: true,
            resolve: true,
            reopen: false,
        };
        let states = HashMap::from([(
            "PRRC_kwDOAroot10".to_owned(),
            state("PRRT_kwDOAthread10", false, all),
        )]);
        let t = threads(&parse_review_comments(FIXTURE).unwrap(), &states);
        let root = t
            .iter()
            .find(|t| t.discussion.remote_id == "PRRC_kwDOAroot10")
            .unwrap();
        assert_eq!(root.discussion.actions, all);
        assert!(root.discussion.state_known);
        assert_eq!(root.thread_id.as_deref(), Some("PRRT_kwDOAthread10"));
        assert_eq!(root.root_rest_id, 10);
        assert_eq!(root.max_comment_id, 11, "the reply has the highest ID");
        assert_eq!(root.discussion.comments.len(), 2);
        assert!(root.discussion.comments[0].body.contains("<b>this</b>"));
    }

    #[test]
    fn a_thread_missing_from_graphql_has_no_actions() {
        let t = threads(&parse_review_comments(FIXTURE).unwrap(), &HashMap::new());
        let new = t
            .iter()
            .find(|t| t.discussion.remote_id == "PRRC_kwDOAnew60")
            .unwrap();
        assert!(!new.discussion.state_known);
        assert_eq!(new.discussion.actions, Actions::default());
        assert_eq!(new.thread_id, None);
        assert!(!new.discussion.resolved);
    }
}
