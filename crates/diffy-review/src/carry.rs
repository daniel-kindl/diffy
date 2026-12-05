//! Carry the findings of a review onto new commits (O-05, Q88). A new head of a
//! pull request opens a new review. Each finding of the old review is copied
//! into it: onto the new lines when `map_anchors` (Q45) maps its lines, or with
//! its original anchor, as outdated, when it does not. The old review is not
//! changed.

use crate::{Anchor, Finding, FindingId, RepositoryId, ReviewSession};

/// What the caller read for one finding of the old review.
#[derive(Clone, Debug, Default)]
pub struct CarrySource {
    /// The file at the finding's own revision and path. `None` when it cannot be read.
    pub old: Option<Vec<u8>>,
    /// The path of the file at the new head: the same path, the path after a
    /// rename, or `None` when the file is not there.
    pub new_path: Option<String>,
    /// The file at the new head and `new_path`.
    pub new: Option<Vec<u8>>,
}

/// What a carry did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CarryCounts {
    /// Findings that were moved onto the new lines.
    pub moved: usize,
    /// Findings that were carried with their original anchor: their lines changed,
    /// or the file is gone, binary or not readable.
    pub outdated: usize,
    /// Findings that this review already has from an earlier carry.
    pub skipped: usize,
}

/// The key of a finding in a review: the review and the finding ID. A carried
/// finding keeps the key of the first finding of its chain (its origin).
pub fn carried_key(review: &RepositoryId, id: FindingId) -> String {
    format!("{}#{}", review.0, id.0)
}

/// The origin of a carried finding, read from its key: the review of two
/// commits in a folder, and the finding ID in that review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub root: String,
    pub base: String,
    pub head: String,
    pub finding: FindingId,
}

/// Read the key of a carried finding: `<root>@<base>..<head>#<id>`. It is
/// read from the right, so a folder with `@`, `..` or `#` in its name is
/// kept whole: a commit and an ID have none of them. `None` when the key is
/// not the key of a review of two commits.
pub fn origin_of(key: &str) -> Option<Origin> {
    let (review, id) = key.rsplit_once('#')?;
    let finding = FindingId(id.parse().ok()?);
    let (rest, head) = review.rsplit_once("..")?;
    let (root, base) = rest.rsplit_once('@')?;
    let commit = |c: &str| !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric());
    (!root.is_empty() && commit(base) && commit(head)).then(|| Origin {
        root: root.to_owned(),
        base: base.to_owned(),
        head: head.to_owned(),
        finding,
    })
}

/// The key of the first finding of the chain: a finding that was carried
/// before keeps the key of its origin.
fn origin_key(from: &RepositoryId, f: &Finding) -> String {
    f.carried_from
        .clone()
        .unwrap_or_else(|| carried_key(from, f.id))
}

/// The new lines of an anchor at the new head, or `None` (outdated).
fn mapped(anchor: &Anchor, source: &CarrySource) -> Option<(String, std::ops::Range<u32>)> {
    let old = source.old.as_deref()?;
    let path = source.new_path.as_ref()?;
    let new = source.new.as_deref()?;
    if old.contains(&0) || new.contains(&0) {
        return None;
    }
    anchor.map_to(old, new).map(|lines| (path.clone(), lines))
}

impl ReviewSession {
    /// Does this review already have the finding with the origin `key`: a copy
    /// carried from it, or the finding itself when this review is its origin?
    fn has_copy_of(&self, key: &str) -> bool {
        let findings = &self.review.findings;
        if findings
            .iter()
            .any(|x| x.carried_from.as_deref() == Some(key))
        {
            return true;
        }
        let Some((review, id)) = key.rsplit_once('#') else {
            return false;
        };
        review == self.repository.0
            && id
                .parse::<u64>()
                .is_ok_and(|id| findings.iter().any(|x| x.id == FindingId(id)))
    }

    /// The number of findings of `old` (from the review `from`) that
    /// `carry_findings` would add to this review. Findings with the same origin
    /// count one time. This review does not change.
    pub fn carry_candidates(&self, from: &RepositoryId, old: &[Finding]) -> usize {
        let mut keys = std::collections::BTreeSet::new();
        old.iter()
            .map(|f| origin_key(from, f))
            .filter(|key| !self.has_copy_of(key) && keys.insert(key.clone()))
            .count()
    }

