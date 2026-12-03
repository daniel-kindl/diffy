//! The bodies of the calls that publish a finding to OneDev (O-04). It builds
//! JSON and does no network access, so each rule is tested alone.
//!
//! A finding goes as an inline code comment (`POST /~api/code-comments`). OneDev
//! can refuse that comment (for example "Comment range must be within a diff
//! hunk", 406), and then the finding goes as a pull request comment with its
//! path, its lines, its text and the marker (Q70, `POST
//! /~api/pull-request-comments`). Each body ends with the hidden marker of ADR
//! 0003, so a retry can find the comment first ([`crate::onedev::count_marked`]).
//!
//! The shapes come from the OneDev v17.2.4 source (`CodeCommentResource.
//! createComment` and its `CodeCommentCreateData`, `PullRequestCommentResource.
//! create`) and the recorded Q49 run. Neither call was sent to a server by this
//! code: O-06 (#152) does that.

use crate::onedev::with_marker;
use diffy_review::{Category, Finding, Severity};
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
pub fn finding_text(f: &Finding) -> String {
    format!(
        "**{}** {}: {}",
        severity_word(f.severity),
        category_word(f.category),
        f.notes.trim()
    )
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
    let a = &finding.anchor;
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
        finding_text(finding),
        code_span(&a.path),
        place,
        short
    );
    if let Some(text) = &a.text {
        // The lines are code of the pull request author, and OneDev renders a
        // comment as Markdown: a quote would turn `[t](url)` into a live link,
        // `![](url)` into a fetched image and `# x` into a heading, under the
        // reviewer's name. A fenced code block renders nothing. Its fence is
        // longer than any run of backticks in the text, so the text cannot end
        // the block.
        let shown: Vec<&str> = text.lines().take(MAX_QUOTED_LINES).collect();
        let fence = "`".repeat(backtick_run(text).max(2) + 1);
        body.push_str(&format!(":\n\n{fence}\n{}", shown.join("\n")));
        if text.lines().count() > MAX_QUOTED_LINES {
            body.push_str("\n…");
        }
        body.push_str(&format!("\n{fence}"));
    }
    let content = with_marker(&body, &finding.id.0.to_string(), attempt)?;
    if content.len() > MAX_CONTENT_LEN {
        return None;
    }
    Some(json!({ "requestId": request_id, "userId": user_id, "content": content }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onedev::count_marked;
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
}
