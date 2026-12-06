//! Read the discussions of a OneDev pull request (O-03): its code comments and
//! the replies of each. The shapes are from the recorded runs on OneDev 17.2.4
//! (Q49, and the #149 record of 2026-12-06):
//!
//! - `GET /~api/code-comments/{id}` gives one code comment with `id`,
//!   `content`, `userId`, `resolved`, `replyCount`, `mark` and
//!   `compareContext`. `GET /~api/pulls/{id}/code-comments` gives a list of
//!   code comments. The list was not recorded field by field: Diffy expects
//!   the same shape, and reads the replies of a comment that has no
//!   `replyCount`.
//! - `GET /~api/code-comments/{id}/replies` gives a list of replies. Each has
//!   `id`, `date`, `content`, `userId` and `commentId`.
//!
//! Nothing here sends a write, and nothing here holds a token: the caller
//! gives a function that makes an authorized `GET`.

use crate::Discussion;
use crate::onedev::{InstanceUrl, discussion_from_json};

/// The most code comments whose replies are read in one read. Each needs a
/// request of its own, so a read stays bounded.
pub const MAX_CODE_COMMENTS: usize = 300;

/// The discussions of a pull request, and what the read did not get.
#[derive(Debug, PartialEq, Eq)]
pub struct Read {
    /// In the order of the comment IDs, which grow with time.
    pub discussions: Vec<Discussion>,
    /// The code comments that Diffy cannot map: no ID, a field that is
    /// missing or of another type, a mark that is on neither commit of its
    /// compare context, a range that is not valid, or a reply that has no ID,
    /// content or user.
    pub unreadable: u32,
    /// The pull request has more than [`MAX_CODE_COMMENTS`] code comments:
    /// only the first are in `discussions`.
    pub capped: bool,
}

/// The URL of the code comments of a pull request, by its internal ID.
pub fn code_comments_url(instance: &InstanceUrl, pull_request_id: u64) -> String {
    instance.api_path(&format!("pulls/{pull_request_id}/code-comments"))
}

/// The URL of the replies of a code comment.
pub fn replies_url(instance: &InstanceUrl, comment_id: u64) -> String {
    instance.api_path(&format!("code-comments/{comment_id}/replies"))
}

