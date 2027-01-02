//! The review report as one self-contained HTML page (E-02).
//!
//! The page has the same parts as the Markdown report. It has no script and
//! loads nothing: the styles are inline, and a Content Security Policy forbids
//! every other source. All text from files, paths and findings is escaped, so
//! it stays text (spec section 13). The page follows the light or dark theme of
//! the system, and each text color meets WCAG 2.2 AA (4.5:1) on each background
//! of its theme (spec section 15).

use super::{
    Compared, Report, ReportFinding, category, lines, mark, one_line, severity, sorted_files,
    sorted_findings, state,
};

/// The colors of one theme. The tests check the contrast of each text color on
/// each background.
struct Palette {
    canvas: &'static str,
    surface: &'static str,
    separator: &'static str,
    text: &'static str,
    muted: &'static str,
    warning: &'static str,
}

/// The light theme of the app (`tokens.css`).
const LIGHT: Palette = Palette {
    canvas: "#fafafa",
    surface: "#f4f4f5",
    separator: "#d4d4d8",
    text: "#18181b",
    muted: "#52525b",
    warning: "#92400e",
};

/// The dark theme of the app (`tokens.css`).
const DARK: Palette = Palette {
    canvas: "#18181b",
    surface: "#27272a",
    separator: "#3f3f46",
    text: "#fafafa",
    muted: "#a1a1aa",
    warning: "#fcd34d",
};

fn vars(p: &Palette) -> String {
    format!(
        "--canvas:{};--surface:{};--separator:{};--text:{};--muted:{};--warning:{};",
        p.canvas, p.surface, p.separator, p.text, p.muted, p.warning
    )
}

fn style() -> String {
    format!(
        ":root{{color-scheme:light dark;{}}}\
@media (prefers-color-scheme:dark){{:root{{{}}}}}\
body{{margin:0;background:var(--canvas);color:var(--text);\
font:16px/1.5 system-ui,\"Segoe UI\",Ubuntu,Cantarell,\"Noto Sans\",sans-serif}}\
main{{max-width:60rem;margin:0 auto;padding:1.5rem 1rem}}\
h1{{font-size:1.5rem}}h2{{font-size:1.25rem;margin-top:2rem;\
border-bottom:1px solid var(--separator)}}h3{{font-size:1.125rem;margin-top:1.5rem}}\
h4{{font-size:1rem;margin:1rem 0 .25rem}}\
dt{{color:var(--muted)}}dd{{margin:0 0 .5rem}}\
code,pre{{font-family:\"Cascadia Mono\",Consolas,\"DejaVu Sans Mono\",\"Liberation Mono\",monospace;\
font-size:.875rem}}\
pre{{background:var(--surface);color:var(--text);padding:.75rem;overflow-x:auto;\
white-space:pre-wrap;overflow-wrap:anywhere;border-radius:6px}}\
.outdated{{color:var(--warning);font-weight:600}}",
        vars(&LIGHT),
        vars(&DARK)
    )
}

/// Text for an element or an attribute: `&`, `<`, `>`, `"` and `'` become
/// character references.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// One line of text in `<code>`, as in the Markdown report.
fn code(text: &str) -> String {
    format!("<code>{}</code>", escape(&one_line(text)))
}

/// Text of several lines in `<pre>`. Line endings become `\n`.
fn pre(out: &mut String, text: &str) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    out.push_str("<pre><code>");
    out.push_str(&escape(&text));
    out.push_str("</code></pre>\n");
}

