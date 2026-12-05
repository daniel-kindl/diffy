//! The bodies of the calls that publish a finding to OneDev (O-04). It builds
//! JSON and does no network access, so each rule is tested alone.
//!
//! A finding goes as an inline code comment (`POST /~api/code-comments`). OneDev
//! can refuse that comment (for example "Comment range must be within a diff
//! hunk", 406), and then the finding goes as a pull request comment with its
//! path, its lines, its text and the marker (Q70, `POST
//! /~api/pull-request-comments`). Each body ends with the hidden marker of ADR
//! 0003, so a retry can find the comment first ([`crate::marker::count_marked`]).
//!
//! The shapes come from the OneDev v17.2.4 source (`CodeCommentResource.
//! createComment` and its `CodeCommentCreateData`, `PullRequestCommentResource.
//! create`) and the recorded Q49 run. Neither call was sent to a server by this
//! code: O-06 (#152) does that.

use crate::Outcome;
use crate::marker::{
    count_marked, count_marked_lines, leaves_fence_open, lf_line_ends, with_marker,
};
use crate::onedev::{InstanceUrl, Transport};
use diffy_review::{Category, Finding, Severity};
use serde::Deserialize;
use serde_json::{Value, json};

/// The longest comment (`CodeComment.MAX_CONTENT_LEN` and the one of
/// `EntityComment`). OneDev refuses a longer inline comment (`@Size`, which
/// counts UTF-16 units) and cuts a longer pull request comment, so Diffy
/// refuses both and never sends a cut text. The count here is in UTF-8 bytes,
/// which is never smaller, so the check is stricter than the server's.
pub const MAX_CONTENT_LEN: usize = 100_000;

/// At most this many lines of the anchored text go into a pull request comment.
const MAX_QUOTED_LINES: usize = 20;

/// The comparison that an inline comment belongs to. `old_commit` is the base
/// of the comparison (the merge base) and `new_commit` the head. The ids are
/// the internal IDs of OneDev: the project of the pull request (its target
/// project) and the pull request.
#[derive(Clone, Copy, Debug)]
pub struct CompareTarget<'a> {
    pub project_id: u64,
    pub pull_request_id: u64,
    pub old_commit: &'a str,
    pub new_commit: &'a str,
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

/// The text of a finding without its marker: `**major** security: notes`.
/// Its line ends are LF only (`lf_line_ends`).
pub fn finding_text(f: &Finding) -> String {
    lf_line_ends(&format!(
        "**{}** {}: {}",
        severity_word(f.severity),
        category_word(f.category),
        f.notes.trim()
    ))
}

