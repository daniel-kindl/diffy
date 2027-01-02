//! The review report (E-01): one Markdown file with the source, the overview,
//! each file review state and each finding.
//!
//! The report is a pure function of its input, so the same review gives the
//! same bytes, apart from the export time that the caller passes in. Text that
//! comes from files, paths or findings is put in code spans and fenced code
//! blocks that it cannot close, so it cannot change the structure of the report.
//!
//! "Copy findings as Markdown" (R-08, `ReviewSession::findings_markdown`) stays a
//! short list for an agent. The report is the full record for a person.
//!
//! [`html::html`] gives the same report as one HTML page (E-02).

pub mod html;

use crate::overview::Overview;
use crate::{Category, Finding, Severity};

/// What the review compares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compared {
    /// The worktree against the commit of `HEAD` (empty on an unborn branch).
    Worktree { head: String },
    /// One commit against another.
    Revisions { base: String, head: String },
    /// The worktree against a commit that is not the one of `HEAD`.
    WorktreeSince { base: String },
    /// The worktree against another worktree of the repository, at `base`.
    Worktrees { base: String },
}

/// The review state of one changed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMark {
    Reviewed,
    /// Reviewed once, but the content changed since then.
    ChangedSinceReview,
    NotReviewed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileState {
    pub path: String,
    pub mark: FileMark,
}

/// A finding and whether its anchor no longer fits the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportFinding {
    pub finding: Finding,
    pub outdated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The repository folder.
    pub repository: String,
    pub compared: Compared,
    /// The time of the export, as the caller formats it.
    pub exported_at: String,
    pub overview: Overview,
    pub files: Vec<FileState>,
    pub findings: Vec<ReportFinding>,
}

/// The report as Markdown. Files are sorted by path and findings by ID, and
/// each line ends with `\n`.
pub fn markdown(report: &Report) -> String {
    let mut out = String::from("# Diffy review report\n\n");
    out.push_str(&format!("- Repository: {}\n", code(&report.repository)));
    match &report.compared {
        Compared::Worktree { head } if head.is_empty() => {
            out.push_str("- Compared: the worktree against `HEAD` (no commit yet)\n");
        }
        Compared::Worktree { head } => {
            out.push_str(&format!(
                "- Compared: the worktree against `HEAD` at {}\n",
                code(head)
            ));
        }
        Compared::Revisions { base, head } => {
            out.push_str(&format!(
                "- Compared: commit {} (base) against commit {} (head)\n",
                code(base),
                code(head)
            ));
        }
        Compared::WorktreeSince { base } => {
            out.push_str(&format!(
                "- Compared: the worktree against commit {}\n",
                code(base)
            ));
        }
        Compared::Worktrees { base } => {
            out.push_str(&format!(
                "- Compared: the worktree against the worktree {}\n",
                code(base)
            ));
        }
    }
    out.push_str(&format!("- Exported: {}\n", code(&report.exported_at)));

    let o = &report.overview;
    out.push_str("\n## Overview\n\n");
    out.push_str(&format!(
        "- Files reviewed: {} of {} ({} %)\n",
        o.files_reviewed, o.files_total, o.progress_percent
    ));
    out.push_str(&format!(
        "- Findings: {} in total, {} unresolved, {} unresolved blockers\n",
        o.findings_total, o.findings_unresolved, o.blockers_unresolved
    ));
    out.push_str(&format!("- Outdated findings: {}\n", o.outdated));

    out.push_str("\n## Files\n\n");
    if report.files.is_empty() {
        out.push_str("No changed files.\n");
    }
    for f in sorted_files(report) {
        out.push_str(&format!("- {}: {}\n", code(&f.path), mark(f.mark)));
    }

    out.push_str("\n## Findings\n");
    if report.findings.is_empty() {
        out.push_str("\nNo findings.\n");
    }
    // Numbered from 1 in ID order: the IDs are internal and start at 0.
    for (n, rf) in sorted_findings(report).into_iter().enumerate() {
        finding(&mut out, n + 1, rf);
    }
    out
}

fn finding(out: &mut String, number: usize, rf: &ReportFinding) {
    let f = &rf.finding;
    out.push_str(&format!(
        "\n### Finding {number}: {}, {}\n\n",
        severity(f.severity),
        category(f.category)
    ));
    out.push_str(&format!("- File: {}\n", code(&f.anchor.path)));
    out.push_str(&format!("- {}\n", lines(f)));
    if !f.anchor.revision.is_empty() {
        out.push_str(&format!("- Revision: {}\n", code(&f.anchor.revision)));
    }
    out.push_str(&format!("- State: {}\n", state(rf)));
    out.push_str("\nNotes:\n\n");
    fenced(out, &f.notes);
    match &f.anchor.text {
        Some(text) => {
            out.push_str("\nAnchored text:\n\n");
            fenced(out, text);
        }
        None => out.push_str("\nAnchored text: not kept.\n"),
    }
}

