//! The review state of a repository in the app: reviewed files and findings,
//! saved in the SQLite store (R-03 to R-05, R-08). The frontend names a file
//! only by a path that Rust checks, and sends text that Rust validates.

use crate::ipc::{Base, MAX_SIDE_BYTES, RepoState, Repository};
use diffy_comparison::{ContentId, Snapshot, Source};
use diffy_git::Repo;
use diffy_review::{
    Anchor, Baseline, Category, FindingId, RepositoryId, ReviewSession, Severity, SourceState,
    report,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

/// The most bytes of the notes of one finding.
pub const MAX_NOTES_BYTES: usize = 20_000;
/// The most line number of an anchor. A larger value is a mistake.
pub const MAX_LINE: u32 = 10_000_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddFindingInput {
    pub path: String,
    /// 1-based, inclusive.
    pub start_line: u32,
    pub end_line: u32,
    pub severity: String,
    pub category: String,
    pub notes: String,
}

/// The new text of a saved finding. Its file and its lines stay.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditFindingInput {
    /// The review that the page shows, so a late answer changes no other one.
    pub review_key: u64,
    pub id: u64,
    pub severity: String,
    pub category: String,
    pub notes: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FindingDto {
    pub id: u64,
    pub path: String,
    pub start_line: u32,
    pub end_line: u32,
    pub severity: String,
    pub category: String,
    pub notes: String,
    pub resolved: bool,
}

pub fn parse_severity(s: &str) -> Result<Severity, String> {
    Ok(match s {
        "blocker" => Severity::Blocker,
        "major" => Severity::Major,
        "minor" => Severity::Minor,
        "nit" => Severity::Nit,
        _ => return Err(format!("unknown severity {s}")),
    })
}

pub fn parse_category(s: &str) -> Result<Category, String> {
    Ok(match s {
        "correctness" => Category::Correctness,
        "security" => Category::Security,
        "performance" => Category::Performance,
        "design" => Category::Design,
        "tests" => Category::Tests,
        "docs" => Category::Docs,
        "style" => Category::Style,
        _ => return Err(format!("unknown category {s}")),
    })
}

fn names(f: &diffy_review::Finding) -> (&'static str, &'static str) {
    let sev = match f.severity {
        Severity::Blocker => "blocker",
        Severity::Major => "major",
        Severity::Minor => "minor",
        Severity::Nit => "nit",
    };
    let cat = match f.category {
        Category::Correctness => "correctness",
        Category::Security => "security",
        Category::Performance => "performance",
        Category::Design => "design",
        Category::Tests => "tests",
        Category::Docs => "docs",
        Category::Style => "style",
    };
    (sev, cat)
}

fn db_path(r: &RepoState) -> Result<&std::path::Path, String> {
    r.db.as_deref()
        .ok_or_else(|| "the review database is not set".to_owned())
}

fn head_commit(r: &RepoState) -> Result<String, String> {
    if let Some(head) = r.frozen_head() {
        return Ok(head.to_owned());
    }
    // An unborn branch has no commit: the revision is empty then.
    Ok(r.repos()?
        .after
        .head_commit()
        .map_err(|e| e.to_string())?
        .unwrap_or_default())
}

/// The canonical path of the repository folder, as review IDs have it.
pub(crate) fn root_key(r: &RepoState) -> String {
    let root = r.review_root();
    root.canonicalize()
        .unwrap_or_else(|_| root.to_owned())
        .display()
        .to_string()
}

/// Two versions that a review is made between.
struct Pair {
    base: String,
    head: String,
}

/// The review ID of the comparison `pair` in the folder `root` (see `root_key`).
/// It is stored, so its form never changes: `<root>@<base>..<head>`.
fn review_id(root: &str, pair: &Pair) -> RepositoryId {
    RepositoryId(format!("{root}@{}..{}", pair.base, pair.head))
}

fn repository_id(r: &RepoState) -> RepositoryId {
    let root = root_key(r);
    // Each comparison has its own review, apart from the one of the work that is not
    // committed. A commit id is never the word `worktree`.
    match &r.revisions {
        Some(v) => review_id(
            &root,
            &Pair {
                base: v.base.to_string(),
                head: v.head.clone().unwrap_or_else(|| "worktree".to_owned()),
            },
        ),
        None => RepositoryId(root),
    }
}

/// Is a review saved for the comparison of the worktree `before` with `after`?
pub(crate) fn has_pair(r: &RepoState, before: &Path, after: &Path) -> bool {
    let base = Base::Folder {
        before: before.to_owned(),
        after: after.to_owned(),
        common: std::path::PathBuf::new(),
    };
    let id = RepositoryId(format!("{}@{base}..worktree", after.display()));
    let Some(db) = r.db.as_deref() else {
        return false;
    };
    let session = diffy_storage::open(db)
        .and_then(|conn| diffy_storage::review_store::load(&conn, &id, &Baseline::Head));
    match session {
        // A review with each mark and finding removed is as good as none.
        Ok(session) => {
            session.is_some_and(|s| s.reviewed_files().next().is_some() || !s.findings().is_empty())
        }
        Err(e) => {
            tracing::warn!("the saved review is not searched: {e}");
            false
        }
    }
}

/// The content identity of a worktree file now. A missing file has the identity
/// of empty content, so a deleted file can be reviewed.
fn content_id(r: &RepoState, path: &str) -> Result<ContentId, String> {
    let repos = r.repos()?;
    let bytes = r
        .current_bytes(&repos.after, path)?
        .ok_or_else(|| format!("{path} is larger than {MAX_SIDE_BYTES} bytes"))?;
    r.identity(&repos, path, bytes)
        .ok_or_else(|| format!("{path} cannot be read in the other worktree"))
}

fn changed(r: &RepoState, path: &str) -> Result<(), String> {
    if r.files.iter().any(|f| f.path == path) {
        Ok(())
    } else {
        Err(format!("{path} is not a changed file"))
    }
}

pub(crate) fn load(r: &RepoState) -> Result<(rusqlite::Connection, ReviewSession), String> {
    let conn = diffy_storage::open(db_path(r)?).map_err(|e| e.to_string())?;
    let id = repository_id(r);
    let session = diffy_storage::review_store::load(&conn, &id, &Baseline::Head)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| {
            ReviewSession::new(
                id.clone(),
                Baseline::Head,
                SourceState {
                    head_revision: String::new(),
                },
            )
        });
    Ok((conn, session))
}

fn save(conn: &mut rusqlite::Connection, session: &ReviewSession) -> Result<(), String> {
    diffy_storage::review_store::save(conn, session).map_err(|e| e.to_string())
}

