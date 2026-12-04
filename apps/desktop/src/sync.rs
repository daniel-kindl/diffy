//! Open the new commits of a pull request (O-05, Q88). The check for new
//! commits says that the head or the merge base moved. This action reads the
//! pull request again, opens the new pair of commits as a new review, carries
//! each finding of the old review into it, and switches the open comparison.
//! The old review stays in the database unchanged.

use crate::ipc::{Open, RepoState};
use crate::remote::{PullRequestRef, pull_request_points_in, revisions_in_repo};
use diffy_providers::onedev::{CredentialStore, Transport};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

/// What the page shows after the new commits opened.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct NewCommitsDto {
    pub base: String,
    pub head: String,
    /// Findings that moved onto the new lines.
    pub moved: usize,
    /// Findings that stayed on the earlier commits: their lines changed or their
    /// file is gone, binary or not readable.
    pub outdated: usize,
    /// Findings that the new review already has: a copy from an earlier carry,
    /// or the finding itself when the new review is its origin.
    pub skipped: usize,
}

/// A copy of the open state, so Git and the server are read with no lock held.
fn snapshot(repository: &Mutex<Option<RepoState>>) -> Result<RepoState, String> {
    let guard = repository
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let r = guard.as_ref().ok_or("no repository is open")?;
    if r.revisions.is_none() {
        return Err("open the pull request first: it opens as a comparison of two commits".into());
    }
    Ok(RepoState {
        review_key: r.review_key,
        root: r.root.clone(),
        files: r.files.clone(),
        db: r.db.clone(),
        revisions: r.revisions.clone(),
    })
}

/// Read the pull request again. When its commits moved, open the new pair as a
/// new review, carry the findings of the open review into it, and switch the
/// open comparison to it. The page names no commit: the old pair is the open
/// comparison, and the new pair comes from the server and the repository. When
/// the pair did not change, or a commit is not in the repository, it writes
/// nothing.
pub fn open_new_commits_in(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    db: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
    before_replace: impl FnOnce(),
) -> Result<NewCommitsDto, String> {
    let prepared = prepare(repository, db, input, transport, store)?;
    finish(repository, open, prepared, before_replace)
}

/// What `prepare` read with no lock held.
struct Prepared {
    old_key: u64,
    new: RepoState,
    carry: crate::review::PreparedCarry,
}

/// Read the server, Git and the old review with no lock held. It writes nothing.
fn prepare(
    repository: &Mutex<Option<RepoState>>,
    db: &Path,
    input: &PullRequestRef,
    transport: &dyn Transport,
    store: &dyn CredentialStore,
) -> Result<Prepared, String> {
    let old = snapshot(repository)?;
    let Some(shown) = old.revisions.clone() else {
        return Err("open the pull request first".into());
    };
    let points = pull_request_points_in(db, input, transport, store)?;
    let now = revisions_in_repo(&old.root, &points.head, &points.target_head)?;
    if now.base == shown.base && now.head == shown.head {
        return Err(format!(
            "pull request #{} has no new commits: nothing was changed",
            input.number
        ));
    }
    let new = old.compare_revisions(&now.base, &now.head)?;
    let carry = crate::review::prepare_carry(&old, &new)?;
    Ok(Prepared {
        old_key: old.review_key,
        new,
        carry,
    })
}

/// Carry the findings and switch the open comparison. The carry reloads the new
/// review and saves it under the repository lock, as each other review write
/// does. It is made before the switch: a switch that fails leaves the open
/// comparison, and a second try skips the findings that were carried.
fn finish(
    repository: &Mutex<Option<RepoState>>,
    open: &Open,
    prepared: Prepared,
    before_replace: impl FnOnce(),
) -> Result<NewCommitsDto, String> {
    let key = prepared.old_key;
    let changed = || "the comparison changed while the new commits opened".to_owned();
    let counts = {
        let guard = repository
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        if guard.as_ref().map(|r| r.review_key) != Some(key) {
            return Err(changed());
        }
        crate::review::apply_carry(&prepared.new, prepared.carry)?
    };
    let Some(revisions) = prepared.new.revisions.clone() else {
        return Err(changed());
    };
    crate::revisions::replace_if(
        repository,
        open,
        prepared.new,
        |current| current.review_key == key,
        before_replace,
    )?;
    Ok(NewCommitsDto {
        base: revisions.base,
        head: revisions.head,
        moved: counts.moved,
        outdated: counts.outdated,
        skipped: counts.skipped,
    })
}

