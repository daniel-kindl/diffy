//! The comparison of two folders (FD-01, #539): the union of both trees, with a
//! status for each file. It reads both folders and never writes to them.
//!
//! A tab owns its comparison (`tabs.rs`). The scan runs on its own thread, so
//! the window stays responsive. The page asks for the state with `folder_files`
//! after each `diffy-folder-changed` event. It shows a count during the scan and
//! the list at the end.

use crate::ipc::{
    Comparison, FileOpens, ListInput, ListingDto, MAX_SIDE_BYTES, Open, Repository, SUPERSEDED,
    Session, Side as IpcSide, ViewOptions, equal_in_view, list_files, parse_status,
    store_unless_superseded, whitespace_label,
};
use crate::shown::shown;
use crate::tabs::Tabs;
use diffy_comparison::text::decode;
use diffy_comparison::{Snapshot, Source};
use diffy_git::folder::{self, Kind, ScanError, Stamp};
use diffy_review::explorer::{ChangedFile, Status};
use diffy_review::folders::{EmptyFolder, Pair, empty_folders, pair, status_by_name};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::Manager;

/// The most entries of one folder. A larger folder is an error that says so, and
/// never a list that is cut without a word (spec section 18).
const MAX_ENTRIES: usize = 100_000;

/// The shortest time between two progress events.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);

/// What a comparison uses besides the two folders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The `.gitignore` files in each folder apply. Off until the person turns
    /// it on.
    pub gitignore: bool,
    /// The options that make two files with different bytes equal in the view.
    pub view: ViewOptions,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// The folders are listed: the entries so far.
    Listing(usize),
    /// The files are compared: the count so far, and of all.
    Comparing(usize, usize),
    Done,
    Stopped,
    Failed(String),
}

#[derive(Debug, Default)]
struct Outcome {
    files: Vec<ChangedFile>,
    /// What each side has for each of the files. The text of a path does not lead
    /// back to its name, so an open looks here.
    pairs: Vec<Pair<SideFile>>,
    /// The stamps of both files of a pair when they were compared, for each of the
    /// pairs. A live refresh does not read a pair again that kept them.
    stamps: Vec<Option<[Stamp; 2]>>,
    /// What the row of a file says besides its status, by path.
    notes: HashMap<String, String>,
    folders: Vec<EmptyFolder>,
    /// The paths that could not be read, each with its reason.
    problems: Vec<String>,
}

impl Outcome {
    /// Does the page show the same for both?
    fn shows_same(&self, other: &Outcome) -> bool {
        self.files == other.files
            && self.notes == other.notes
            && self.folders == other.folders
            && self.problems == other.problems
    }

    /// The place of the file `path` in the list. After a swap, a pair whose two names
    /// differ in upper and lower case only has the other one as its path.
    fn find(&self, path: &str) -> Option<usize> {
        let named = |p: &Pair<SideFile>| p.renamed_from.as_deref() == Some(path);
        let exact = self.pairs.iter().position(|p| p.path == path);
        exact.or_else(|| self.pairs.iter().position(named))
    }

    /// The path that the list has for the file `path`, or `path` when it has none.
    fn listed_path(&self, path: &str) -> String {
        let at = self.find(path);
        at.map_or_else(|| path.to_owned(), |at| self.pairs[at].path.clone())
    }

    fn add(
        &mut self,
        p: &Pair<SideFile>,
        status: Status,
        note: Option<String>,
        stamps: Option<[Stamp; 2]>,
    ) {
        if let Some(note) = note {
            self.notes.insert(p.path.clone(), note);
        }
        self.stamps.push(stamps);
        self.files.push(ChangedFile {
            path: p.path.clone(),
            status,
            generated_attribute: None,
            reviewed: false,
        });
    }
}

struct Inner {
    base: PathBuf,
    head: PathBuf,
    options: Options,
    state: State,
    outcome: Arc<Outcome>,
    /// How long the last refresh read the folders.
    refresh_took: Duration,
    /// The file that a restored session had open (#541), until a file is open.
    restored: Option<RestoredFile>,
}

/// The file that a saved session had open. The page opens it when the folders are
/// compared, also when another tab was active meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestoredFile {
    pub path: String,
    /// The first visible line of the head side, 0 for the top.
    pub line: u32,
    /// The labels of the legacy encodings of the base and the head side. An empty
    /// label is the automatic decoding.
    pub encodings: [String; 2],
}

pub struct FolderComparison {
    inner: Mutex<Inner>,
    /// The number of the newest run. A run with another number stores nothing.
    run: AtomicU64,
    /// Held for a whole refresh, so one that read the folders earlier never stores
    /// its result after a newer one. It is taken before each other lock.
    refreshing: Mutex<()>,
}

/// The number of a run and its input: the two folders and the options.
type Run = (u64, PathBuf, PathBuf, Options);

