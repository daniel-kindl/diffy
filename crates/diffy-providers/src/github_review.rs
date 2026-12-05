//! Draft and publish a GitHub review (G-04): the rules only.
//!
//! One Publish is one call: `POST /repos/{owner}/{repo}/pulls/{number}/reviews`
//! with `commit_id`, `event`, `body` and `comments` (Q33, ADR 0003). A finding
//! goes as an inline comment when GitHub can place it, and otherwise as a
//! section of the review body. Each comment and each section ends with the
//! hidden marker of its finding (Q34), so a later Publish reads the markers
//! first and does not send a finding twice.
//!
//! These are the rules only. They read no token and send nothing: the desktop
//! app sends the requests through a [`Transport`](crate::transport::Transport).
//! The calls and the fields come from the GitHub REST docs, API version
//! 2022-11-28: <https://docs.github.com/en/rest/pulls/reviews>. From those
//! docs: a review with no `event` stays `PENDING`, so Diffy always sends one;
//! `subject_type` is not an input of this call; the body is required for
//! `REQUEST_CHANGES` and `COMMENT`, so Diffy always sends one.

use crate::github::RestComment;
use crate::github_auth::Endpoints;
use crate::github_pulls::{CallError, JS_SAFE_NUMBER, MESSAGE_CAP, Repository, check_status};
use crate::github_threads::{PAGE_SIZE, Paged, ReadError, read_pages};
use crate::marker::{
    count_marked, count_marked_lines, holds_marker, leaves_fence_open, with_marker,
};
use crate::onedev_publish::{finding_text, located_text};
use diffy_review::Finding;
use serde::Deserialize;
use serde_json::{Value, json};
use std::ops::Range;

/// The longest comment body and review body that Diffy sends, in characters.
pub const MAX_TEXT_CHARS: usize = 65_536;

/// The lines of context that a diff of GitHub shows around a change. A line
/// comment can go on a changed line or on one of these.
pub const CONTEXT_LINES: u32 = 3;

/// What the review says about the pull request as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Comment,
    RequestChanges,
    Approve,
}

impl Event {
    /// Read the name that the page sends: `comment`, `request_changes` or
    /// `approve`. Anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "comment" => Some(Self::Comment),
            "request_changes" => Some(Self::RequestChanges),
            "approve" => Some(Self::Approve),
            _ => None,
        }
    }

    /// The `event` of the request.
    pub fn api_name(self) -> &'static str {
        match self {
            Self::Comment => "COMMENT",
            Self::RequestChanges => "REQUEST_CHANGES",
            Self::Approve => "APPROVE",
        }
    }
}

/// One hunk of the canonical diff of a file: 0-based line ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub base: Range<u32>,
    pub head: Range<u32>,
}

/// What the caller knows about one file of the open comparison.
#[derive(Clone, Copy, Debug)]
pub struct FileDiff<'a> {
    pub hunks: &'a [DiffHunk],
    /// The number of lines on each side.
    pub base_lines: u32,
    pub head_lines: u32,
    /// The file has another path on the base side.
    pub renamed: bool,
}

/// The side of a line comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewSide {
    /// The base side (the merge base of a three-dot diff).
    Left,
    /// The head side.
    Right,
}

impl ReviewSide {
    fn api_name(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }
}

/// Why a finding goes into the review body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyReason {
    /// Its revision is not a commit of the open comparison.
    AnotherCommit,
    /// Its lines are not inside one hunk and its context lines.
    NotInDiff,
    /// It is on the base side of a renamed file.
    RenamedBase,
    /// It has no line.
    NoLines,
}

/// Where a finding goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A line comment. The lines are 1-based. `start_line` is set for more
    /// than one line, on the same side.
    Inline {
        side: ReviewSide,
        start_line: Option<u32>,
        line: u32,
    },
    Body(BodyReason),
}

/// Where a finding goes. `base` and `head` are the commits of the open
/// comparison; `file` is `None` when the file is not in its diff.
///
/// A finding on the head goes on the `RIGHT` side, one on the base on the
/// `LEFT` side. It is inline only when all its lines are inside one hunk and
/// its [`CONTEXT_LINES`] on that side: GitHub refuses a comment on any other
/// line, and one refused comment refuses the whole review. The base side of a
/// renamed file is never inline.
pub fn place(f: &Finding, base: &str, head: &str, file: Option<&FileDiff<'_>>) -> Place {
    let lines = &f.anchor.lines;
    if lines.is_empty() {
        return Place::Body(BodyReason::NoLines);
    }
    let side = if f.anchor.revision == head {
        ReviewSide::Right
    } else if f.anchor.revision == base {
        ReviewSide::Left
    } else {
        return Place::Body(BodyReason::AnotherCommit);
    };
    let Some(file) = file else {
        return Place::Body(BodyReason::NotInDiff);
    };
    if side == ReviewSide::Left && file.renamed {
        return Place::Body(BodyReason::RenamedBase);
    }
    let len = match side {
        ReviewSide::Left => file.base_lines,
        ReviewSide::Right => file.head_lines,
    };
    let inside = file.hunks.iter().any(|h| {
        let r = match side {
            ReviewSide::Left => &h.base,
            ReviewSide::Right => &h.head,
        };
        let from = r.start.saturating_sub(CONTEXT_LINES);
        let to = r.end.saturating_add(CONTEXT_LINES).min(len);
        from <= lines.start && lines.end <= to
    });
    if !inside {
        return Place::Body(BodyReason::NotInDiff);
    }
    Place::Inline {
        side,
        start_line: (lines.len() > 1).then_some(lines.start + 1),
        line: lines.end,
    }
}