/// The changed files that are reviewed at their current content. It reads only
/// the files that have a saved reviewed mark, and opens the repository once, so
/// a repository with thousands of changed files stays fast.
pub fn reviewed_paths(r: &RepoState) -> Result<HashSet<String>, String> {
    let (_, session) = load(r)?;
    let marked: Vec<(&str, ContentId)> = session
        .reviewed_files()
        .filter(|(p, _)| r.files.iter().any(|f| f.path == *p))
        .collect();
    if marked.is_empty() {
        return Ok(HashSet::new());
    }
    let repos = r.repos()?;
    let mut out = HashSet::new();
    for (path, saved) in marked {
        // A file that is too large to open is not the one that was reviewed.
        let Some(bytes) = r.current_bytes(&repos.after, path)? else {
            continue;
        };
        if r.identity(&repos, path, bytes) == Some(saved) {
            out.insert(path.to_owned());
        }
    }
    Ok(out)
}

pub fn mark_reviewed(r: &RepoState, path: &str) -> Result<(), String> {
    changed(r, path)?;
    let (mut conn, mut session) = load(r)?;
    session.update_source(SourceState {
        head_revision: head_commit(r)?,
    });
    session.mark_reviewed(path, content_id(r, path)?);
    save(&mut conn, &session)
}

pub fn unmark_reviewed(r: &RepoState, path: &str) -> Result<(), String> {
    changed(r, path)?;
    let (mut conn, mut session) = load(r)?;
    session.unmark_reviewed(path);
    save(&mut conn, &session)
}

fn check_notes(notes: &str) -> Result<(), String> {
    if notes.trim().is_empty() || notes.len() > MAX_NOTES_BYTES {
        return Err(format!("the notes must have 1 to {MAX_NOTES_BYTES} bytes"));
    }
    Ok(())
}

pub fn add_finding(r: &RepoState, input: &AddFindingInput) -> Result<u64, String> {
    changed(r, &input.path)?;
    if input.start_line == 0 || input.end_line < input.start_line || input.end_line > MAX_LINE {
        return Err("the lines must start at 1 and end at or after the start".into());
    }
    check_notes(&input.notes)?;
    let severity = parse_severity(&input.severity)?;
    let category = parse_category(&input.category)?;
    let (mut conn, mut session) = load(r)?;
    let revision = head_commit(r)?;
    session.update_source(SourceState {
        head_revision: revision.clone(),
    });
    let lines = (input.start_line - 1)..input.end_line;
    // Keep the text of the lines, so the overview can tell a moved anchor from one
    // that is gone. A file that cannot be read keeps none: the finding is still added.
    let text = r
        .repos()
        .ok()
        .and_then(|repos| r.current_bytes(&repos.after, &input.path).ok().flatten())
        .and_then(|bytes| Anchor::text_of(&bytes, &lines));
    let id = session.add_finding(
        Anchor {
            path: input.path.clone(),
            revision,
            lines,
            text,
        },
        severity,
        category,
        input.notes.clone(),
    );
    save(&mut conn, &session)?;
    Ok(id.0)
}

pub fn findings(r: &RepoState) -> Result<Vec<FindingDto>, String> {
    let (_, session) = load(r)?;
    Ok(session
        .findings()
        .iter()
        .map(|f| {
            let (sev, cat) = names(f);
            FindingDto {
                id: f.id.0,
                path: f.anchor.path.clone(),
                start_line: f.anchor.lines.start + 1,
                end_line: f.anchor.lines.end,
                severity: sev.into(),
                category: cat.into(),
                notes: f.notes.clone(),
                resolved: f.resolved,
            }
        })
        .collect())
}

pub fn set_resolved(r: &RepoState, id: u64, resolved: bool) -> Result<(), String> {
    let (mut conn, mut session) = load(r)?;
    if !session.set_resolved(FindingId(id), resolved) {
        return Err(format!("no finding {id}"));
    }
    save(&mut conn, &session)
}

fn of_this_review(r: &RepoState, review_key: u64) -> Result<(), String> {
    if review_key == r.review_key {
        Ok(())
    } else {
        Err("The finding is no longer in the current review.".into())
    }
}

pub fn edit_finding(r: &RepoState, input: &EditFindingInput) -> Result<(), String> {
    of_this_review(r, input.review_key)?;
    check_notes(&input.notes)?;
    let severity = parse_severity(&input.severity)?;
    let category = parse_category(&input.category)?;
    let (mut conn, mut session) = load(r)?;
    if !session.edit_finding(FindingId(input.id), severity, category, input.notes.clone()) {
        return Err(format!("no finding {}", input.id));
    }
    save(&mut conn, &session)
}

pub fn delete_finding(r: &RepoState, review_key: u64, id: u64) -> Result<(), String> {
    of_this_review(r, review_key)?;
    let (mut conn, mut session) = load(r)?;
    if !session.delete_finding(FindingId(id)) {
        return Err(format!("no finding {id}"));
    }
    save(&mut conn, &session)
}

/// The unresolved findings, or the selected ones, as Markdown for an agent (Q28).
pub fn markdown(r: &RepoState, selected: Option<&[u64]>) -> Result<String, String> {
    let (_, session) = load(r)?;
    let ids: Option<Vec<FindingId>> = selected.map(|s| s.iter().map(|i| FindingId(*i)).collect());
    Ok(session.findings_markdown(ids.as_deref(), r.frozen_head().is_none()))
}

fn with_repo<T>(
    state: &Repository,
    f: impl FnOnce(&RepoState) -> Result<T, String>,
) -> Result<T, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    f(guard
        .as_ref()
        .ok_or_else(|| "no repository is open".to_owned())?)
}

#[tauri::command]
pub fn mark_file_reviewed(state: tauri::State<'_, Repository>, path: String) -> Result<(), String> {
    with_repo(&state, |r| mark_reviewed(r, &path))
}

#[tauri::command]
pub fn unmark_file_reviewed(
    state: tauri::State<'_, Repository>,
    path: String,
) -> Result<(), String> {
    with_repo(&state, |r| unmark_reviewed(r, &path))
}

#[tauri::command]
pub fn add_review_finding(
    state: tauri::State<'_, Repository>,
    input: AddFindingInput,
) -> Result<u64, String> {
    with_repo(&state, |r| add_finding(r, &input))
}

#[derive(Serialize)]
pub struct ReviewFindings {
    review_key: u64,
    findings: Vec<FindingDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingSelection {
    review_key: u64,
    ids: Option<Vec<u64>>,
}

#[tauri::command]
pub fn review_findings(
    state: tauri::State<'_, Repository>,
) -> Result<Option<ReviewFindings>, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    let Some(repo) = guard.as_ref() else {
        return Ok(None);
    };
    findings(repo).map(|findings| {
        Some(ReviewFindings {
            review_key: repo.review_key,
            findings,
        })
    })
}

#[tauri::command]
pub fn resolve_finding(
    state: tauri::State<'_, Repository>,
    id: u64,
    resolved: bool,
) -> Result<(), String> {
    with_repo(&state, |r| set_resolved(r, id, resolved))
}

#[tauri::command]
pub fn edit_review_finding(
    state: tauri::State<'_, Repository>,
    input: EditFindingInput,
) -> Result<(), String> {
    with_repo(&state, |r| edit_finding(r, &input))
}

#[tauri::command]
pub fn delete_review_finding(
    state: tauri::State<'_, Repository>,
    review_key: u64,
    id: u64,
) -> Result<(), String> {
    with_repo(&state, |r| delete_finding(r, review_key, id))
}

