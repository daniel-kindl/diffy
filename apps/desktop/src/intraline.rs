//! The marks inside a changed line pair (C-04). In a hunk, the removed line k
//! pairs with the added line k. A mark is a view hint only: it never changes
//! the canonical hunks, the anchors or a publication.

use crate::ipc::{HunkDto, Open, change_and_compute};
use diffy_comparison::profile::{Intraline, intraline};
use serde::Serialize;

/// The longest line that is refined, in bytes. A longer line shows no marks.
const MAX_LINE_BYTES: usize = 2000;
/// The most line pairs that are refined for one comparison.
const MAX_PAIRS: usize = 5000;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LineMarks {
    /// "base" or "head".
    pub side: &'static str,
    /// The 1-based line number in that side's text.
    pub line: u32,
    /// UTF-16 offsets from the line start, as Monaco counts a column minus one.
    pub ranges: Vec<(u32, u32)>,
}

pub fn parse_mode(mode: &str) -> Result<Intraline, String> {
    match mode {
        "off" => Ok(Intraline::Off),
        "word" => Ok(Intraline::Word),
        "character" => Ok(Intraline::Character),
        other => Err(format!("unknown intraline mode {other}")),
    }
}

fn lines(text: &str) -> Vec<&str> {
    let mut v: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    if v.last() == Some(&"") {
        v.pop();
    }
    v
}

fn utf16(line: &str, byte: usize) -> u32 {
    line[..byte].encode_utf16().count() as u32
}

/// Whether less than half of the shorter line is in both lines. The marks of a line that
/// was written again are a patchwork of the few words that happen to be equal, and the
/// color of the line already says that it changed. Whitespace does not count.
fn is_rewritten(
    (old, removed): (&str, &[std::ops::Range<usize>]),
    (new, added): (&str, &[std::ops::Range<usize>]),
) -> bool {
    let visible = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let marked = |line: &str, ranges: &[std::ops::Range<usize>]| -> usize {
        ranges.iter().map(|r| visible(&line[r.clone()])).sum()
    };
    let (all_old, all_new) = (visible(old), visible(new));
    let kept = (all_old - marked(old, removed)).min(all_new - marked(new, added));
    kept * 2 < all_old.min(all_new)
}

pub fn marks(base: &str, head: &str, hunks: &[HunkDto], mode: Intraline) -> Vec<LineMarks> {
    if mode == Intraline::Off {
        return Vec::new();
    }
    let (a, b) = (lines(base), lines(head));
    let mut out = Vec::new();
    let mut pairs = 0;
    for h in hunks {
        // A hunk of blank lines only is not shown as a change: no mark inside it.
        if h.ignored {
            continue;
        }
        let removed = (h.base.end - h.base.start) as usize;
        let added = (h.head.end - h.head.start) as usize;
        for k in 0..removed.min(added) {
            pairs += 1;
            if pairs > MAX_PAIRS {
                return out;
            }
            let (i, j) = (h.base.start as usize + k, h.head.start as usize + k);
            let (Some(old), Some(new)) = (a.get(i), b.get(j)) else {
                continue;
            };
            if old.len() > MAX_LINE_BYTES || new.len() > MAX_LINE_BYTES {
                continue;
            }
            let (l, r) = intraline(old, new, mode);
            if is_rewritten((old, &l), (new, &r)) {
                continue;
            }
            let convert = |line: &str, ranges: Vec<std::ops::Range<usize>>| {
                ranges
                    .into_iter()
                    .map(|r| (utf16(line, r.start), utf16(line, r.end)))
                    .collect::<Vec<_>>()
            };
            let (l, r) = (convert(old, l), convert(new, r));
            if !l.is_empty() {
                out.push(LineMarks {
                    side: "base",
                    line: i as u32 + 1,
                    ranges: l,
                });
            }
            if !r.is_empty() {
                out.push(LineMarks {
                    side: "head",
                    line: j as u32 + 1,
                    ranges: r,
                });
            }
        }
    }
    out
}

