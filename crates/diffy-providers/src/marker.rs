//! The hidden marker of a published finding (ADR 0003, Q34), for every
//! provider: `<!-- diffy:f=<finding-id> a=<attempt-id> -->`. Diffy writes it
//! on a line of its own, and a retry reads the remote comments for it before
//! it sends anything.

use crate::MARKER_START;

/// The hidden marker at the end of each published comment (ADR 0003, Q34):
/// `<!-- diffy:f=<finding-id> a=<attempt-id> -->`. The IDs are local. An ID
/// with a character outside `A-Z a-z 0-9 _ -` is refused, so a marker never
/// holds a path, a token or text that could end the comment early.
pub fn marker(finding: &str, attempt: &str) -> Option<String> {
    let ok = |id: &str| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    (ok(finding) && ok(attempt)).then(|| format!("{}f={finding} a={attempt} -->", MARKER_START))
}

/// A comment body with its marker on a line of its own at the end.
pub fn with_marker(body: &str, finding: &str, attempt: &str) -> Option<String> {
    let marker = marker(finding, attempt)?;
    let body = body.trim_end();
    // A comment that is only a marker says nothing, so it is refused.
    (!body.is_empty()).then(|| format!("{body}\n\n{marker}"))
}

/// How many of the given comment contents have this marker as the whole last
/// line. A retry reads the comments first: 0 means send, 1 means it was
/// published, and more than 1 means a duplicate that needs a person. A missing
/// marker is an unknown result, not a failure (ADR 0003).
pub fn count_marked<'a>(
    contents: impl IntoIterator<Item = &'a str>,
    finding: &str,
    attempt: &str,
) -> Option<usize> {
    let marker = marker(finding, attempt)?;
    Some(
        contents
            .into_iter()
            // The marker must be the whole last line, as `with_marker` writes
            // it. A quote (`> <!-- ... -->`) or text before it does not count.
            .filter(|c| c.trim_end().lines().next_back() == Some(marker.as_str()))
            .count(),
    )
}

/// How many lines of the given texts are this marker, whole and outside a
/// fenced code block. A review body holds one section for each finding, and
/// each section ends with its marker on a line of its own. A quote (`> ...`),
/// text before or after it on the line, and a line of quoted code in a fence
/// do not count. Line ends can be CRLF. `None` when an ID is not safe.
pub fn count_marked_lines<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    finding: &str,
    attempt: &str,
) -> Option<usize> {
    let marker = marker(finding, attempt)?;
    Some(
        texts
            .into_iter()
            .map(|text| outside_fences(text).filter(|line| *line == marker).count())
            .sum(),
    )
}

/// The lines of a text that are outside a fenced code block, with no space
/// at the end.
fn outside_fences(text: &str) -> impl Iterator<Item = &str> {
    let mut open = None;
    text.lines().filter_map(move |line| {
        let (next, inside) = fence_step(open, line);
        open = next;
        (!inside).then_some(line.trim_end())
    })
}

/// An open fence: its character and its length.
type Fence = (char, usize);

/// The fence on a line, if the line is one (CommonMark): at most 3 spaces,
/// then 3 or more backticks or tildes. The rest of a backtick fence has no
/// backtick. It gives the fence and the text after it.
fn fence_of(line: &str) -> Option<(Fence, &str)> {
    let body = line.trim_start_matches(' ');
    if line.len() - body.len() > 3 {
        return None;
    }
    let c = body.chars().next().filter(|&c| c == '`' || c == '~')?;
    let n = body.chars().take_while(|&x| x == c).count();
    let rest = &body[n..];
    (n >= 3 && !(c == '`' && rest.contains('`'))).then_some(((c, n), rest))
}

/// Whether a text is only spaces and tabs (or empty). CommonMark lets only
/// these follow a closing fence. Other Unicode white space, such as U+00A0,
/// makes the line text inside the block.
fn spaces_and_tabs(text: &str) -> bool {
    text.chars().all(|c| c == ' ' || c == '\t')
}

