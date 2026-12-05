//! The link from a pull request to its last review (O-05, Q94). Diffy keeps, for
//! each pull request and repository folder, the last pair of commits that was
//! opened and the last earlier pair whose review has findings. When the person
//! opens a newer head, the app offers to carry the findings of that review.
//!
//! The folder is part of the key, because a review ID is
//! `<folder>@<base>..<head>`. Findings are never offered from another folder.

use crate::StorageError;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// One pull request in one repository folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequestKey {
    /// The address of the server.
    pub url: String,
    /// The project path on that server.
    pub project: String,
    /// The number of the pull request, as the person sees it.
    pub number: u64,
    /// The canonical path of the repository folder.
    pub root: String,
}

/// Two commits that a pull request is reviewed between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub base: String,
    pub head: String,
}

/// The stored link of one pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The last pair that was opened.
    pub opened: Pair,
    /// The last pair before `opened` whose review has findings.
    pub reviewed: Option<Pair>,
}

impl Link {
    /// The pair to carry findings from into `pair`: the reviewed pair, when it
    /// is not `pair`.
    pub fn source(&self, pair: &Pair) -> Option<&Pair> {
        self.reviewed.as_ref().filter(|r| *r != pair)
    }
}

/// The review ID of the comparison `pair` in the folder `root`. The app uses
/// the same form for the review of two commits.
pub fn review_id(root: &str, pair: &Pair) -> String {
    format!("{root}@{}..{}", pair.base, pair.head)
}

fn has_findings(conn: &Connection, root: &str, pair: &Pair) -> Result<bool, StorageError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM findings f JOIN review_sessions s ON s.id = f.session_id
         WHERE s.repository = ?1 AND s.baseline_kind = 'head')",
        [review_id(root, pair)],
        |r| r.get(0),
    )?)
}

/// The stored link of `key`, or `None` when no pair was opened.
pub fn get(conn: &Connection, key: &PullRequestKey) -> Result<Option<Link>, StorageError> {
    Ok(conn
        .query_row(
            "SELECT opened_base, opened_head, reviewed_base, reviewed_head FROM pull_request_reviews
             WHERE url = ?1 AND project = ?2 AND number = ?3 AND root = ?4",
            params![key.url, key.project, key.number as i64, key.root],
            |r| {
                let reviewed = match (r.get::<_, Option<String>>(2)?, r.get(3)?) {
                    (Some(base), Some(head)) => Some(Pair { base, head }),
                    _ => None,
                };
                Ok(Link {
                    opened: Pair {
                        base: r.get(0)?,
                        head: r.get(1)?,
                    },
                    reviewed,
                })
            },
        )
        .optional()?)
}