/// Async, so the refinement runs off the main thread and a large file does not
/// freeze the window.
#[tauri::command]
pub async fn intraline_marks(
    app: tauri::AppHandle,
    mode: String,
) -> Result<Option<Vec<LineMarks>>, String> {
    let mode = parse_mode(&mode)?;
    // The comparison is computed outside the lock of the session, so a large
    // file does not make the other commands wait (#475).
    crate::ipc::off_main_thread(app, move |app| {
        use tauri::Manager;
        change_and_compute(
            &app.state::<Open>(),
            |_| Ok(()),
            |s| {
                let c = s.comparison()?;
                Ok(marks(&c.base, &c.head, &c.hunks, mode))
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Range;

    fn hunk(b: (u32, u32), h: (u32, u32)) -> HunkDto {
        HunkDto {
            ignored: false,
            base: Range {
                start: b.0,
                end: b.1,
            },
            head: Range {
                start: h.0,
                end: h.1,
            },
        }
    }

    #[test]
    fn a_changed_word_is_marked_on_both_sides() {
        let m = marks(
            "a\nlet x = 1;\n",
            "a\nlet y = 1;\n",
            &[hunk((1, 2), (1, 2))],
            Intraline::Word,
        );
        assert_eq!(
            m,
            vec![
                LineMarks {
                    side: "base",
                    line: 2,
                    ranges: vec![(4, 5)]
                },
                LineMarks {
                    side: "head",
                    line: 2,
                    ranges: vec![(4, 5)]
                },
            ]
        );
    }

    #[test]
    fn a_line_that_was_written_again_has_no_marks() {
        let marks_of = |old: &str, new: &str, mode| {
            marks(
                &format!("{old}\n"),
                &format!("{new}\n"),
                &[hunk((0, 1), (0, 1))],
                mode,
            )
        };
        let old = "The tool reads a file and shows it to the user.";
        let new = "Review the changes of an agent before a commit to main.";
        for mode in [Intraline::Word, Intraline::Character] {
            assert_eq!(marks_of(old, new, mode), vec![], "{mode:?}");
        }
        // A long addition keeps the whole old line, so it is marked.
        let added = marks_of(
            "run()",
            "run(first, second, third, fourth)",
            Intraline::Word,
        );
        assert_eq!(added.iter().map(|m| m.side).collect::<Vec<_>>(), ["head"]);
        // A change of the indent only is no new line.
        assert!(!marks_of("  a = 1", "    a = 1", Intraline::Word).is_empty());
    }

    #[test]
    fn off_and_a_pure_insertion_give_no_marks() {
        let h = [hunk((1, 2), (1, 2))];
        assert!(marks("a\nb\n", "a\nc\n", &h, Intraline::Off).is_empty());
        assert!(marks("a\n", "a\nb\n", &[hunk((1, 1), (1, 2))], Intraline::Word).is_empty());
    }

    #[test]
    fn an_ignored_hunk_has_no_marks() {
        let mut ignored = hunk((1, 2), (1, 2));
        ignored.ignored = true;
        let m = marks(" \n", "\t\n", &[ignored], Intraline::Character);
        assert!(m.is_empty());
    }

    #[test]
    fn extra_lines_of_a_hunk_are_not_paired() {
        // 1 removed, 3 added: only the first pair is refined.
        let m = marks(
            "a\nx1\nz\n",
            "a\ny1\nq\nr\nz\n",
            &[hunk((1, 2), (1, 4))],
            Intraline::Character,
        );
        assert!(m.iter().all(|l| l.line == 2));
    }

    #[test]
    fn columns_count_utf16_units_and_a_cr_is_not_part_of_the_line() {
        // The emoji is two UTF-16 units, so the changed character starts at 3.
        let m = marks(
            "😀 a\r\n",
            "😀 b\r\n",
            &[hunk((0, 1), (0, 1))],
            Intraline::Character,
        );
        assert_eq!(m[0].ranges, vec![(3, 4)]);
        assert_eq!(m[1].ranges, vec![(3, 4)]);
    }

    #[test]
    fn a_hunk_beyond_the_lines_is_skipped_without_a_panic() {
        let m = marks("a\n", "b\n", &[hunk((5, 7), (5, 7))], Intraline::Word);
        assert!(m.is_empty());
    }

    #[test]
    fn a_very_long_line_is_skipped_and_a_bad_mode_is_an_error() {
        let long = "x".repeat(MAX_LINE_BYTES + 1);
        let m = marks(
            &long,
            &format!("{long}y"),
            &[hunk((0, 1), (0, 1))],
            Intraline::Word,
        );
        assert!(m.is_empty());
        assert!(parse_mode("words").is_err());
    }
}