fn export_markdown(r: &RepoState, selection: &FindingSelection) -> Result<String, String> {
    if selection.review_key != r.review_key {
        return Err("The selected findings are no longer in the current review.".into());
    }
    markdown(r, selection.ids.as_deref())
}

/// The state of the review at a glance (R-06).
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct OverviewDto {
    pub files_total: usize,
    pub files_reviewed: usize,
    pub findings_total: usize,
    pub findings_unresolved: usize,
    pub blockers_unresolved: usize,
    /// Unresolved findings whose anchor cannot fit the file any more: the file
    /// is no longer changed, its text is gone, or the range is past its end.
    pub outdated: usize,
    pub progress_percent: u32,
}

/// The number of lines of a file, as the line numbers of a finding count them.
fn line_count(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    bytes.iter().filter(|b| **b == b'\n').count() + usize::from(!bytes.ends_with(b"\n"))
}

/// A review read once against the files now: the session, the identity of each
/// changed file, the unresolved findings whose anchor no longer fits, and the
/// overview. The overview and the report share it, so they agree.
struct Judged {
    session: ReviewSession,
    current: std::collections::BTreeMap<String, ContentId>,
    outdated: HashSet<FindingId>,
    overview: diffy_review::overview::Overview,
}

/// An identity for a file that is too large to open: it differs from the one that
/// was reviewed, so the file needs review.
fn not_the_reviewed(session: &ReviewSession, path: &str) -> ContentId {
    let id = |text: &str| Snapshot::new(Source::Text(String::new()), text.as_bytes().to_vec()).id();
    let reviewed = session.reviewed_files().find(|(p, _)| *p == path);
    let (empty, other) = (id(""), id("too large"));
    if reviewed.is_some_and(|(_, saved)| saved == empty) {
        other
    } else {
        empty
    }
}

fn judge(r: &RepoState) -> Result<Judged, String> {
    let (_, session) = load(r)?;
    // Read each judged file once: its identity for the progress, its length for
    // the anchors. Only a file with a reviewed mark or a finding is judged and
    // needs its content. A repository can have thousands of untracked files (#469).
    let judged_paths: HashSet<&str> = session
        .reviewed_files()
        .map(|(p, _)| p)
        .chain(session.findings().iter().map(|f| f.anchor.path.as_str()))
        .collect();
    // A file with no reviewed mark needs review whatever its content, so its
    // identity is never compared: the identity of no content stands in for it.
    let unread = Snapshot::new(Source::Text(String::new()), Vec::new()).id();
    let repos = r.repos()?;
    let mut current = std::collections::BTreeMap::new();
    // The length of the files whose anchors can be checked. A deleted file has no
    // worktree lines (a finding on it refers to the lines it had), and a binary
    // file has no lines: neither is judged by its length.
    let mut lengths = std::collections::HashMap::new();
    // For a finding that kept its text: does the text still occur in the file now,
    // at any place? A moved anchor is not outdated, a gone one is.
    let mut text_fits = std::collections::HashMap::new();
    for f in &r.files {
        if !judged_paths.contains(f.path.as_str()) {
            current.insert(f.path.clone(), unread);
            continue;
        }
        let Some(bytes) = r.current_bytes(&repos.after, &f.path)? else {
            // Its findings are not judged, as for a binary file.
            current.insert(f.path.clone(), not_the_reviewed(&session, &f.path));
            continue;
        };
        if f.status != diffy_review::explorer::Status::Deleted && !bytes.contains(&0) {
            lengths.insert(f.path.clone(), line_count(&bytes));
        }
        // A deleted file has no lines now: its findings refer to the lines it had.
        let judged = f.status != diffy_review::explorer::Status::Deleted;
        // The file is split once for all its findings.
        let lines = diffy_review::lines_of(&bytes);
        for finding in session
            .findings()
            .iter()
            .filter(|x| judged && x.anchor.path == f.path)
        {
            if let Some(fits) = finding.anchor.text_in_lines(&lines) {
                text_fits.insert(finding.id, fits);
            }
        }
        let id = r
            .identity(&repos, &f.path, bytes)
            .unwrap_or_else(|| not_the_reviewed(&session, &f.path));
        current.insert(f.path.clone(), id);
    }
    let is_outdated = |f: &diffy_review::Finding| {
        if !current.contains_key(&f.anchor.path) {
            // The file is no longer changed.
            return true;
        }
        // A finding with its text is judged by the text. An older one has none and
        // is judged by the length of the file.
        if let Some(fits) = text_fits.get(&f.id) {
            return !fits;
        }
        lengths
            .get(&f.anchor.path)
            .is_some_and(|len| f.anchor.lines.end as usize > *len)
    };
    // Only an unresolved finding is outdated, as the overview counts it.
    let outdated: HashSet<FindingId> = session
        .findings()
        .iter()
        .filter(|f| !f.resolved && is_outdated(f))
        .map(|f| f.id)
        .collect();
    let overview =
        diffy_review::overview::overview(&session, &current, |f| outdated.contains(&f.id));
    Ok(Judged {
        session,
        current,
        outdated,
        overview,
    })
}

pub fn overview_of(r: &RepoState) -> Result<OverviewDto, String> {
    let o = judge(r)?.overview;
    Ok(OverviewDto {
        files_total: o.files_total,
        files_reviewed: o.files_reviewed,
        findings_total: o.findings_total,
        findings_unresolved: o.findings_unresolved,
        blockers_unresolved: o.blockers_unresolved,
        outdated: o.outdated,
        progress_percent: o.progress_percent,
    })
}

/// The review as a report (E-01), exported at `exported_at`.
pub fn report_of(r: &RepoState, exported_at: String) -> Result<report::Report, String> {
    let j = judge(r)?;
    let compared = match &r.revisions {
        Some(v) => match (&v.head, &v.base) {
            (Some(head), base) => report::Compared::Revisions {
                base: base.to_string(),
                head: head.clone(),
            },
            (None, Base::Commit(base)) => report::Compared::WorktreeSince { base: base.clone() },
            (None, Base::Folder { before, .. }) => report::Compared::Worktrees {
                base: crate::shown::shown(&before.display().to_string()),
            },
        },
        None => report::Compared::Worktree {
            head: head_commit(r)?,
        },
    };
    let files = j
        .current
        .iter()
        .map(|(path, id)| report::FileState {
            path: path.clone(),
            mark: match j.session.review().file(path) {
                diffy_review::FileReview::Reviewed(saved) if saved == *id => {
                    report::FileMark::Reviewed
                }
                diffy_review::FileReview::Reviewed(_) => report::FileMark::ChangedSinceReview,
                diffy_review::FileReview::NotReviewed => report::FileMark::NotReviewed,
            },
        })
        .collect();
    let findings = j
        .session
        .findings()
        .iter()
        .map(|f| report::ReportFinding {
            finding: f.clone(),
            outdated: j.outdated.contains(&f.id),
        })
        .collect();
    Ok(report::Report {
        repository: crate::shown::shown(&root_key(r)),
        compared,
        exported_at,
        overview: j.overview,
        files,
        findings,
    })
}