/// The report as one HTML page. Files are sorted by path and findings by ID,
/// and each line ends with `\n`.
pub fn html(report: &Report) -> String {
    let mut out = String::from(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" \
         content=\"default-src 'none'; style-src 'unsafe-inline'\">\n\
         <title>Diffy review report</title>\n<style>",
    );
    out.push_str(&style());
    out.push_str("</style>\n</head>\n<body>\n<main>\n<h1>Diffy review report</h1>\n<dl>\n");
    out.push_str(&format!(
        "<dt>Repository</dt><dd>{}</dd>\n",
        code(&report.repository)
    ));
    let compared = match &report.compared {
        Compared::Worktree { head } if head.is_empty() => {
            "the worktree against <code>HEAD</code> (no commit yet)".to_owned()
        }
        Compared::Worktree { head } => {
            format!("the worktree against <code>HEAD</code> at {}", code(head))
        }
        Compared::Revisions { base, head } => format!(
            "commit {} (base) against commit {} (head)",
            code(base),
            code(head)
        ),
        Compared::WorktreeSince { base } => {
            format!("the worktree against commit {}", code(base))
        }
        Compared::Worktrees { base } => {
            format!("the worktree against the worktree {}", code(base))
        }
    };
    out.push_str(&format!("<dt>Compared</dt><dd>{compared}</dd>\n"));
    out.push_str(&format!(
        "<dt>Exported</dt><dd>{}</dd>\n</dl>\n",
        code(&report.exported_at)
    ));

    let o = &report.overview;
    out.push_str("<h2>Overview</h2>\n<ul>\n");
    out.push_str(&format!(
        "<li>Files reviewed: {} of {} ({} %)</li>\n",
        o.files_reviewed, o.files_total, o.progress_percent
    ));
    out.push_str(&format!(
        "<li>Findings: {} in total, {} unresolved, {} unresolved blockers</li>\n",
        o.findings_total, o.findings_unresolved, o.blockers_unresolved
    ));
    out.push_str(&format!(
        "<li>Outdated findings: {}</li>\n</ul>\n",
        o.outdated
    ));

    out.push_str("<h2>Files</h2>\n");
    if report.files.is_empty() {
        out.push_str("<p>No changed files.</p>\n");
    } else {
        out.push_str("<ul>\n");
        for f in sorted_files(report) {
            out.push_str(&format!("<li>{}: {}</li>\n", code(&f.path), mark(f.mark)));
        }
        out.push_str("</ul>\n");
    }

    out.push_str("<h2>Findings</h2>\n");
    if report.findings.is_empty() {
        out.push_str("<p>No findings.</p>\n");
    }
    for (n, rf) in sorted_findings(report).into_iter().enumerate() {
        finding(&mut out, n + 1, rf);
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

fn finding(out: &mut String, number: usize, rf: &ReportFinding) {
    let f = &rf.finding;
    out.push_str(&format!(
        "<section>\n<h3>Finding {number}: {}, {}</h3>\n<ul>\n",
        severity(f.severity),
        category(f.category)
    ));
    out.push_str(&format!("<li>File: {}</li>\n", code(&f.anchor.path)));
    out.push_str(&format!("<li>{}</li>\n", lines(f)));
    if !f.anchor.revision.is_empty() {
        out.push_str(&format!(
            "<li>Revision: {}</li>\n",
            code(&f.anchor.revision)
        ));
    }
    let class = if rf.outdated && !f.resolved {
        " class=\"outdated\""
    } else {
        ""
    };
    out.push_str(&format!(
        "<li>State: <span{class}>{}</span></li>\n</ul>\n",
        state(rf)
    ));
    out.push_str("<h4>Notes</h4>\n");
    pre(out, &f.notes);
    match &f.anchor.text {
        Some(text) => {
            out.push_str("<h4>Anchored text</h4>\n");
            pre(out, text);
        }
        None => out.push_str("<p>Anchored text: not kept.</p>\n"),
    }
    out.push_str("</section>\n");
}

#[cfg(test)]
mod tests {
    use super::super::{FileMark, FileState};
    use super::*;
    use crate::overview::Overview;
    use crate::{Anchor, Category, Finding, FindingId, Severity};

    fn finding(id: u64, notes: &str, text: Option<&str>) -> ReportFinding {
        ReportFinding {
            finding: Finding {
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
            },
            outdated: false,
        }
    }

    fn report(findings: Vec<ReportFinding>) -> Report {
        Report {
            repository: "/home/me/repo".into(),
            compared: Compared::Worktree {
                head: "abc123".into(),
            },
            exported_at: "2026-12-12 10:00:00 UTC".into(),
            overview: Overview {
                files_total: 2,
                files_reviewed: 1,
                findings_total: findings.len(),
                findings_unresolved: findings.len(),
                blockers_unresolved: 0,
                outdated: 0,
                progress_percent: 50,
            },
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
    fn a_hidden_character_is_replaced_in_a_name_and_kept_in_a_text() {
        let mut r = report(vec![finding(1, "a\u{202E}b", Some("if \u{2066}x\u{2069}"))]);
        r.files[0].path = "invoice-\u{202E}txt\u{2062}.exe".into();
        let html = html(&r);
        assert!(html.contains("<code>invoice-\u{FFFD}txt\u{FFFD}.exe</code>"));
        let markdown = crate::report::markdown(&r);
        assert!(markdown.contains("- `invoice-\u{FFFD}txt\u{FFFD}.exe`: not reviewed"));
        // The note and the text of the file are exact in both reports.
        for report in [html, markdown] {
            assert!(report.contains("a\u{202E}b"));
            assert!(report.contains("if \u{2066}x\u{2069}"));
        }
    }

    /// The names of the tags in `html`, in order. All text is escaped, so each
    /// `<` starts a tag of the page itself.
    fn tags(html: &str) -> Vec<String> {
        html.split('<')
            .skip(1)
            .map(|t| {
                t.split(|c: char| c.is_whitespace() || c == '>')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn the_page_has_each_part_of_the_markdown_report() {
        let html = html(&report(vec![finding(
            1,
            "Check the input.",
            Some("let x = y;"),
        )]));
        for part in [
            "<h1>Diffy review report</h1>",
            "<dt>Repository</dt><dd><code>/home/me/repo</code></dd>",
            "<dd>the worktree against <code>HEAD</code> at <code>abc123</code></dd>",
            "<dt>Exported</dt><dd><code>2026-12-12 10:00:00 UTC</code></dd>",
            "<li>Files reviewed: 1 of 2 (50 %)</li>",
            "<li>Findings: 1 in total, 1 unresolved, 0 unresolved blockers</li>",
            "<li>Outdated findings: 0</li>",
            "<li><code>src/a.rs</code>: reviewed</li>\n<li><code>src/b.rs</code>: not reviewed</li>",
            "<h3>Finding 1: major, security</h3>",
            "<li>File: <code>src/a.rs</code></li>\n<li>Lines: 4 to 5</li>\n<li>Revision: <code>abc123</code></li>",
            "<li>State: <span>unresolved</span></li>",
            "<h4>Notes</h4>\n<pre><code>Check the input.</code></pre>",
            "<h4>Anchored text</h4>\n<pre><code>let x = y;</code></pre>",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        assert!(html.starts_with("<!doctype html>\n<html lang=\"en\">"));
        assert!(html.ends_with("</main>\n</body>\n</html>\n"));
    }

    #[test]
    fn the_page_has_no_script_and_loads_nothing() {
        let html = html(&report(vec![finding(1, "n", None)]));
        let tags = tags(&html);
        for t in &tags {
            assert!(
                [
                    "!doctype", "html", "head", "meta", "title", "style", "body", "main", "h1",
                    "h2", "h3", "h4", "dl", "dt", "dd", "ul", "li", "p", "code", "pre", "section",
                    "span"
                ]
                .contains(&t.trim_start_matches('/')),
                "unexpected tag {t}"
            );
        }
        for source in ["src=", "href=", "url("] {
            assert!(!html.contains(source), "{source}");
        }
        assert!(html.contains("content=\"default-src 'none'; style-src 'unsafe-inline'\""));
    }

    #[test]
    fn text_from_files_and_findings_stays_text() {
        let mut f = finding(
            1,
            "</code></pre><script>alert(1)</script>\r\n<img src=x onerror=alert(2)>",
            Some("a && b < c > \"d\" 'e'"),
        );
        f.finding.anchor.path = "<b>evil</b>\n.rs".into();
        let html = html(&report(vec![f]));
        for tag in ["<script", "<img", "<b>"] {
            assert!(!html.contains(tag), "{tag}");
        }
        assert!(html.contains(
            "<pre><code>&lt;/code&gt;&lt;/pre&gt;&lt;script&gt;alert(1)&lt;/script&gt;\n\
             &lt;img src=x onerror=alert(2)&gt;</code></pre>"
        ));
        assert!(html.contains(
            "<pre><code>a &amp;&amp; b &lt; c &gt; &quot;d&quot; &#39;e&#39;</code></pre>"
        ));
        assert!(html.contains("<li>File: <code>&lt;b&gt;evil&lt;/b&gt;\u{FFFD}.rs</code></li>"));
        // Only the page's own tags: two code blocks, and no tag from the text.
        let tags = tags(&html);
        assert_eq!(tags.iter().filter(|t| *t == "pre").count(), 2);
        for tag in ["script", "img", "b"] {
            assert!(!tags.contains(&tag.to_owned()), "{tag}");
        }
    }

    #[test]
    fn the_headings_are_in_order() {
        let html = html(&report(vec![
            finding(2, "b", None),
            finding(0, "a", Some("x")),
        ]));
        let headings: Vec<String> = tags(&html)
            .into_iter()
            .filter(|t| t.len() == 2 && t.starts_with('h'))
            .collect();
        assert_eq!(
            headings,
            ["h1", "h2", "h2", "h2", "h3", "h4", "h4", "h3", "h4"],
            "one h1, then h2 parts, an h3 per finding and an h4 per block"
        );
        assert!(html.find("Finding 1").unwrap() < html.find("Finding 2").unwrap());
        assert!(!html.contains("Finding 0"));
    }

    #[test]
    fn an_empty_review_and_the_states_of_findings_show() {
        let mut r = report(Vec::new());
        r.files.clear();
        r.compared = Compared::Worktree {
            head: String::new(),
        };
        let page = html(&r);
        assert!(page.contains("(no commit yet)"));
        assert!(page.contains("<h2>Files</h2>\n<p>No changed files.</p>"));
        assert!(page.contains("<h2>Findings</h2>\n<p>No findings.</p>"));

        let mut outdated = finding(1, "gone", None);
        outdated.outdated = true;
        let mut resolved = finding(2, "done", None);
        resolved.finding.resolved = true;
        resolved.outdated = true;
        resolved.finding.anchor.lines = 0..1;
        resolved.finding.anchor.revision = String::new();
        let mut r = report(vec![outdated, resolved]);
        r.compared = Compared::Revisions {
            base: "aaa".into(),
            head: "bbb".into(),
        };
        let page = html(&r);
        assert!(page.contains(
            "<span class=\"outdated\">unresolved, outdated: the anchor no longer fits the file</span>"
        ));
        assert!(page.contains("<li>Line: 1</li>\n<li>State: <span>resolved</span></li>"));
        assert!(page.contains("<p>Anchored text: not kept.</p>"));
        assert!(
            page.contains("commit <code>aaa</code> (base) against commit <code>bbb</code> (head)")
        );
        r.compared = Compared::WorktreeSince { base: "aaa".into() };
        assert!(html(&r).contains("the worktree against commit <code>aaa</code>"));
    }

    #[test]
    fn the_same_review_gives_the_same_bytes_apart_from_the_time() {
        let a = report(vec![finding(1, "x", None), finding(2, "y", None)]);
        let mut b = report(vec![finding(2, "y", None), finding(1, "x", None)]);
        b.files.reverse();
        assert_eq!(html(&a), html(&b));
        b.exported_at = "2027-01-01 00:00:00 UTC".into();
        assert_eq!(
            html(&a).replace("2026-12-12 10:00:00 UTC", "T"),
            html(&b).replace("2027-01-01 00:00:00 UTC", "T")
        );
    }

    #[test]
    fn unicode_and_long_lines_stay_whole() {
        let long = "ž".repeat(10_000);
        let notes = format!("Grüße 👋 漢字\n{long}");
        let page = html(&report(vec![finding(1, &notes, Some(&long))]));
        assert!(page.contains(&format!("<pre><code>Grüße 👋 漢字\n{long}</code></pre>")));
        assert!(page.contains("<meta charset=\"utf-8\">"));
        // A long line wraps instead of making the page wider.
        assert!(page.contains("white-space:pre-wrap;overflow-wrap:anywhere"));
    }

    fn luminance(hex: &str) -> f64 {
        let channel = |i: usize| {
            let c = f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn each_text_color_meets_aa_on_each_background_in_both_themes() {
        for p in [&LIGHT, &DARK] {
            for text in [p.text, p.muted, p.warning] {
                for bg in [p.canvas, p.surface] {
                    let ratio = contrast(text, bg);
                    assert!(ratio >= 4.5, "{text} on {bg}: {ratio:.2}");
                }
            }
        }
        assert!((contrast("#000000", "#ffffff") - 21.0).abs() < 1e-9);
        let page = html(&report(Vec::new()));
        assert!(page.contains(&vars(&LIGHT)));
        assert!(page.contains(&vars(&DARK)));
        assert!(page.contains("@media (prefers-color-scheme:dark)"));
    }
}
