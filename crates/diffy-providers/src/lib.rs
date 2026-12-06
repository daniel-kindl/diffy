//! Provider-neutral contracts for pull requests, revisions, discussions and
//! publications. A provider adapter implements [`Provider`]. Nothing here
//! names GitHub or OneDev, and nothing here holds a credential.

pub mod credentials;
pub mod github;
pub mod github_auth;
pub mod github_limits;
pub mod github_pulls;
pub mod github_review;
pub mod github_threads;
pub mod marker;
pub mod onedev;
pub mod onedev_publish;
pub mod onedev_review;
pub mod onedev_threads;
pub mod transport;

use diffy_review::Finding;

/// The start of the hidden marker of a published finding (ADR 0003):
/// `<!-- diffy:f=<finding-id> a=<attempt-id> -->`. The OneDev and GitHub
/// writers make it, a GitHub reply must not hold it, and the page hides it.
pub const MARKER_START: &str = "<!-- diffy:";

/// The capabilities differ by provider, server version and permission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub inline_comments: bool,
    pub multi_line_comments: bool,
    pub publish_review: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PullRequestRef {
    /// The provider instance, for example a host name.
    pub instance: String,
    /// The repository path on that instance.
    pub repository: String,
    pub number: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRequest {
    pub reference: PullRequestRef,
    pub title: String,
    pub open: bool,
}

/// One revision of a pull request: the base and the head commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub base: String,
    pub head: String,
}

/// The two commits that a provider gives for the current revision of a pull
/// request: the head and the head of the target branch. The base to compare
/// is the merge base of the two, which the caller computes with Git
/// (`diffy-git`).
///
/// - OneDev: the head and the target head of the latest update. Its own diff
///   uses the merge base of the two (`getComparisonBase`, v17.2.4). The
///   `baseCommitHash` of the pull request is set once and gets stale.
/// - GitHub: `head.sha` and `base.sha` of the pull request. The "Files
///   changed" view of GitHub is a three-dot diff: from the merge base of the
///   two to the head.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionPoints {
    pub head: String,
    pub target_head: String,
}

/// A remote comment thread, anchored to a file and a line range of a revision.
/// Which side of the diff the lines are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discussion {
    pub remote_id: String,
    pub path: String,
    pub revision: Revision,
    /// The lines, 0-based with an exclusive end. `None` for a thread on the
    /// whole file, and for an outdated thread that has no line.
    pub lines: Option<std::ops::Range<u32>>,
    pub side: Side,
    pub resolved: bool,
    /// The provider says the lines no longer exist at the current head.
    pub outdated: bool,
    /// Whether the provider gave the state of the thread (resolved or not, and
    /// the actions). When it did not, the thread has no action.
    pub state_known: bool,
    pub actions: Actions,
    pub comments: Vec<Comment>,
}

/// What the signed-in account may do with a thread, as the provider says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub reply: bool,
    pub resolve: bool,
    pub reopen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub remote_id: String,
    pub author: String,
    pub body: String,
}

/// What happened to one finding in a publication attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Published {
        remote_id: String,
    },
    /// The provider cannot anchor it. It is not lost: it stays local.
    Unsupported {
        reason: String,
    },
    Failed {
        reason: String,
    },
}

/// One attempt to send findings to a pull request, and its reconciled result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publication {
    pub pull_request: PullRequestRef,
    pub results: Vec<(u64, Outcome)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProviderError {
    Unauthorized,
    NotFound,
    Unavailable(String),
}

/// The contract that each provider adapter implements.
pub trait Provider {
    fn capabilities(&self) -> Capabilities;
    fn list_pull_requests(&self, repository: &str) -> Result<Vec<PullRequest>, ProviderError>;
    fn revisions(&self, pr: &PullRequestRef) -> Result<Vec<Revision>, ProviderError>;
    fn discussions(&self, pr: &PullRequestRef) -> Result<Vec<Discussion>, ProviderError>;
    fn publish(
        &self,
        pr: &PullRequestRef,
        revision: &Revision,
        findings: &[Finding],
    ) -> Result<Publication, ProviderError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffy_review::{Anchor, Category, Severity};

    /// A fake provider proves that the contract needs no provider detail.
    struct Fake;

    impl Provider for Fake {
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                inline_comments: true,
                ..Default::default()
            }
        }
        fn list_pull_requests(&self, repository: &str) -> Result<Vec<PullRequest>, ProviderError> {
            Ok(vec![PullRequest {
                reference: PullRequestRef {
                    instance: "h".into(),
                    repository: repository.into(),
                    number: 1,
                },
                title: "t".into(),
                open: true,
            }])
        }
        fn revisions(&self, _: &PullRequestRef) -> Result<Vec<Revision>, ProviderError> {
            Ok(vec![Revision {
                base: "b".into(),
                head: "h".into(),
            }])
        }
        fn discussions(&self, _: &PullRequestRef) -> Result<Vec<Discussion>, ProviderError> {
            Ok(vec![])
        }
        fn publish(
            &self,
            pr: &PullRequestRef,
            _: &Revision,
            findings: &[Finding],
        ) -> Result<Publication, ProviderError> {
            Ok(Publication {
                pull_request: pr.clone(),
                results: findings
                    .iter()
                    .map(|f| {
                        (
                            f.id.0,
                            Outcome::Published {
                                remote_id: "r".into(),
                            },
                        )
                    })
                    .collect(),
            })
        }
    }

    #[test]
    fn the_page_hides_the_marker_that_the_writer_makes() {
        // The page has its own copy of the rule: it must match this format.
        let page = include_str!("../../../apps/desktop/ui/src/discussions.ts");
        assert!(page.contains(&format!("const MARKER_START = \"{MARKER_START}\";")));
        assert!(page.contains(r#"const MARKER_LINE = /^<!-- diffy:[^>]*-->$/;"#));
        let ui_test = include_str!("../../../apps/desktop/ui/src/discussions.test.ts");
        let made = marker::marker("F1", "a1").unwrap();
        assert_eq!(made, "<!-- diffy:f=F1 a=a1 -->");
        assert!(made.starts_with(MARKER_START));
        assert!(
            ui_test.contains(&made),
            "the vitest case uses the written marker"
        );
    }

    #[test]
    fn a_provider_works_through_the_neutral_contract() {
        fn run(p: &dyn Provider) -> Publication {
            let pr = p.list_pull_requests("o/r").unwrap().remove(0).reference;
            let rev = p.revisions(&pr).unwrap().remove(0);
            let f = Finding {
                id: diffy_review::FindingId(7),
                anchor: Anchor {
                    path: "a".into(),
                    revision: "h".into(),
                    lines: 0..1,
                    text: None,
                },
                severity: Severity::Nit,
                category: Category::Style,
                notes: "n".into(),
                resolved: false,
                carried_from: None,
            };
            p.publish(&pr, &rev, &[f]).unwrap()
        }
        let out = run(&Fake);
        assert_eq!(out.results[0].0, 7);
        assert!(Fake.capabilities().inline_comments);
    }
}