/// A finding that the person chose, with where it goes.
pub struct Chosen<'a> {
    pub finding: &'a Finding,
    pub place: Place,
}

/// The request of one Publish. `request` is `null` when `sent` is empty:
/// then nothing is sent.
#[derive(Debug)]
pub struct Built {
    pub request: Value,
    /// The findings in the request, in the order given.
    pub sent: Vec<u64>,
    /// The findings that cannot go, with the reason.
    pub unsupported: Vec<(u64, String)>,
}

fn header(n: usize) -> String {
    if n == 1 {
        "Review from Diffy: 1 finding.".to_owned()
    } else {
        format!("Review from Diffy: {n} findings.")
    }
}

const SECTION_BREAK: &str = "\n\n---\n\n";

/// Why the note of a finding cannot go, if it cannot.
fn note_problem(f: &Finding) -> Option<String> {
    holds_marker(&f.notes).then(|| {
        "the note holds a Diffy marker (<!-- diffy:), which is kept for published findings: remove it"
            .into()
    })
}

/// Why the text that goes out cannot go: it leaves a code block open, so
/// the marker after it would show and the count would not find it.
fn text_problem(text: &str) -> Option<String> {
    leaves_fence_open(text).then(|| {
        "the text leaves a code block (``` or ~~~) open before the marker: start the code block on its own line after a line of text, and close it".into()
    })
}

const NOT_FOUND_ONCE: &str =
    "Diffy does not find its marker exactly once in the text to send, so it does not send it";

/// The findings of `sent` whose marker the request does not hold exactly
/// once: as the last line of a comment, or as a line of the body outside a
/// code block. The marker check of a later Publish counts the same way.
pub fn unmarked(request: &Value, sent: &[u64], attempt: &str) -> Vec<u64> {
    let body = request["body"].as_str().unwrap_or_default();
    let comments: Vec<&str> = request["comments"]
        .as_array()
        .map(|list| list.iter().filter_map(|c| c["body"].as_str()).collect())
        .unwrap_or_default();
    sent.iter()
        .copied()
        .filter(|id| {
            let fid = id.to_string();
            let n = count_marked_lines([body], &fid, attempt).unwrap_or(0)
                + count_marked(comments.iter().copied(), &fid, attempt).unwrap_or(0);
            n != 1
        })
        .collect()
}