fn sorted_files(report: &Report) -> Vec<&FileState> {
    let mut files: Vec<&FileState> = report.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

fn sorted_findings(report: &Report) -> Vec<&ReportFinding> {
    let mut findings: Vec<&ReportFinding> = report.findings.iter().collect();
    findings.sort_by_key(|f| f.finding.id);
    findings
}

fn mark(m: FileMark) -> &'static str {
    match m {
        FileMark::Reviewed => "reviewed",
        FileMark::ChangedSinceReview => "changed since it was reviewed",
        FileMark::NotReviewed => "not reviewed",
    }
}

fn state(rf: &ReportFinding) -> &'static str {
    match (rf.finding.resolved, rf.outdated) {
        (true, _) => "resolved",
        (false, true) => "unresolved, outdated: the anchor no longer fits the file",
        (false, false) => "unresolved",
    }
}

/// The lines of a finding, 1-based: `Line: 4` or `Lines: 4 to 5`.
fn lines(f: &Finding) -> String {
    let (a, b) = (f.anchor.lines.start + 1, f.anchor.lines.end);
    if a >= b {
        format!("Line: {a}")
    } else {
        format!("Lines: {a} to {b}")
    }
}

fn severity(s: Severity) -> &'static str {
    match s {
        Severity::Blocker => "blocker",
        Severity::Major => "major",
        Severity::Minor => "minor",
        Severity::Nit => "nit",
    }
}

fn category(c: Category) -> &'static str {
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

/// The longest run of backticks in `s`.
fn longest_backtick_run(s: &str) -> usize {
    let (mut longest, mut run) = (0, 0);
    for c in s.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    longest
}

/// A character that a reader cannot see or that changes the direction of the text
/// around it: the default ignorable characters of Unicode and the line separators.
/// The two joiners (U+200C and U+200D) and the variation selectors are not here:
/// some scripts and emoji need them. `visibleName.ts` has the same list.
fn misleads(c: char) -> bool {
    matches!(
        c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}' | '\u{180E}' | '\u{200B}' | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}'
            | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E00FF}'
            | '\u{E01F0}'..='\u{E0FFF}'
    )
}

/// A name on one line. A line break, another control character or a character that
/// misleads, which a path can hold, becomes U+FFFD.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || misleads(c) {
                '\u{FFFD}'
            } else {
                c
            }
        })
        .collect()
}

/// One line of text as a code span that the text cannot close. It cannot start a
/// new block (see `one_line`).
pub(crate) fn code(text: &str) -> String {
    let text = one_line(text);
    let ticks = "`".repeat(longest_backtick_run(&text) + 1);
    // CommonMark removes one space at each end when both ends have one, so a
    // span that starts or ends with a backtick or a space keeps its text.
    if text.starts_with(['`', ' ']) || text.ends_with(['`', ' ']) {
        format!("{ticks} {text} {ticks}")
    } else {
        format!("{ticks}{text}{ticks}")
    }
}