/// The time now as `YYYY-MM-DD HH:MM:SS UTC`.
fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc_time(secs)
}

fn utc_time(secs: u64) -> String {
    let rest = secs % 86_400;
    format!(
        "{} {:02}:{:02}:{:02} UTC",
        crate::about::build_info::civil_date(secs / 86_400),
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The folders of the repository that `root` is in: the worktree, which can be
/// above `root` when Diffy opened a subfolder, and the Git folders, which a
/// linked worktree keeps elsewhere. `root` itself is always one of them.
fn repository_folders(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut folders = vec![root.to_path_buf()];
    if let Ok(repo) = Repo::discover(root) {
        folders.extend(repo.workdir().map(std::path::Path::to_path_buf));
        folders.extend(repo.git_dirs().iter().map(|p| p.to_path_buf()));
    }
    folders
        .into_iter()
        .map(|f| f.canonicalize().unwrap_or(f))
        .collect()
}

/// Write the report to the file that the person chose. Diffy never writes to
/// the repository (spec section 02), so a file in the repository is refused: it
/// would also show up as a changed file of the review. The place is judged
/// after links are followed, so a link into the repository is refused too.
fn write_report(
    roots: &[&std::path::Path],
    path: &std::path::Path,
    text: &str,
) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let folder = parent
        .canonicalize()
        .map_err(|e| format!("{}: {e}", parent.display()))?;
    // An existing file can be a link: judge the file it points to. A link to a
    // file that does not exist yet cannot be judged, so it is refused.
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    let target = match path.canonicalize() {
        Ok(target) => target,
        Err(_) if is_link => {
            return Err(format!(
                "{} is a link to a file that does not exist. Choose another file.",
                path.display()
            ));
        }
        Err(_) => folder.join(path.file_name().unwrap_or_default()),
    };
    if roots
        .iter()
        .flat_map(|root| repository_folders(root))
        .any(|f| target.starts_with(f))
    {
        return Err(
            "Diffy does not write to the repository. Choose a folder outside it.".to_owned(),
        );
    }
    std::fs::write(&target, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// What happened to a request to export the review.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Exported {
    Saved,
    /// The person closed the dialog. Nothing was written.
    Cancelled,
}

/// What the page was last told about the review: the reviewed files of the list,
/// and the count of the findings that no longer fit. `None` before the first read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub reviewed: Option<HashSet<String>>,
    pub outdated: Option<usize>,
}

/// Whether the content of the files now gives another review than the page shows.
/// A file that was modified before and after has the same entry in the list, so
/// only its content tells. It reads the files with no lock held. A review that
/// cannot be read changes nothing on the page.
pub fn differs_from_told(repo: &Mutex<Option<RepoState>>) -> Result<bool, String> {
    let copy = repo
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?
        .as_ref()
        .filter(|r| r.told != Told::default())
        .map(copy_of);
    let Some(r) = copy else {
        return Ok(false);
    };
    let Ok(now) = judge(&r) else {
        return Ok(false);
    };
    let reviewed: HashSet<String> = now
        .current
        .iter()
        .filter(|(path, id)| !now.session.needs_review(path, **id))
        .map(|(path, _)| path.clone())
        .collect();
    Ok(r.told.reviewed.is_some_and(|told| told != reviewed)
        || r.told
            .outdated
            .is_some_and(|told| told != now.overview.outdated))
}

/// A copy of the open repository, so a slow step does not hold the lock.
pub(crate) fn copy_open(state: &Repository) -> Result<Option<RepoState>, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    Ok(guard.as_ref().map(copy_of))
}

pub(crate) fn copy_of(r: &RepoState) -> RepoState {
    RepoState {
        review_key: r.review_key,
        root: r.root.clone(),
        branch: r.branch.clone(),
        files: r.files.clone(),
        db: r.db.clone(),
        revisions: r.revisions.clone(),
        renamed_from: r.renamed_from.clone(),
        sides: r.sides.clone(),
        told: r.told.clone(),
        counted: r.counted.clone(),
    }
}

/// The file format of a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    /// One Markdown file (E-01).
    Markdown,
    /// One self-contained HTML page (E-02).
    Html,
}

impl ReportFormat {
    /// The dialog title, the default file name, and the filter name and extension.
    fn dialog(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Markdown => (
                "Export the review as Markdown",
                "diffy-review.md",
                "Markdown",
                "md",
            ),
            Self::Html => (
                "Export the review as HTML",
                "diffy-review.html",
                "HTML",
                "html",
            ),
        }
    }
}

/// The report of the open review, if `review_key` still names it.
fn export_text(
    open: Option<&RepoState>,
    review_key: u64,
    format: ReportFormat,
    exported_at: String,
) -> Result<String, String> {
    let r = open.ok_or_else(|| "no repository is open".to_owned())?;
    if r.review_key != review_key {
        return Err("The review changed. Export it again.".into());
    }
    let report = report_of(r, exported_at)?;
    Ok(match format {
        ReportFormat::Markdown => report::markdown(&report),
        ReportFormat::Html => report::html::html(&report),
    })
}