/// Build the request of one Publish: `commit_id`, `event`, `body` and
/// `comments`. Each inline comment is the text of its finding with the marker
/// on its last line. Each finding in the body has its own section: its text,
/// its path, its lines, its revision and its quoted lines, with the marker
/// on the last line. A comment that is too long, a section that does not fit
/// in the body, a note with a marker, and a text that leaves a code block
/// open are unsupported, and the rest go.
///
/// Last, the request is checked with the counting code of the marker check:
/// a finding whose marker is not there exactly once is unsupported, and the
/// request is built again without it.
pub fn review_request(
    commit_id: &str,
    event: Event,
    chosen: &[Chosen<'_>],
    attempt: &str,
) -> Built {
    let mut left: Vec<&Chosen<'_>> = chosen.iter().collect();
    let mut dropped: Vec<(u64, String)> = Vec::new();
    loop {
        let mut built = assemble(commit_id, event, &left, attempt);
        let bad = unmarked(&built.request, &built.sent, attempt);
        if bad.is_empty() {
            built.unsupported.extend(dropped);
            return built;
        }
        left.retain(|c| !bad.contains(&c.finding.id.0));
        dropped.extend(bad.into_iter().map(|id| (id, NOT_FOUND_ONCE.to_owned())));
    }
}

fn assemble(commit_id: &str, event: Event, chosen: &[&Chosen<'_>], attempt: &str) -> Built {
    let mut comments = Vec::new();
    let mut sections: Vec<String> = Vec::new();
    let mut sent = Vec::new();
    let mut unsupported = Vec::new();
    // The header can only get shorter than this.
    let mut used = header(chosen.len()).chars().count();
    for c in chosen {
        let f = c.finding;
        let id = f.id.0;
        if let Some(problem) = note_problem(f) {
            unsupported.push((id, problem));
            continue;
        }
        let text = match &c.place {
            Place::Inline { .. } => finding_text(f),
            Place::Body(_) => located_text(f),
        };
        if let Some(problem) = text_problem(&text) {
            unsupported.push((id, problem));
            continue;
        }
        let Some(text) = with_marker(&text, &id.to_string(), attempt) else {
            unsupported.push((id, "its attempt ID is not safe for a marker".into()));
            continue;
        };
        let n = text.chars().count();
        match &c.place {
            Place::Inline {
                side,
                start_line,
                line,
            } => {
                if n > MAX_TEXT_CHARS {
                    unsupported.push((
                        id,
                        format!(
                            "the comment has {n} characters, and GitHub takes at most {MAX_TEXT_CHARS}"
                        ),
                    ));
                    continue;
                }
                let mut comment = json!({
                    "path": f.anchor.path,
                    "body": text,
                    "line": line,
                    "side": side.api_name(),
                });
                if let Some(start) = start_line {
                    comment["start_line"] = json!(start);
                    comment["start_side"] = json!(side.api_name());
                }
                comments.push(comment);
            }
            Place::Body(_) => {
                let more = SECTION_BREAK.chars().count() + n;
                if used + more > MAX_TEXT_CHARS {
                    unsupported.push((
                        id,
                        format!(
                            "the review body has no room for it: GitHub takes at most {MAX_TEXT_CHARS} characters. Publish it in another review"
                        ),
                    ));
                    continue;
                }
                used += more;
                sections.push(text);
            }
        }
        sent.push(id);
    }
    if sent.is_empty() {
        return Built {
            request: Value::Null,
            sent,
            unsupported,
        };
    }
    let mut body = header(sent.len());
    for s in &sections {
        body.push_str(SECTION_BREAK);
        body.push_str(s);
    }
    Built {
        request: json!({
            "commit_id": commit_id,
            "event": event.api_name(),
            "body": body,
            "comments": comments,
        }),
        sent,
        unsupported,
    }
}

/// The URL of the create call.
pub fn create_url(endpoints: &Endpoints, repository: &Repository, number: u64) -> Option<String> {
    (1..=JS_SAFE_NUMBER).contains(&number).then(|| {
        endpoints.api_url(&format!(
            "repos/{}/pulls/{number}/reviews",
            repository.path()
        ))
    })
}

/// The URL of one page of the reviews of a pull request.
pub fn reviews_url(
    endpoints: &Endpoints,
    repository: &Repository,
    number: u64,
    page: u32,
) -> Option<String> {
    ((1..=JS_SAFE_NUMBER).contains(&number) && page >= 1).then(|| {
        endpoints.api_url(&format!(
            "repos/{}/pulls/{number}/reviews?per_page={PAGE_SIZE}&page={page}",
            repository.path()
        ))
    })
}

#[derive(Debug, Deserialize)]
struct UserJson {
    #[serde(default)]
    id: Option<u64>,
}

/// One review of the REST API (the fields that Diffy uses).
#[derive(Debug, Deserialize)]
pub struct RestReview {
    pub id: u64,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    user: Option<UserJson>,
}

impl RestReview {
    fn author_id(&self) -> Option<u64> {
        self.user.as_ref().and_then(|u| u.id)
    }
}

/// Read one page of reviews. `None` when it is not a list of reviews.
pub fn parse_reviews(json: &str) -> Option<Vec<RestReview>> {
    serde_json::from_str(json).ok()
}

/// Read every review, page by page, as
/// [`read_comments`](crate::github_threads::read_comments) reads the comments.
pub fn read_reviews<E>(
    endpoints: &Endpoints,
    repository: &Repository,
    number: u64,
    get: impl FnMut(&str) -> Result<String, E>,
) -> Result<Paged<RestReview>, ReadError<E>> {
    read_pages(
        |page| reviews_url(endpoints, repository, number, page),
        parse_reviews,
        get,
    )
}

/// What the marker check found for one finding.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Missing,
    /// It is on GitHub once, in this review.
    Once {
        review_id: String,
    },
    /// It is on GitHub more than once: a person must look.
    Many(usize),
    /// Only another account has this marker. The attempt ID has no account,
    /// so it can be a copy that this person sent with another account: a
    /// person must look, and it is not sent.
    OtherAccount(usize),
}

/// Look for the marker of a finding in the review comments (as the last line)
/// and in the review bodies (as a whole line outside a code block). Only what
/// the account `user_id` wrote makes a finding published: a copy of a marker
/// by another account does not. When only another account has it, the
/// finding is [`Found::OtherAccount`].
pub fn find_marker(
    comments: &[RestComment],
    reviews: &[RestReview],
    user_id: u64,
    finding: u64,
    attempt: &str,
) -> Found {
    let fid = finding.to_string();
    let mut places: Vec<String> = Vec::new();
    let mut others = 0;
    for c in comments {
        let n = count_marked([c.body.as_str()], &fid, attempt).unwrap_or(0);
        if c.author_id() == Some(user_id) {
            let id = c.pull_request_review_id.unwrap_or(c.id).to_string();
            places.extend(std::iter::repeat_n(id, n));
        } else {
            others += n;
        }
    }
    for r in reviews {
        let body = r.body.as_deref().unwrap_or_default();
        let n = count_marked_lines([body], &fid, attempt).unwrap_or(0);
        if r.author_id() == Some(user_id) {
            places.extend(std::iter::repeat_n(r.id.to_string(), n));
        } else {
            others += n;
        }
    }
    match places.len() {
        0 if others > 0 => Found::OtherAccount(others),
        0 => Found::Missing,
        1 => Found::Once {
            review_id: places.remove(0),
        },
        n => Found::Many(n),
    }
}

/// What the create call gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// The review is on GitHub.
    Created { review_id: u64 },
    /// GitHub refused the review, and nothing of it was made. The text says
    /// why, in plain words.
    Refused(String),
    /// 401: the token does not work now.
    SignedOut,
    /// The review may or may not be on GitHub.
    Unknown(String),
}

