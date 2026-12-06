//! Place a remote discussion on the open comparison (G-03, Q1).
//!
//! A discussion of a provider names a file, a commit, a side and lines. The
//! open comparison has a base and a head commit. A discussion at the open head
//! is at its lines: the head side on the head, the base side on the base. The
//! base of a pull request comparison is the merge base, as in the three-dot
//! diff of GitHub, so its base side is the open base. A discussion on another
//! commit is moved to the open head with the M3 mapping of the findings (Q45)
//! when it can be, and listed with the reason when it cannot. When the
//! provider gives the base of a discussion (OneDev), that base alone decides a
//! base side discussion: at the open base it is at its lines, whatever head it
//! was made on, and with another base it is listed. An outdated
//! discussion is never placed. Nothing here reads a file: the caller gives a
//! reader.

use crate::lines_of;
use std::ops::Range;

/// The side of the comparison that the lines are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadSide {
    Base,
    Head,
}

/// Where a discussion says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position<'a> {
    pub path: &'a str,
    /// The path of the file on the base side of the open comparison: the old
    /// path of a renamed file, otherwise `path`.
    pub base_path: &'a str,
    /// The commit of the lines.
    pub commit: &'a str,
    /// The base commit that the provider compared against, when it gives one.
    /// GitHub does not: its base side is the merge base, the open base. OneDev
    /// does (the old commit of the compare context), and its base can be
    /// another commit than the open base. When it is given, it alone decides
    /// a base side thread: at the open base it is at its lines, otherwise it
    /// is listed.
    pub base: Option<&'a str>,
    pub side: ThreadSide,
    /// 0-based, with an exclusive end. `None` for the whole file.
    pub lines: Option<Range<u32>>,
    /// The provider says the lines are gone at the current head.
    pub outdated: bool,
}

/// The two commits of the open comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenPair<'a> {
    pub base: &'a str,
    pub head: &'a str,
}

/// Why a discussion is in the list and not at lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaced {
    /// The provider says the lines are gone.
    Outdated,
    /// The repository does not have the commit of the discussion.
    CommitMissing,
    /// The file is not in the commit.
    FileMissing,
    /// The base side of the open comparison has no file under this path.
    NotOnBase,
    /// The lines changed after the commit of the discussion.
    LinesChanged,
    /// The lines are past the end of the file.
    PastEnd,
    /// A base side line of another commit: its base is not known here.
    BaseOfAnotherCommit,
    /// A base side line of a base commit that is not the open base.
    OtherBase,
}

/// Where a discussion is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// At these lines (0-based, exclusive end) of a side. `moved` says that
    /// the discussion was on another commit and the lines were mapped.
    Lines {
        side: ThreadSide,
        lines: Range<u32>,
        moved: bool,
    },
    /// On its file, with no line.
    File,
    Listed(Unplaced),
}

/// The repository does not have the commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoCommit;

/// The reader of a file: `Ok(None)` when the file is not in the commit.
pub type Reader<'r> = &'r dyn Fn(&str, &str) -> Result<Option<Vec<u8>>, NoCommit>;

/// Read a file, or say why it cannot be.
fn file(read: Reader<'_>, commit: &str, path: &str) -> Result<Vec<u8>, Unplaced> {
    match read(commit, path) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(Unplaced::FileMissing),
        Err(NoCommit) => Err(Unplaced::CommitMissing),
    }
}

fn within(content: &[u8], lines: &Range<u32>) -> bool {
    !lines.is_empty() && lines.end as usize <= lines_of(content).len()
}

/// Place one discussion on the open comparison.
pub fn place(position: &Position<'_>, open: OpenPair<'_>, read: Reader<'_>) -> Placement {
    match place_or_reason(position, open, read) {
        Ok(p) => p,
        Err(reason) => Placement::Listed(reason),
    }
}