/// The longest run of backticks in `text`.
fn backtick_run(text: &str) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// A Markdown code span around `text`, with a fence that is longer than any
/// run of backticks inside it, so a path cannot end the span early.
fn code_span(text: &str) -> String {
    let fence = "`".repeat(backtick_run(text) + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

/// The body of `POST /~api/code-comments` for one finding, or `None` when the
/// finding cannot be an inline comment: its revision is not one of the two
/// comparison commits (OneDev answers 406), or it has no line, or the text is
/// too long, or the attempt ID is not safe for a marker.
///
/// A row is a 0-based line index and the range includes its last row (OneDev's
/// `Mark.mapTo`). A finding anchor has 0-based lines with an exclusive end, so
/// the last row is `end - 1`. The columns are -1 (the whole line) and the tab
/// width is 1, as in the Q49 run.
pub fn code_comment_body(
    target: &CompareTarget<'_>,
    finding: &Finding,
    attempt: &str,
) -> Option<Value> {
    let a = &finding.anchor;
    if a.revision != target.old_commit && a.revision != target.new_commit {
        return None;
    }
    if a.lines.end <= a.lines.start {
        return None;
    }
    let content = with_marker(&finding_text(finding), &finding.id.0.to_string(), attempt)?;
    if content.len() > MAX_CONTENT_LEN {
        return None;
    }
    Some(json!({
        "projectId": target.project_id,
        "mark": {
            "commitHash": a.revision,
            "path": a.path,
            "range": {
                "fromRow": a.lines.start,
                "fromColumn": -1,
                "toRow": a.lines.end - 1,
                "toColumn": -1,
                "tabWidth": 1
            }
        },
        "compareContext": {
            "oldCommitHash": target.old_commit,
            "newCommitHash": target.new_commit,
            "pullRequestId": target.pull_request_id
        },
        "content": content
    }))
}

/// The text of a finding with where it is: the text, then the path, the
/// lines (1-based, as a person counts them) and the revision, then the
/// anchored lines in a fenced code block. It has no marker. A provider puts it
/// where the finding cannot be an inline comment. Its line ends are LF only
/// (`lf_line_ends`), also in the path and the anchored lines.
pub fn located_text(f: &Finding) -> String {
    let a = &f.anchor;
    let first = a.lines.start + 1;
    let last = a.lines.end.max(first);
    let place = if last > first {
        format!("lines {first} to {last}")
    } else {
        format!("line {first}")
    };
    let short: String = a.revision.chars().take(12).collect();
    let mut body = format!(
        "{}\n\n{}, {} (revision {})",
        finding_text(f),
        code_span(&a.path),
        place,
        short
    );
    if let Some(text) = a.text.as_deref().map(lf_line_ends) {
        // The lines are code of the pull request author, and OneDev and GitHub
        // render a comment as Markdown: a quote would turn `[t](url)` into a live link,
        // `![](url)` into a fetched image and `# x` into a heading, under the
        // reviewer's name. A fenced code block renders nothing. Its fence is
        // longer than any run of backticks in the text, so the text cannot end
        // the block.
        let shown: Vec<&str> = text.lines().take(MAX_QUOTED_LINES).collect();
        let fence = "`".repeat(backtick_run(&text).max(2) + 1);
        body.push_str(&format!(":\n\n{fence}\n{}", shown.join("\n")));
        if text.lines().count() > MAX_QUOTED_LINES {
            body.push_str("\n…");
        }
        body.push_str(&format!("\n{fence}"));
    }
    lf_line_ends(&body)
}

/// The body of `POST /~api/pull-request-comments` for a finding that cannot be
/// an inline comment (Q70): the text, then the path, the lines (1-based, as a
/// person counts them) and the anchored text, then the marker. `user_id` must
/// be the ID of the signed-in user: OneDev refuses a comment of another user
/// unless the caller is an administrator. `None` when the text is too long or
/// the attempt ID is not safe for a marker.
pub fn pull_request_comment_body(
    request_id: u64,
    user_id: u64,
    finding: &Finding,
    attempt: &str,
) -> Option<Value> {
    let body = located_text(finding);
    let content = with_marker(&body, &finding.id.0.to_string(), attempt)?;
    if content.len() > MAX_CONTENT_LEN {
        return None;
    }
    Some(json!({ "requestId": request_id, "userId": user_id, "content": content }))
}

/// Why a finding cannot go, if it cannot, from the texts that Publish can
/// send for it: the text of an inline comment ([`finding_text`]) and the text
/// of a pull request comment ([`located_text`]). Both are checked, because
/// OneDev can refuse the inline comment and then the other text goes.
///
/// - A text that leaves a code block open is refused: the marker after it
///   would be inside the block, so it would show (the rule of GitHub,
///   [`leaves_fence_open`]).
/// - A text whose marker is not exactly once a line outside a code block is
///   refused. The marker check of a retry must find one comment, so the text
///   is counted with the same code before it goes.
///
/// `None` also when the attempt ID is not safe: the body builders refuse that.
pub fn refusal(f: &Finding, attempt: &str) -> Option<String> {
    let id = f.id.0.to_string();
    for text in [finding_text(f), located_text(f)] {
        if leaves_fence_open(&text) {
            return Some(OPEN_FENCE.to_owned());
        }
        let content = with_marker(&text, &id, attempt)?;
        if count_marked_lines([content.as_str()], &id, attempt) != Some(1) {
            return Some(NOT_FOUND_ONCE.to_owned());
        }
    }
    None
}

const OPEN_FENCE: &str = "the text leaves a code block (``` or ~~~) open before the marker: start the code block on its own line after a line of text, and close it";

const NOT_FOUND_ONCE: &str =
    "Diffy does not find its marker exactly once in the text to send, so it does not send it";

/// What a publication needs besides the findings. `attempt` is the ID of this
/// publication: a retry of it uses the same ID, so the comments that the first
/// try made are found by their marker. Another publication has another ID.
#[derive(Clone, Copy, Debug)]
pub struct Publication<'a> {
    pub instance: &'a InstanceUrl,
    pub token: &'a str,
    pub target: CompareTarget<'a>,
    /// The ID of the signed-in user, for the pull request comment.
    pub user_id: u64,
    pub attempt: &'a str,
}

#[derive(Deserialize)]
struct Existing {
    id: u64,
    #[serde(default)]
    content: Option<String>,
}

/// A comment that is already on the pull request.
struct Remote {
    id: u64,
    content: String,
}

fn read_comments(
    transport: &dyn Transport,
    url: &str,
    token: &str,
    what: &str,
) -> Result<Vec<Remote>, String> {
    let r = transport
        .get(url, token)
        .map_err(|why| format!("the {what} could not be read: {why}"))?;
    if r.status == 401 {
        return Err("the server did not accept the token (401): add a new token".to_owned());
    }
    if r.status != 200 {
        return Err(format!(
            "the {what} could not be read: the server answered with the status {}",
            r.status
        ));
    }
    let list: Vec<Existing> = serde_json::from_str(&r.body)
        .map_err(|_| format!("the {what} are not a list that Diffy can read"))?;
    Ok(list
        .into_iter()
        .map(|c| Remote {
            id: c.id,
            content: c.content.unwrap_or_default(),
        })
        .collect())
}

/// What a publication gave: the outcome of each finding, in the order of the
/// input, and whether the server refused the token (401) on the way. A refused
/// token stops the publication, and what was published before it stays known.
#[derive(Debug, PartialEq, Eq)]
pub struct Published {
    pub results: Vec<(u64, Outcome)>,
    pub token_refused: bool,
    /// The findings that are `Published` because the marker of an earlier
    /// review was found ([`Earlier`]): nothing was sent for them.
    pub earlier: Vec<u64>,
    /// A create call got no clear answer: the comment may exist.
    pub unknown: bool,
}

/// A carried finding of this publication, and its copies in the earlier
/// reviews of the same pull request that published (D6). Each copy is the
/// finding ID in that review and the attempt ID of that review. The caller
/// only reads the attempt IDs: it never makes one for an earlier review.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Earlier {
    /// The ID of the finding in this publication.
    pub finding: u64,
    pub copies: Vec<(u64, String)>,
    /// Why the finding waits, when an earlier review got no clear answer and
    /// is in its quiet time. It applies only when no copy is found.
    pub wait: Option<String>,
}

/// The answer of one create call.
enum Sent {
    /// 200 with the ID of the new comment.
    Created(String),
    /// No answer, or an answer that is not a comment ID: the comment may exist.
    Unknown(String),
    TokenRefused,
    Status(u16, String),
}

fn send(transport: &dyn Transport, url: &str, token: &str, body: &Value) -> Sent {
    match transport.post_json(url, token, &body.to_string()) {
        Err(why) => Sent::Unknown(why),
        Ok(r) => match r.status {
            // A bare number. Anything else with a 200 (a page from a proxy) is
            // not an ID, and the comment may still have been made.
            200 => match r.body.trim().parse::<u64>() {
                Ok(id) => Sent::Created(id.to_string()),
                Err(_) => {
                    Sent::Unknown("the server answered 200 but not with a comment ID".to_owned())
                }
            },
            401 => Sent::TokenRefused,
            status => Sent::Status(status, r.body),
        },
    }
}

/// The 406 answers of the inline create that mean "OneDev cannot place this
/// comment here" (`CodeCommentResource.createComment`, v17.2.4). The same call
/// also answers 406 for a bad commit, a wrong project or an invalid range,
/// which are bugs of Diffy or of its input: they must be seen, not hidden as a
/// pull request comment that a retry would then keep.
fn cannot_place(answer: &str) -> bool {
    [
        "Comment range must be within a diff hunk",
        "Comment range is outside the file",
        "Comment path must refer to a text file",
    ]
    .iter()
    .any(|m| answer.contains(m))
}