#[derive(Deserialize)]
struct CreatedJson {
    id: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ErrorItem {
    Text(String),
    Object {
        #[serde(default)]
        message: Option<String>,
    },
}

#[derive(Deserialize)]
struct ErrorJson {
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    errors: Vec<ErrorItem>,
}

/// GitHub's words of an error answer, as plain text and cut to
/// [`MESSAGE_CAP`] characters: the items of `errors`, or else `message`.
fn error_words(body: &str) -> Option<String> {
    let e: ErrorJson = serde_json::from_str(body).ok()?;
    let items: Vec<String> = e
        .errors
        .into_iter()
        .filter_map(|i| match i {
            ErrorItem::Text(t) => Some(t),
            ErrorItem::Object { message } => message,
        })
        .collect();
    let text = if items.is_empty() {
        e.message.unwrap_or_default()
    } else {
        items.join("; ")
    };
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= MESSAGE_CAP {
        return Some(text.to_owned());
    }
    let mut cut: String = text.chars().take(MESSAGE_CAP - 1).collect();
    cut.push('…');
    Some(cut)
}

const NOTHING: &str = "Nothing of the review was published";

/// Read the answer of the create call. `show_message`: GitHub's words may go
/// into the text (the caller says no when they hold a piece of the token).
///
/// A 2xx with a review ID is `Created`. A 401 is `SignedOut`. A status of 500
/// or more, and a 2xx with no review ID, are `Unknown`: the review can be on
/// GitHub. Any other status is `Refused`: GitHub makes the review and its
/// comments in one step, so a refused review made nothing.
pub fn read_answer(status: u16, body: &str, show_message: bool) -> Answer {
    if (200..300).contains(&status) {
        return match serde_json::from_str::<CreatedJson>(body) {
            Ok(r) => Answer::Created { review_id: r.id },
            Err(_) => Answer::Unknown("GitHub answered, but not with a review".into()),
        };
    }
    if status >= 500 {
        return Answer::Unknown(format!("GitHub answered with the status {status}"));
    }
    if status == 401 {
        return Answer::SignedOut;
    }
    let words = error_words(body).filter(|_| show_message);
    let lower = words.as_deref().unwrap_or_default().to_ascii_lowercase();
    let text = if status == 422 && lower.contains("own pull request") {
        "GitHub does not let you approve or request changes on your own pull request: choose Comment".to_owned()
    } else if status == 422
        && (lower.contains("could not be resolved")
            || lower.contains("part of the diff")
            || lower.contains("diff hunk"))
    {
        "GitHub could not place a comment on its lines (the line could not be resolved): open the new commits of the pull request, then preview again".to_owned()
    } else if status == 422 && lower.contains("pending review") {
        "you have a pending review on this pull request: submit or delete it on GitHub, then publish again".to_owned()
    } else {
        match check_status(status, body) {
            Err(CallError::RateLimited) => {
                "the GitHub rate limit is reached (a secondary rate limit counts too): wait some minutes, then publish again".to_owned()
            }
            Err(CallError::NotFound) => {
                "GitHub found no such pull request, or the account cannot see it (404)".to_owned()
            }
            _ => match &words {
                Some(w) => format!("GitHub refused the review ({status}): {w}"),
                None => format!("GitHub refused the review ({status})"),
            },
        }
    };
    Answer::Refused(format!("{text}. {NOTHING}"))
}

#[derive(Deserialize)]
struct PullUserJson {
    user: Option<UserJson>,
}

/// The account ID of the author of a pull request. `None` when GitHub does
/// not give it.
pub fn pull_author_id(json: &str) -> Option<u64> {
    serde_json::from_str::<PullUserJson>(json).ok()?.user?.id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::parse_review_comments;
    use crate::marker::marker;
    use diffy_review::{Anchor, Category, FindingId, Severity};

    const HEAD: &str = "hhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhh";
    const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const ATTEMPT: &str = "r0000000000000000000000a1";
    const CREATED: &str = include_str!("../tests/fixtures/github/create-review-200.json");
    const OWN_PR: &str = include_str!("../tests/fixtures/github/create-review-422-own-pr.json");
    const LINE: &str = include_str!("../tests/fixtures/github/create-review-422-line.json");
    const REVIEWS: &str = include_str!("../tests/fixtures/github/reviews-page.json");
    const MARKED: &str = include_str!("../tests/fixtures/github/review-comments-marked.json");
    const RATE_LIMIT: &str = include_str!("../tests/fixtures/github/rate-limit.json");
    const ME: u64 = 583231;

    fn finding(id: u64, revision: &str, lines: Range<u32>) -> Finding {
        Finding {
            id: FindingId(id),
            anchor: Anchor {
                path: "src/a.rs".into(),
                revision: revision.into(),
                lines,
                text: Some("let x = 1;".into()),
            },
            severity: Severity::Major,
            category: Category::Correctness,
            notes: "Check the bound.".into(),
            resolved: false,
            carried_from: None,
        }
    }

    /// A file of 40 lines on each side with one changed line: line 20 (0-based
    /// 19). With 3 lines of context, lines 17 to 23 are in the diff on each side.
    const HUNKS: [DiffHunk; 1] = [DiffHunk {
        base: 19..20,
        head: 19..20,
    }];

    fn file(renamed: bool) -> FileDiff<'static> {
        FileDiff {
            hunks: &HUNKS,
            base_lines: 40,
            head_lines: 40,
            renamed,
        }
    }

    fn placed(f: &Finding) -> Place {
        place(f, BASE, HEAD, Some(&file(false)))
    }

    #[test]
    fn a_head_side_finding_is_a_right_comment_on_its_last_line() {
        assert_eq!(
            placed(&finding(1, HEAD, 19..20)),
            Place::Inline {
                side: ReviewSide::Right,
                start_line: None,
                line: 20
            }
        );
    }

    #[test]
    fn a_multi_line_finding_has_start_line_and_start_side() {
        let p = placed(&finding(1, HEAD, 17..22));
        assert_eq!(
            p,
            Place::Inline {
                side: ReviewSide::Right,
                start_line: Some(18),
                line: 22
            }
        );
        let built = review_request(
            HEAD,
            Event::Comment,
            &[Chosen {
                finding: &finding(1, HEAD, 17..22),
                place: p,
            }],
            ATTEMPT,
        );
        let c = &built.request["comments"][0];
        assert_eq!(c["start_line"], 18);
        assert_eq!(c["start_side"], "RIGHT");
        assert_eq!(c["line"], 22);
        assert_eq!(c["side"], "RIGHT");
    }