impl FolderComparison {
    /// A comparison that has not started. The folders are resolved here, so a
    /// link that moves later does not change what is compared.
    pub fn new(base: &Path, head: &Path) -> Result<Arc<Self>, String> {
        Self::with(base, head, Options::default(), None)
    }

    /// The same with the options and the open file of a saved session.
    pub fn with(
        base: &Path,
        head: &Path,
        options: Options,
        restored: Option<RestoredFile>,
    ) -> Result<Arc<Self>, String> {
        let real = |p: &Path| {
            let root = p
                .canonicalize()
                .map_err(|e| format!("{}: {e}", p.display()))?;
            if !root.is_dir() {
                return Err(format!("{} is not a folder", p.display()));
            }
            Ok(root)
        };
        Ok(Arc::new(Self {
            inner: Mutex::new(Inner {
                base: real(base)?,
                head: real(head)?,
                options,
                state: State::Listing(0),
                outcome: Arc::default(),
                refresh_took: Duration::ZERO,
                restored,
            }),
            run: AtomicU64::new(0),
            refreshing: Mutex::default(),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The base folder and the head folder.
    pub fn roots(&self) -> (PathBuf, PathBuf) {
        let inner = self.lock();
        (inner.base.clone(), inner.head.clone())
    }

    pub fn options(&self) -> Options {
        self.lock().options
    }

    /// The file that a restored session had open, when no file was opened since.
    #[cfg(test)]
    pub fn restored(&self) -> Option<RestoredFile> {
        self.lock().restored.clone()
    }

    /// The path that the list has now for the open file `path`, or `None` when the
    /// comparison is done and leaves the file out, as with new `.gitignore` rules.
    pub fn listed_path(&self, path: &str) -> Option<String> {
        let inner = self.lock();
        let gone = matches!(inner.state, State::Done) && inner.outcome.find(path).is_none();
        (!gone).then(|| inner.outcome.listed_path(path))
    }

    /// How long the last refresh read the folders, without its wait for a run of
    /// the person or for another refresh.
    pub fn refresh_took(&self) -> Duration {
        self.lock().refresh_took
    }

    /// End the run that is going, if one is. Its result is not used.
    pub fn stop(&self) {
        let mut inner = self.lock();
        self.run.fetch_add(1, Ordering::SeqCst);
        if matches!(inner.state, State::Listing(_) | State::Comparing(..)) {
            inner.state = State::Stopped;
        }
    }

    /// Change the options. It returns whether they differ from before.
    fn change(&self, change: impl FnOnce(&mut Options)) -> bool {
        let mut inner = self.lock();
        let before = inner.options;
        change(&mut inner.options);
        inner.options != before
    }

    /// The listed file `path`, with all that an open needs.
    fn listed(&self, path: &str) -> Result<Listed, String> {
        let inner = self.lock();
        let gone = || format!("{path} is not in the list of the two folders");
        let at = inner.outcome.find(path).ok_or_else(gone)?;
        let pair = &inner.outcome.pairs[at];
        let unreadable = inner.outcome.files[at].status == Status::Unreadable;
        let is_restored = |e: &RestoredFile| {
            e.path == pair.path || pair.renamed_from.as_deref() == Some(e.path.as_str())
        };
        Ok(Listed {
            base: inner.base.clone(),
            head: inner.head.clone(),
            view: inner.options.view,
            pair: pair.clone(),
            encodings: (inner.restored.as_ref())
                .filter(|r| is_restored(r))
                .map(|r| r.encodings.clone()),
            unreadable: unreadable
                .then(|| inner.outcome.notes.get(&pair.path).cloned())
                .flatten(),
        })
    }

    fn swap(&self) {
        let inner = &mut *self.lock();
        std::mem::swap(&mut inner.base, &mut inner.head);
        if let Some(file) = &mut inner.restored {
            file.encodings.reverse();
        }
    }

    /// Compare the two folders on this thread, from the start to the end.
    #[cfg(test)]
    pub fn run_now(&self) {
        self.run(self.begin(), &|| {});
    }

    /// Begin a run: the old result goes away at once, because it may be wrong
    /// now. It gives the number of the run and its input.
    fn begin(&self) -> Run {
        let mut inner = self.lock();
        let mine = self.run.fetch_add(1, Ordering::SeqCst) + 1;
        inner.state = State::Listing(0);
        inner.outcome = Arc::default();
        (mine, inner.base.clone(), inner.head.clone(), inner.options)
    }

    fn is_current(&self, mine: u64) -> bool {
        self.run.load(Ordering::SeqCst) == mine
    }

    /// Store the state of the run `mine`. It returns false for an older run,
    /// which changes nothing. `stop` and `begin` hold the same lock.
    fn store(&self, mine: u64, state: State, outcome: Option<Outcome>) -> bool {
        let mut inner = self.lock();
        if !self.is_current(mine) {
            return false;
        }
        inner.state = state;
        if let Some(outcome) = outcome {
            inner.outcome = Arc::new(outcome);
        }
        true
    }

    /// Compare the folders again after a change on disk (FD-03). The page keeps the
    /// list until the new one is complete, and the open pair is read again. It
    /// returns whether something that the page shows changed, or `None` when it was
    /// cancelled.
    ///
    /// A run that the person started comes first: this one waits for it, and
    /// begins again when one comes meanwhile. A comparison that the person stopped
    /// stays stopped.
    pub fn refresh(
        &self,
        open: &Open,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, String> {
        let _one_at_a_time = self
            .refreshing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if cancelled() {
                return Ok(None);
            }
            let (mine, base, head, options, before, failed) = {
                let inner = self.lock();
                let failed = match inner.state {
                    State::Stopped => return Ok(Some(false)),
                    State::Listing(_) | State::Comparing(..) => {
                        drop(inner);
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    State::Done => false,
                    State::Failed(_) => true,
                };
                (
                    self.run.load(Ordering::SeqCst),
                    inner.base.clone(),
                    inner.head.clone(),
                    inner.options,
                    Arc::clone(&inner.outcome),
                    failed,
                )
            };
            let began = Instant::now();
            let compared = compare_folders(
                (&base, &head),
                options,
                MAX_ENTRIES,
                Some(&before),
                &|| !cancelled() && self.is_current(mine),
                &mut |_| {},
            );
            let mut changed = failed;
            {
                let mut inner = self.lock();
                inner.refresh_took = began.elapsed();
                let same_input = self.is_current(mine)
                    && inner.options == options
                    && (&inner.base, &inner.head) == (&base, &head);
                if cancelled() || !same_input {
                    continue;
                }
                let Some(outcome) = compared? else { continue };
                changed |= !outcome.shows_same(&before);
                inner.state = State::Done;
                inner.outcome = Arc::new(outcome);
            }
            match self.refresh_open(open, &|| {
                !cancelled()
                    && self.is_current(mine)
                    && self.roots() == (base.clone(), head.clone())
            })? {
                Some(pair) => return Ok(Some(changed || pair)),
                None => continue,
            }
        }
    }

    /// Read the open pair again. A pair that left the list stays as it was, like a
    /// file of a repository that is no longer changed. It returns whether the pair
    /// changed, or `None` when `current` became false.
    fn refresh_open(
        &self,
        open: &Open,
        current: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, String> {
        let lock = || {
            open.0
                .lock()
                .map_err(|_| "the session is locked".to_owned())
        };
        let shown = lock()?
            .as_ref()
            .and_then(|s| s.folder_path().map(str::to_owned));
        let Some(listed) = shown.and_then(|path| self.listed(&path).ok()) else {
            return Ok(Some(false));
        };
        // The read holds no lock.
        let mut new = session_of(&listed);
        let mut guard = lock()?;
        // A swap changes the folders and the session under this lock.
        if !current() {
            return Ok(None);
        }
        match guard.as_mut() {
            // The person can have opened another file meanwhile.
            Some(old) if old.folder_path() == Some(&listed.pair.path) && !old.same_inputs(&new) => {
                new.keep_view_of(old);
                *old = new;
                Ok(Some(true))
            }
            _ => Ok(Some(false)),
        }
    }

    /// Compare the two folders on this thread, for a run that `begin` gave.
    /// `tell` runs after each change of the state that the page can show.
    fn run(&self, (mine, base, head, options): Run, tell: &dyn Fn()) {
        tell();
        let mut told = Instant::now();
        let result = compare_folders(
            (&base, &head),
            options,
            MAX_ENTRIES,
            None,
            &|| self.is_current(mine),
            &mut |state| {
                if told.elapsed() >= PROGRESS_EVERY && self.store(mine, state, None) {
                    told = Instant::now();
                    tell();
                }
            },
        );
        let stored = match result {
            Ok(Some(outcome)) => self.store(mine, State::Done, Some(outcome)),
            Ok(None) => false,
            Err(e) => {
                tracing::error!("two folders were not compared: {e}");
                self.store(mine, State::Failed(e), None)
            }
        };
        if stored {
            tell();
        }
    }
}

/// One listed file, and how the two folders are compared now.
struct Listed {
    base: PathBuf,
    head: PathBuf,
    view: ViewOptions,
    pair: Pair<SideFile>,
    /// The encodings that the restored session chose for this file.
    encodings: Option<[String; 2]>,
    /// Why the list says that the file was not compared.
    unreadable: Option<String>,
}

/// One file of one side: its path from the folder, and what it is.
#[derive(Clone, Debug)]
struct SideFile {
    path: PathBuf,
    kind: Kind,
}

/// The path as text, with `/` between its parts on each system. Bytes that are
/// not Unicode show as escapes, and a backslash in a name of Unix as two, so two
/// names never become the same text.
fn path_text(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|c| name_text(c.as_os_str()))
        .collect();
    parts.join("/")
}

#[cfg(unix)]
fn name_text(name: &std::ffi::OsStr) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut text = String::new();
    for chunk in name.as_bytes().utf8_chunks() {
        text.push_str(&chunk.valid().replace('\\', "\\\\"));
        for byte in chunk.invalid() {
            text.push_str(&format!("\\x{byte:02x}"));
        }
    }
    text
}

#[cfg(not(unix))]
fn name_text(name: &std::ffi::OsStr) -> String {
    name.to_string_lossy().into_owned()
}

type Named = Vec<(String, SideFile)>;

/// One side, as its files, its folders and the folders that cannot be read.
struct Side {
    files: Named,
    folders: Named,
    unreadable: HashSet<String>,
}

/// List one folder. `None` means that the scan was stopped.
fn list_side(
    root: &Path,
    options: Options,
    limit: usize,
    step: &mut dyn FnMut(usize) -> bool,
    problems: &mut Vec<String>,
) -> Result<Option<Side>, String> {
    let found = match folder::scan(root, options.gitignore, limit, step) {
        Ok(found) => found,
        Err(ScanError::Cancelled) => return Ok(None),
        Err(ScanError::TooMany(limit)) => {
            return Err(format!(
                "{} has more than {limit} entries. Choose a smaller folder, or use its .gitignore rules",
                root.display()
            ));
        }
        Err(ScanError::Io(e)) => return Err(e),
    };
    // The folder was resolved when it was opened. A link that took its place since
    // then leads to a folder that nobody chose.
    if found.root != root {
        return Err(format!(
            "{} is now a link to another folder",
            root.display()
        ));
    }
    let mut unreadable = HashSet::new();
    for (path, reason) in found.unreadable {
        unreadable.insert(path_text(&path));
        problems.push(reason);
    }
    let (folders, files) = found
        .entries
        .into_iter()
        .map(|e| {
            let file = SideFile {
                path: e.path,
                kind: e.kind,
            };
            (path_text(&file.path), file)
        })
        .partition(|(_, f)| f.kind == Kind::Folder);
    Ok(Some(Side {
        files,
        folders,
        unreadable,
    }))
}

/// A path that the `.gitignore` rules of one side hide, and that the other side
/// lists, is not missing: show what is there. So a file is left out only when
/// each side that has it ignores it. It returns false when it was stopped.
fn find_ignored(
    pairs: &mut [Pair<SideFile>],
    (base, head): (&Path, &Path),
    unreadable: &mut [HashSet<String>; 2],
    problems: &mut Vec<String>,
    going: &dyn Fn() -> bool,
) -> bool {
    for p in pairs {
        if !going() {
            return false;
        }
        let (known, side) = match (&p.base, &p.head) {
            (Some(known), None) => (known, 1),
            (None, Some(known)) => (known, 0),
            _ => continue,
        };
        let looked = folder::probe([base, head][side], &known.path);
        let kind = match looked {
            Ok(Some(kind)) if (kind == Kind::Folder) == (known.kind == Kind::Folder) => kind,
            Ok(_) => continue,
            // It can be there: a hidden folder that cannot be read was never
            // listed, so nothing else tells.
            Err(e) => {
                if !is_unreadable(&p.path, &unreadable[side], cfg!(windows)) {
                    problems.push(format!("{}: {e}", p.path));
                    unreadable[side].insert(p.path.clone());
                }
                continue;
            }
        };
        let found = Some(SideFile {
            path: known.path.clone(),
            kind,
        });
        if side == 0 {
            p.base = found;
        } else {
            p.head = found;
        }
    }
    true
}

/// Is `path`, or a folder above it, in `unreadable`? With `fold_case` a name in
/// another case is the same folder, as in `pair`.
fn is_unreadable(path: &str, unreadable: &HashSet<String>, fold_case: bool) -> bool {
    let known = |path: &str| {
        unreadable.contains(path)
            || fold_case && {
                let path = path.to_lowercase();
                unreadable.iter().any(|u| u.to_lowercase() == path)
            }
    };
    if unreadable.is_empty() {
        return false;
    }
    let mut rest = path;
    loop {
        if known(rest) {
            return true;
        }
        match rest.rsplit_once('/') {
            Some((parent, _)) => rest = parent,
            None => return false,
        }
    }
}

/// Compare what both sides have at one path. `None` means that it was stopped.
fn compare_pair(
    (base, head): (&Path, &Path),
    (left, right): (&SideFile, &SideFile),
    view: ViewOptions,
    going: &dyn Fn() -> bool,
) -> std::io::Result<Option<(Status, Option<String>)>> {
    match (left.kind, right.kind) {
        (Kind::File, Kind::File) => {
            match folder::same_content(base, &left.path, head, &right.path, going)? {
                None => return Ok(None),
                Some(true) => return Ok(Some((Status::Identical, None))),
                Some(false) => {}
            }
            // A file that is too large for the view stays changed.
            let read = |root, file: &SideFile| {
                folder::read_inside(root, &file.path, MAX_SIDE_BYTES as u64)
            };
            let equal = match (read(base, left), read(head, right)) {
                (Ok(left), Ok(right)) => equal_in_view(&left, &right, view),
                _ => false,
            };
            Ok(Some(if equal {
                (
                    Status::Equivalent,
                    Some("The bytes differ. The view shows no difference.".to_owned()),
                )
            } else {
                (Status::Modified, None)
            }))
        }
        // A link is compared by where it points, as Git does, and never followed.
        (Kind::Link, Kind::Link) => {
            let same =
                folder::link_target(base, &left.path)? == folder::link_target(head, &right.path)?;
            Ok(Some(if same {
                (Status::Identical, None)
            } else {
                (
                    Status::Modified,
                    Some("The symbolic link points to another place.".to_owned()),
                )
            }))
        }
        (Kind::Other, _) | (_, Kind::Other) => Err(std::io::Error::other(
            "it is not a regular file, so it is not read",
        )),
        _ => Ok(Some((
            Status::Modified,
            Some("One side is a symbolic link and the other side is a file.".to_owned()),
        ))),
    }
}

/// The results of an earlier comparison with the same options, by path.
struct Known<'a> {
    outcome: &'a Outcome,
    by_path: HashMap<&'a str, usize>,
}

impl<'a> Known<'a> {
    fn new(outcome: &'a Outcome) -> Self {
        let paths = outcome.files.iter().map(|f| f.path.as_str());
        Self {
            outcome,
            by_path: paths.zip(0..).collect(),
        }
    }

    /// The status and the note of a pair whose two files did not change.
    fn result(
        &self,
        p: &Pair<SideFile>,
        now: Option<[Stamp; 2]>,
    ) -> Option<(Status, Option<String>)> {
        let at = *self.by_path.get(p.path.as_str())?;
        let same = now.is_some()
            && self.outcome.stamps.get(at) == Some(&now)
            && self.outcome.pairs.get(at)?.renamed_from == p.renamed_from;
        same.then(|| {
            (
                self.outcome.files[at].status,
                self.outcome.notes.get(&p.path).cloned(),
            )
        })
    }
}

/// Compare two folders. `None` means that `going` became false. With an outcome
/// from `before`, a pair that has the same stamps keeps its result.
fn compare_folders(
    (base, head): (&Path, &Path),
    options: Options,
    limit: usize,
    before: Option<&Outcome>,
    going: &dyn Fn() -> bool,
    report: &mut dyn FnMut(State),
) -> Result<Option<Outcome>, String> {
    let mut outcome = Outcome::default();
    let mut listed = 0;
    let mut sides = Vec::with_capacity(2);
    for root in [base, head] {
        let before = listed;
        let side = list_side(
            root,
            options,
            limit,
            &mut |n| {
                listed = before + n;
                report(State::Listing(listed));
                going()
            },
            &mut outcome.problems,
        )?;
        let Some(side) = side else { return Ok(None) };
        sides.push(side);
    }
    let [left, right] = <[Side; 2]>::try_from(sides).map_err(|_| "two folders are needed")?;

    // The file system of Windows does not tell two names apart by their case.
    let fold_case = cfg!(windows);
    let mut unreadable = [left.unreadable, right.unreadable];
    let mut files = pair(left.files, right.files, fold_case);
    let mut folders = pair(left.folders, right.folders, fold_case);
    if options.gitignore {
        for pairs in [&mut files, &mut folders] {
            let problems = &mut outcome.problems;
            if !find_ignored(pairs, (base, head), &mut unreadable, problems, going) {
                return Ok(None);
            }
        }
    }

    let known = before.map(Known::new);
    let total = files.len();
    for (done, p) in files.iter().enumerate() {
        if !going() {
            return Ok(None);
        }
        report(State::Comparing(done, total));
        let mut status = status_by_name(p);
        let mut note = None;
        let mut stamps = None;
        if let (Some(l), Some(r)) = (&p.base, &p.head) {
            // Before the read: a write during it makes another stamp.
            stamps = folder::settled_stamp(base, &l.path)
                .zip(folder::settled_stamp(head, &r.path))
                .map(|(l, r)| [l, r]);
            if let Some((was, why)) = known.as_ref().and_then(|k| k.result(p, stamps)) {
                outcome.add(p, was, why, stamps);
                continue;
            }
            match compare_pair((base, head), (l, r), options.view, going) {
                Ok(None) => return Ok(None),
                Ok(Some((by_content, why))) => {
                    note = why;
                    if let Some(old) = &p.renamed_from {
                        let same = by_content == Status::Identical;
                        note = Some(format!(
                            "The name was {old}. The content is {}.",
                            if same { "the same" } else { "different" }
                        ));
                    }
                    status = status.or(Some(by_content));
                }
                Err(e) => {
                    stamps = None;
                    status = Some(Status::Unreadable);
                    note = Some(e.to_string());
                    outcome.problems.push(format!("{}: {e}", p.path));
                }
            }
        } else {
            // A folder that cannot be read may have the file: do not call it
            // added or deleted.
            let missing = &unreadable[usize::from(p.base.is_some())];
            if is_unreadable(&p.path, missing, fold_case) {
                status = Some(Status::Unreadable);
                note = Some("The folder on the other side cannot be read.".to_owned());
            }
        }
        outcome.add(p, status.unwrap_or(Status::Unreadable), note, stamps);
    }
    outcome.folders = empty_folders(&files, &folders);
    outcome.pairs = files;
    for f in &mut outcome.folders {
        // Nothing is known about what a folder that cannot be read holds.
        if unreadable
            .iter()
            .any(|side| is_unreadable(&f.path, side, fold_case))
        {
            f.status = Status::Unreadable;
        }
    }
    Ok(Some(outcome))
}

/// What one side has, read now and not at the time of the list.
enum Content {
    /// The side has no file.
    Missing,
    Link(String),
    Text(Vec<u8>),
    Binary(Vec<u8>),
}

/// Read one side of a pair. Nothing outside the folder is read, and no link is
/// followed.
fn read_side(root: &Path, file: Option<&SideFile>) -> std::io::Result<Content> {
    let Some(file) = file else {
        return Ok(Content::Missing);
    };
    match file.kind {
        Kind::File => {
            let raw = folder::read_inside(root, &file.path, MAX_SIDE_BYTES as u64)?;
            // A text has no NUL, in the sense of `equal_in_view`. A file in an old
            // encoding stays a text, because the person can select its encoding.
            Ok(if decode(&raw, None).text.contains('\0') {
                Content::Binary(raw)
            } else {
                Content::Text(raw)
            })
        }
        Kind::Link => {
            let target = folder::link_target(root, &file.path)?;
            Ok(Content::Link(name_text(target.as_os_str())))
        }
        Kind::Folder | Kind::Other => Err(std::io::Error::other(
            "it is not a regular file, so it is not read",
        )),
    }
}

/// The session that shows a listed file: its text, or a notice that says why it
/// has none. A side with no file is an empty text.
fn session_of(listed: &Listed) -> Session {
    let pair = &listed.pair;
    // The path of a side with no file is the one that the other side has.
    let place = |root: &Path, own: &Option<SideFile>, other: &Option<SideFile>| {
        let file = own.as_ref().or(other.as_ref());
        let path = file.map_or_else(|| root.to_path_buf(), |f| root.join(&f.path));
        shown(&path.display().to_string())
    };
    let places = [
        place(&listed.base, &pair.base, &pair.head),
        place(&listed.head, &pair.head, &pair.base),
    ];
    let with_notice = |notice: String| {
        let [left, right] = places
            .clone()
            .map(|p| Snapshot::new(Source::Text(p), Vec::new()));
        Session::in_folders(&pair.path, left, right, listed.view, Some(notice))
    };
    if let Some(why) = &listed.unreadable {
        return with_notice(shown(&format!("Not compared: {why}")));
    }
    let read = read_side(&listed.base, pair.base.as_ref())
        .and_then(|base| Ok([base, read_side(&listed.head, pair.head.as_ref())?]));
    let sides = match read {
        Ok(sides) => sides,
        Err(e) => return with_notice(shown(&format!("This file cannot be shown: {e}"))),
    };
    match &sides {
        [Content::Binary(l), Content::Binary(r) | Content::Text(r)]
        | [Content::Text(l), Content::Binary(r)] => {
            let what = if l == r { "equal" } else { "different" };
            return with_notice(format!(
                "This is a binary file, so it has no text to show. The bytes of the two files are {what}."
            ));
        }
        [Content::Binary(_), _] | [_, Content::Binary(_)] => {
            return with_notice("This is a binary file, so it has no text to show.".to_owned());
        }
        _ => {}
    }
    let snapshot = |side: Content, place: &str| match side {
        Content::Text(raw) | Content::Binary(raw) => {
            Snapshot::new(Source::File(place.to_owned()), raw)
        }
        Content::Missing => Snapshot::new(Source::Text(format!("No file: {place}")), Vec::new()),
        Content::Link(to) => Snapshot::new(
            Source::Text(format!("Symbolic link: {place}")),
            to.into_bytes(),
        ),
    };
    let [base, head] = sides;
    let (left, right) = (snapshot(base, &places[0]), snapshot(head, &places[1]));
    Session::in_folders(&pair.path, left, right, listed.view, None)
}

/// Open a listed file as the current comparison, like a file of a repository
/// (#509): a newer open replaces this one, which then stores nothing.
fn open_file_in(
    folder: &FolderComparison,
    open: &Open,
    opens: &FileOpens,
    mine: u64,
    path: &str,
    tab_switched: impl Fn() -> bool,
) -> Result<Comparison, String> {
    let opened = read_and_store(folder, open, opens, mine, path, tab_switched);
    // From here on the person chooses the file and its encodings. A file that cannot
    // be opened was said once. An open that a newer one replaced leaves it to that one.
    if !opened.as_ref().is_err_and(|e| e == SUPERSEDED) {
        folder.lock().restored = None;
    }
    opened
}

fn read_and_store(
    folder: &FolderComparison,
    open: &Open,
    opens: &FileOpens,
    mine: u64,
    path: &str,
    tab_switched: impl Fn() -> bool,
) -> Result<Comparison, String> {
    let superseded = || tab_switched() || opens.superseded(mine);
    let Some(_place) = opens.slot(superseded) else {
        return Err(SUPERSEDED.to_owned());
    };
    let listed = folder.listed(path)?;
    // The read can take a while, and the sides can be swapped meanwhile.
    let superseded =
        || superseded() || folder.roots() != (listed.base.clone(), listed.head.clone());
    let mut session = session_of(&listed);
    if let Some([base, head]) = &listed.encodings {
        session.set_encoding(IpcSide::Left, base)?;
        session.set_encoding(IpcSide::Right, head)?;
    }
    if superseded() {
        return Err(SUPERSEDED.to_owned());
    }
    let comparison = session.comparison()?;
    store_unless_superseded(open, session, superseded)?;
    Ok(comparison)
}

#[tauri::command]
pub async fn open_folder_file(app: tauri::AppHandle, path: String) -> Result<Comparison, String> {
    // The order of the opens follows the clicks, as in `open_repository_file`.
    let mine = app.state::<FileOpens>().start();
    crate::ipc::off_main_thread(app, move |app| {
        let tab_switched = crate::live::superseded_check(app);
        open_file_in(
            &*active(app)?,
            &app.state::<Open>(),
            &app.state::<FileOpens>(),
            mine,
            &path,
            tab_switched,
        )
    })
    .await
}

/// What a tab with a file list shows before the person selects a file. A tab with
/// no list has nothing to say.
pub fn nothing_selected<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<Comparison> {
    if let Some(folder) = app.state::<Tabs>().active_folder() {
        return Some(nothing_of(&folder));
    }
    let repository = app.state::<Repository>();
    let guard = repository.0.lock().ok()?;
    let notice = if guard.as_ref()?.files.is_empty() {
        "There are no changed files."
    } else {
        SELECT_A_FILE
    };
    Some(nothing_with(ViewOptions::default(), notice))
}

const SELECT_A_FILE: &str = "Select a file in the list.";

fn nothing_of(folder: &FolderComparison) -> Comparison {
    let view = folder.lock().options.view;
    nothing_with(view, SELECT_A_FILE)
}

fn nothing_with(view: ViewOptions, notice: &str) -> Comparison {
    Comparison {
        base: String::new(),
        head: String::new(),
        hunks: Vec::new(),
        sides: Vec::new(),
        whitespace: whitespace_label(view.whitespace),
        ignore_cr: view.ignore_cr,
        ignore_blank_lines: view.ignore_blank_lines,
        notice: Some(notice.to_owned()),
    }
}

/// Tell the page to look again, when the active tab shows this comparison.
fn tell<R: tauri::Runtime>(app: &tauri::AppHandle<R>, folder: &Arc<FolderComparison>) {
    use tauri::Emitter;
    let shown = app.state::<Tabs>().active_folder();
    if shown.is_some_and(|f| Arc::ptr_eq(&f, folder)) {
        let _ = app.emit("diffy-folder-changed", ());
    }
}

/// Compare the two folders again on a thread of its own. A run that is going
/// ends.
pub fn start<R: tauri::Runtime>(app: &tauri::AppHandle<R>, folder: Arc<FolderComparison>) {
    let app = app.clone();
    // The run exists before the thread does, so a stop that comes at once ends it.
    let run = folder.begin();
    std::thread::spawn(move || folder.run(run, &|| tell(&app, &folder)));
}

fn active(app: &tauri::AppHandle) -> Result<Arc<FolderComparison>, String> {
    app.state::<Tabs>()
        .active_folder()
        .ok_or_else(|| "no folders are open".to_owned())
}

/// The view options changed. The folders of the active tab follow them, because
/// they decide which files are equal in the view.
pub fn change_view(app: &tauri::AppHandle, change: impl FnOnce(&mut ViewOptions)) {
    if let Ok(folder) = active(app)
        && folder.change(|o| change(&mut o.view))
    {
        start(app, folder);
    }
}

/// Swap the two folders of the active tab, and the open pair with them. It
/// returns false when the tab shows no folders.
pub fn swap(app: &tauri::AppHandle) -> Result<bool, String> {
    use tauri::Emitter;
    let Ok(folder) = active(app) else {
        return Ok(false);
    };
    swap_with_open(&folder, &app.state::<Open>())?;
    let _ = app.emit("diffy-tabs-changed", ());
    start(app, folder);
    Ok(true)
}

/// Both change under one lock, so a refresh never pairs the old order of the
/// folders with the new order of the open pair.
fn swap_with_open(folder: &FolderComparison, open: &Open) -> Result<(), String> {
    let mut session = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    folder.swap();
    if let Some(session) = session.as_mut() {
        session.swap();
    }
    Ok(())
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct StateDto {
    /// listing, comparing, done, stopped or failed.
    pub kind: &'static str,
    pub done: usize,
    pub total: usize,
    pub message: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct EmptyFolderDto {
    pub path: String,
    pub status: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RestoredDto {
    pub path: String,
    pub line: u32,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FolderListingDto {
    #[serde(flatten)]
    pub listing: ListingDto,
    /// The folders that hold nothing on either side.
    pub folders: Vec<EmptyFolderDto>,
    pub notes: HashMap<String, String>,
    pub base: String,
    pub head: String,
    /// The file to open when the comparison is done, from a restored session.
    pub restored: Option<RestoredDto>,
    pub state: StateDto,
    /// The count of the paths that could not be read, and the first one.
    pub problems: usize,
    pub first_problem: Option<String>,
    pub gitignore: bool,
    pub whitespace: &'static str,
    pub ignore_cr: bool,
    pub ignore_blank_lines: bool,
}

fn listing_of(folder: &FolderComparison, input: &ListInput) -> Result<FolderListingDto, String> {
    let inner = folder.lock();
    let listing = list_files(&inner.outcome.files, &HashSet::new(), input)?;
    let status = input.status.as_deref().map(parse_status).transpose()?;
    let needle = input.search.to_lowercase();
    let folders = inner
        .outcome
        .folders
        .iter()
        .filter(|f| status.is_none_or(|s| s == f.status))
        .filter(|f| f.path.to_lowercase().contains(&needle))
        .map(|f| EmptyFolderDto {
            path: f.path.clone(),
            status: format!("{:?}", f.status).to_lowercase(),
        })
        .collect();
    let (kind, done, total, message) = match &inner.state {
        State::Listing(n) => ("listing", *n, 0, None),
        State::Comparing(done, total) => ("comparing", *done, *total, None),
        State::Done => ("done", 0, 0, None),
        State::Stopped => ("stopped", 0, 0, None),
        State::Failed(e) => ("failed", 0, 0, Some(shown(e))),
    };
    let view = inner.options.view;
    Ok(FolderListingDto {
        listing,
        folders,
        notes: (inner.outcome.notes.iter())
            .map(|(path, note)| (path.clone(), shown(note)))
            .collect(),
        base: shown(&inner.base.display().to_string()),
        head: shown(&inner.head.display().to_string()),
        restored: inner.restored.as_ref().map(|r| RestoredDto {
            path: inner.outcome.listed_path(&r.path),
            line: r.line,
        }),
        state: StateDto {
            kind,
            done,
            total,
            message,
        },
        problems: inner.outcome.problems.len(),
        first_problem: inner.outcome.problems.first().map(|p| shown(p)),
        gitignore: inner.options.gitignore,
        whitespace: whitespace_label(view.whitespace),
        ignore_cr: view.ignore_cr,
        ignore_blank_lines: view.ignore_blank_lines,
    })
}

/// The two folders of the active tab, or `None` when it shows something else.
/// Off the main thread: the list can be long.
#[tauri::command]
pub async fn folder_files(
    app: tauri::AppHandle,
    input: ListInput,
) -> Result<Option<FolderListingDto>, String> {
    crate::ipc::off_main_thread(app, move |app| {
        let folder = app.state::<Tabs>().active_folder();
        folder.map(|f| listing_of(&f, &input)).transpose()
    })
    .await
}

#[tauri::command]
pub fn set_folder_gitignore(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    let folder = active(&app)?;
    if folder.change(|o| o.gitignore = on) {
        start(&app, folder);
    }
    Ok(())
}

#[tauri::command]
pub fn stop_folder_comparison(app: tauri::AppHandle) -> Result<(), String> {
    let folder = active(&app)?;
    folder.stop();
    tell(&app, &folder);
    Ok(())
}

#[tauri::command]
pub fn compare_folders_again(app: tauri::AppHandle) -> Result<(), String> {
    let folder = active(&app)?;
    start(&app, folder);
    Ok(())
}

/// Show two folders like a second `diffy <left> <right>`: in a tab of their own,
/// or in the tab that already shows them, which compares them again.
pub fn open<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    folder: Arc<FolderComparison>,
) -> Result<bool, String> {
    let tabs = app.state::<Tabs>();
    let was_new = tabs.open_folder_in_tab(
        &app.state::<crate::ipc::Repository>().0,
        &app.state::<Open>(),
        folder,
    )?;
    if let Some(shown) = tabs.active_folder() {
        start(app, shown);
    }
    Ok(was_new)
}

#[cfg(test)]
mod tests;