/// Record that `pair` of `key` was opened, and return the new link. When the
/// pair opened before is another pair and its review has findings, it becomes
/// the reviewed pair. An opened pair without findings does not replace the
/// reviewed pair. It is one transaction that takes the write lock first, so two
/// callers at once do not lose a step.
pub fn record_opened(
    conn: &mut Connection,
    key: &PullRequestKey,
    pair: &Pair,
) -> Result<Link, StorageError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let link = match get(&tx, key)? {
        Some(link) if link.opened == *pair => return Ok(link),
        Some(link) => {
            let reviewed = if has_findings(&tx, &key.root, &link.opened)? {
                Some(link.opened)
            } else {
                link.reviewed
            };
            Link {
                opened: pair.clone(),
                reviewed,
            }
        }
        None => Link {
            opened: pair.clone(),
            reviewed: None,
        },
    };
    let (rb, rh) = match &link.reviewed {
        Some(p) => (Some(p.base.as_str()), Some(p.head.as_str())),
        None => (None, None),
    };
    tx.execute(
        "INSERT INTO pull_request_reviews
         (url, project, number, root, opened_base, opened_head, reviewed_base, reviewed_head)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (url, project, number, root) DO UPDATE SET
         opened_base = excluded.opened_base, opened_head = excluded.opened_head,
         reviewed_base = excluded.reviewed_base, reviewed_head = excluded.reviewed_head",
        params![
            key.url,
            key.project,
            key.number as i64,
            key.root,
            link.opened.base,
            link.opened.head,
            rb,
            rh
        ],
    )?;
    tx.commit()?;
    Ok(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::open(&dir.path().join("diffy.db")).unwrap();
        (dir, conn)
    }

    fn key(root: &str) -> PullRequestKey {
        PullRequestKey {
            url: "https://h.example".into(),
            project: "team/app".into(),
            number: 5,
            root: root.into(),
        }
    }

    fn pair(head: &str) -> Pair {
        Pair {
            base: "b".into(),
            head: head.into(),
        }
    }

    /// Give the review of `pair` in `root` one finding.
    fn add_finding(conn: &Connection, root: &str, pair: &Pair) {
        conn.execute(
            "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
             VALUES (?1, 'head', '', ?2, 1)",
            params![review_id(root, pair), pair.head],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO findings (session_id, id, path, revision, line_start, line_end, severity, category, notes, resolved)
             VALUES (last_insert_rowid(), 0, 'a.txt', ?1, 1, 2, 'major', 'security', 'n', 0)",
            [&pair.head],
        )
        .unwrap();
    }

    #[test]
    fn opening_a_new_pair_after_one_with_findings_makes_it_the_reviewed_pair() {
        let (_d, mut c) = db();
        let k = key("/r");
        assert_eq!(get(&c, &k).unwrap(), None);
        let first = record_opened(&mut c, &k, &pair("a")).unwrap();
        assert_eq!(
            first,
            Link {
                opened: pair("a"),
                reviewed: None
            }
        );
        assert_eq!(first.source(&pair("a")), None);
        add_finding(&c, "/r", &pair("a"));
        let link = record_opened(&mut c, &k, &pair("b2")).unwrap();
        assert_eq!(
            link,
            Link {
                opened: pair("b2"),
                reviewed: Some(pair("a"))
            }
        );
        assert_eq!(link.source(&pair("b2")), Some(&pair("a")));
        assert_eq!(get(&c, &k).unwrap(), Some(link.clone()));
        // The head goes back to A: the reviewed pair is A, so no source.
        let back = record_opened(&mut c, &k, &pair("a")).unwrap();
        assert_eq!(back.reviewed, Some(pair("a")));
        assert_eq!(back.source(&pair("a")), None);
    }

    #[test]
    fn an_empty_opened_pair_does_not_replace_the_reviewed_pair() {
        let (_d, mut c) = db();
        let k = key("/r");
        add_finding(&c, "/r", &pair("a"));
        record_opened(&mut c, &k, &pair("a")).unwrap();
        record_opened(&mut c, &k, &pair("b2")).unwrap();
        // B has no findings: opening C keeps A as the reviewed pair.
        let link = record_opened(&mut c, &k, &pair("c")).unwrap();
        assert_eq!(
            link,
            Link {
                opened: pair("c"),
                reviewed: Some(pair("a"))
            }
        );
        // A review of another baseline kind is not the review of the pair.
        c.execute(
            "INSERT INTO review_sessions (repository, baseline_kind, baseline_value, head_revision, next_finding_id)
             VALUES (?1, 'commit', 'x', 'c', 1)",
            [review_id("/r", &pair("c"))],
        )
        .unwrap();
        c.execute(
            "INSERT INTO findings (session_id, id, path, revision, line_start, line_end, severity, category, notes, resolved)
             VALUES (last_insert_rowid(), 0, 'a.txt', 'c', 1, 2, 'major', 'security', 'n', 0)",
            [],
        )
        .unwrap();
        let link = record_opened(&mut c, &k, &pair("d")).unwrap();
        assert_eq!(link.reviewed, Some(pair("a")));
    }

    #[test]
    fn opening_the_same_pair_changes_nothing() {
        let (_d, mut c) = db();
        let k = key("/r");
        add_finding(&c, "/r", &pair("a"));
        record_opened(&mut c, &k, &pair("a")).unwrap();
        let link = record_opened(&mut c, &k, &pair("b2")).unwrap();
        // B gets findings, then B is opened again (a restart): A stays.
        add_finding(&c, "/r", &pair("b2"));
        assert_eq!(record_opened(&mut c, &k, &pair("b2")).unwrap(), link);
        assert_eq!(get(&c, &k).unwrap(), Some(link));
    }

    #[test]
    fn two_folders_of_one_pull_request_have_separate_links() {
        let (_d, mut c) = db();
        add_finding(&c, "/one", &pair("a"));
        add_finding(&c, "/two", &pair("a"));
        record_opened(&mut c, &key("/one"), &pair("a")).unwrap();
        record_opened(&mut c, &key("/one"), &pair("b2")).unwrap();
        // The other folder opened B first: no link to the review in `/one`.
        let two = record_opened(&mut c, &key("/two"), &pair("b2")).unwrap();
        assert_eq!(two.reviewed, None);
        assert_eq!(
            get(&c, &key("/one")).unwrap().unwrap().reviewed,
            Some(pair("a"))
        );
        // Another pull request number is another link.
        let other = PullRequestKey {
            number: 6,
            ..key("/one")
        };
        assert_eq!(get(&c, &other).unwrap(), None);
        assert_eq!(review_id("/r", &pair("h")), "/r@b..h");
    }
}
