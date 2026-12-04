//! Approve a OneDev pull request, or request changes (O-04, Q49, Q71).
//!
//! Both are one POST with no body: `POST /~api/pulls/{id}/approve` and
//! `POST /~api/pulls/{id}/request-for-changes` (`PullRequestResource` in
//! v17.2.4). Only a reviewer of the pull request may do it: anyone else gets
//! the error 406 (Q49), and Diffy never adds the user as a reviewer (Q71).
//!
//! The safety rules are those of a publication (ADR 0003), with the reviews in
//! the place of the comments:
//! - Read first. `GET /~api/pulls/{id}/reviews` says whether the user is a
//!   reviewer and what their status is. Not a reviewer: nothing is sent.
//! - A status that is already the wanted one sends nothing. A repeated approve
//!   is not a no-op on OneDev: it adds a second entry to the activity (Q49).
//! - After the POST, whatever its answer was, read again. Only the status in
//!   the reviews says whether it worked. A POST whose answer was lost is
//!   confirmed or not by that read, and never sent twice by Diffy.
//! - 401 stops with `TokenRefused`. Any other unexpected answer is `Failed`
//!   with the reason, and the status is still read to confirm.

use crate::onedev::{InstanceUrl, ReviewStatus, Transport, reviewer_status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    Approve,
    RequestChanges,
}