fn status_reason(status: u16, answer: &str) -> String {
    let answer: String = answer.trim().chars().take(200).collect();
    if answer.is_empty() {
        format!("the server answered with the status {status}")
    } else {
        format!("the server answered with the status {status}: {answer}")
    }
}

fn unknown(why: &str) -> Outcome {
    Outcome::Failed {
        reason: format!("the result is unknown, publish again and Diffy checks first: {why}"),
    }
}

/// Publish findings to a pull request, one operation for each finding, and
/// say what happened to each (ADR 0003). The order of the steps is the safety:
///
/// 1. Read the comments that are on the pull request. If that fails, nothing
///    is sent: a retry must not make a duplicate, and without the list it
///    cannot be known. (A 401 here is an error too: nothing was sent yet.)
/// 2. A finding whose marker is already there is not sent again: it is
///    `Published` with the ID of the comment that is there. More than one
///    comment with the marker is a duplicate that a person must look at, and
///    nothing more is sent for that finding. A finding that is listed twice is
///    sent once.
/// 3. A finding that [`refusal`] refuses is `Unsupported`, and nothing is
///    sent for it.
/// 4. Otherwise the finding goes as an inline comment. If OneDev answers that
///    it cannot place the comment ([`cannot_place`]), or the finding cannot be
///    inline at all, it goes as a pull request comment with its path, its
///    lines and its text (Q70). Any other answer is a `Failed` for that
///    finding, with the server's words, and it is not tried as a pull request
///    comment.
/// 5. A 401 stops the publication (`token_refused`). A request that got no
///    answer, or an answer that is not a comment ID, may have made the
///    comment: its finding is `Failed` with "the result is unknown", the
///    publication stops, the rest are `Failed` with "not sent", and the next
///    try reads the comments first and finds whatever did arrive.
pub fn publish_findings(
    p: &Publication<'_>,
    findings: &[Finding],
    transport: &dyn Transport,
) -> Result<Published, String> {
    publish_findings_with(p, findings, &[], transport)
}