    #[test]
    fn a_base_side_finding_is_left() {
        assert_eq!(
            placed(&finding(1, BASE, 16..17)),
            Place::Inline {
                side: ReviewSide::Left,
                start_line: None,
                line: 17
            }
        );
    }

    #[test]
    fn a_finding_on_another_commit_goes_to_the_body() {
        assert_eq!(
            placed(&finding(1, "cccc", 19..20)),
            Place::Body(BodyReason::AnotherCommit)
        );
        // A finding with no line goes to the body too.
        assert_eq!(
            placed(&finding(1, HEAD, 4..4)),
            Place::Body(BodyReason::NoLines)
        );
    }

    #[test]
    fn a_range_outside_a_hunk_and_its_context_goes_to_the_body() {
        // Line 17 (0-based 16) is the first context line; line 16 is not in the diff.
        assert!(matches!(
            placed(&finding(1, HEAD, 16..17)),
            Place::Inline { .. }
        ));
        assert_eq!(
            placed(&finding(1, HEAD, 15..17)),
            Place::Body(BodyReason::NotInDiff)
        );
        assert!(matches!(
            placed(&finding(1, HEAD, 22..23)),
            Place::Inline { .. }
        ));
        assert_eq!(
            placed(&finding(1, HEAD, 22..24)),
            Place::Body(BodyReason::NotInDiff)
        );
        // A file that is not in the diff, and lines past the end of the file.
        assert_eq!(
            place(&finding(1, HEAD, 19..20), BASE, HEAD, None),
            Place::Body(BodyReason::NotInDiff)
        );
        let short = FileDiff {
            hunks: &HUNKS,
            base_lines: 40,
            head_lines: 21,
            renamed: false,
        };
        assert!(matches!(
            place(&finding(1, HEAD, 20..21), BASE, HEAD, Some(&short)),
            Place::Inline { .. }
        ));
        assert_eq!(
            place(&finding(1, HEAD, 20..22), BASE, HEAD, Some(&short)),
            Place::Body(BodyReason::NotInDiff)
        );
        // A range across two hunks is not in one of them.
        let two = [
            DiffHunk {
                base: 5..6,
                head: 5..6,
            },
            DiffHunk {
                base: 30..31,
                head: 30..31,
            },
        ];
        let both = FileDiff {
            hunks: &two,
            base_lines: 40,
            head_lines: 40,
            renamed: false,
        };
        assert_eq!(
            place(&finding(1, HEAD, 5..31), BASE, HEAD, Some(&both)),
            Place::Body(BodyReason::NotInDiff)
        );
        // A pure insertion has an empty base range: its base context still counts.
        let insert = [DiffHunk {
            base: 10..10,
            head: 10..12,
        }];
        let ins = FileDiff {
            hunks: &insert,
            base_lines: 40,
            head_lines: 42,
            renamed: false,
        };
        assert!(matches!(
            place(&finding(1, BASE, 7..13), BASE, HEAD, Some(&ins)),
            Place::Inline { .. }
        ));
        assert_eq!(
            place(&finding(1, BASE, 6..7), BASE, HEAD, Some(&ins)),
            Place::Body(BodyReason::NotInDiff)
        );
    }

    #[test]
    fn a_renamed_files_base_side_goes_to_the_body() {
        let f = finding(1, BASE, 19..20);
        assert_eq!(
            place(&f, BASE, HEAD, Some(&file(true))),
            Place::Body(BodyReason::RenamedBase)
        );
        // Its head side is inline.
        assert!(matches!(
            place(&finding(1, HEAD, 19..20), BASE, HEAD, Some(&file(true))),
            Place::Inline { .. }
        ));
    }