    /// Carry the findings `old` of the review `from` into this review, whose head
    /// is `new_head`. `source` reads the files of one finding. A carried finding
    /// keeps the key of its origin. A finding is skipped when this review already
    /// has a copy of its origin, or is its origin: a second carry adds nothing,
    /// and a head that goes back gets no second copy of its own findings. Each carried
    /// finding gets a new ID and keeps its severity, category, notes and resolved
    /// mark.
    pub fn carry_findings(
        &mut self,
        from: &RepositoryId,
        old: &[Finding],
        new_head: &str,
        mut source: impl FnMut(&Finding) -> CarrySource,
    ) -> CarryCounts {
        let mut counts = CarryCounts::default();
        for f in old {
            let key = origin_key(from, f);
            if self.has_copy_of(&key) {
                counts.skipped += 1;
                continue;
            }
            let src = source(f);
            // The old text, or the text of the lines in the old file when the
            // finding kept none.
            let text = f.anchor.text.clone().or_else(|| {
                src.old
                    .as_deref()
                    .and_then(|bytes| Anchor::text_of(bytes, &f.anchor.lines))
            });
            let anchor = match mapped(&f.anchor, &src) {
                Some((path, lines)) => {
                    counts.moved += 1;
                    Anchor {
                        path,
                        revision: new_head.to_owned(),
                        lines,
                        text,
                    }
                }
                None => {
                    counts.outdated += 1;
                    Anchor {
                        text,
                        ..f.anchor.clone()
                    }
                }
            };
            let id = FindingId(self.review.next_id);
            self.review.next_id += 1;
            self.review.findings.push(Finding {
                id,
                anchor,
                severity: f.severity,
                category: f.category,
                notes: f.notes.clone(),
                resolved: f.resolved,
                carried_from: Some(key),
            });
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Baseline, Category, Severity, SourceState};

    const OLD: &str = "/repo@b1..h1";

    fn session(head: &str) -> ReviewSession {
        ReviewSession::new(
            RepositoryId(format!("/repo@b..{head}")),
            Baseline::Head,
            SourceState {
                head_revision: head.into(),
            },
        )
    }

    /// The old review: one finding on lines 2-3 ("b", "c") of `f.txt` at `h1`.
    fn old_review(text: Option<&str>) -> ReviewSession {
        let mut s = session("h1");
        let id = s.add_finding(
            Anchor {
                path: "f.txt".into(),
                revision: "h1".into(),
                lines: 1..3,
                text: text.map(String::from),
            },
            Severity::Blocker,
            Category::Security,
            "check it".into(),
        );
        s.set_resolved(id, true);
        s
    }

    fn src(old: &[u8], new_path: Option<&str>, new: Option<&[u8]>) -> CarrySource {
        CarrySource {
            old: Some(old.to_vec()),
            new_path: new_path.map(String::from),
            new: new.map(<[u8]>::to_vec),
        }
    }

    fn carry(target: &mut ReviewSession, old: &ReviewSession, source: CarrySource) -> CarryCounts {
        target.carry_findings(&RepositoryId(OLD.into()), old.findings(), "h2", |_| {
            source.clone()
        })
    }

    #[test]
    fn a_finding_whose_lines_map_moves_onto_the_new_head_and_keeps_its_fields() {
        let old = old_review(Some("b\nc"));
        let mut new = session("h2");
        // One finding is already in the new review: the carried one gets the next ID.
        new.add_finding(
            Anchor {
                path: "g".into(),
                revision: "h2".into(),
                lines: 0..1,
                text: None,
            },
            Severity::Nit,
            Category::Style,
            "own".into(),
        );
        let counts = carry(
            &mut new,
            &old,
            src(b"a\nb\nc\nd\n", Some("f.txt"), Some(b"x\ny\na\nb\nc\nd\n")),
        );
        assert_eq!(
            counts,
            CarryCounts {
                moved: 1,
                outdated: 0,
                skipped: 0
            }
        );
        let f = &new.findings()[1];
        assert_eq!(f.id, FindingId(1));
        assert_eq!(
            f.anchor,
            Anchor {
                path: "f.txt".into(),
                revision: "h2".into(),
                lines: 3..5,
                text: Some("b\nc".into()),
            }
        );
        assert_eq!(
            (f.severity, f.category, f.notes.as_str(), f.resolved),
            (Severity::Blocker, Category::Security, "check it", true)
        );
        assert_eq!(f.carried_from.as_deref(), Some("/repo@b1..h1#0"));
        // The old review is not changed.
        assert_eq!(old.findings(), old_review(Some("b\nc")).findings());
    }

    #[test]
    fn a_renamed_file_takes_the_new_path_and_a_finding_without_text_gets_the_old_text() {
        let old = old_review(None);
        let mut new = session("h2");
        let counts = carry(
            &mut new,
            &old,
            src(b"a\nb\nc\n", Some("g.txt"), Some(b"a\nb\nc\n")),
        );
        assert_eq!(counts.moved, 1);
        let a = &new.findings()[0].anchor;
        assert_eq!(
            (a.path.as_str(), a.lines.clone(), a.text.as_deref()),
            ("g.txt", 1..3, Some("b\nc"))
        );
    }

    #[test]
    fn changed_lines_keep_the_original_anchor_and_count_as_outdated() {
        let old = old_review(None);
        let mut new = session("h2");
        let counts = carry(
            &mut new,
            &old,
            src(b"a\nb\nc\nd\n", Some("f.txt"), Some(b"a\nB\nc\nd\n")),
        );
        assert_eq!(
            counts,
            CarryCounts {
                moved: 0,
                outdated: 1,
                skipped: 0
            }
        );
        let f = &new.findings()[0];
        assert_eq!(
            f.anchor,
            Anchor {
                path: "f.txt".into(),
                revision: "h1".into(),
                lines: 1..3,
                text: Some("b\nc".into()),
            }
        );
        assert_eq!(f.carried_from.as_deref(), Some("/repo@b1..h1#0"));
    }

    #[test]
    fn a_gone_binary_or_unreadable_file_makes_the_finding_outdated() {
        let old = old_review(Some("b\nc"));
        let text = b"a\nb\nc\n";
        let cases = [
            // The file is not at the new head.
            src(text, None, None),
            src(text, Some("f.txt"), None),
            // A binary file on either side.
            src(b"a\nb\0\nc\n", Some("f.txt"), Some(text)),
            src(text, Some("f.txt"), Some(b"a\nb\nc\n\0")),
            // The old file cannot be read: no text is added to a finding without one.
            CarrySource {
                old: None,
                new_path: Some("f.txt".into()),
                new: Some(text.to_vec()),
            },
        ];
        for (n, case) in cases.into_iter().enumerate() {
            let mut new = session("h2");
            let counts = carry(&mut new, &old, case);
            assert_eq!((counts.moved, counts.outdated), (0, 1), "case {n}");
            assert_eq!(new.findings()[0].anchor.revision, "h1", "case {n}");
        }
        let mut new = session("h2");
        let gone = CarrySource::default();
        carry(&mut new, &old_review(None), gone);
        assert_eq!(new.findings()[0].anchor.text, None);
    }

    #[test]
    fn a_carried_finding_keeps_the_key_of_its_origin_and_does_not_go_back_to_it() {
        let a = RepositoryId(OLD.into());
        let same = src(b"a\nb\nc\n", Some("f.txt"), Some(b"a\nb\nc\n"));
        // A to B: the key is the finding of A.
        let old = old_review(Some("b\nc"));
        let mut b = session("h2");
        b.carry_findings(&a, old.findings(), "h2", |_| same.clone());
        assert_eq!(
            b.findings()[0].carried_from.as_deref(),
            Some("/repo@b1..h1#0")
        );
        // B to C: the key stays the one of A, not of B.
        let mut c = session("h3");
        let to_c = c.carry_findings(b.repository(), b.findings(), "h3", |_| same.clone());
        assert_eq!(to_c.moved, 1);
        assert_eq!(
            c.findings()[0].carried_from.as_deref(),
            Some("/repo@b1..h1#0")
        );
        // B back to A: A is the origin and has finding 0, so nothing is added.
        let mut back = ReviewSession::from_parts(crate::SessionParts {
            repository: a.clone(),
            ..old.to_parts()
        });
        let before = back.clone();
        let again = back.carry_findings(b.repository(), b.findings(), "h1", |_| same.clone());
        assert_eq!(
            again,
            CarryCounts {
                moved: 0,
                outdated: 0,
                skipped: 1
            }
        );
        assert_eq!(back, before);
        // A key without a finding ID, or with an ID that the origin does not have,
        // is no copy of a finding of the origin.
        let mut odd = b.to_parts();
        odd.findings[0].carried_from = Some(format!("{}#x", a.0));
        let odd = ReviewSession::from_parts(odd);
        let mut fresh = before.clone();
        assert_eq!(
            fresh
                .carry_findings(odd.repository(), odd.findings(), "h1", |_| same.clone())
                .moved,
            1
        );
        let mut gone = b.to_parts();
        gone.findings[0].carried_from = Some(format!("{}#9", a.0));
        let gone = ReviewSession::from_parts(gone);
        let mut fresh = before.clone();
        assert_eq!(
            fresh
                .carry_findings(gone.repository(), gone.findings(), "h1", |_| same.clone())
                .moved,
            1
        );
    }

    #[test]
    fn a_second_carry_adds_nothing_and_another_review_is_a_new_key() {
        let old = old_review(Some("b\nc"));
        let mut new = session("h2");
        let same = src(b"a\nb\nc\n", Some("f.txt"), Some(b"a\nb\nc\n"));
        carry(&mut new, &old, same.clone());
        let mut read = 0;
        let again = new.carry_findings(&RepositoryId(OLD.into()), old.findings(), "h2", |_| {
            read += 1;
            same.clone()
        });
        assert_eq!(
            again,
            CarryCounts {
                moved: 0,
                outdated: 0,
                skipped: 1
            }
        );
        assert_eq!(read, 0, "a skipped finding reads no file");
        assert_eq!(new.findings().len(), 1);
        // The same finding ID from another review is another finding.
        let other = new.carry_findings(
            &RepositoryId("/repo@b0..h0".into()),
            old.findings(),
            "h2",
            |_| same.clone(),
        );
        assert_eq!(other.moved, 1);
        assert_eq!(
            carried_key(&RepositoryId("/r".into()), FindingId(4)),
            "/r#4"
        );
    }

    #[test]
    fn a_carried_key_gives_the_origin_review_and_finding() {
        let o = origin_of("/repo@b1..h1#7").unwrap();
        assert_eq!(
            o,
            Origin {
                root: "/repo".into(),
                base: "b1".into(),
                head: "h1".into(),
                finding: FindingId(7),
            }
        );
        // The key that a carry writes reads back to its parts.
        let key = carried_key(&RepositoryId(OLD.into()), FindingId(3));
        assert_eq!(origin_of(&key).unwrap().finding, FindingId(3));
    }

    #[test]
    fn a_root_with_an_at_sign_is_parsed_from_the_right() {
        let o = origin_of("/home/a@b/x..y#z@r@b1..h1#2").unwrap();
        assert_eq!(o.root, "/home/a@b/x..y#z@r");
        assert_eq!((o.base.as_str(), o.head.as_str()), ("b1", "h1"));
        assert_eq!(o.finding, FindingId(2));
    }

    #[test]
    fn a_bad_key_gives_none() {
        for key in [
            "",
            "/repo#1",
            "/repo@b1..h1",
            "/repo@b1..h1#x",
            "/repo@b1..h1#-1",
            "@b1..h1#1",
            "/repo@..h1#1",
            "/repo@b1..#1",
            "/repo@b 1..h1#1",
            "/repob1..h1#1",
            "old#0",
        ] {
            assert_eq!(origin_of(key), None, "{key}");
        }
    }

    #[test]
    fn carry_candidates_counts_only_findings_without_a_copy() {
        let a = RepositoryId(OLD.into());
        let mut old = old_review(Some("b\nc"));
        old.add_finding(
            Anchor {
                path: "g.txt".into(),
                revision: "h1".into(),
                lines: 0..1,
                text: None,
            },
            Severity::Nit,
            Category::Style,
            "second".into(),
        );
        let mut new = session("h2");
        assert_eq!(new.carry_candidates(&a, old.findings()), 2);
        assert_eq!(new.carry_candidates(&a, &[]), 0);
        // Carry only the first finding: one is left.
        let same = src(b"a\nb\nc\n", Some("f.txt"), Some(b"a\nb\nc\n"));
        new.carry_findings(&a, &old.findings()[..1], "h2", |_| same.clone());
        let before = new.clone();
        assert_eq!(new.carry_candidates(&a, old.findings()), 1);
        // Counting does not change the review.
        assert_eq!(new, before);
    }

    #[test]
    fn carry_candidates_is_zero_after_a_carry_and_when_the_head_goes_back() {
        let a = RepositoryId(OLD.into());
        let old = old_review(Some("b\nc"));
        let same = src(b"a\nb\nc\n", Some("f.txt"), Some(b"a\nb\nc\n"));
        let mut b = session("h2");
        b.carry_findings(&a, old.findings(), "h2", |_| same.clone());
        assert_eq!(b.carry_candidates(&a, old.findings()), 0);
        // B back to A: A is the origin of the finding of B.
        let back = ReviewSession::from_parts(crate::SessionParts {
            repository: a.clone(),
            ..old.to_parts()
        });
        assert_eq!(back.carry_candidates(b.repository(), b.findings()), 0);
        // Two findings of one review with the same origin count one time.
        let mut twice = b.to_parts();
        twice.findings.push(twice.findings[0].clone());
        let twice = ReviewSession::from_parts(twice);
        assert_eq!(
            session("h3").carry_candidates(twice.repository(), twice.findings()),
            1
        );
    }
}