/// [`publish_findings`], with the copies of the carried findings in earlier
/// reviews. After its own marker, a carried finding is looked for under each
/// copy in `earlier`, in the comments that were read. A copy that is there
/// once means that an earlier review published the finding: it is
/// `Published` with the ID of that comment, it is in [`Published::earlier`],
/// and nothing is sent. A copy that is there more than once is `Failed`, for
/// a person to look at. With no copy found, a finding with a `wait` is
/// `Failed` with that reason, and nothing is sent for it.
pub fn publish_findings_with(
    p: &Publication<'_>,
    findings: &[Finding],
    earlier: &[Earlier],
    transport: &dyn Transport,
) -> Result<Published, String> {
    let id = p.target.pull_request_id;
    let mut remote = read_comments(
        transport,
        &p.instance.api_path(&format!("pulls/{id}/code-comments")),
        p.token,
        "code comments",
    )?;
    remote.extend(read_comments(
        transport,
        &p.instance.api_path(&format!("pulls/{id}/comments")),
        p.token,
        "pull request comments",
    )?);

    let code_url = p.instance.api_path("code-comments");
    let pr_url = p.instance.api_path("pull-request-comments");
    let mut results = Vec::with_capacity(findings.len());
    let mut token_refused = false;
    let mut stopped: Option<&str> = None;
    let mut seen = std::collections::HashSet::new();
    let mut found_earlier = Vec::new();
    let mut unknown_answer = false;
    let marked_by = |fid: u64, attempt: &str| -> Vec<u64> {
        remote
            .iter()
            .filter(|c| count_marked([c.content.as_str()], &fid.to_string(), attempt) == Some(1))
            .map(|c| c.id)
            .collect()
    };
    for f in findings {
        let fid = f.id.0;
        if let Some(why) = stopped {
            let reason = format!("not sent: {why}");
            results.push((fid, Outcome::Failed { reason }));
            continue;
        }
        if !seen.insert(fid) {
            let reason = "this finding is listed twice: it is sent once".to_owned();
            results.push((fid, Outcome::Failed { reason }));
            continue;
        }
        let marked = marked_by(fid, p.attempt);
        match marked.len() {
            0 => {}
            1 => {
                let remote_id = marked[0].to_string();
                results.push((fid, Outcome::Published { remote_id }));
                continue;
            }
            n => {
                let reason =
                    format!("{n} comments have the marker of this finding: a person must look");
                results.push((fid, Outcome::Failed { reason }));
                continue;
            }
        }
        // A carried finding: the copies of the earlier reviews.
        if let Some(e) = earlier.iter().find(|e| e.finding == fid) {
            let outcome = e
                .copies
                .iter()
                .map(|(cfid, attempt)| marked_by(*cfid, attempt))
                .find(|m| !m.is_empty())
                .map(|m| match m.as_slice() {
                    [one] => {
                        found_earlier.push(fid);
                        Outcome::Published {
                            remote_id: one.to_string(),
                        }
                    }
                    many => Outcome::Failed {
                        reason: format!(
                            "{} comments have the marker of this finding by a review of earlier commits of this pull request: a person must look",
                            many.len()
                        ),
                    },
                })
                .or_else(|| {
                    e.wait.clone().map(|reason| Outcome::Failed { reason })
                });
            if let Some(o) = outcome {
                results.push((fid, o));
                continue;
            }
        }
        // Nothing is sent for a finding whose text could show its marker or
        // hide it from the marker check.
        if let Some(reason) = refusal(f, p.attempt) {
            results.push((fid, Outcome::Unsupported { reason }));
            continue;
        }
        // The inline comment first, when the finding can be one.
        if let Some(body) = code_comment_body(&p.target, f, p.attempt) {
            match send(transport, &code_url, p.token, &body) {
                Sent::Created(remote_id) => {
                    results.push((fid, Outcome::Published { remote_id }));
                    continue;
                }
                Sent::Unknown(why) => {
                    results.push((fid, unknown(&why)));
                    unknown_answer = true;
                    stopped = Some("an earlier request did not get a clear answer");
                    continue;
                }
                Sent::TokenRefused => {
                    let reason =
                        "the server did not accept the token (401): add a new token".to_owned();
                    results.push((fid, Outcome::Failed { reason }));
                    token_refused = true;
                    stopped = Some("the server refused the token (401)");
                    continue;
                }
                Sent::Status(406, answer) if cannot_place(&answer) => {} // the fallback
                Sent::Status(status, answer) => {
                    results.push((
                        fid,
                        Outcome::Failed {
                            reason: status_reason(status, &answer),
                        },
                    ));
                    continue;
                }
            }
        }
        let Some(body) = pull_request_comment_body(id, p.user_id, f, p.attempt) else {
            let reason =
                "the finding is too long for a comment, or its attempt ID is not safe".to_owned();
            results.push((fid, Outcome::Unsupported { reason }));
            continue;
        };
        match send(transport, &pr_url, p.token, &body) {
            Sent::Created(remote_id) => results.push((fid, Outcome::Published { remote_id })),
            Sent::Unknown(why) => {
                results.push((fid, unknown(&why)));
                unknown_answer = true;
                stopped = Some("an earlier request did not get a clear answer");
            }
            Sent::TokenRefused => {
                let reason =
                    "the server did not accept the token (401): add a new token".to_owned();
                results.push((fid, Outcome::Failed { reason }));
                token_refused = true;
                stopped = Some("the server refused the token (401)");
            }
            Sent::Status(status, answer) => {
                results.push((
                    fid,
                    Outcome::Failed {
                        reason: status_reason(status, &answer),
                    },
                ));
            }
        }
    }
    Ok(Published {
        results,
        token_refused,
        earlier: found_earlier,
        unknown: unknown_answer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marker::count_marked;
    use diffy_review::{Anchor, FindingId};

    fn finding(path: &str, lines: std::ops::Range<u32>, text: Option<&str>) -> Finding {
        Finding {
            id: FindingId(7),
            anchor: Anchor {
                path: path.into(),
                revision: "head1234567890abcdef".into(),
                lines,
                text: text.map(Into::into),
            },
            severity: Severity::Major,
            category: Category::Security,
            notes: "  Check the input.  ".into(),
            resolved: false,
            carried_from: None,
        }
    }

    const TARGET: CompareTarget<'static> = CompareTarget {
        project_id: 8,
        pull_request_id: 74,
        old_commit: "base1234567890abcdef",
        new_commit: "head1234567890abcdef",
    };

    #[test]
    fn an_inline_comment_body_has_the_documented_shape() {
        let f = finding("src/lib.rs", 9..12, None);
        let body = code_comment_body(&TARGET, &f, "a1").unwrap();
        let content = "**major** security: Check the input.\n\n<!-- diffy:f=7 a=a1 -->";
        assert_eq!(
            body,
            json!({
                "projectId": 8,
                "mark": {
                    "commitHash": "head1234567890abcdef",
                    "path": "src/lib.rs",
                    "range": {"fromRow": 9, "fromColumn": -1, "toRow": 11, "toColumn": -1, "tabWidth": 1}
                },
                "compareContext": {
                    "oldCommitHash": "base1234567890abcdef",
                    "newCommitHash": "head1234567890abcdef",
                    "pullRequestId": 74
                },
                "content": content
            })
        );
        // One line: from and to are the same row.
        let one = code_comment_body(&TARGET, &finding("a", 4..5, None), "a1").unwrap();
        assert_eq!(one["mark"]["range"]["fromRow"], 4);
        assert_eq!(one["mark"]["range"]["toRow"], 4);
    }

    #[test]
    fn a_finding_on_the_base_side_is_an_inline_comment_on_the_base_commit() {
        let mut f = finding("a", 0..1, None);
        f.anchor.revision = TARGET.old_commit.into();
        let body = code_comment_body(&TARGET, &f, "a1").unwrap();
        assert_eq!(body["mark"]["commitHash"], "base1234567890abcdef");
    }

    #[test]
    fn what_cannot_be_inline_is_none() {
        let ok = finding("a", 0..1, None);
        let mut other = ok.clone();
        other.anchor.revision = "some-other-commit".into();
        assert!(
            code_comment_body(&TARGET, &other, "a1").is_none(),
            "not a comparison commit"
        );
        assert!(
            code_comment_body(&TARGET, &finding("a", 3..3, None), "a1").is_none(),
            "no line"
        );
        assert!(
            code_comment_body(&TARGET, &ok, "a b").is_none(),
            "an unsafe attempt ID"
        );
        let mut long = ok.clone();
        long.notes = "x".repeat(MAX_CONTENT_LEN);
        assert!(
            code_comment_body(&TARGET, &long, "a1").is_none(),
            "too long"
        );
        assert!(
            pull_request_comment_body(74, 2, &long, "a1").is_none(),
            "too long"
        );
        assert!(pull_request_comment_body(74, 2, &ok, "bad id").is_none());
    }

    #[test]
    fn a_pull_request_comment_has_the_place_the_text_and_the_marker() {
        let f = finding(
            "src/lib.rs",
            9..12,
            Some("let a = 1;\nlet b = 2;\nlet c = 3;"),
        );
        let body = pull_request_comment_body(74, 2, &f, "a1").unwrap();
        assert_eq!(body["requestId"], 74);
        assert_eq!(body["userId"], 2);
        let content = body["content"].as_str().unwrap();
        assert_eq!(
            content,
            "**major** security: Check the input.\n\n`src/lib.rs`, lines 10 to 12 (revision head12345678):\n\n```\nlet a = 1;\nlet b = 2;\nlet c = 3;\n```\n\n<!-- diffy:f=7 a=a1 -->"
        );
        // A single line, and a finding with no kept text.
        let one = pull_request_comment_body(74, 2, &finding("a.rs", 4..5, None), "a1").unwrap();
        let text = one["content"].as_str().unwrap();
        assert!(text.contains("`a.rs`, line 5 (revision"), "{text}");
        assert!(!text.contains("```"), "no code block without text: {text}");
    }

    #[test]
    fn a_long_quote_is_cut_and_a_path_cannot_end_the_code_span() {
        let many: String = (1..=30).map(|i| format!("l{i}\n")).collect();
        let f = finding("we`ird``path", 0..30, Some(&many));
        let content = pull_request_comment_body(1, 1, &f, "a1").unwrap()["content"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(content.contains("```we`ird``path```"), "{content}");
        assert!(content.contains("\nl20\n…\n```"), "{content}");
        assert!(!content.contains("l21"), "{content}");
        // A path that starts or ends with a backtick gets a longer fence and a space.
        assert_eq!(code_span("`x"), "`` `x ``");
        assert_eq!(code_span("plain"), "`plain`");
    }

    #[test]
    fn each_body_is_found_again_by_its_marker_and_a_note_cannot_fake_one() {
        let mut f = finding("a", 0..1, Some("t"));
        // A note that carries a marker line of its own, for another finding.
        f.notes = "see\n<!-- diffy:f=99 a=a1 -->".into();
        let inline = code_comment_body(&TARGET, &f, "a1").unwrap();
        let fallback = pull_request_comment_body(74, 2, &f, "a1").unwrap();
        for body in [&inline, &fallback] {
            let c = body["content"].as_str().unwrap();
            assert_eq!(count_marked([c], "7", "a1"), Some(1), "its own marker: {c}");
            assert_eq!(
                count_marked([c], "99", "a1"),
                Some(0),
                "not the note's: {c}"
            );
            assert_eq!(count_marked([c], "7", "a2"), Some(0), "another attempt");
        }
    }

    #[test]
    fn a_lone_carriage_return_in_a_note_is_sent_as_a_line_feed() {
        let mut f = finding("a", 0..1, Some("x\ry"));
        f.notes = "a\r```\rcode\r\n```".into();
        let inline = code_comment_body(&TARGET, &f, "a1").unwrap();
        let fallback = pull_request_comment_body(74, 2, &f, "a1").unwrap();
        for body in [&inline, &fallback] {
            let c = body["content"].as_str().unwrap();
            assert!(!c.contains('\r'), "{c:?}");
            assert!(
                c.starts_with("**major** security: a\n```\ncode\n```\n\n"),
                "{c:?}"
            );
            assert_eq!(count_marked([c], "7", "a1"), Some(1), "{c:?}");
        }
    }

    #[test]
    fn the_quoted_code_is_a_fenced_block_that_renders_nothing() {
        // Code of the pull request author that Markdown would turn into a link,
        // an image, an unclosed comment and a closing fence.
        let text = "[click](https://evil.example)\n![i](https://evil.example/x.png)\n<!-- unclosed\n```\n# a heading";
        let f = finding("src/a.rs", 0..5, Some(text));
        let c = pull_request_comment_body(1, 1, &f, "a1").unwrap()["content"]
            .as_str()
            .unwrap()
            .to_owned();
        // The text has a run of three backticks, so the fence has four.
        let expected_tail = "````\n[click](https://evil.example)\n![i](https://evil.example/x.png)\n<!-- unclosed\n```\n# a heading\n````\n\n<!-- diffy:f=7 a=a1 -->";
        assert!(c.ends_with(expected_tail), "{c}");
        assert_eq!(count_marked([c.as_str()], "7", "a1"), Some(1));
    }

    use crate::onedev::Response;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    type Post = Result<(u16, String), String>;

    /// A server that answers the two lists and the two creates from a script,
    /// and records each POST as (url, token, body).
    struct Fake {
        code_list: (u16, String),
        pr_list: (u16, String),
        code_posts: RefCell<VecDeque<Post>>,
        pr_posts: RefCell<VecDeque<Post>>,
        sent: RefCell<Vec<(String, String, String)>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                code_list: (200, "[]".into()),
                pr_list: (200, "[]".into()),
                code_posts: RefCell::default(),
                pr_posts: RefCell::default(),
                sent: RefCell::default(),
            }
        }
        fn code(self, posts: Vec<Post>) -> Self {
            *self.code_posts.borrow_mut() = posts.into();
            self
        }
        fn pr(self, posts: Vec<Post>) -> Self {
            *self.pr_posts.borrow_mut() = posts.into();
            self
        }
        fn urls(&self) -> Vec<String> {
            self.sent
                .borrow()
                .iter()
                .map(|(u, _, _)| u.clone())
                .collect()
        }
    }

    impl Transport for Fake {
        fn get(&self, url: &str, _token: &str) -> Result<Response, String> {
            let (status, body) = if url.ends_with("/code-comments") {
                self.code_list.clone()
            } else if url.ends_with("/comments") {
                self.pr_list.clone()
            } else {
                panic!("unexpected GET {url}");
            };
            Ok(Response::new(status, body))
        }
        fn post_json(&self, url: &str, token: &str, body: &str) -> Result<Response, String> {
            self.sent
                .borrow_mut()
                .push((url.into(), token.into(), body.into()));
            let queue = if url.ends_with("/code-comments") {
                &self.code_posts
            } else {
                &self.pr_posts
            };
            match queue.borrow_mut().pop_front().expect("an unexpected POST") {
                Ok((status, body)) => Ok(Response::new(status, body)),
                Err(why) => Err(why),
            }
        }
    }

    /// The outcomes only: most tests do not look at `token_refused`.
    fn publish(
        p: &Publication<'_>,
        f: &[Finding],
        t: &dyn Transport,
    ) -> Result<Vec<(u64, Outcome)>, String> {
        publish_findings(p, f, t).map(|r| r.results)
    }

    fn ok(id: &str) -> Post {
        Ok((200, id.into()))
    }

    fn with_id(id: u64, path: &str) -> Finding {
        let mut f = finding(path, 0..2, Some("a\nb"));
        f.id = FindingId(id);
        f
    }

    fn publication<'a>(i: &'a InstanceUrl, attempt: &'a str) -> Publication<'a> {
        Publication {
            instance: i,
            token: "tok-1",
            target: TARGET,
            user_id: 2,
            attempt,
        }
    }

    fn instance() -> InstanceUrl {
        InstanceUrl::parse("https://h.example").unwrap()
    }

    #[test]
    fn findings_are_published_as_inline_comments_with_the_token_after_reading_the_lists() {
        let (i, fake) = (instance(), Fake::new().code(vec![ok("101"), ok("102")]));
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), with_id(8, "b.rs")],
            &fake,
        )
        .unwrap();
        assert_eq!(
            got,
            vec![
                (
                    7,
                    Outcome::Published {
                        remote_id: "101".into()
                    }
                ),
                (
                    8,
                    Outcome::Published {
                        remote_id: "102".into()
                    }
                ),
            ]
        );
        assert_eq!(fake.urls(), vec!["https://h.example/~api/code-comments"; 2]);
        assert!(
            fake.sent
                .borrow()
                .iter()
                .all(|(_, token, _)| token == "tok-1")
        );
        let body: Value = serde_json::from_str(&fake.sent.borrow()[1].2).unwrap();
        assert_eq!(body["mark"]["path"], "b.rs");
        assert!(
            body["content"]
                .as_str()
                .unwrap()
                .ends_with("<!-- diffy:f=8 a=a1 -->")
        );
    }

    #[test]
    fn a_finding_that_is_already_there_is_not_sent_again() {
        let mut fake = Fake::new().code(vec![ok("102")]);
        // The first try made finding 7 as an inline comment, and finding 8 as a pull request comment.
        fake.code_list = (
            200,
            r#"[{"id":55,"content":"x\n\n<!-- diffy:f=7 a=a1 -->"},{"id":56}]"#.into(),
        );
        fake.pr_list = (
            200,
            r#"[{"id":60,"content":"y\n\n<!-- diffy:f=8 a=a1 -->"}]"#.into(),
        );
        let i = instance();
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), with_id(8, "b.rs"), with_id(9, "c.rs")],
            &fake,
        )
        .unwrap();
        assert_eq!(
            got[0],
            (
                7,
                Outcome::Published {
                    remote_id: "55".into()
                }
            )
        );
        assert_eq!(
            got[1],
            (
                8,
                Outcome::Published {
                    remote_id: "60".into()
                }
            )
        );
        assert_eq!(
            got[2],
            (
                9,
                Outcome::Published {
                    remote_id: "102".into()
                }
            )
        );
        assert_eq!(fake.sent.borrow().len(), 1, "only finding 9 was sent");
        // The marker of another attempt is not this publication's.
        let mut other = Fake::new().code(vec![ok("1")]);
        other.code_list = (
            200,
            r#"[{"id":55,"content":"x\n\n<!-- diffy:f=7 a=a0 -->"}]"#.into(),
        );
        publish(&publication(&i, "a1"), &[with_id(7, "a.rs")], &other).unwrap();
        assert_eq!(other.sent.borrow().len(), 1);
    }

    #[test]
    fn two_comments_with_one_marker_are_a_duplicate_that_nothing_more_is_sent_for() {
        let mut fake = Fake::new();
        fake.code_list = (200, r#"[{"id":1,"content":"\n<!-- diffy:f=7 a=a1 -->"},{"id":2,"content":"\n<!-- diffy:f=7 a=a1 -->"}]"#.into());
        let i = instance();
        let got = publish(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
        match &got[0].1 {
            Outcome::Failed { reason } => assert!(reason.contains("2 comments"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(fake.sent.borrow().is_empty());
    }

    #[test]
    fn a_406_falls_back_to_a_pull_request_comment_and_a_finding_that_cannot_be_inline_goes_straight_there()
     {
        let i = instance();
        let fake = Fake::new()
            .code(vec![Ok((
                406,
                "Comment range must be within a diff hunk".into(),
            ))])
            .pr(vec![ok("900"), ok("901")]);
        let mut elsewhere = with_id(8, "b.rs");
        elsewhere.anchor.revision = "some-other-commit".into();
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), elsewhere],
            &fake,
        )
        .unwrap();
        assert_eq!(
            got[0],
            (
                7,
                Outcome::Published {
                    remote_id: "900".into()
                }
            )
        );
        assert_eq!(
            got[1],
            (
                8,
                Outcome::Published {
                    remote_id: "901".into()
                }
            )
        );
        assert_eq!(
            fake.urls(),
            vec![
                "https://h.example/~api/code-comments",
                "https://h.example/~api/pull-request-comments",
                "https://h.example/~api/pull-request-comments",
            ],
            "finding 8 was never tried inline"
        );
        let body: Value = serde_json::from_str(&fake.sent.borrow()[1].2).unwrap();
        assert_eq!(
            (body["requestId"].as_u64(), body["userId"].as_u64()),
            (Some(74), Some(2))
        );
        assert!(
            body["content"]
                .as_str()
                .unwrap()
                .contains("`a.rs`, lines 1 to 2")
        );
    }

    #[test]
    fn another_status_is_a_failure_without_a_fallback_and_a_failed_fallback_is_a_failure() {
        let i = instance();
        let hunk = "Comment range must be within a diff hunk";
        let fake = Fake::new()
            .code(vec![Ok((500, String::new())), Ok((406, hunk.into()))])
            .pr(vec![Ok((500, String::new()))]);
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), with_id(8, "b.rs")],
            &fake,
        )
        .unwrap();
        for (_, outcome) in &got {
            match outcome {
                Outcome::Failed { reason } => assert!(reason.contains("500"), "{reason}"),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(
            fake.urls().len(),
            3,
            "7 inline once (a 500 has no fallback); 8 inline, then its fallback"
        );
    }

    #[test]
    fn only_a_placement_406_falls_back_and_any_other_406_is_seen() {
        let i = instance();
        for placement in [
            "Comment range must be within a diff hunk",
            "Comment range is outside the file",
            "Comment path must refer to a text file at the specified commit",
        ] {
            let fake = Fake::new()
                .code(vec![Ok((406, placement.into()))])
                .pr(vec![ok("900")]);
            let got = publish(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
            assert_eq!(
                got[0].1,
                Outcome::Published {
                    remote_id: "900".into()
                },
                "{placement}"
            );
        }
        // These 406 answers are bugs of Diffy or of its input: no pull request comment.
        for bug in [
            "A full commit hash is required",
            "Commit does not exist in the comment project",
            "Pull request must belong to the comment project",
            "Comment commit must be one of the comparison commits",
            "Invalid comment range",
            "",
        ] {
            let fake = Fake::new().code(vec![Ok((406, bug.into()))]);
            let got = publish(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
            match &got[0].1 {
                Outcome::Failed { reason } => {
                    assert!(reason.contains("406") && reason.contains(bug), "{reason}")
                }
                other => panic!("{bug:?}: {other:?}"),
            }
            assert_eq!(fake.urls().len(), 1, "{bug:?}: no fallback");
        }
    }
    #[test]
    fn a_401_stops_the_run_and_keeps_what_was_done_and_a_dead_connection_stops_it_as_unknown() {
        let i = instance();
        let fake = Fake::new().code(vec![ok("1"), Ok((401, String::new()))]);
        let done = publish_findings(
            &publication(&i, "a1"),
            &[with_id(7, "a"), with_id(8, "b"), with_id(9, "c")],
            &fake,
        )
        .unwrap();
        assert!(done.token_refused);
        assert_eq!(
            done.results[0],
            (
                7,
                Outcome::Published {
                    remote_id: "1".into()
                }
            ),
            "what was published stays known"
        );
        match (&done.results[1].1, &done.results[2].1) {
            (Outcome::Failed { reason: a }, Outcome::Failed { reason: b }) => {
                assert!(a.contains("401") && !a.contains("tok-1"), "{a}");
                assert!(b.contains("not sent") && b.contains("401"), "{b}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fake.sent.borrow().len(), 2, "finding 9 was not sent");

        let fake = Fake::new().code(vec![Err("timed out".into())]);
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a"), with_id(8, "b")],
            &fake,
        )
        .unwrap();
        match (&got[0].1, &got[1].1) {
            (Outcome::Failed { reason: a }, Outcome::Failed { reason: b }) => {
                assert!(
                    a.contains("result is unknown") && a.contains("timed out"),
                    "{a}"
                );
                assert!(b.contains("not sent"), "{b}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fake.sent.borrow().len(), 1);
    }
    #[test]
    fn nothing_is_sent_when_the_lists_cannot_be_read() {
        let i = instance();
        let p = publication(&i, "a1");
        for (code, pr) in [
            ((500, String::new()), (200, "[]".to_owned())),
            ((200, "[]".to_owned()), (404, String::new())),
            ((200, "{}".to_owned()), (200, "[]".to_owned())),
            ((401, String::new()), (200, "[]".to_owned())),
        ] {
            let mut fake = Fake::new().code(vec![ok("1")]);
            fake.code_list = code;
            fake.pr_list = pr;
            assert!(publish(&p, &[with_id(7, "a")], &fake).is_err());
            assert!(fake.sent.borrow().is_empty(), "no POST without the lists");
        }
    }

    #[test]
    fn a_finding_that_is_too_long_is_unsupported_and_a_read_only_transport_cannot_publish() {
        let i = instance();
        let mut long = with_id(7, "a");
        long.notes = "x".repeat(MAX_CONTENT_LEN);
        let fake = Fake::new();
        let got = publish(&publication(&i, "a1"), &[long], &fake).unwrap();
        assert!(
            matches!(got[0].1, Outcome::Unsupported { .. }),
            "{:?}",
            got[0]
        );
        assert!(fake.sent.borrow().is_empty());

        struct ReadOnly;
        impl Transport for ReadOnly {
            fn get(&self, _: &str, _: &str) -> Result<Response, String> {
                Ok(Response::new(200, "[]"))
            }
        }
        let got = publish(&publication(&i, "a1"), &[with_id(7, "a")], &ReadOnly).unwrap();
        match &got[0].1 {
            Outcome::Failed { reason } => assert!(reason.contains("cannot write"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_200_that_is_not_a_comment_id_is_unknown_and_never_posted_again_as_a_fallback() {
        let i = instance();
        // A page from a proxy, or JSON in place of a bare number.
        for junk in [
            "<html>login</html>",
            "",
            "\"101\"",
            "{\"id\":101}",
            "-5",
            "12x",
        ] {
            let fake = Fake::new().code(vec![Ok((200, junk.into()))]);
            let got = publish(
                &publication(&i, "a1"),
                &[with_id(7, "a"), with_id(8, "b")],
                &fake,
            )
            .unwrap();
            match (&got[0].1, &got[1].1) {
                (Outcome::Failed { reason: a }, Outcome::Failed { reason: b }) => {
                    assert!(
                        a.contains("result is unknown") && a.contains("not with a comment ID"),
                        "{junk:?}: {a}"
                    );
                    assert!(b.contains("not sent"), "{junk:?}: {b}");
                }
                other => panic!("{junk:?}: {other:?}"),
            }
            assert_eq!(
                fake.urls().len(),
                1,
                "{junk:?}: the comment may exist, so no fallback and no more"
            );
        }
    }

    #[test]
    fn a_note_that_leaves_a_code_block_open_is_unsupported_as_a_line_and_a_body_comment() {
        let i = instance();
        // The prefix "**major** security: " makes the first fence plain text,
        // so the last fence opens a block. Text after a closing fence other
        // than spaces and tabs (here U+00A0) keeps the block open.
        let notes = [
            "```suggestion\nlet x = 1;\n```",
            "text\n```\nopen",
            "Use this:\n~~~\nlet x = 1;\n~~~\u{a0}\nmore",
        ];
        for note in notes {
            // A line comment (the revision is in the comparison), and a body
            // comment (the revision is not, so it goes as a pull request comment).
            for revision in [TARGET.new_commit, "elsewhere1234567890"] {
                let mut f = with_id(7, "a.rs");
                f.notes = note.into();
                f.anchor.revision = revision.into();
                assert!(refusal(&f, "a1").is_some(), "{note:?} {revision}");
                let fake = Fake::new();
                let got = publish(&publication(&i, "a1"), &[f], &fake).unwrap();
                match &got[0].1 {
                    Outcome::Unsupported { reason } => {
                        assert!(reason.contains("code block"), "{note:?}: {reason}")
                    }
                    other => panic!("{note:?} {revision}: {other:?}"),
                }
                assert!(fake.sent.borrow().is_empty(), "{note:?} {revision}");
            }
        }
        // A closed block, also with spaces and a tab after the closing fence, goes.
        let mut f = with_id(8, "a.rs");
        f.notes = "Use this:\n```\nlet x = 1;\n``` \t\nmore".into();
        assert_eq!(refusal(&f, "a1"), None);
        let fake = Fake::new().code(vec![ok("101")]);
        let got = publish(&publication(&i, "a1"), &[f], &fake).unwrap();
        assert!(matches!(got[0].1, Outcome::Published { .. }), "{got:?}");
    }

    #[test]
    fn a_text_with_its_marker_twice_is_unsupported_and_not_sent() {
        // The last check before a send counts the marker lines outside code
        // blocks, as GitHub does: the marker must be there exactly once.
        let i = instance();
        for revision in [TARGET.new_commit, "elsewhere1234567890"] {
            let mut f = with_id(7, "a.rs");
            f.anchor.revision = revision.into();
            f.notes = "see\n<!-- diffy:f=7 a=a1 -->\nmore".into();
            let fake = Fake::new();
            let got = publish(&publication(&i, "a1"), &[f], &fake).unwrap();
            match &got[0].1 {
                Outcome::Unsupported { reason } => {
                    assert!(reason.contains("exactly once"), "{reason}")
                }
                other => panic!("{revision}: {other:?}"),
            }
            assert!(fake.sent.borrow().is_empty(), "{revision}");
        }
        // The marker of another finding in a note is not this finding's marker.
        let mut f = with_id(7, "a.rs");
        f.notes = "see\n<!-- diffy:f=99 a=a1 -->".into();
        assert_eq!(refusal(&f, "a1"), None);
    }

    #[test]
    fn a_finding_listed_twice_is_sent_once() {
        let i = instance();
        let fake = Fake::new().code(vec![ok("101")]);
        let got = publish(
            &publication(&i, "a1"),
            &[with_id(7, "a"), with_id(7, "a")],
            &fake,
        )
        .unwrap();
        assert_eq!(
            got[0],
            (
                7,
                Outcome::Published {
                    remote_id: "101".into()
                }
            )
        );
        match &got[1].1 {
            Outcome::Failed { reason } => assert!(reason.contains("listed twice"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(fake.sent.borrow().len(), 1);
    }

    fn earlier(finding: u64, copies: &[(u64, &str)], wait: Option<&str>) -> Earlier {
        Earlier {
            finding,
            copies: copies.iter().map(|(f, a)| (*f, (*a).to_owned())).collect(),
            wait: wait.map(Into::into),
        }
    }

    #[test]
    fn a_carried_finding_found_under_an_earlier_review_is_not_sent() {
        let mut fake = Fake::new().code(vec![ok("102")]);
        // An earlier review (attempt e1) has finding 1 under another attempt
        // and finding 2 under its own: only the second is its copy.
        fake.code_list = (
            200,
            r#"[{"id":55,"content":"x\n\n<!-- diffy:f=2 a=e0 -->"},{"id":56,"content":"x\n\n<!-- diffy:f=2 a=e1 -->"}]"#.into(),
        );
        let i = instance();
        let e = [earlier(7, &[(1, "e0"), (2, "e1")], Some("wait"))];
        let done = publish_findings_with(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), with_id(8, "b.rs")],
            &e,
            &fake,
        )
        .unwrap();
        assert_eq!(
            done.results,
            vec![
                (
                    7,
                    Outcome::Published {
                        remote_id: "56".into()
                    }
                ),
                (
                    8,
                    Outcome::Published {
                        remote_id: "102".into()
                    }
                ),
            ]
        );
        assert_eq!(done.earlier, vec![7]);
        assert!(!done.unknown);
        assert_eq!(fake.urls().len(), 1, "only finding 8 is sent");
    }

    #[test]
    fn a_carried_finding_with_no_copy_found_waits_or_is_sent() {
        let i = instance();
        // Nothing is on the server. With a wait, it is not sent.
        let fake = Fake::new();
        let e = [earlier(7, &[(2, "e1")], Some("an earlier review waits"))];
        let done = publish_findings_with(&publication(&i, "a1"), &[with_id(7, "a.rs")], &e, &fake)
            .unwrap();
        assert_eq!(
            done.results,
            vec![(
                7,
                Outcome::Failed {
                    reason: "an earlier review waits".into()
                }
            )]
        );
        assert!(fake.urls().is_empty() && done.earlier.is_empty());
        // With no wait, it is sent.
        let fake = Fake::new().code(vec![ok("101")]);
        let e = [earlier(7, &[(2, "e1")], None)];
        let done = publish_findings_with(&publication(&i, "a1"), &[with_id(7, "a.rs")], &e, &fake)
            .unwrap();
        assert!(matches!(done.results[0].1, Outcome::Published { .. }));
        assert_eq!(fake.urls().len(), 1);
    }

    #[test]
    fn two_copies_of_an_earlier_marker_are_for_a_person_and_its_own_marker_comes_first() {
        let mut fake = Fake::new();
        fake.code_list = (
            200,
            r#"[{"id":55,"content":"x\n\n<!-- diffy:f=2 a=e1 -->"},{"id":56,"content":"y\n\n<!-- diffy:f=2 a=e1 -->"},{"id":57,"content":"z\n\n<!-- diffy:f=8 a=a1 -->"}]"#.into(),
        );
        let i = instance();
        let e = [
            earlier(7, &[(2, "e1")], None),
            earlier(8, &[(2, "e1")], None),
        ];
        let done = publish_findings_with(
            &publication(&i, "a1"),
            &[with_id(7, "a.rs"), with_id(8, "b.rs")],
            &e,
            &fake,
        )
        .unwrap();
        match &done.results[0] {
            (7, Outcome::Failed { reason }) => {
                assert!(reason.starts_with("2 comments") && reason.contains("earlier"))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            done.results[1],
            (
                8,
                Outcome::Published {
                    remote_id: "57".into()
                }
            )
        );
        assert!(
            done.earlier.is_empty(),
            "finding 8 was found by its own marker"
        );
        assert!(fake.urls().is_empty());
    }

    #[test]
    fn a_lost_answer_is_reported_as_unknown() {
        let i = instance();
        let fake = Fake::new().code(vec![Err("reset".into())]);
        let done = publish_findings(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
        assert!(done.unknown);
        let fake = Fake::new()
            .code(vec![Ok((
                406,
                "Comment range must be within a diff hunk".into(),
            ))])
            .pr(vec![Err("reset".into())]);
        let done = publish_findings(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
        assert!(done.unknown, "also for a pull request comment");
        let fake = Fake::new().code(vec![ok("1")]);
        let done = publish_findings(&publication(&i, "a1"), &[with_id(7, "a.rs")], &fake).unwrap();
        assert!(!done.unknown);
    }
}