// The server, the repository and the review database are read on a blocking
// thread (see `revisions::switch`).
#[tauri::command]
pub async fn open_new_commits(
    app: tauri::AppHandle,
    db: tauri::State<'_, crate::sessions::Db>,
    input: PullRequestRef,
) -> Result<NewCommitsDto, String> {
    use tauri::Manager;
    let path = crate::sessions::db_path(&db)?;
    crate::revisions::switch(app, move |repository, open, stale, app| {
        let store = diffy_remote::KeyringStore::native()
            .map_err(|e| format!("the credential store is not available: {e:?}"))?;
        open_new_commits_in(
            repository,
            open,
            &path,
            &input,
            &diffy_remote::UreqTransport::new(),
            &store,
            || {
                *stale = true;
                crate::live::invalidate(app);
                app.state::<crate::revisions::RenameJob>().cancel();
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Session;
    use diffy_comparison::{Snapshot, Source};
    use diffy_providers::onedev::{InstanceUrl, Response};
    use diffy_remote::KeyringStore;
    use diffy_review::{Anchor, Baseline, Category, RepositoryId, Severity};
    use rusqlite::types::Value;
    use std::cell::RefCell;
    use std::fs;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    /// A OneDev with one pull request (#5, ID 74) whose head can move.
    struct Server {
        head: RefCell<String>,
        target: String,
    }

    impl Transport for Server {
        fn get(&self, url: &str, _token: &str) -> Result<Response, String> {
            let body = if url.ends_with("/pulls/74/updates") {
                format!(
                    r#"[{{"id":1,"headCommitHash":"{}","targetHeadCommitHash":"{}"}}]"#,
                    self.head.borrow(),
                    self.target
                )
            } else if url.contains("~api/pulls?query=") {
                r#"[{"id":74,"number":5,"status":"OPEN","title":"T"}]"#.to_owned()
            } else {
                panic!("unexpected GET {url}");
            };
            Ok(Response { status: 200, body })
        }
    }

    struct World {
        _dir: tempfile::TempDir,
        root: std::path::PathBuf,
        db: std::path::PathBuf,
        store: KeyringStore,
        server: Server,
        repository: Mutex<Option<RepoState>>,
        open: Open,
        base: String,
        old_head: String,
        new_head: String,
    }

    fn lines(range: std::ops::Range<u32>) -> String {
        range.map(|i| format!("line {i}\n")).collect()
    }

    /// A main branch with a root commit, and a topic branch with two commits: the
    /// old head and the new head. The new head adds lines at the top of
    /// `move.txt`, edits line 3 of `edit.txt`, renames `old.txt` with an edit and
    /// deletes `gone.txt`. The open comparison is the old pair, with findings.
    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir(&root).unwrap();
        let p = root.as_path();
        git(p, &["init", "-q", "-b", "main"]);
        fs::write(p.join("README"), "root\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "root"]);
        let base = git(p, &["rev-parse", "HEAD"]);
        git(p, &["checkout", "-q", "-b", "topic"]);
        fs::write(p.join("move.txt"), lines(0..10)).unwrap();
        fs::write(p.join("edit.txt"), lines(0..10)).unwrap();
        fs::write(p.join("old.txt"), lines(0..20)).unwrap();
        fs::write(p.join("gone.txt"), lines(0..5)).unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "old head"]);
        let old_head = git(p, &["rev-parse", "HEAD"]);
        fs::write(
            p.join("move.txt"),
            format!("new a\nnew b\n{}", lines(0..10)),
        )
        .unwrap();
        fs::write(
            p.join("edit.txt"),
            lines(0..10).replace("line 3\n", "line three\n"),
        )
        .unwrap();
        fs::remove_file(p.join("old.txt")).unwrap();
        fs::write(
            p.join("renamed.txt"),
            lines(0..20).replace("line 15\n", "line fifteen\n"),
        )
        .unwrap();
        fs::remove_file(p.join("gone.txt")).unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", "new head"]);
        let new_head = git(p, &["rev-parse", "HEAD"]);
        let db = dir.path().join("diffy.db");
        let store = KeyringStore::with_store(keyring_core::mock::Store::new().unwrap());
        let instance = InstanceUrl::parse("https://h.example").unwrap();
        store.save(&instance, "tok-1").unwrap();
        diffy_storage::instances::save(
            &diffy_storage::open(&db).unwrap(),
            &diffy_storage::instances::Instance {
                url: "https://h.example".into(),
                provider: "onedev".into(),
                version: "17.2.4".into(),
                user_name: "ada".into(),
                signed_in: true,
                plain_http: false,
            },
        )
        .unwrap();
        let mut worktree = RepoState::open(p).unwrap();
        worktree.db = Some(db.clone());
        let state = worktree.compare_revisions(&base, &old_head).unwrap();
        // Four findings on the old head, one on each file.
        let (mut conn, mut session) = crate::review::load(&state).unwrap();
        for (path, range) in [
            ("move.txt", 4..6),
            ("edit.txt", 2..4),
            ("old.txt", 4..6),
            ("gone.txt", 1..2),
        ] {
            session.add_finding(
                Anchor {
                    path: path.into(),
                    revision: old_head.clone(),
                    lines: range.clone(),
                    text: None,
                },
                Severity::Major,
                Category::Correctness,
                format!("about {path}"),
            );
        }
        session.set_resolved(diffy_review::FindingId(3), true);
        diffy_storage::review_store::save(&mut conn, &session).unwrap();
        let server = Server {
            head: RefCell::new(new_head.clone()),
            target: base.clone(),
        };
        World {
            _dir: dir,
            root: root.clone(),
            db,
            store,
            server,
            repository: Mutex::new(Some(state)),
            open: Open::default(),
            base,
            old_head,
            new_head,
        }
    }

    fn pull() -> PullRequestRef {
        PullRequestRef {
            url: "https://h.example".into(),
            project: "team/app".into(),
            number: 5,
        }
    }

    fn run(w: &World, before: impl FnOnce()) -> Result<NewCommitsDto, String> {
        open_new_commits_in(
            &w.repository,
            &w.open,
            &w.db,
            &pull(),
            &w.server,
            &w.store,
            before,
        )
    }

    fn review_id(w: &World, head: &str) -> RepositoryId {
        RepositoryId(format!(
            "{}@{}..{head}",
            w.root.canonicalize().unwrap().display(),
            w.base
        ))
    }

    /// Each row of the review of `id`, as SQLite has it.
    fn rows(w: &World, id: &RepositoryId) -> Vec<Vec<Value>> {
        let conn = diffy_storage::open(&w.db).unwrap();
        let mut out = Vec::new();
        for sql in [
            "SELECT * FROM review_sessions WHERE repository = ?1",
            "SELECT f.* FROM findings f JOIN review_sessions s ON s.id = f.session_id WHERE s.repository = ?1 ORDER BY f.id",
            "SELECT r.* FROM review_files r JOIN review_sessions s ON s.id = r.session_id WHERE s.repository = ?1",
        ] {
            let mut stmt = conn.prepare(sql).unwrap();
            let n = stmt.column_count();
            let found: Vec<Vec<Value>> = stmt
                .query_map([&id.0], |r| (0..n).map(|i| r.get::<_, Value>(i)).collect())
                .unwrap()
                .map(Result::unwrap)
                .collect();
            out.extend(found);
        }
        out
    }

    fn sessions(w: &World) -> i64 {
        diffy_storage::open(&w.db)
            .unwrap()
            .query_row("SELECT count(*) FROM review_sessions", [], |r| r.get(0))
            .unwrap()
    }

    fn pair(w: &World) -> (String, String) {
        let guard = w.repository.lock().unwrap();
        let v = guard.as_ref().unwrap().revisions.clone().unwrap();
        (v.base, v.head)
    }

    #[test]
    fn the_new_commits_open_as_a_new_review_with_the_findings_carried() {
        let w = world();
        let old_id = review_id(&w, &w.old_head);
        let before = rows(&w, &old_id);
        assert_eq!(before.len(), 5, "one session row and four findings");
        *w.open.0.lock().unwrap() = Some(Session::new(
            Snapshot::new(Source::File("l".into()), b"x".to_vec()),
            Snapshot::new(Source::File("r".into()), b"y".to_vec()),
        ));
        let mut stale = false;
        let out = run(&w, || stale = true).unwrap();
        assert_eq!(
            out,
            NewCommitsDto {
                base: w.base.clone(),
                head: w.new_head.clone(),
                moved: 2,
                outdated: 2,
                skipped: 0,
            }
        );
        assert!(stale, "the refresh jobs are made stale before the switch");
        assert!(w.open.0.lock().unwrap().is_none(), "the open file closes");
        assert_eq!(pair(&w), (w.base.clone(), w.new_head.clone()));
        // The old review is the same, byte for byte.
        assert_eq!(rows(&w, &old_id), before);
        // The new review has the carried findings.
        let conn = diffy_storage::open(&w.db).unwrap();
        let new =
            diffy_storage::review_store::load(&conn, &review_id(&w, &w.new_head), &Baseline::Head)
                .unwrap()
                .unwrap();
        let shown: Vec<(&str, &str, std::ops::Range<u32>, bool)> = new
            .findings()
            .iter()
            .map(|f| {
                (
                    f.anchor.path.as_str(),
                    if f.anchor.revision == w.new_head {
                        "new"
                    } else {
                        "old"
                    },
                    f.anchor.lines.clone(),
                    f.resolved,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("move.txt", "new", 6..8, false),
                ("edit.txt", "old", 2..4, false),
                ("renamed.txt", "new", 4..6, false),
                ("gone.txt", "old", 1..2, true),
            ]
        );
        assert_eq!(
            new.findings()[1].carried_from,
            Some(format!("{}#1", old_id.0))
        );
        assert_eq!(
            new.findings()[0].anchor.text.as_deref(),
            Some("line 4\nline 5")
        );
        // The page shows the outdated ones from the open comparison.
        let guard = w.repository.lock().unwrap();
        let listed: Vec<(bool, bool)> = crate::review::findings(guard.as_ref().unwrap())
            .unwrap()
            .into_iter()
            .map(|f| (f.carried, f.outdated))
            .collect();
        assert_eq!(
            listed,
            [(true, false), (true, true), (true, false), (true, true)]
        );
    }

    #[test]
    fn the_same_commits_or_a_missing_commit_change_nothing() {
        let w = world();
        let count = sessions(&w);
        *w.server.head.borrow_mut() = w.old_head.clone();
        let e = run(&w, || panic!("no switch")).unwrap_err();
        assert!(e.contains("no new commits"), "{e}");
        *w.server.head.borrow_mut() = "e".repeat(40);
        let e = run(&w, || panic!("no switch")).unwrap_err();
        assert!(e.contains("fetch it first"), "{e}");
        assert_eq!(sessions(&w), count, "nothing is written");
        assert_eq!(pair(&w), (w.base.clone(), w.old_head.clone()));
    }

    #[test]
    fn a_second_carry_into_the_same_review_adds_nothing() {
        let w = world();
        run(&w, || {}).unwrap();
        let new_id = review_id(&w, &w.new_head);
        let after_first = rows(&w, &new_id);
        // Back to the old commits, and open the new ones again.
        crate::revisions::compare_in(&w.repository, &w.open, &w.base, &w.old_head, || {}).unwrap();
        let out = run(&w, || {}).unwrap();
        assert_eq!((out.moved, out.outdated, out.skipped), (0, 0, 4));
        assert_eq!(rows(&w, &new_id), after_first);
    }

    #[test]
    fn a_finding_written_to_the_new_review_while_the_files_are_read_is_kept() {
        let w = world();
        let p = prepare(&w.repository, &w.db, &pull(), &w.server, &w.store).unwrap();
        // A write to the new review after the files were read, before the save.
        let (mut conn, mut session) = crate::review::load(&p.new).unwrap();
        session.add_finding(
            Anchor {
                path: "move.txt".into(),
                revision: w.new_head.clone(),
                lines: 0..1,
                text: None,
            },
            Severity::Nit,
            Category::Docs,
            "written meanwhile".into(),
        );
        diffy_storage::review_store::save(&mut conn, &session).unwrap();
        let out = finish(&w.repository, &w.open, p, || {}).unwrap();
        assert_eq!((out.moved, out.outdated), (2, 2));
        let conn = diffy_storage::open(&w.db).unwrap();
        let new =
            diffy_storage::review_store::load(&conn, &review_id(&w, &w.new_head), &Baseline::Head)
                .unwrap()
                .unwrap();
        let notes: Vec<&str> = new.findings().iter().map(|f| f.notes.as_str()).collect();
        assert_eq!(
            notes,
            [
                "written meanwhile",
                "about move.txt",
                "about edit.txt",
                "about old.txt",
                "about gone.txt"
            ]
        );
    }

    #[test]
    fn a_head_that_goes_back_gets_no_copy_and_its_review_does_not_change() {
        let w = world();
        let a = review_id(&w, &w.old_head);
        let before = rows(&w, &a);
        run(&w, || {}).unwrap();
        // The head goes back to the old commit: A gets nothing from B.
        *w.server.head.borrow_mut() = w.old_head.clone();
        let out = run(&w, || {}).unwrap();
        assert_eq!((out.moved, out.outdated, out.skipped), (0, 0, 4));
        assert_eq!(pair(&w).1, w.old_head);
        assert_eq!(rows(&w, &a), before);
    }

    #[test]
    fn a_chain_of_heads_keeps_the_origin_and_a_second_carry_adds_nothing() {
        let w = world();
        run(&w, || {}).unwrap();
        // A third head C after B.
        fs::write(
            w.root.join("move.txt"),
            format!("top\nnew a\nnew b\n{}", lines(0..10)),
        )
        .unwrap();
        git(&w.root, &["commit", "-q", "-am", "third head"]);
        let c_head = git(&w.root, &["rev-parse", "HEAD"]);
        *w.server.head.borrow_mut() = c_head.clone();
        let out = run(&w, || {}).unwrap();
        assert_eq!(out.moved + out.outdated, 4);
        let c = review_id(&w, &c_head);
        let after = rows(&w, &c);
        let a = review_id(&w, &w.old_head);
        let conn = diffy_storage::open(&w.db).unwrap();
        let review = diffy_storage::review_store::load(&conn, &c, &Baseline::Head)
            .unwrap()
            .unwrap();
        assert_eq!(
            review.findings()[0].carried_from,
            Some(format!("{}#0", a.0)),
            "the key is the one of A"
        );
        // Back to B, and carry into C again: nothing is added.
        crate::revisions::compare_in(&w.repository, &w.open, &w.base, &w.new_head, || {}).unwrap();
        let out = run(&w, || {}).unwrap();
        assert_eq!((out.moved, out.outdated, out.skipped), (0, 0, 4));
        assert_eq!(rows(&w, &c), after);
    }

    #[test]
    fn the_worktree_or_a_comparison_that_changed_meanwhile_is_refused() {
        let w = world();
        // The comparison is replaced while the new commits are read: nothing is
        // carried, there is no switch, and the work before a switch does not run.
        let p = prepare(&w.repository, &w.db, &pull(), &w.server, &w.store).unwrap();
        w.repository.lock().unwrap().as_mut().unwrap().review_key += 1;
        let count = sessions(&w);
        let e = finish(&w.repository, &w.open, p, || panic!("no switch")).unwrap_err();
        assert!(e.contains("changed"), "{e}");
        assert_eq!(pair(&w).1, w.old_head);
        assert_eq!(sessions(&w), count, "nothing is written");
        crate::revisions::worktree_in(&w.repository, &w.open, || {}).unwrap();
        let e = run(&w, || {}).unwrap_err();
        assert!(e.contains("open the pull request"), "{e}");
        let none = World {
            repository: Mutex::new(None),
            ..w
        };
        assert!(run(&none, || {}).unwrap_err().contains("no repository"));
    }
}