/// Read the code comments of a pull request and the replies of each, and map
/// them to discussions. `get` makes one authorized `GET` and gives the body of
/// a 200 answer, or the text of an error, which stops the read. Replies are
/// read only for a comment whose `replyCount` is not 0.
pub fn read_discussions(
    instance: &InstanceUrl,
    pull_request_id: u64,
    mut get: impl FnMut(&str) -> Result<String, String>,
) -> Result<Read, String> {
    let body = get(&code_comments_url(instance, pull_request_id))?;
    let items: Vec<serde_json::Value> = serde_json::from_str(&body)
        .map_err(|_| "the code comments are not a list that Diffy can read".to_owned())?;
    let mut unreadable = 0u32;
    let mut comments: Vec<(u64, serde_json::Value)> = Vec::with_capacity(items.len());
    for item in items {
        match item.get("id").and_then(serde_json::Value::as_u64) {
            Some(id) => comments.push((id, item)),
            None => unreadable += 1,
        }
    }
    comments.sort_by_key(|(id, _)| *id);
    let capped = comments.len() > MAX_CODE_COMMENTS;
    comments.truncate(MAX_CODE_COMMENTS);
    let mut discussions = Vec::with_capacity(comments.len());
    for (id, item) in comments {
        let no_reply = item.get("replyCount").and_then(serde_json::Value::as_u64) == Some(0);
        let replies = if no_reply {
            "[]".to_owned()
        } else {
            get(&replies_url(instance, id))?
        };
        // An unreadable reply list is an answer that Diffy cannot use, so
        // the read stops: a comment with some of its replies would mislead.
        if serde_json::from_str::<Vec<serde_json::Value>>(&replies).is_err() {
            return Err(format!(
                "the replies of code comment {id} are not a list that Diffy can read"
            ));
        }
        match discussion_from_json(&item.to_string(), &replies) {
            Ok(d) => discussions.push(d),
            Err(_) => unreadable += 1,
        }
    }
    Ok(Read {
        discussions,
        unreadable,
        capped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const OLD: &str = "87a4ad59e89a18d6a85d85f1806d3531091d05bb";
    const NEW: &str = "4b479c9ec39ba07fe86fd3e54c73938fa282985e";

    /// A code comment in the shape of the #149 record (OneDev 17.2.4).
    fn comment(id: u64, commit: &str, replies: Option<u64>) -> String {
        let count = replies.map_or_else(String::new, |n| format!(r#""replyCount":{n},"#));
        format!(
            r#"{{"id":{id},"content":"Comment {id}.","userId":1,"resolved":false,{count}
            "projectId":8,
            "mark":{{"commitHash":"{commit}","path":"src/lib.rs",
              "range":{{"fromRow":8,"fromColumn":-1,"toRow":9,"toColumn":-1,"tabWidth":1}}}},
            "compareContext":{{"oldCommitHash":"{OLD}","newCommitHash":"{NEW}",
              "whitespaceOption":"IGNORE_TRAILING","pullRequestId":75}}}}"#
        )
    }

    /// The reply of the #149 record.
    const REPLY: &str = r#"[{"id":26,"date":"2026-12-06T11:07:56.706+00:00","content":"O-06 reply to record the shape (#149)","compareContext":{"oldCommitHash":"87a4ad59e89a18d6a85d85f1806d3531091d05bb","newCommitHash":"4b479c9ec39ba07fe86fd3e54c73938fa282985e","whitespaceOption":"IGNORE_TRAILING","pullRequestId":75},"userId":1,"commentId":10}]"#;

    fn instance() -> InstanceUrl {
        InstanceUrl::parse("https://h.example").unwrap()
    }

    /// A fake server: the body of each URL, and the URLs that were asked.
    struct Fake {
        answers: HashMap<String, Result<String, String>>,
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(answers: &[(&str, &str)]) -> Self {
            Self {
                answers: answers
                    .iter()
                    .map(|(u, b)| ((*u).to_owned(), Ok((*b).to_owned())))
                    .collect(),
                asked: RefCell::new(Vec::new()),
            }
        }

        fn get(&self, url: &str) -> Result<String, String> {
            self.asked.borrow_mut().push(url.to_owned());
            self.answers
                .get(url)
                .cloned()
                .unwrap_or_else(|| Err(format!("no answer for {url}")))
        }
    }

    const LIST: &str = "https://h.example/~api/pulls/75/code-comments";

    #[test]
    fn the_urls_use_the_internal_ids() {
        assert_eq!(code_comments_url(&instance(), 75), LIST);
        assert_eq!(
            replies_url(&instance(), 10),
            "https://h.example/~api/code-comments/10/replies"
        );
    }

    #[test]
    fn the_recorded_comment_and_reply_map_to_one_discussion() {
        let list = format!("[{}]", comment(10, NEW, Some(1)));
        let fake = Fake::new(&[
            (LIST, &list),
            ("https://h.example/~api/code-comments/10/replies", REPLY),
        ]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        assert_eq!((read.unreadable, read.capped), (0, false));
        assert_eq!(read.discussions.len(), 1);
        let d = &read.discussions[0];
        assert_eq!(d.remote_id, "10");
        assert_eq!(d.side, crate::Side::Head);
        assert_eq!(d.lines, Some(8..10), "lines 9..10, 0-based half open");
        assert_eq!(d.comments.len(), 2);
        assert_eq!(d.comments[1].body, "O-06 reply to record the shape (#149)");
        assert_eq!(d.comments[1].author, "user 1");
    }

    #[test]
    fn a_comment_with_no_reply_asks_for_no_replies() {
        let list = format!("[{}]", comment(10, NEW, Some(0)));
        let fake = Fake::new(&[(LIST, &list)]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        assert_eq!(read.discussions[0].comments.len(), 1);
        assert_eq!(*fake.asked.borrow(), vec![LIST.to_owned()]);
    }

    #[test]
    fn a_comment_with_no_reply_count_asks_for_its_replies() {
        let list = format!("[{}]", comment(10, NEW, None));
        let fake = Fake::new(&[
            (LIST, &list),
            ("https://h.example/~api/code-comments/10/replies", "[]"),
        ]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        assert_eq!(read.discussions.len(), 1);
        assert_eq!(fake.asked.borrow().len(), 2);
    }

    #[test]
    fn the_discussions_are_in_the_order_of_their_ids() {
        let list = format!(
            "[{},{}]",
            comment(12, NEW, Some(0)),
            comment(10, OLD, Some(0))
        );
        let fake = Fake::new(&[(LIST, &list)]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        let ids: Vec<_> = read
            .discussions
            .iter()
            .map(|d| d.remote_id.as_str())
            .collect();
        assert_eq!(ids, ["10", "12"]);
        assert_eq!(read.discussions[0].side, crate::Side::Base);
    }

    #[test]
    fn a_comment_that_cannot_be_mapped_is_counted_not_dropped_silently() {
        let list = format!(
            r#"[{},{},{{"content":"no id"}}]"#,
            comment(10, NEW, Some(0)),
            comment(11, "ffffffffffffffffffffffffffffffffffffffff", Some(0))
        );
        let fake = Fake::new(&[(LIST, &list)]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        assert_eq!(read.discussions.len(), 1);
        assert_eq!(read.unreadable, 2);
    }

    #[test]
    fn more_than_the_cap_reads_the_first_and_says_so() {
        let items: Vec<String> = (1..=MAX_CODE_COMMENTS as u64 + 1)
            .rev()
            .map(|id| comment(id, NEW, Some(0)))
            .collect();
        let list = format!("[{}]", items.join(","));
        let fake = Fake::new(&[(LIST, &list)]);
        let read = read_discussions(&instance(), 75, |u| fake.get(u)).unwrap();
        assert!(read.capped);
        assert_eq!(read.discussions.len(), MAX_CODE_COMMENTS);
        assert_eq!(read.discussions[0].remote_id, "1", "the oldest are kept");
        let exactly: Vec<String> = (1..=MAX_CODE_COMMENTS as u64)
            .map(|id| comment(id, NEW, Some(0)))
            .collect();
        let list = format!("[{}]", exactly.join(","));
        let fake = Fake::new(&[(LIST, &list)]);
        assert!(
            !read_discussions(&instance(), 75, |u| fake.get(u))
                .unwrap()
                .capped
        );
    }

    #[test]
    fn an_error_or_a_bad_answer_stops_the_read() {
        let fake = Fake::new(&[]);
        assert_eq!(
            read_discussions(&instance(), 75, |u| fake.get(u)).unwrap_err(),
            format!("no answer for {LIST}")
        );
        let fake = Fake::new(&[(LIST, "{}")]);
        assert_eq!(
            read_discussions(&instance(), 75, |u| fake.get(u)).unwrap_err(),
            "the code comments are not a list that Diffy can read"
        );
        let list = format!("[{}]", comment(10, NEW, Some(1)));
        let fake = Fake::new(&[
            (LIST, &list),
            ("https://h.example/~api/code-comments/10/replies", "{}"),
        ]);
        assert_eq!(
            read_discussions(&instance(), 75, |u| fake.get(u)).unwrap_err(),
            "the replies of code comment 10 are not a list that Diffy can read"
        );
        let fake = Fake::new(&[(LIST, &list)]);
        assert!(
            read_discussions(&instance(), 75, |u| fake.get(u))
                .unwrap_err()
                .contains("/code-comments/10/replies")
        );
    }
}