/// One line of a fence walk. A fence opens a block. A fence of the same
/// character, at least as long, with only spaces and tabs after it, closes
/// the block. It gives the new open fence, and whether the line is inside a
/// block (a fence line is).
fn fence_step(open: Option<Fence>, line: &str) -> (Option<Fence>, bool) {
    match (open, fence_of(line)) {
        (Some((c, n)), Some(((d, m), rest))) if c == d && m >= n && spaces_and_tabs(rest) => {
            (None, true)
        }
        (Some(f), _) => (Some(f), true),
        (None, Some((f, _))) => (Some(f), true),
        (None, None) => (None, false),
    }
}

/// Whether a text opens a fenced code block and does not close it. Such a
/// text is not published: the marker after it would be inside the block, so
/// it would show, and the count would not find it.
pub fn leaves_fence_open(text: &str) -> bool {
    text.lines()
        .fold(None, |open, line| fence_step(open, line).0)
        .is_some()
}

/// The text with each CRLF and each lone CR changed to LF. CommonMark ends a
/// line at a lone CR, and Rust `lines()` does not. So each text that goes out
/// gets LF line ends first, and the fence check and the marker count see the
/// lines that GitHub and OneDev see.
pub fn lf_line_ends(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Whether a text holds the start of a Diffy marker anywhere. Such a note is
/// not published: its marker could be taken for the marker of a finding.
pub fn holds_marker(text: &str) -> bool {
    text.contains(MARKER_START)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_is_built_for_safe_ids_only_and_found_again() {
        assert_eq!(
            marker("F1", "a23ba812").as_deref(),
            Some("<!-- diffy:f=F1 a=a23ba812 -->"),
            "the format of the Q49 run"
        );
        for bad in ["", "a b", "a-->b", "../x", "a\nb", "tok=1"] {
            assert!(
                marker(bad, "a").is_none() && marker("f", bad).is_none(),
                "{bad:?}"
            );
        }
        let body = with_marker("A note.\n\n", "F1", "a1").unwrap();
        assert_eq!(body, "A note.\n\n<!-- diffy:f=F1 a=a1 -->");
        let others = ["x", "<!-- diffy:f=F1 a=a2 -->", "<!-- diffy:f=F2 a=a1 -->"];
        let all = [body.as_str(), others[0], others[1], others[2]];
        assert_eq!(count_marked(all, "F1", "a1"), Some(1));
        assert_eq!(count_marked(all, "F9", "a1"), Some(0));
        assert_eq!(
            count_marked([body.as_str(), body.as_str()], "F1", "a1"),
            Some(2)
        );
        assert_eq!(count_marked(all, "bad id", "a1"), None);
        let m = marker("F1", "a1").unwrap();
        let quoted = format!("> {m}");
        let inline = format!("see {m}");
        let reply = format!("Re:\n{quoted}\n\nmine");
        assert_eq!(
            count_marked(
                [quoted.as_str(), inline.as_str(), reply.as_str()],
                "F1",
                "a1"
            ),
            Some(0)
        );
        assert_eq!(
            count_marked([m.as_str(), format!("x\n{m}\n").as_str()], "F1", "a1"),
            Some(2)
        );
        assert!(with_marker("", "F1", "a1").is_none() && with_marker(" \n", "F1", "a1").is_none());
    }

    #[test]
    fn a_marker_section_in_a_review_body_is_found() {
        let m = marker("7", "r1").unwrap();
        let body = format!(
            "Review from Diffy: 2 findings.\n\n---\n\n**major** tests: one\n\n{m}\n\n---\n\nnext\n\n<!-- diffy:f=8 a=r1 -->\n"
        );
        assert_eq!(count_marked_lines([body.as_str()], "7", "r1"), Some(1));
        assert_eq!(count_marked_lines([body.as_str()], "8", "r1"), Some(1));
        assert_eq!(count_marked_lines([body.as_str()], "9", "r1"), Some(0));
        assert_eq!(count_marked_lines([body.as_str()], "7", "r2"), Some(0));
        // GitHub can keep line ends as CRLF; the marker still counts.
        let crlf = body.replace('\n', "\r\n");
        assert_eq!(count_marked_lines([crlf.as_str()], "7", "r1"), Some(1));
        // Two bodies, or one body with the section twice, count twice.
        assert_eq!(
            count_marked_lines([body.as_str(), body.as_str()], "7", "r1"),
            Some(2)
        );
        assert_eq!(count_marked_lines([body.as_str()], "bad id", "r1"), None);
    }

    #[test]
    fn a_quoted_or_mid_line_marker_does_not_count() {
        let m = marker("7", "r1").unwrap();
        let quoted = format!("> {m}");
        let mid = format!("see {m} here");
        // Code of the pull request, quoted in a fence, is not a marker.
        let fenced = format!("text\n\n```\n{m}\n```\n");
        let long_fence = format!("````\n```\n{m}\n```\n````\n");
        let after = format!("```\ncode\n```\n\n{m}");
        for body in [&quoted, &mid, &fenced, &long_fence] {
            assert_eq!(
                count_marked_lines([body.as_str()], "7", "r1"),
                Some(0),
                "{body}"
            );
        }
        assert_eq!(count_marked_lines([after.as_str()], "7", "r1"), Some(1));
    }

    #[test]
    fn a_note_with_a_marker_line_is_refused() {
        assert!(holds_marker("fine\n<!-- diffy:f=1 a=x -->"));
        assert!(holds_marker("text <!-- diffy:f=1 a=x --> more"));
        assert!(!holds_marker("an <!-- html --> comment and diffy:"));
        // A note that opens a code block and does not close it would hide the
        // marker after it from the count.
        assert!(leaves_fence_open("see\n```rust\nlet x = 1;"));
        assert!(!leaves_fence_open("see\n```rust\nlet x = 1;\n```\nok"));
        assert!(!leaves_fence_open("inline ``` is not a fence"));
    }

    #[test]
    fn only_spaces_and_tabs_may_follow_a_closing_fence() {
        // CommonMark: a closing fence can have spaces and tabs after it, and
        // nothing else. Other Unicode white space, such as U+00A0, makes the
        // line text inside the block, so the block stays open.
        assert!(!leaves_fence_open("a\n```\ncode\n``` \t \nok"));
        assert!(!leaves_fence_open("a\n~~~\ncode\n~~~\t\nok"));
        for ws in ['\u{a0}', '\u{2003}', '\u{3000}', '\u{b}', '\u{c}'] {
            for close in [format!("```{ws}"), format!("``` {ws}"), format!("~~~{ws}")] {
                let open = if close.starts_with('`') { "```" } else { "~~~" };
                let text = format!("a\n{open}\ncode\n{close}\nmore");
                assert!(leaves_fence_open(&text), "{text:?}");
            }
        }
        // So a marker after such a line is inside the block, and not counted.
        let m = marker("7", "r1").unwrap();
        let text = format!("a\n```\ncode\n```\u{a0}\n\n{m}");
        assert_eq!(count_marked_lines([text.as_str()], "7", "r1"), Some(0));
        let text = format!("a\n```\ncode\n```\t\n\n{m}");
        assert_eq!(count_marked_lines([text.as_str()], "7", "r1"), Some(1));
    }

    #[test]
    fn tilde_and_indented_fences_are_fences() {
        // CommonMark: a fence is 3 or more backticks or tildes, after at most
        // 3 spaces. A closing fence uses the same character, at least as many.
        assert!(leaves_fence_open("see\n~~~\ncode"));
        assert!(leaves_fence_open("see\n   ```\ncode"));
        assert!(
            leaves_fence_open("~~~\ncode\n```\n"),
            "backticks do not close tildes"
        );
        assert!(
            leaves_fence_open("````\ncode\n```\n"),
            "a shorter fence does not close"
        );
        assert!(!leaves_fence_open("~~~\ncode\n~~~~\nok"));
        assert!(!leaves_fence_open("  ~~~ rust\ncode\n  ~~~\n"));
        // Four spaces are an indented code block, not a fence.
        assert!(!leaves_fence_open("    ```\ncode"));
        // A backtick fence has no backtick in its info string.
        assert!(!leaves_fence_open("```inline``` text"));
        let m = marker("7", "r1").unwrap();
        let tilde = format!("~~~\n{m}\n~~~\n");
        let indented = format!("  ```\n{m}\n  ```\n\n{m}");
        assert_eq!(count_marked_lines([tilde.as_str()], "7", "r1"), Some(0));
        assert_eq!(count_marked_lines([indented.as_str()], "7", "r1"), Some(1));
    }
}