    fn chosen(f: &Finding) -> Chosen<'_> {
        Chosen {
            finding: f,
            place: placed(f),
        }
    }

    #[test]
    fn the_request_has_commit_id_event_body_and_comments() {
        let inline = finding(1, HEAD, 19..20);
        let body = finding(2, HEAD, 2..3);
        let built = review_request(
            HEAD,
            Event::RequestChanges,
            &[chosen(&inline), chosen(&body)],
            ATTEMPT,
        );
        assert_eq!(built.sent, [1, 2]);
        assert!(built.unsupported.is_empty());
        let r = &built.request;
        assert_eq!(r["commit_id"], HEAD);
        assert_eq!(r["event"], "REQUEST_CHANGES");
        assert_eq!(
            r["comments"],
            json!([{
                "path": "src/a.rs",
                "body": "**major** correctness: Check the bound.\n\n<!-- diffy:f=1 a=r0000000000000000000000a1 -->",
                "line": 20,
                "side": "RIGHT"
            }])
        );
        let text = r["body"].as_str().unwrap();
        assert!(text.starts_with("Review from Diffy: 2 findings."), "{text}");
        assert!(
            text.contains("`src/a.rs`, line 3 (revision hhhhhhhhhhhh)"),
            "{text}"
        );
        assert!(text.contains("```\nlet x = 1;\n```"), "{text}");
        // Only the listed keys go: no subject_type, no position.
        let keys: Vec<&String> = r.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["body", "comments", "commit_id", "event"]);
        for (event, name) in [
            (Event::Comment, "COMMENT"),
            (Event::Approve, "APPROVE"),
            (Event::RequestChanges, "REQUEST_CHANGES"),
        ] {
            assert_eq!(event.api_name(), name);
        }
        assert_eq!(Event::parse("comment"), Some(Event::Comment));
        assert_eq!(Event::parse("request_changes"), Some(Event::RequestChanges));
        assert_eq!(Event::parse("approve"), Some(Event::Approve));
        for bad in ["", "PENDING", "COMMENT", "dismiss"] {
            assert_eq!(Event::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn every_request_has_a_body() {
        let built = review_request(
            HEAD,
            Event::Approve,
            &[chosen(&finding(1, HEAD, 19..20))],
            ATTEMPT,
        );
        assert_eq!(built.request["body"], "Review from Diffy: 1 finding.");
        assert_eq!(built.request["comments"].as_array().unwrap().len(), 1);
        // With nothing to send, there is no request at all.
        let mut bad = finding(1, HEAD, 19..20);
        bad.notes = "<!-- diffy:f=1 a=x -->".into();
        let none = review_request(HEAD, Event::Comment, &[chosen(&bad)], ATTEMPT);
        assert!(none.sent.is_empty());
        assert!(none.request.is_null());
    }

    #[test]
    fn each_comment_and_section_ends_with_its_marker() {
        let a = finding(1, HEAD, 19..20);
        let b = finding(2, HEAD, 2..3);
        let c = finding(3, "cccc", 2..3);
        let built = review_request(
            HEAD,
            Event::Comment,
            &[chosen(&a), chosen(&b), chosen(&c)],
            ATTEMPT,
        );
        let comment = built.request["comments"][0]["body"].as_str().unwrap();
        assert_eq!(count_marked([comment], "1", ATTEMPT), Some(1));
        let body = built.request["body"].as_str().unwrap();
        for id in ["2", "3"] {
            assert_eq!(count_marked_lines([body], id, ATTEMPT), Some(1), "{body}");
        }
        assert_eq!(count_marked_lines([body], "1", ATTEMPT), Some(0));
        // Each section ends with its marker, before the next section.
        let m2 = marker("2", ATTEMPT).unwrap();
        let after = &body[body.find(&m2).unwrap() + m2.len()..];
        assert!(after.starts_with("\n\n---\n\n"), "{after}");
        assert!(body.trim_end().ends_with(&marker("3", ATTEMPT).unwrap()));
    }

    #[test]
    fn too_long_is_unsupported() {
        let mut long = finding(1, HEAD, 19..20);
        long.notes = "x".repeat(MAX_TEXT_CHARS);
        let short = finding(2, HEAD, 19..20);
        let built = review_request(
            HEAD,
            Event::Comment,
            &[chosen(&long), chosen(&short)],
            ATTEMPT,
        );
        assert_eq!(built.sent, [2]);
        assert_eq!(built.unsupported.len(), 1);
        assert_eq!(built.unsupported[0].0, 1);
        assert!(
            built.unsupported[0].1.contains("65536"),
            "{:?}",
            built.unsupported
        );
        // Body sections that do not fit are unsupported; the others go.
        let mut big: Vec<Finding> = (1..=3)
            .map(|i| {
                let mut f = finding(i, HEAD, 2..3);
                f.notes = "y".repeat(40_000);
                f
            })
            .collect();
        big[2].notes = "short".into();
        let list: Vec<Chosen> = big.iter().map(chosen).collect();
        let built = review_request(HEAD, Event::Comment, &list, ATTEMPT);
        assert_eq!(built.sent, [1, 3]);
        assert_eq!(built.unsupported[0].0, 2);
        assert!(built.request["body"].as_str().unwrap().chars().count() <= MAX_TEXT_CHARS);
        // A note with a marker or an open code block is unsupported.
        let mut marked = finding(4, HEAD, 19..20);
        marked.notes = "see <!-- diffy:f=9 a=x -->".into();
        let mut fence = finding(5, HEAD, 2..3);
        fence.notes = "text\n```\nopen".into();
        let built = review_request(
            HEAD,
            Event::Comment,
            &[chosen(&marked), chosen(&fence)],
            ATTEMPT,
        );
        let reasons: Vec<&str> = built.unsupported.iter().map(|u| u.1.as_str()).collect();
        assert!(reasons[0].contains("marker"), "{reasons:?}");
        assert!(reasons[1].contains("code block"), "{reasons:?}");
        // A bad attempt ID sends nothing.
        let built = review_request(HEAD, Event::Comment, &[chosen(&short)], "bad id");
        assert!(built.sent.is_empty());
    }

    #[test]
    fn a_note_that_starts_with_a_fence_is_unsupported_in_a_section_and_a_comment() {
        // The prefix "**major** correctness: " makes the first fence plain
        // text, so the last fence of the note opens a block that would hide
        // the marker.
        for (id, lines) in [(7, 2..3), (8, 19..20)] {
            let mut f = finding(id, HEAD, lines);
            f.notes = "```suggestion\nlet x = 1;\n```".into();
            let built = review_request(HEAD, Event::Comment, &[chosen(&f)], ATTEMPT);
            assert!(built.sent.is_empty(), "{id}: {:?}", built.request);
            assert!(
                built.unsupported[0].1.contains("code block"),
                "{:?}",
                built.unsupported
            );
        }
        // A fence after a first line of text is fine.
        let mut f = finding(9, HEAD, 2..3);
        f.notes = "Use this:\n```rust\nlet x = 1;\n```".into();
        let built = review_request(HEAD, Event::Comment, &[chosen(&f)], ATTEMPT);
        assert_eq!(built.sent, [9]);
    }

    #[test]
    fn a_closing_fence_with_other_white_space_after_it_leaves_the_block_open() {
        // CommonMark takes only spaces and tabs after a closing fence. After
        // U+00A0 the line is code, so GitHub keeps the block open and would
        // show the marker. The note is refused, as a comment and as a section.
        for (id, lines) in [(7, 2..3), (8, 19..20)] {
            let mut f = finding(id, HEAD, lines);
            f.notes = "Use this:\n```\nlet x = 1;\n```\u{a0}\nmore".into();
            let built = review_request(HEAD, Event::Comment, &[chosen(&f)], ATTEMPT);
            assert!(built.sent.is_empty(), "{id}: {:?}", built.request);
            assert!(
                built.unsupported[0].1.contains("code block"),
                "{:?}",
                built.unsupported
            );
        }
        // Spaces and a tab after the closing fence close the block.
        let mut f = finding(9, HEAD, 2..3);
        f.notes = "Use this:\n```\nlet x = 1;\n``` \t\nmore".into();
        let built = review_request(HEAD, Event::Comment, &[chosen(&f)], ATTEMPT);
        assert_eq!(built.sent, [9], "{:?}", built.unsupported);
    }

    #[test]
    fn a_lone_carriage_return_in_a_note_is_a_line_end_in_a_comment_and_a_section() {
        // CommonMark ends a line at a lone CR, and Rust `lines()` does not.
        // So this note opens a code block after its first line.
        for (id, lines) in [(7, 2..3), (8, 19..20)] {
            let mut f = finding(id, HEAD, lines);
            f.notes = "a\r```\rcode".into();
            let built = review_request(HEAD, Event::Comment, &[chosen(&f)], ATTEMPT);
            assert!(built.sent.is_empty(), "{id}: {:?}", built.request);
            assert!(
                built.unsupported[0].1.contains("code block"),
                "{:?}",
                built.unsupported
            );
        }
        // A closed block with CR and CRLF line ends goes, with LF line ends
        // only, and its marker is found once.
        let mut inline = finding(9, HEAD, 2..3);
        inline.notes = "a\r```\rcode\r\n```\rb".into();
        let mut section = inline.clone();
        section.id = FindingId(10);
        section.anchor.lines = 19..20;
        let built = review_request(
            HEAD,
            Event::Comment,
            &[chosen(&inline), chosen(&section)],
            ATTEMPT,
        );
        assert_eq!(built.sent, [9, 10], "{:?}", built.unsupported);
        let text = built.request.to_string();
        assert!(!text.contains("\\r"), "{text}");
        assert!(
            built.request["comments"][0]["body"]
                .as_str()
                .unwrap()
                .starts_with("**major** correctness: a\n```\ncode\n```\nb\n\n"),
            "{:?}",
            built.request
        );
        assert!(unmarked(&built.request, &built.sent, ATTEMPT).is_empty());
    }

    #[test]
    fn every_sent_marker_is_found_once_in_the_request() {
        let notes = [
            "```suggestion\nx\n```",
            "~~~\nx\n~~~",
            "  ```\nx",
            "text\n```\nx\n```",
            "text\n~~~\nx",
            "<!-- open html comment",
            "> quote\n```",
            "    ```\nindented",
            "a `` ` `` span",
            "plain",
        ];
        let mut findings = Vec::new();
        for (i, note) in notes.iter().enumerate() {
            for lines in [2..3, 19..20] {
                let id = (i * 2 + usize::from(lines.start == 19)) as u64 + 1;
                let mut f = finding(id, HEAD, lines);
                f.notes = (*note).into();
                findings.push(f);
            }
        }
        let list: Vec<Chosen> = findings.iter().map(chosen).collect();
        let built = review_request(HEAD, Event::Comment, &list, ATTEMPT);
        assert!(!built.sent.is_empty());
        assert!(unmarked(&built.request, &built.sent, ATTEMPT).is_empty());
        for id in &built.sent {
            let fid = id.to_string();
            let body = built.request["body"].as_str().unwrap();
            let comments: Vec<&str> = built.request["comments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["body"].as_str().unwrap())
                .collect();
            let n = count_marked_lines([body], &fid, ATTEMPT).unwrap()
                + count_marked(comments.iter().copied(), &fid, ATTEMPT).unwrap();
            assert_eq!(n, 1, "finding {id}: {body}");
        }
        // The check finds a marker that is missing or there twice.
        let m1 = marker("1", ATTEMPT).unwrap();
        let request = json!({
            "body": format!("Review from Diffy: 2 findings.\n\n~~~\n{m1}\n~~~"),
            "comments": [{"body": format!("x\n\n{}", marker("2", ATTEMPT).unwrap())},
                         {"body": format!("y\n\n{}", marker("2", ATTEMPT).unwrap())}]
        });
        assert_eq!(unmarked(&request, &[1, 2], ATTEMPT), [1, 2]);
    }

    #[test]
    fn markers_are_found_in_comments_and_review_bodies() {
        let comments = parse_review_comments(MARKED).unwrap();
        let reviews = parse_reviews(REVIEWS).unwrap();
        assert_eq!(
            find_marker(&comments, &reviews, ME, 11, "r0000000000000000000000a1"),
            Found::Once {
                review_id: "71".into()
            },
            "an inline comment, with CRLF line ends"
        );
        assert_eq!(
            find_marker(&comments, &reviews, ME, 12, "r0000000000000000000000a1"),
            Found::Once {
                review_id: "71".into()
            },
            "a section of a review body"
        );
        assert_eq!(
            find_marker(&comments, &reviews, ME, 12, "r0000000000000000000000b2"),
            Found::Missing
        );
        // A marker that another account wrote is not taken for ours, and it
        // is not sent again either: a person must look (the attempt ID has no
        // account, so another account of this person can have sent it).
        assert_eq!(
            find_marker(&comments, &reviews, ME, 13, "r0000000000000000000000a1"),
            Found::OtherAccount(1)
        );
        // Ours and a copy by another account: it is ours, and on GitHub.
        let copy = MARKED.replace("Copied: ", "x").replace("f=13", "f=11");
        let both = parse_review_comments(&copy).unwrap();
        assert_eq!(
            find_marker(&both, &[], ME, 11, "r0000000000000000000000a1"),
            Found::Once {
                review_id: "71".into()
            }
        );
        assert!(parse_reviews("{}").is_none());
    }

    #[test]
    fn a_finding_found_twice_needs_a_person() {
        let comments = parse_review_comments(MARKED).unwrap();
        let mut reviews = parse_reviews(REVIEWS).unwrap();
        reviews.extend(parse_reviews(REVIEWS).unwrap());
        assert_eq!(
            find_marker(&comments, &reviews, ME, 12, "r0000000000000000000000a1"),
            Found::Many(2)
        );
        let doubled: Vec<_> = parse_review_comments(MARKED)
            .unwrap()
            .into_iter()
            .chain(parse_review_comments(MARKED).unwrap())
            .collect();
        assert_eq!(
            find_marker(&doubled, &[], ME, 11, "r0000000000000000000000a1"),
            Found::Many(2)
        );
    }

    #[test]
    fn each_answer_maps_to_its_outcome() {
        assert_eq!(
            read_answer(200, CREATED, true),
            Answer::Created { review_id: 80 }
        );
        // A 200 with no ID can still be a review on GitHub.
        assert!(matches!(
            read_answer(200, "<html>", true),
            Answer::Unknown(_)
        ));
        assert!(matches!(read_answer(200, "{}", true), Answer::Unknown(_)));
        for status in [500, 502, 503, 504] {
            assert!(
                matches!(read_answer(status, "", true), Answer::Unknown(_)),
                "{status}"
            );
        }
        assert_eq!(read_answer(401, "{}", true), Answer::SignedOut);
        let Answer::Refused(own) = read_answer(422, OWN_PR, true) else {
            panic!("a refusal");
        };
        assert!(own.contains("your own pull request"), "{own}");
        let Answer::Refused(line) = read_answer(422, LINE, true) else {
            panic!("a refusal");
        };
        assert!(line.contains("line could not be resolved"), "{line}");
        let pending = r#"{"message":"Unprocessable Entity","errors":["User can only have one pending review per pull request"]}"#;
        let Answer::Refused(p) = read_answer(422, pending, true) else {
            panic!("a refusal");
        };
        assert!(p.contains("pending review"), "{p}");
        let other = r#"{"message":"Validation Failed","errors":[{"resource":"PullRequestReview","code":"custom","message":"Something new\nhere"}]}"#;
        let Answer::Refused(o) = read_answer(422, other, true) else {
            panic!("a refusal");
        };
        assert!(
            o.contains("Something new here"),
            "GitHub's words, plain: {o}"
        );
        // A message that must not be shown is not shown.
        let Answer::Refused(hidden) = read_answer(422, other, false) else {
            panic!("a refusal");
        };
        assert!(!hidden.contains("Something"), "{hidden}");
        let long = format!(r#"{{"message":"{}"}}"#, "z".repeat(500));
        let Answer::Refused(cut) = read_answer(422, &long, true) else {
            panic!("a refusal");
        };
        assert!(
            cut.chars().filter(|&c| c == 'z').count() < MESSAGE_CAP,
            "{cut}"
        );
        let Answer::Refused(rate) = read_answer(403, RATE_LIMIT, true) else {
            panic!("a refusal");
        };
        assert!(rate.contains("rate limit"), "{rate}");
        let secondary = r#"{"message":"You have exceeded a secondary rate limit."}"#;
        let Answer::Refused(rate) = read_answer(403, secondary, true) else {
            panic!("a refusal");
        };
        assert!(rate.contains("rate limit"), "{rate}");
        let Answer::Refused(f) = read_answer(
            403,
            r#"{"message":"Resource not accessible by integration"}"#,
            true,
        ) else {
            panic!("a refusal");
        };
        assert!(f.contains("Resource not accessible"), "{f}");
        assert!(matches!(read_answer(404, "{}", true), Answer::Refused(_)));
        assert!(matches!(read_answer(429, "{}", true), Answer::Refused(_)));
    }

    #[test]
    fn the_reviews_url_and_the_pull_author() {
        let e = Endpoints::production();
        let repo = Repository::parse("Octo-Org/App").unwrap();
        assert_eq!(
            reviews_url(&e, &repo, 5, 2).as_deref(),
            Some("https://api.github.com/repos/octo-org/app/pulls/5/reviews?per_page=100&page=2")
        );
        assert_eq!(
            create_url(&e, &repo, 5).as_deref(),
            Some("https://api.github.com/repos/octo-org/app/pulls/5/reviews")
        );
        assert_eq!(reviews_url(&e, &repo, 0, 1), None);
        assert_eq!(create_url(&e, &repo, 0), None);
        let fork = include_str!("../tests/fixtures/github/fork-pull.json");
        assert_eq!(pull_author_id(fork), Some(77));
        assert_eq!(pull_author_id(r#"{"user":null}"#), None);
        let mut pages = 0;
        let read = read_reviews(&e, &repo, 5, |_| {
            pages += 1;
            Ok::<_, String>(REVIEWS.to_owned())
        })
        .unwrap();
        assert_eq!((read.items.len(), read.capped, pages), (3, false, 1));
    }
}