/// Text in a fenced code block that the text cannot close: the fence is longer
/// than each run of backticks in it. Line endings become `\n`.
pub(crate) fn fenced(out: &mut String, text: &str) {
    let ticks = "`".repeat((longest_backtick_run(text) + 1).max(3));
    out.push_str(&ticks);
    out.push_str("text\n");
    for line in text.split('\n') {
        // A bare CR is a line ending in CommonMark as well.
        for part in line.strip_suffix('\r').unwrap_or(line).split('\r') {
            out.push_str(part);
            out.push('\n');
        }
    }
    out.push_str(&ticks);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, FindingId};

    fn overview(findings_total: usize, unresolved: usize, outdated: usize) -> Overview {
        Overview {
            files_total: 2,
            files_reviewed: 1,
            findings_total,
            findings_unresolved: unresolved,
            blockers_unresolved: 0,
            outdated,
            progress_percent: 50,
        }
    }

    fn finding(id: u64, notes: &str, text: Option<&str>) -> Finding {
        Finding {
            id: FindingId(id),
            anchor: Anchor {
                path: "src/a.rs".into(),
                revision: "abc123".into(),
                lines: 3..5,
                text: text.map(String::from),
            },
            severity: Severity::Major,
            category: Category::Security,
            notes: notes.into(),
            resolved: false,
        }
    }

    fn report(findings: Vec<ReportFinding>) -> Report {
        Report {
            repository: "/home/me/repo".into(),
            compared: Compared::Worktree {
                head: "abc123".into(),
            },
            exported_at: "2026-12-12 10:00:00 UTC".into(),
            overview: overview(findings.len(), findings.len(), 0),
            files: vec![
                FileState {
                    path: "src/b.rs".into(),
                    mark: FileMark::NotReviewed,
                },
                FileState {
                    path: "src/a.rs".into(),
                    mark: FileMark::Reviewed,
                },
            ],
            findings,
        }
    }

    #[test]
    fn a_review_gives_each_part_of_the_report() {
        let r = report(vec![ReportFinding {
            finding: finding(1, "Check the input.", Some("let x = y;")),
            outdated: false,
        }]);
        assert_eq!(
            markdown(&r),
            "# Diffy review report\n\
             \n\
             - Repository: `/home/me/repo`\n\
             - Compared: the worktree against `HEAD` at `abc123`\n\
             - Exported: `2026-12-12 10:00:00 UTC`\n\
             \n\
             ## Overview\n\
             \n\
             - Files reviewed: 1 of 2 (50 %)\n\
             - Findings: 1 in total, 1 unresolved, 0 unresolved blockers\n\
             - Outdated findings: 0\n\
             \n\
             ## Files\n\
             \n\
             - `src/a.rs`: reviewed\n\
             - `src/b.rs`: not reviewed\n\
             \n\
             ## Findings\n\
             \n\
             ### Finding 1: major, security\n\
             \n\
             - File: `src/a.rs`\n\
             - Lines: 4 to 5\n\
             - Revision: `abc123`\n\
             - State: unresolved\n\
             \n\
             Notes:\n\
             \n\
             ```text\n\
             Check the input.\n\
             ```\n\
             \n\
             Anchored text:\n\
             \n\
             ```text\n\
             let x = y;\n\
             ```\n"
        );
    }

    #[test]
    fn an_empty_review_says_so() {
        let mut r = report(Vec::new());
        r.files.clear();
        r.compared = Compared::Worktree {
            head: String::new(),
        };
        let md = markdown(&r);
        assert!(md.contains("- Compared: the worktree against `HEAD` (no commit yet)\n"));
        assert!(md.contains("## Files\n\nNo changed files.\n"));
        assert!(md.ends_with("## Findings\n\nNo findings.\n"));
    }

    #[test]
    fn the_same_review_gives_the_same_bytes_apart_from_the_time() {
        let findings = vec![
            ReportFinding {
                finding: finding(2, "second", None),
                outdated: false,
            },
            ReportFinding {
                finding: finding(1, "first", None),
                outdated: false,
            },
        ];
        let a = report(findings.clone());
        let mut b = report(findings.into_iter().rev().collect());
        b.files.reverse();
        assert_eq!(
            markdown(&a),
            markdown(&b),
            "the order of the input does not count"
        );
        b.exported_at = "2027-01-01 00:00:00 UTC".into();
        let (ma, mb) = (markdown(&a), markdown(&b));
        assert_ne!(ma, mb);
        assert_eq!(
            ma.replace("2026-12-12 10:00:00 UTC", "T"),
            mb.replace("2027-01-01 00:00:00 UTC", "T")
        );
        // Findings in ID order.
        assert!(ma.find("Finding 1").unwrap() < ma.find("Finding 2").unwrap());
    }

    #[test]
    fn outdated_resolved_and_single_line_findings_show_their_state() {
        let mut resolved = finding(2, "done", None);
        resolved.resolved = true;
        resolved.anchor.lines = 0..1;
        resolved.anchor.revision = String::new();
        resolved.severity = Severity::Blocker;
        resolved.category = Category::Correctness;
        let mut r = report(vec![
            ReportFinding {
                finding: finding(1, "gone", Some("old line")),
                outdated: true,
            },
            ReportFinding {
                finding: resolved,
                outdated: false,
            },
        ]);
        r.overview = overview(2, 1, 1);
        r.files[0].mark = FileMark::ChangedSinceReview;
        let md = markdown(&r);
        assert!(md.contains("- Outdated findings: 1\n"));
        assert!(md.contains("- State: unresolved, outdated: the anchor no longer fits the file\n"));
        assert!(md.contains("### Finding 2: blocker, correctness\n"));
        assert!(md.contains("- Line: 1\n- State: resolved\n"), "{md}");
        assert!(md.contains("Anchored text: not kept.\n"));
        assert!(md.contains("- `src/b.rs`: changed since it was reviewed\n"));
    }

    #[test]
    fn findings_are_numbered_from_one_in_id_order() {
        let md = markdown(&report(vec![
            ReportFinding {
                finding: finding(9, "later", None),
                outdated: false,
            },
            ReportFinding {
                finding: finding(0, "first", None),
                outdated: false,
            },
        ]));
        let (one, two) = (
            md.find("### Finding 1:").unwrap(),
            md.find("### Finding 2:").unwrap(),
        );
        assert!(one < md.find("first").unwrap() && md.find("first").unwrap() < two);
        assert!(!md.contains("Finding 0") && !md.contains("Finding 9"));
    }

    #[test]
    fn two_revisions_name_both_commits() {
        let mut r = report(Vec::new());
        r.compared = Compared::Revisions {
            base: "aaa".into(),
            head: "bbb".into(),
        };
        assert!(
            markdown(&r).contains("- Compared: commit `aaa` (base) against commit `bbb` (head)\n")
        );
        r.compared = Compared::WorktreeSince { base: "aaa".into() };
        assert!(markdown(&r).contains("- Compared: the worktree against commit `aaa`\n"));
        r.compared = Compared::Worktrees {
            base: "/p/b".into(),
        };
        assert!(markdown(&r).contains("- Compared: the worktree against the worktree `/p/b`\n"));
    }

    #[test]
    fn text_from_files_and_findings_cannot_break_the_structure() {
        let notes = "# Not a heading\n```\n````\nend\r\nlast\rline";
        let mut f = finding(1, notes, Some("```rust\n</pre><script>x</script>"));
        f.anchor.path = "evil\n# path`x`".into();
        let md = markdown(&report(vec![ReportFinding {
            finding: f,
            outdated: false,
        }]));
        // The fence is longer than the longest run of backticks in the notes.
        assert!(
            md.contains(
                "Notes:\n\n`````text\n# Not a heading\n```\n````\nend\nlast\nline\n`````\n"
            )
        );
        assert!(
            md.contains("Anchored text:\n\n````text\n```rust\n</pre><script>x</script>\n````\n")
        );
        // A line break in a path does not start a line of its own.
        assert!(md.contains("- File: `` evil\u{FFFD}# path`x` ``\n"), "{md}");
        assert!(!md.contains("\n# path"));
        // A CommonMark parser sees only the report's own headings, the two code
        // blocks with the text unchanged, and the path as one code span.
        let p = parse(&md);
        assert_eq!(
            p.headings,
            [
                "Diffy review report",
                "Overview",
                "Files",
                "Findings",
                "Finding 1: major, security"
            ]
        );
        assert_eq!(
            p.blocks,
            [
                "# Not a heading\n```\n````\nend\nlast\nline\n",
                "```rust\n</pre><script>x</script>\n"
            ]
        );
        assert!(p.spans.contains(&"evil\u{FFFD}# path`x`".to_owned()));
        assert!(!p.html, "no raw HTML reaches the output");
    }

    #[derive(Default)]
    struct Parsed {
        headings: Vec<String>,
        blocks: Vec<String>,
        spans: Vec<String>,
        html: bool,
    }

    fn parse(md: &str) -> Parsed {
        use pulldown_cmark::{Event, Parser, Tag, TagEnd};
        let mut p = Parsed::default();
        let (mut heading, mut block) = (None::<String>, None::<String>);
        for event in Parser::new(md) {
            match event {
                Event::Start(Tag::Heading { .. }) => heading = Some(String::new()),
                Event::End(TagEnd::Heading(_)) => p.headings.extend(heading.take()),
                Event::Start(Tag::CodeBlock(_)) => block = Some(String::new()),
                Event::End(TagEnd::CodeBlock) => p.blocks.extend(block.take()),
                Event::Text(t) => {
                    if let Some(h) = heading.as_mut() {
                        h.push_str(&t);
                    } else if let Some(b) = block.as_mut() {
                        b.push_str(&t);
                    }
                }
                Event::Code(c) => p.spans.push(c.to_string()),
                Event::Html(_) | Event::InlineHtml(_) => p.html = true,
                _ => {}
            }
        }
        p
    }

    #[test]
    fn each_code_span_parses_back_to_its_text() {
        for text in ["a", "`a", "a`", " a ", "a``b", "x ` y"] {
            let p = parse(&code(text));
            assert_eq!(p.spans, [text], "{text:?}");
        }
    }

    #[test]
    fn a_code_span_keeps_text_at_its_ends() {
        assert_eq!(code("a"), "`a`");
        assert_eq!(code("`a"), "`` `a ``");
        assert_eq!(code("a`"), "`` a` ``");
        assert_eq!(code(" a"), "`  a `");
        assert_eq!(code("a\tb"), "`a\u{FFFD}b`");
        assert_eq!(longest_backtick_run("a``b```c`"), 3);
    }

    #[test]
    fn unicode_and_long_lines_stay_whole() {
        let long = "ž".repeat(10_000);
        let notes = format!("Grüße 👋 漢字\n{long}");
        let mut f = finding(1, &notes, Some(&long));
        f.anchor.path = "docs/über 漢字.md".into();
        let md = markdown(&report(vec![ReportFinding {
            finding: f,
            outdated: false,
        }]));
        assert!(md.contains(&format!("```text\nGrüße 👋 漢字\n{long}\n```\n")));
        assert!(md.contains(&format!("Anchored text:\n\n```text\n{long}\n```\n")));
        assert!(md.contains("- File: `docs/über 漢字.md`\n"));
    }
}