/// The page asks Rust to export the open review as Markdown (E-01) or HTML
/// (E-02). Rust makes the report, then opens the save dialog: the page sends no
/// path (Q87). The dialog and the write run off the main thread.
#[tauri::command]
pub async fn export_review(
    app: tauri::AppHandle,
    review_key: u64,
    format: ReportFormat,
) -> Result<Exported, String> {
    use tauri::Manager;
    let open = copy_open(&app.state::<Repository>())?;
    tauri::async_runtime::spawn_blocking(move || {
        let text = export_text(open.as_ref(), review_key, format, utc_now())?;
        let Some(path) = pick_save(&app, format) else {
            return Ok(Exported::Cancelled);
        };
        let roots: Vec<&std::path::Path> = open.iter().flat_map(RepoState::folders).collect();
        write_report(&roots, &path, &text)?;
        Ok(Exported::Saved)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ask where to save the report. It blocks until the person answers, so never
/// call it on the main thread.
fn pick_save<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    format: ReportFormat,
) -> Option<std::path::PathBuf> {
    use tauri::Manager;
    use tauri_plugin_dialog::DialogExt;
    let (title, file_name, filter, extension) = format.dialog();
    let mut dialog = app
        .dialog()
        .file()
        .set_title(title)
        .set_file_name(file_name)
        .add_filter(filter, &[extension]);
    // Start outside the repository: the dialog would start in the folder that
    // Diffy was started in, often the repository, where the report is refused.
    let path = app.path();
    if let Ok(dir) = path.document_dir().or_else(|_| path.home_dir()) {
        dialog = dialog.set_directory(dir);
    }
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    dialog.blocking_save_file()?.into_path().ok()
}

// It reads every file with a reviewed mark or a finding: it runs on a worker
// thread, so a long count does not stop the window (#469).
#[tauri::command(async)]
pub fn review_overview(state: tauri::State<'_, Repository>) -> Result<Option<OverviewDto>, String> {
    // Copy what the count needs and free the lock: it reads each file with a
    // reviewed mark or a finding.
    let Some(copy) = copy_open(&state)? else {
        return Ok(None);
    };
    let overview = overview_of(&copy)?;
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    // Another repository may have been opened meanwhile.
    if let Some(r) = guard.as_mut().filter(|r| r.review_key == copy.review_key) {
        r.told.outdated = Some(overview.outdated);
    }
    Ok(Some(overview))
}

#[tauri::command]
pub fn findings_markdown(
    state: tauri::State<'_, Repository>,
    selection: FindingSelection,
) -> Result<String, String> {
    with_repo(&state, |r| export_markdown(r, &selection))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::git;
    use std::fs;

    /// A repository with `a.txt` changed in the worktree, and a database.
    fn fixture() -> (tempfile::TempDir, tempfile::TempDir, RepoState) {
        let d = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "one\ntwo\n", "first");
        fs::write(d.path().join("a.txt"), "one\nTWO\n").unwrap();
        let db = tempfile::tempdir().unwrap();
        let mut state = RepoState::open(d.path()).unwrap();
        state.db = Some(db.path().join("diffy.db"));
        (d, db, state)
    }

    fn input(path: &str) -> AddFindingInput {
        AddFindingInput {
            path: path.into(),
            start_line: 2,
            end_line: 3,
            severity: "major".into(),
            category: "security".into(),
            notes: "check this".into(),
        }
    }

    #[test]
    fn a_reviewed_file_needs_review_again_when_its_content_changes() {
        let (d, _db, state) = fixture();
        assert!(reviewed_paths(&state).unwrap().is_empty());
        mark_reviewed(&state, "a.txt").unwrap();
        assert!(reviewed_paths(&state).unwrap().contains("a.txt"));
        fs::write(d.path().join("a.txt"), "one\nTHREE\n").unwrap();
        assert!(reviewed_paths(&state).unwrap().is_empty());
    }

    #[test]
    fn a_reviewed_mark_can_be_taken_back() {
        let (_d, _db, state) = fixture();
        mark_reviewed(&state, "a.txt").unwrap();
        unmark_reviewed(&state, "a.txt").unwrap();
        assert!(reviewed_paths(&state).unwrap().is_empty());
        assert_eq!(overview_of(&state).unwrap().files_reviewed, 0);
        assert!(unmark_reviewed(&state, "no-such.txt").is_err());
    }

    /// The commit does not have the lines of the working copy, so the text names both
    /// and quotes the lines.
    #[test]
    fn markdown_says_where_the_lines_are_and_quotes_them() {
        let (d, _db, state) = fixture();
        let mut one = input("a.txt");
        one.end_line = 2;
        add_finding(&state, &one).unwrap();
        let commit = head_commit(&state).unwrap();
        assert_eq!(
            markdown(&state, None).unwrap(),
            format!(
                "- **Major** (Security) `a.txt:2` in the working copy, on commit `{commit}`\n  ```text\n  TWO\n  ```\n  check this\n"
            )
        );

        crate::testutil::git(d.path(), &["commit", "-qam", "second"]);
        let two = RepoState {
            db: state.db.clone(),
            ..state.compare_revisions("HEAD~1", "HEAD").unwrap()
        };
        add_finding(&two, &one).unwrap();
        let head = head_commit(&two).unwrap();
        let md = markdown(&two, None).unwrap();
        assert!(
            md.contains(&format!("`a.txt:2` at `{head}`\n  ```text\n  TWO\n")),
            "{md}"
        );
    }

    /// #594: a reviewed file can grow. The sparse file takes no disk space.
    #[test]
    fn a_reviewed_file_that_grows_over_the_limit_needs_review_and_is_not_read() {
        let (d, _db, r) = fixture();
        let repo = Repo::discover(&r.root).unwrap();
        let path = d.path().join("a.txt");
        let report = || export_text(Some(&r), r.review_key, ReportFormat::Markdown, utc_now());
        for reviewed in ["one\nTWO\n", "", "too large"] {
            fs::write(&path, reviewed).unwrap();
            mark_reviewed(&r, "a.txt").unwrap();
            assert_eq!(overview_of(&r).unwrap().files_reviewed, 1);
            assert!(report().unwrap().contains("- `a.txt`: reviewed\n"));
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_len(MAX_SIDE_BYTES as u64 + 1).unwrap();
            assert_eq!(r.current_bytes(&repo, "a.txt"), Ok(None));
            assert!(reviewed_paths(&r).unwrap().is_empty());
            assert_eq!(overview_of(&r).unwrap().files_reviewed, 0);
            let text = report().unwrap();
            assert!(text.contains("- `a.txt`: changed since it was reviewed\n"));
        }
        let e = mark_reviewed(&r, "a.txt").unwrap_err();
        assert_eq!(e, "a.txt is larger than 67108864 bytes");
    }

    /// The overview reads only the files that it must judge: the files with a
    /// reviewed mark or a finding. A repository with thousands of untracked files
    /// stays fast (#469). A file that the overview cannot read shows that.
    #[cfg(unix)]
    #[test]
    fn the_overview_does_not_read_a_file_without_a_mark_or_a_finding() {
        use std::os::unix::fs::PermissionsExt;
        let (d, _db, state) = fixture();
        mark_reviewed(&state, "a.txt").unwrap();
        let locked = d.path().join("locked.txt");
        fs::write(&locked, "secret\n").unwrap();
        let state = RepoState {
            files: crate::ipc::scan_files(d.path()).unwrap().files,
            ..state
        };
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&locked).is_ok() {
            // The test runs as root, which reads every file: nothing to prove.
            return;
        }
        let o = overview_of(&state).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!((o.files_total, o.files_reviewed), (2, 1));
    }

    /// The timing of the change list of a repository with 1,000 changed files
    /// (spec section 18: p95 under 3 s). It is not part of the normal run:
    /// `cargo test --release -p diffy-desktop -- --ignored --nocapture perf_`
    #[test]
    #[ignore = "a timing, run it in release mode"]
    fn perf_a_thousand_changed_files() {
        use std::time::Instant;
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        for i in 0..1000 {
            let dir = d.path().join(format!("dir{}", i % 50));
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join(format!("f{i}.txt")),
                "one\ntwo\nthree\n".repeat(50),
            )
            .unwrap();
        }
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "first"]);
        for i in 0..1000 {
            let path = d
                .path()
                .join(format!("dir{}", i % 50))
                .join(format!("f{i}.txt"));
            fs::write(path, "one\nTWO\nthree\n".repeat(50)).unwrap();
        }
        let db = tempfile::tempdir().unwrap();
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let (mut open_ms, mut list_ms, mut overview_ms) = (vec![], vec![], vec![]);
        for _ in 0..10 {
            let t = Instant::now();
            let mut state = RepoState::open(d.path()).unwrap();
            open_ms.push(ms(t));
            state.db = Some(db.path().join("diffy.db"));
            assert_eq!(state.files.len(), 1000);
            let t = Instant::now();
            let reviewed = reviewed_paths(&state).unwrap();
            let listing = crate::ipc::list_files(
                &state.files,
                &reviewed,
                &crate::ipc::ListInput {
                    search: String::new(),
                    show_generated: false,
                    generated_globs: Vec::new(),
                    status: None,
                    reviewed: None,
                },
            )
            .unwrap();
            list_ms.push(ms(t));
            assert_eq!(listing.total, 1000);
            let t = Instant::now();
            overview_of(&state).unwrap();
            overview_ms.push(ms(t));
        }
        let p95 = |v: &mut Vec<f64>| {
            v.sort_by(|a, b| a.total_cmp(b));
            v[(v.len() * 95).div_ceil(100) - 1]
        };
        println!(
            "{{\"case\":\"1000_changed_files\",\"runs\":10,\"open_ms_p95\":{:.1},\"list_ms_p95\":{:.1},\"overview_ms_p95\":{:.1}}}",
            p95(&mut open_ms),
            p95(&mut list_ms),
            p95(&mut overview_ms)
        );
    }

    #[test]
    fn the_overview_counts_progress_findings_and_anchors_that_no_longer_fit() {
        let (d, _db, state) = fixture();
        let o = overview_of(&state).unwrap();
        assert_eq!(
            (o.files_total, o.files_reviewed, o.progress_percent),
            (1, 0, 0)
        );
        mark_reviewed(&state, "a.txt").unwrap();
        // A blocker on lines 2-2 fits the two-line file. A finding past the end does not.
        let mut blocker = input("a.txt");
        blocker.severity = "blocker".into();
        blocker.end_line = 2;
        add_finding(&state, &blocker).unwrap();
        let far = add_finding(&state, &input("a.txt")).unwrap();
        let o = overview_of(&state).unwrap();
        assert_eq!(
            (
                o.files_reviewed,
                o.progress_percent,
                o.findings_total,
                o.findings_unresolved,
                o.blockers_unresolved,
                o.outdated
            ),
            (1, 100, 2, 2, 1, 1),
            "the finding on lines 2-3 of a two-line file is outdated"
        );
        // A resolved finding is not counted as unresolved or outdated.
        set_resolved(&state, far, true).unwrap();
        let o = overview_of(&state).unwrap();
        assert_eq!((o.findings_unresolved, o.outdated), (1, 0));
        // The file changes: it needs a review again, and the progress follows.
        fs::write(d.path().join("a.txt"), "one\nTHREE\n").unwrap();
        let o = overview_of(&state).unwrap();
        assert_eq!((o.files_reviewed, o.progress_percent), (0, 0));
    }

    #[test]
    fn a_finding_that_kept_its_text_is_outdated_only_when_the_text_is_gone() {
        let (d, _db, state) = fixture();
        // Three lines, and a finding on line 2: the text of that line is kept.
        fs::write(d.path().join("a.txt"), "one\nTWO\nthree\n").unwrap();
        let state = RepoState::open(d.path())
            .map(|mut s| {
                s.db = state.db.clone();
                s
            })
            .unwrap();
        let mut note = input("a.txt");
        note.start_line = 2;
        note.end_line = 2;
        let id = add_finding(&state, &note).unwrap();
        let outdated = |s: &RepoState| overview_of(s).unwrap().outdated;
        assert_eq!(outdated(&state), 0, "the text is where it was");
        // Lines are added above: the finding moved. The old length check cannot
        // tell, but the text can: it is not outdated.
        fs::write(d.path().join("a.txt"), "zero\nzero2\none\nTWO\nthree\n").unwrap();
        assert_eq!(outdated(&state), 0, "the text moved down, it is not gone");
        // A change of line endings is not a change of the text (Q64).
        fs::write(d.path().join("a.txt"), "one\r\nTWO\r\nthree\r\n").unwrap();
        assert_eq!(outdated(&state), 0);
        // The line itself changes: the anchor no longer fits, though the file is
        // as long as before.
        fs::write(d.path().join("a.txt"), "one\nTWO changed\nthree\n").unwrap();
        assert_eq!(outdated(&state), 1, "the text is gone");
        // A resolved finding is not counted.
        set_resolved(&state, id, true).unwrap();
        assert_eq!(outdated(&state), 0);
    }

    #[test]
    fn a_finding_without_text_keeps_the_check_by_the_length_of_the_file() {
        let (_d, _db, state) = fixture();
        // A finding of the version before the text was kept: no text.
        let (mut conn, mut session) = load(&state).unwrap();
        session.add_finding(
            Anchor {
                path: "a.txt".into(),
                revision: head_commit(&state).unwrap(),
                lines: 1..3,
                text: None,
            },
            parse_severity("major").unwrap(),
            parse_category("security").unwrap(),
            "old finding".into(),
        );
        save(&mut conn, &session).unwrap();
        // Lines 2-3 of a two-line file: past the end, so outdated (as before).
        assert_eq!(overview_of(&state).unwrap().outdated, 1);
    }

    #[test]
    fn a_finding_on_a_binary_file_or_past_the_end_keeps_no_text() {
        let (d, _db, state) = fixture();
        // Lines 2-3 of a two-line file are not inside it: no text, and outdated by length.
        add_finding(&state, &input("a.txt")).unwrap();
        let (_, session) = load(&state).unwrap();
        assert_eq!(session.findings()[0].anchor.text, None);
        // A line inside the file keeps its text.
        let mut inside = input("a.txt");
        inside.start_line = 2;
        inside.end_line = 2;
        add_finding(&state, &inside).unwrap();
        let (_, session) = load(&state).unwrap();
        assert_eq!(session.findings()[1].anchor.text.as_deref(), Some("TWO"));
        let _ = d;
    }

    #[test]
    fn a_deleted_or_a_binary_file_is_not_judged_by_its_length() {
        let (d, _db, _) = fixture();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "second"]);
        fs::write(d.path().join("gone.txt"), "x\ny\nz\nw\n").unwrap();
        fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "third"]);
        fs::remove_file(d.path().join("gone.txt")).unwrap();
        fs::write(d.path().join("bin.dat"), [0u8, 9, 9, 9]).unwrap();
        let db = tempfile::tempdir().unwrap();
        let mut state = RepoState::open(d.path()).unwrap();
        state.db = Some(db.path().join("diffy.db"));
        // Findings on lines 3-4 of the deleted file and of the binary file.
        for path in ["gone.txt", "bin.dat"] {
            let mut f = input(path);
            f.start_line = 3;
            f.end_line = 4;
            add_finding(&state, &f).unwrap();
        }
        let o = overview_of(&state).unwrap();
        assert_eq!((o.findings_unresolved, o.outdated), (2, 0));
    }

    #[test]
    fn a_file_without_a_final_newline_counts_its_last_line() {
        let (d, _db, state) = fixture();
        fs::write(d.path().join("a.txt"), "one\nTWO").unwrap();
        // Lines 2-2 fit a two-line file that has no final newline.
        let mut f = input("a.txt");
        f.end_line = 2;
        add_finding(&state, &f).unwrap();
        assert_eq!(overview_of(&state).unwrap().outdated, 0);
        let mut past = input("a.txt");
        past.end_line = 3;
        add_finding(&state, &past).unwrap();
        assert_eq!(overview_of(&state).unwrap().outdated, 1);
    }

    #[test]
    fn a_finding_on_a_file_that_is_no_longer_changed_is_outdated() {
        let (d, _db, mut state) = fixture();
        add_finding(&state, &input("a.txt")).unwrap();
        fs::write(d.path().join("a.txt"), "one\ntwo\n").unwrap();
        state.refresh().unwrap();
        let o = overview_of(&state).unwrap();
        assert_eq!((o.files_total, o.progress_percent, o.outdated), (0, 100, 1));
    }

    #[test]
    fn the_review_id_of_two_commits_keeps_its_stored_form() {
        let pair = Pair {
            base: "aaa111".into(),
            head: "bbb222".into(),
        };
        assert_eq!(
            review_id("/home/me/repo", &pair).0,
            "/home/me/repo@aaa111..bbb222"
        );
    }

    #[test]
    fn the_line_count_follows_the_line_numbers_of_a_finding() {
        assert_eq!(line_count(b""), 0);
        assert_eq!(line_count(b"a"), 1);
        assert_eq!(line_count(b"a\n"), 1);
        assert_eq!(line_count(b"a\nb"), 2);
        assert_eq!(line_count(b"a\n\nb\n"), 3);
    }

    #[test]
    fn findings_are_saved_and_survive_a_restart() {
        let (d, db, state) = fixture();
        let id = add_finding(&state, &input("a.txt")).unwrap();
        // A new state over the same database stands for a restart.
        let mut again = RepoState::open(d.path()).unwrap();
        again.db = Some(db.path().join("diffy.db"));
        let f = findings(&again).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].id, f[0].start_line, f[0].end_line), (id, 2, 3));
        assert_eq!(
            (f[0].severity.as_str(), f[0].category.as_str()),
            ("major", "security")
        );
        let second = add_finding(&again, &input("a.txt")).unwrap();
        assert_ne!(second, id, "the IDs stay unique after a restart");
    }

    #[test]
    fn markdown_lists_unresolved_findings_for_an_agent() {
        let (_d, _db, state) = fixture();
        let a = add_finding(&state, &input("a.txt")).unwrap();
        let mut second = input("a.txt");
        second.notes = "second".into();
        let b = add_finding(&state, &second).unwrap();
        set_resolved(&state, b, true).unwrap();
        let md = markdown(&state, None).unwrap();
        assert!(md.contains("check this") && md.contains("`a.txt:2-3`") && !md.contains("second"));
        let selected = markdown(&state, Some(&[b])).unwrap();
        assert!(selected.contains("second") && !selected.contains("check this"));
        let both = markdown(&state, Some(&[a, b])).unwrap();
        assert!(both.contains("check this") && both.contains("second"));
        assert_eq!(markdown(&state, Some(&[])).unwrap(), "");
        assert!(set_resolved(&state, 999, true).is_err());
    }

    #[test]
    fn a_saved_finding_is_edited_and_deleted() {
        let (_d, _db, state) = fixture();
        let a = add_finding(&state, &input("a.txt")).unwrap();
        let b = add_finding(&state, &input("a.txt")).unwrap();
        let before = findings(&state).unwrap();
        let edit = |review_key, notes: &str| EditFindingInput {
            review_key,
            id: b,
            severity: "nit".into(),
            category: "docs".into(),
            notes: notes.into(),
        };
        edit_finding(&state, &edit(state.review_key, "clearer")).unwrap();
        let after = findings(&state).unwrap();
        assert_eq!(after[0], before[0]);
        assert_eq!(
            (&*after[1].severity, &*after[1].category, &*after[1].notes),
            ("nit", "docs", "clearer")
        );
        assert_eq!(after[1].start_line, before[1].start_line);

        // An empty text, another review and a finding that is gone change nothing.
        assert!(edit_finding(&state, &edit(state.review_key, " ")).is_err());
        assert!(edit_finding(&state, &edit(state.review_key + 1, "x")).is_err());
        assert!(delete_finding(&state, state.review_key + 1, a).is_err());
        assert_eq!(findings(&state).unwrap(), after);

        delete_finding(&state, state.review_key, a).unwrap();
        assert_eq!(findings(&state).unwrap(), after[1..]);
        assert!(delete_finding(&state, state.review_key, a).is_err());
    }

    #[test]
    fn selected_export_rejects_a_finding_id_from_another_review() {
        let (_first_dir, _first_db, first) = fixture();
        let (_second_dir, _second_db, second) = fixture();
        let first_id = add_finding(&first, &input("a.txt")).unwrap();
        let mut other = input("a.txt");
        other.notes = "only in the second review".into();
        let second_id = add_finding(&second, &other).unwrap();
        assert_eq!(first_id, second_id, "finding IDs are local to a review");
        let selection = FindingSelection {
            review_key: first.review_key,
            ids: Some(vec![first_id]),
        };
        let selected = export_markdown(&first, &selection).unwrap();
        assert!(selected.contains("check this"));
        assert!(export_markdown(&second, &selection).is_err());
        let unresolved_from_first = FindingSelection {
            review_key: first.review_key,
            ids: None,
        };
        assert!(export_markdown(&second, &unresolved_from_first).is_err());
        let unresolved_from_second = FindingSelection {
            review_key: second.review_key,
            ids: None,
        };
        assert!(
            export_markdown(&second, &unresolved_from_second)
                .unwrap()
                .contains("only in the second review")
        );
    }

    #[test]
    fn the_report_has_the_file_states_and_the_outdated_findings() {
        let (d, _db, state) = fixture();
        fs::write(d.path().join("b.txt"), "new\n").unwrap();
        fs::write(d.path().join("c.txt"), "c\n").unwrap();
        let state = RepoState {
            files: crate::ipc::scan_files(d.path()).unwrap().files,
            ..state
        };
        mark_reviewed(&state, "a.txt").unwrap();
        mark_reviewed(&state, "c.txt").unwrap();
        fs::write(d.path().join("c.txt"), "c changed\n").unwrap();
        // Line 2 of a.txt keeps its text; lines 2-3 are past its end: outdated.
        let mut fits = input("a.txt");
        fits.end_line = 2;
        add_finding(&state, &fits).unwrap();
        let far = add_finding(&state, &input("a.txt")).unwrap();
        let report = report_of(&state, "T".into()).unwrap();
        let marks: Vec<(&str, report::FileMark)> = report
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.mark))
            .collect();
        assert_eq!(
            marks,
            [
                ("a.txt", report::FileMark::Reviewed),
                ("b.txt", report::FileMark::NotReviewed),
                ("c.txt", report::FileMark::ChangedSinceReview),
            ]
        );
        let outdated: Vec<(u64, bool)> = report
            .findings
            .iter()
            .map(|f| (f.finding.id.0, f.outdated))
            .collect();
        assert_eq!(outdated, [(far - 1, false), (far, true)]);
        assert_eq!(report.overview, judge(&state).unwrap().overview);
        assert_eq!(report.overview.outdated, 1);
        assert_eq!(report.repository, crate::shown::shown(&root_key(&state)));
        assert!(
            !report.repository.starts_with(r"\\?\"),
            "{}",
            report.repository
        );
        assert_eq!(
            report.compared,
            report::Compared::Worktree {
                head: head_commit(&state).unwrap()
            }
        );
        // A resolved finding is not outdated, as the overview counts it.
        set_resolved(&state, far, true).unwrap();
        let report = report_of(&state, "T".into()).unwrap();
        assert!(report.findings.iter().all(|f| !f.outdated));
        let md = report::markdown(&report);
        assert!(md.contains("- `c.txt`: changed since it was reviewed\n"));
        assert!(md.contains("TWO"), "the anchored text is in the report");
    }

    #[test]
    fn the_report_of_two_revisions_names_both_commits() {
        let (_d, _db, mut state) = fixture();
        state.revisions = Some(crate::ipc::Revisions {
            base: Base::Commit("aaa".into()),
            head: Some("bbb".into()),
        });
        let report = report_of(&state, "T".into()).unwrap();
        assert_eq!(
            report.compared,
            report::Compared::Revisions {
                base: "aaa".into(),
                head: "bbb".into()
            }
        );
    }

    #[test]
    fn the_report_of_two_worktrees_names_the_other_one_and_is_written_to_neither() {
        let (d, _db, state) = fixture();
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().canonicalize().unwrap().join("topic");
        let at = crate::shown::shown(&other.display().to_string());
        crate::testutil::git(d.path(), &["worktree", "add", "-q", "--detach", &at]);
        let state = state.compare_folder(&other).unwrap();
        let report = report_of(&state, "T".into()).unwrap();
        assert_eq!(report.compared, report::Compared::Worktrees { base: at });
        let roots: Vec<&std::path::Path> = state.folders().collect();
        for inside in roots.iter().map(|root| root.join("review.md")) {
            write_report(&roots, &inside, "x").unwrap_err();
        }
        write_report(&roots, &folder.path().join("review.md"), "x").unwrap();
    }

    #[test]
    fn the_export_is_only_for_the_open_review() {
        let (_d, _db, state) = fixture();
        add_finding(&state, &input("a.txt")).unwrap();
        let key = state.review_key;
        let md = ReportFormat::Markdown;
        let text = export_text(Some(&state), key, md, "T".into()).unwrap();
        assert!(text.starts_with("# Diffy review report\n") && text.contains("check this"));
        let page = export_text(Some(&state), key, ReportFormat::Html, "T".into()).unwrap();
        assert!(page.starts_with("<!doctype html>") && page.contains("check this"));
        assert!(export_text(Some(&state), key + 1, md, "T".into()).is_err());
        assert!(export_text(None, key, md, "T".into()).is_err());
    }

    #[test]
    fn the_format_names_the_dialog_and_the_file() {
        assert_eq!(
            serde_json::from_str::<ReportFormat>(r#""html""#).unwrap(),
            ReportFormat::Html
        );
        assert!(serde_json::from_str::<ReportFormat>(r#""pdf""#).is_err());
        assert_eq!(ReportFormat::Markdown.dialog().1, "diffy-review.md");
        assert_eq!(ReportFormat::Html.dialog().1, "diffy-review.html");
        assert_eq!(ReportFormat::Html.dialog().3, "html");
    }

    #[test]
    fn the_report_is_written_only_outside_the_repository() {
        let (d, _db, _state) = fixture();
        let out = tempfile::tempdir().unwrap();
        let path = out.path().join("review.md");
        write_report(&[d.path()], &path, "# report\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# report\n");
        // A file in the repository folder, or in a folder below it, is refused.
        for inside in [
            d.path().join("review.md"),
            d.path().join(".git").join("x.md"),
        ] {
            let err = write_report(&[d.path()], &inside, "x").unwrap_err();
            assert!(err.contains("does not write to the repository"), "{err}");
            assert!(!inside.exists());
        }
        // Diffy opened a subfolder: the rest of the worktree is still refused.
        let sub = d.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let err = write_report(&[&sub], &d.path().join("review.md"), "x").unwrap_err();
        assert!(err.contains("does not write to the repository"), "{err}");
        assert!(!d.path().join("review.md").exists());
        // A link outside the repository that points into it is refused.
        #[cfg(unix)]
        {
            let inside = d.path().join("linked.md");
            fs::write(&inside, "keep").unwrap();
            let link = out.path().join("link.md");
            std::os::unix::fs::symlink(&inside, &link).unwrap();
            assert!(write_report(&[d.path()], &link, "x").is_err());
            assert_eq!(fs::read_to_string(&inside).unwrap(), "keep");
            // A link to a file that does not exist yet is refused too.
            let dangling = out.path().join("dangling.md");
            std::os::unix::fs::symlink(d.path().join("new.md"), &dangling).unwrap();
            assert!(write_report(&[d.path()], &dangling, "x").is_err());
            assert!(!d.path().join("new.md").exists());
        }
        // A folder that does not exist is an error, not a new folder.
        let missing = out.path().join("missing").join("r.md");
        assert!(write_report(&[d.path()], &missing, "x").is_err());
        assert!(!out.path().join("missing").exists());
    }

    #[test]
    fn the_export_time_is_utc() {
        assert_eq!(utc_time(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc_time(1_797_080_585), "2026-12-12 13:03:05 UTC");
        assert!(utc_now().ends_with(" UTC"));
    }

    #[test]
    fn invalid_input_is_rejected() {
        let (_d, _db, state) = fixture();
        let bad = |f: &dyn Fn(&mut AddFindingInput)| {
            let mut i = input("a.txt");
            f(&mut i);
            assert!(add_finding(&state, &i).is_err());
        };
        bad(&|i| i.path = "unknown.txt".into());
        bad(&|i| i.path = "../outside".into());
        bad(&|i| i.start_line = 0);
        bad(&|i| i.end_line = 1);
        bad(&|i| i.end_line = MAX_LINE + 1);
        bad(&|i| i.severity = "huge".into());
        bad(&|i| i.category = "other".into());
        bad(&|i| i.notes = "  ".into());
        bad(&|i| i.notes = "x".repeat(MAX_NOTES_BYTES + 1));
        assert!(mark_reviewed(&state, "unknown.txt").is_err());
        assert!(findings(&state).unwrap().is_empty());
    }

    #[test]
    fn the_input_rejects_unknown_fields() {
        let ok = r#"{"path":"a","start_line":1,"end_line":1,"severity":"nit","category":"docs","notes":"x"}"#;
        assert!(serde_json::from_str::<AddFindingInput>(ok).is_ok());
        let extra = ok.replace("}", r#","db":"/etc/x"}"#);
        assert!(serde_json::from_str::<AddFindingInput>(&extra).is_err());
    }

    #[test]
    fn without_a_database_the_commands_fail_clearly() {
        let (_d, _db, mut state) = fixture();
        state.db = None;
        assert!(
            add_finding(&state, &input("a.txt"))
                .unwrap_err()
                .contains("database")
        );
    }
}