fn place_or_reason(
    position: &Position<'_>,
    open: OpenPair<'_>,
    read: Reader<'_>,
) -> Result<Placement, Unplaced> {
    if position.outdated {
        return Err(Unplaced::Outdated);
    }
    let Some(lines) = position.lines.clone() else {
        // On the whole file: the file must be on a side of the comparison.
        let on_head = file(read, open.head, position.path);
        if on_head.is_ok() || file(read, open.base, position.base_path).is_ok() {
            return Ok(Placement::File);
        }
        return Err(on_head.err().unwrap_or(Unplaced::FileMissing));
    };
    // A base that the provider gives decides a base side thread: its lines are
    // in that base, whatever head the thread was made on.
    let known_base = position.side == ThreadSide::Base && position.base.is_some();
    if known_base && position.base != Some(open.base) {
        return Err(Unplaced::OtherBase);
    }
    if position.commit == open.head || known_base {
        let content = match position.side {
            ThreadSide::Head => file(read, open.head, position.path)?,
            ThreadSide::Base => match file(read, open.base, position.base_path) {
                Err(Unplaced::FileMissing) => return Err(Unplaced::NotOnBase),
                other => other?,
            },
        };
        return if within(&content, &lines) {
            Ok(Placement::Lines {
                side: position.side,
                lines,
                moved: false,
            })
        } else {
            Err(Unplaced::PastEnd)
        };
    }
    if position.side == ThreadSide::Base {
        return Err(Unplaced::BaseOfAnotherCommit);
    }
    let old = file(read, position.commit, position.path)?;
    if !within(&old, &lines) {
        return Err(Unplaced::PastEnd);
    }
    let new = file(read, open.head, position.path)?;
    if old.contains(&0) || new.contains(&0) {
        return Err(Unplaced::LinesChanged);
    }
    let anchor = crate::Anchor {
        path: position.path.to_owned(),
        revision: position.commit.to_owned(),
        lines,
        text: None,
    };
    anchor
        .map_to(&old, &new)
        .map(|lines| Placement::Lines {
            side: ThreadSide::Head,
            lines,
            moved: true,
        })
        .ok_or(Unplaced::LinesChanged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const OPEN: OpenPair<'static> = OpenPair {
        base: "base",
        head: "head",
    };

    /// A repository as a map: (commit, path) to the text. The commits that
    /// it has are listed in `commits`.
    struct Repo {
        commits: Vec<&'static str>,
        files: HashMap<(&'static str, &'static str), &'static str>,
    }

    impl Repo {
        fn new(files: &[(&'static str, &'static str, &'static str)]) -> Self {
            let mut commits = vec!["base", "head"];
            for (c, _, _) in files {
                if !commits.contains(c) {
                    commits.push(c);
                }
            }
            Self {
                commits,
                files: files.iter().map(|(c, p, t)| ((*c, *p), *t)).collect(),
            }
        }

        fn read(&self, commit: &str, path: &str) -> Result<Option<Vec<u8>>, NoCommit> {
            if !self.commits.contains(&commit) {
                return Err(NoCommit);
            }
            Ok(self
                .files
                .iter()
                .find(|((c, p), _)| *c == commit && *p == path)
                .map(|(_, t)| t.as_bytes().to_vec()))
        }

        fn place(&self, p: &Position<'_>) -> Placement {
            place(p, OPEN, &|c, path| self.read(c, path))
        }
    }

    fn at(commit: &'static str, side: ThreadSide, lines: Range<u32>) -> Position<'static> {
        Position {
            path: "a.rs",
            base_path: "a.rs",
            commit,
            base: None,
            side,
            lines: Some(lines),
            outdated: false,
        }
    }

    const BASE: &str = "one\ntwo\nthree\n";
    const HEAD: &str = "one\nTWO\nthree\nfour\n";

    fn repo() -> Repo {
        Repo::new(&[("base", "a.rs", BASE), ("head", "a.rs", HEAD)])
    }

    #[test]
    fn a_head_side_thread_at_the_open_head_is_at_its_lines() {
        assert_eq!(
            repo().place(&at("head", ThreadSide::Head, 1..4)),
            Placement::Lines {
                side: ThreadSide::Head,
                lines: 1..4,
                moved: false
            }
        );
    }

    #[test]
    fn a_base_side_thread_is_on_the_base() {
        assert_eq!(
            repo().place(&at("head", ThreadSide::Base, 2..3)),
            Placement::Lines {
                side: ThreadSide::Base,
                lines: 2..3,
                moved: false
            }
        );
        // The base has three lines: the fourth is past its end.
        assert_eq!(
            repo().place(&at("head", ThreadSide::Base, 3..4)),
            Placement::Listed(Unplaced::PastEnd)
        );
    }

    #[test]
    fn a_thread_on_another_commit_maps_with_m3() {
        // An older head had one line less at the top: the lines moved down by one.
        let r = Repo::new(&[
            ("base", "a.rs", BASE),
            ("old", "a.rs", "TWO\nthree\nfour\n"),
            ("head", "a.rs", "one\nTWO\nthree\nfour\n"),
        ]);
        assert_eq!(
            r.place(&at("old", ThreadSide::Head, 1..3)),
            Placement::Lines {
                side: ThreadSide::Head,
                lines: 2..4,
                moved: true
            }
        );
    }

    #[test]
    fn changed_lines_are_listed_not_placed() {
        let r = Repo::new(&[
            ("base", "a.rs", BASE),
            ("old", "a.rs", "one\nold two\nthree\n"),
            ("head", "a.rs", HEAD),
        ]);
        assert_eq!(
            r.place(&at("old", ThreadSide::Head, 1..2)),
            Placement::Listed(Unplaced::LinesChanged)
        );
        // A binary file is not mapped.
        let r = Repo::new(&[("old", "a.rs", "a\0\n"), ("head", "a.rs", "a\0\n")]);
        assert_eq!(
            r.place(&at("old", ThreadSide::Head, 0..1)),
            Placement::Listed(Unplaced::LinesChanged)
        );
        // A base side line of another commit has no known base.
        assert_eq!(
            repo().place(&at("old", ThreadSide::Base, 0..1)),
            Placement::Listed(Unplaced::BaseOfAnotherCommit)
        );
    }

    #[test]
    fn a_missing_commit_or_file_gives_the_reason() {
        assert_eq!(
            repo().place(&at("gone", ThreadSide::Head, 0..1)),
            Placement::Listed(Unplaced::CommitMissing)
        );
        let mut p = at("head", ThreadSide::Head, 0..1);
        p.path = "missing.rs";
        p.base_path = "missing.rs";
        assert_eq!(repo().place(&p), Placement::Listed(Unplaced::FileMissing));
        // The file is in the old commit and not at the open head.
        let r = Repo::new(&[("old", "a.rs", BASE)]);
        assert_eq!(
            r.place(&at("old", ThreadSide::Head, 0..1)),
            Placement::Listed(Unplaced::FileMissing)
        );
    }

    #[test]
    fn an_outdated_thread_is_never_placed() {
        let mut p = at("head", ThreadSide::Head, 0..1);
        p.outdated = true;
        assert_eq!(repo().place(&p), Placement::Listed(Unplaced::Outdated));
        p.lines = None;
        assert_eq!(repo().place(&p), Placement::Listed(Unplaced::Outdated));
    }

    #[test]
    fn a_file_thread_is_on_its_file() {
        let mut p = at("old", ThreadSide::Head, 0..1);
        p.lines = None;
        assert_eq!(repo().place(&p), Placement::File);
        // A file that the pull request deletes is on the base only.
        let r = Repo::new(&[("base", "a.rs", BASE)]);
        assert_eq!(r.place(&p), Placement::File);
        // A file on no side is listed.
        p.path = "missing.rs";
        p.base_path = "missing.rs";
        assert_eq!(repo().place(&p), Placement::Listed(Unplaced::FileMissing));
        let none = place(&p, OPEN, &|_, _| Err(NoCommit));
        assert_eq!(none, Placement::Listed(Unplaced::CommitMissing));
    }

    #[test]
    fn a_range_past_the_file_end_is_listed() {
        assert_eq!(
            repo().place(&at("head", ThreadSide::Head, 3..5)),
            Placement::Listed(Unplaced::PastEnd)
        );
        assert_eq!(
            repo().place(&at("head", ThreadSide::Head, 2..2)),
            Placement::Listed(Unplaced::PastEnd),
            "an empty range has no line"
        );
        let r = Repo::new(&[("old", "a.rs", "one\n"), ("head", "a.rs", HEAD)]);
        assert_eq!(
            r.place(&at("old", ThreadSide::Head, 1..2)),
            Placement::Listed(Unplaced::PastEnd)
        );
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    fn read(commit: &str, path: &str) -> Result<Option<Vec<u8>>, NoCommit> {
        Ok(match (commit, path) {
            ("base", "old.rs") => Some(b"one\ntwo\n".to_vec()),
            ("head", "new.rs") => Some(b"one\ntwo\nthree\n".to_vec()),
            _ => None,
        })
    }

    fn base_side(base_path: &'static str) -> Position<'static> {
        Position {
            path: "new.rs",
            base_path,
            commit: "head",
            base: None,
            side: ThreadSide::Base,
            lines: Some(1..2),
            outdated: false,
        }
    }

    const OPEN: OpenPair<'static> = OpenPair {
        base: "base",
        head: "head",
    };

    #[test]
    fn a_base_side_thread_on_a_renamed_file_reads_the_old_path() {
        assert_eq!(
            place(&base_side("old.rs"), OPEN, &read),
            Placement::Lines {
                side: ThreadSide::Base,
                lines: 1..2,
                moved: false
            }
        );
    }

    #[test]
    fn a_base_side_thread_with_no_base_file_says_so() {
        assert_eq!(
            place(&base_side("new.rs"), OPEN, &read),
            Placement::Listed(Unplaced::NotOnBase)
        );
    }

    #[test]
    fn a_given_base_decides_a_base_side_thread_on_another_head() {
        // The provider gives the base: a base side thread made on an older
        // head is at its lines when that base is the open base.
        let older = Position {
            commit: "older",
            base: Some("base"),
            ..base_side("old.rs")
        };
        assert_eq!(
            place(&older, OPEN, &read),
            Placement::Lines {
                side: ThreadSide::Base,
                lines: 1..2,
                moved: false
            }
        );
        let other = Position {
            commit: "older",
            base: Some("other"),
            ..base_side("old.rs")
        };
        assert_eq!(
            place(&other, OPEN, &read),
            Placement::Listed(Unplaced::OtherBase)
        );
        // With no base given, a base side thread of another head is listed.
        let unknown = Position {
            commit: "older",
            ..base_side("old.rs")
        };
        assert_eq!(
            place(&unknown, OPEN, &read),
            Placement::Listed(Unplaced::BaseOfAnotherCommit)
        );
    }

    #[test]
    fn a_base_side_thread_of_another_base_is_listed() {
        let other = Position {
            base: Some("other"),
            ..base_side("old.rs")
        };
        assert_eq!(
            place(&other, OPEN, &read),
            Placement::Listed(Unplaced::OtherBase)
        );
        let same = Position {
            base: Some("base"),
            ..base_side("old.rs")
        };
        assert!(matches!(place(&same, OPEN, &read), Placement::Lines { .. }));
        // The base does not matter for the head side.
        let head = Position {
            base: Some("other"),
            side: ThreadSide::Head,
            path: "new.rs",
            ..base_side("old.rs")
        };
        assert!(matches!(place(&head, OPEN, &read), Placement::Lines { .. }));
    }
}