impl ReviewAction {
    fn path(self) -> &'static str {
        match self {
            ReviewAction::Approve => "approve",
            ReviewAction::RequestChanges => "request-for-changes",
        }
    }

    /// The status that the reviews show once the action worked.
    fn wanted(self) -> ReviewStatus {
        match self {
            ReviewAction::Approve => ReviewStatus::Approved,
            ReviewAction::RequestChanges => ReviewStatus::RequestedForChanges,
        }
    }

    fn word(self) -> &'static str {
        match self {
            ReviewAction::Approve => "approve",
            ReviewAction::RequestChanges => "request changes",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewOutcome {
    /// Sent, and the reviews now show the status.
    Done,
    /// The user already had this status. Nothing was sent.
    AlreadyDone,
    /// The user is not a reviewer of the pull request. Nothing was sent.
    NotReviewer,
    /// The server refused the token. Nothing more was sent.
    TokenRefused,
    /// Not done, or not confirmed. The reason is for the person.
    Failed { reason: String },
}

fn reason(status: u16, answer: &str) -> String {
    let answer: String = answer.trim().chars().take(200).collect();
    if answer.is_empty() {
        format!("the server answered with the status {status}")
    } else {
        format!("the server answered with the status {status}: {answer}")
    }
}

/// What a read of the reviews said about the user.
enum Read {
    Status(Option<ReviewStatus>),
    TokenRefused,
    Failed(String),
}

fn read_reviews(
    instance: &InstanceUrl,
    token: &str,
    user_id: u64,
    pull_request_id: u64,
    transport: &dyn Transport,
) -> Read {
    let url = instance.api_path(&format!("pulls/{pull_request_id}/reviews"));
    match transport.get(&url, token) {
        Err(e) => Read::Failed(format!("the reviews could not be read: {e}")),
        Ok(r) if r.status == 401 => Read::TokenRefused,
        Ok(r) if r.status != 200 => Read::Failed(format!(
            "the reviews could not be read: {}",
            reason(r.status, &r.body)
        )),
        Ok(r) => match reviewer_status(&r.body, user_id) {
            Ok(s) => Read::Status(s),
            Err(_) => Read::Failed(
                "the reviews could not be read: the answer is not a list of reviews".into(),
            ),
        },
    }
}

/// Approve, or request changes. See the module text for the rules.
pub fn send_review(
    instance: &InstanceUrl,
    token: &str,
    user_id: u64,
    pull_request_id: u64,
    action: ReviewAction,
    transport: &dyn Transport,
) -> ReviewOutcome {
    let before = match read_reviews(instance, token, user_id, pull_request_id, transport) {
        Read::TokenRefused => return ReviewOutcome::TokenRefused,
        Read::Failed(reason) => return ReviewOutcome::Failed { reason },
        Read::Status(None) => return ReviewOutcome::NotReviewer,
        Read::Status(Some(s)) => s,
    };
    if !before.can_review() {
        // A status that Q49 did not record: not known to allow the action.
        return ReviewOutcome::NotReviewer;
    }
    if before == action.wanted() {
        return ReviewOutcome::AlreadyDone;
    }
    let url = instance.api_path(&format!("pulls/{pull_request_id}/{}", action.path()));
    let sent = transport.post_json(&url, token, "");
    let why = match &sent {
        Ok(r) if r.status == 401 => return ReviewOutcome::TokenRefused,
        Ok(r) if (200..300).contains(&r.status) => None,
        // 406: the server says this user may not (Q49). Nothing changed.
        Ok(r) if r.status == 406 => {
            return ReviewOutcome::Failed {
                reason: format!(
                    "the server does not allow you to {}: {}",
                    action.word(),
                    reason(r.status, &r.body)
                ),
            };
        }
        Ok(r) => Some(reason(r.status, &r.body)),
        Err(e) => Some(format!("the answer was lost: {e}")),
    };
    // Whatever the answer was, the reviews say what happened.
    match read_reviews(instance, token, user_id, pull_request_id, transport) {
        Read::TokenRefused => ReviewOutcome::TokenRefused,
        Read::Status(Some(s)) if s == action.wanted() => ReviewOutcome::Done,
        Read::Status(_) => ReviewOutcome::Failed {
            reason: match why {
                Some(w) => format!("not confirmed: {w}"),
                None => "not confirmed: the reviews do not show it yet".into(),
            },
        },
        Read::Failed(r) => ReviewOutcome::Failed {
            reason: format!("not confirmed: {r}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onedev::Response;
    use std::cell::{Cell, RefCell};

    /// A server with one pull request whose reviews can be set and whose
    /// approve and request-for-changes answers can be chosen.
    struct Fake {
        /// The status of user 7 in the reviews, or none.
        status: RefCell<Option<&'static str>>,
        /// What a POST does: 0 changes the status and answers 200; 1 answers
        /// 406 and changes nothing; 2 changes the status and loses the answer;
        /// 3 answers 500 and changes nothing; 4 answers 401.
        post: Cell<u8>,
        reviews_status: Cell<u16>,
        gets: RefCell<Vec<String>>,
        posts: RefCell<Vec<(String, String)>>,
    }

    impl Fake {
        fn new(status: Option<&'static str>) -> Self {
            Self {
                status: RefCell::new(status),
                post: Cell::new(0),
                reviews_status: Cell::new(200),
                gets: RefCell::new(vec![]),
                posts: RefCell::new(vec![]),
            }
        }
    }

    impl Transport for Fake {
        fn get(&self, url: &str, _token: &str) -> Result<Response, String> {
            self.gets.borrow_mut().push(url.to_owned());
            assert!(url.ends_with("/~api/pulls/74/reviews"), "{url}");
            let body = match *self.status.borrow() {
                Some(s) => {
                    format!(r#"[{{"userId":7,"status":"{s}"}},{{"userId":9,"status":"APPROVED"}}]"#)
                }
                None => r#"[{"userId":9,"status":"APPROVED"}]"#.to_owned(),
            };
            Ok(Response {
                status: self.reviews_status.get(),
                body,
            })
        }

        fn post_json(&self, url: &str, _token: &str, body: &str) -> Result<Response, String> {
            self.posts
                .borrow_mut()
                .push((url.to_owned(), body.to_owned()));
            let set = |s: &'static str| *self.status.borrow_mut() = Some(s);
            let new = if url.ends_with("/approve") {
                "APPROVED"
            } else {
                "REQUESTED_FOR_CHANGES"
            };
            match self.post.get() {
                0 => {
                    set(new);
                    Ok(Response {
                        status: 200,
                        body: String::new(),
                    })
                }
                1 => Ok(Response {
                    status: 406,
                    body: "Only reviewer can approve".into(),
                }),
                2 => {
                    set(new);
                    Err("connection reset".into())
                }
                3 => Ok(Response {
                    status: 500,
                    body: "boom".into(),
                }),
                _ => Ok(Response {
                    status: 401,
                    body: String::new(),
                }),
            }
        }
    }

    fn inst() -> InstanceUrl {
        InstanceUrl::parse("https://h.example").unwrap()
    }

    fn run(f: &Fake, a: ReviewAction) -> ReviewOutcome {
        send_review(&inst(), "tok", 7, 74, a, f)
    }

    #[test]
    fn a_reviewer_approves_and_the_reviews_confirm_it() {
        let f = Fake::new(Some("PENDING"));
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::Done);
        assert_eq!(
            *f.posts.borrow(),
            vec![(
                "https://h.example/~api/pulls/74/approve".to_owned(),
                String::new()
            )]
        );
        assert_eq!(f.gets.borrow().len(), 2, "read before and read after");
        let f = Fake::new(Some("APPROVED"));
        assert_eq!(run(&f, ReviewAction::RequestChanges), ReviewOutcome::Done);
        assert!(
            f.posts.borrow()[0]
                .0
                .ends_with("/pulls/74/request-for-changes")
        );
    }

    #[test]
    fn a_user_who_is_not_a_reviewer_sends_nothing() {
        let f = Fake::new(None);
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::NotReviewer);
        assert!(f.posts.borrow().is_empty());
        let f = Fake::new(Some("EXCLUDED"));
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::NotReviewer);
        assert!(
            f.posts.borrow().is_empty(),
            "a status that Q49 did not record"
        );
    }

    #[test]
    fn a_status_that_is_already_the_wanted_one_sends_nothing() {
        let f = Fake::new(Some("APPROVED"));
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::AlreadyDone);
        assert!(
            f.posts.borrow().is_empty(),
            "a repeated approve adds a second activity entry"
        );
        let f = Fake::new(Some("REQUESTED_FOR_CHANGES"));
        assert_eq!(
            run(&f, ReviewAction::RequestChanges),
            ReviewOutcome::AlreadyDone
        );
        assert!(f.posts.borrow().is_empty());
    }

    #[test]
    fn a_lost_answer_is_confirmed_by_the_reviews_and_never_sent_twice() {
        let f = Fake::new(Some("PENDING"));
        f.post.set(2);
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::Done);
        assert_eq!(f.posts.borrow().len(), 1);
        // The person presses again: the status is the wanted one, nothing is sent.
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::AlreadyDone);
        assert_eq!(f.posts.borrow().len(), 1);
    }

    #[test]
    fn a_refusal_or_an_error_is_not_confirmed() {
        let f = Fake::new(Some("PENDING"));
        f.post.set(1);
        match run(&f, ReviewAction::Approve) {
            ReviewOutcome::Failed { reason } => {
                assert!(
                    reason.contains("does not allow you to approve") && reason.contains("406"),
                    "{reason}"
                );
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(
            f.gets.borrow().len(),
            1,
            "a 406 is not read again: nothing changed"
        );
        let f = Fake::new(Some("PENDING"));
        f.post.set(3);
        match run(&f, ReviewAction::RequestChanges) {
            ReviewOutcome::Failed { reason } => {
                assert!(
                    reason.starts_with("not confirmed:") && reason.contains("500"),
                    "{reason}"
                );
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(
            f.gets.borrow().len(),
            2,
            "an unexpected answer is confirmed by a read"
        );
    }

    #[test]
    fn a_refused_token_stops_before_and_after() {
        let f = Fake::new(Some("PENDING"));
        f.reviews_status.set(401);
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::TokenRefused);
        assert!(f.posts.borrow().is_empty());
        let f = Fake::new(Some("PENDING"));
        f.post.set(4);
        assert_eq!(run(&f, ReviewAction::Approve), ReviewOutcome::TokenRefused);
        assert_eq!(f.gets.borrow().len(), 1);
    }

    #[test]
    fn reviews_that_cannot_be_read_send_nothing() {
        let f = Fake::new(Some("PENDING"));
        f.reviews_status.set(500);
        assert!(matches!(
            run(&f, ReviewAction::Approve),
            ReviewOutcome::Failed { .. }
        ));
        assert!(f.posts.borrow().is_empty());
    }
}
