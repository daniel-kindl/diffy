//! The commands that the frontend can call. The frontend gets no credential
//! and no file system access: it never sends a path. Each input is validated
//! (spec section 11).

use diffy_comparison::canonical::canonical_hunks;
use diffy_comparison::profile::{Profile, Whitespace};
use diffy_comparison::text::{Detected, decode, legacy_encoding};
use diffy_comparison::{ContentId, Snapshot, Source};
use diffy_git::{Repo, WorktreeKind};
use diffy_review::explorer::{self, ChangedFile, Filter, GeneratedRules, Status};
use encoding_rs::Encoding;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The most bytes of one side that a command accepts.
pub const MAX_SIDE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompareInput {
    pub base: String,
    pub head: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Range {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct HunkDto {
    pub base: Range,
    pub head: Range,
    /// Every line of the hunk is blank on both sides and the view ignores blank
    /// lines. The hunk stays so the two sides stay aligned, and the page does
    /// not mark it as a change.
    pub ignored: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Comparison {
    pub base: String,
    pub head: String,
    pub hunks: Vec<HunkDto>,
    /// The source labels, the encodings and the decode errors for the UI.
    pub sides: Vec<SideInfo>,
    /// The whitespace mode of the view: exact, trailing, amount or all. The
    /// hunks above are the view hunks of this mode, not the canonical ones.
    pub whitespace: &'static str,
    /// A carriage return at the end of a line is ignored by the view hunks.
    pub ignore_cr: bool,
    /// A hunk of blank lines only is marked as ignored (`git diff --ignore-blank-lines`).
    pub ignore_blank_lines: bool,
    /// Why no text is shown, for example for a binary file. The
    /// two texts are empty then.
    pub notice: Option<String>,
    /// The base and the head image of two versions of an image, in place of a
    /// text. A side with no file has none.
    pub images: Option<[Option<ImageDto>; 2]>,
    /// The person swapped the sides: the new version is the base here.
    pub swapped: bool,
    /// The file of the list that is open. `None` for two files or texts.
    pub path: Option<String>,
    /// The lines differ only in their ends: one side has CRLF and the other one LF.
    pub only_line_endings: bool,
}

/// One version of an image.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ImageDto {
    /// The width and the height. `None` for a version that no image can be read from.
    pub size: Option<(u32, u32)>,
    pub bytes: usize,
    /// The file as a `data:` URL, so the page reads no file. `None` for an image
    /// that is too large to show and for a version with no size.
    pub url: Option<String>,
}

/// The largest image that the page gets. The web view decodes the whole picture,
/// four bytes for each pixel, whatever the size of the file is.
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// The most pixels of all frames of an animation: five minutes of 640 × 480 at ten
/// frames for each second.
const MAX_ANIMATION_PIXELS: u64 = 1_000_000_000;

/// What the header of a file says. A pasted text and the target of a link are text.
fn image_of(side: &Snapshot) -> Option<diffy_comparison::image::Image> {
    if matches!(side.source(), Source::Text(_)) {
        return None;
    }
    diffy_comparison::image::read(side.raw())
}

/// The images of the two sides, when one of them is an image file. The other side
/// can be damaged, so it does not hide the image: it has no size then.
fn images_of(sides: [&Snapshot; 2]) -> Option<[Option<ImageDto>; 2]> {
    use base64::Engine;
    if sides.iter().all(|side| image_of(side).is_none()) {
        return None;
    }
    Some(sides.map(|side| {
        let raw = side.raw();
        if raw.is_empty() || matches!(side.source(), Source::Text(_)) {
            return None;
        }
        let image = image_of(side);
        let shown = image.filter(|image| {
            raw.len() <= MAX_IMAGE_BYTES
                && image.size.is_some_and(|(width, height)| {
                    let pixels = u64::from(width) * u64::from(height);
                    pixels <= MAX_IMAGE_PIXELS
                        && pixels.saturating_mul(u64::from(image.frames)) <= MAX_ANIMATION_PIXELS
                })
        });
        Some(ImageDto {
            size: image.and_then(|image| image.size),
            bytes: raw.len(),
            url: shown.map(|image| {
                let mut url = format!("data:{};base64,", image.mime);
                base64::engine::general_purpose::STANDARD.encode_string(raw, &mut url);
                url
            }),
        })
    }))
}

/// How the view reads the lines to find its hunks: the whitespace mode and
/// whether a CR at the line end is ignored. It never changes the canonical diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewOptions {
    pub whitespace: Whitespace,
    pub ignore_cr: bool,
    pub ignore_blank_lines: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            whitespace: Whitespace::Exact,
            ignore_cr: false,
            ignore_blank_lines: false,
        }
    }
}

/// The options of a comparison that starts: those of the settings. They are for the
/// whole run, because a comparison starts in many places.
#[cfg(not(test))]
static START_VIEW: std::sync::Mutex<Option<ViewOptions>> = std::sync::Mutex::new(None);
// The tests run at the same time in one process, so each one has its own.
#[cfg(test)]
thread_local! {
    static START_VIEW: std::sync::Mutex<Option<ViewOptions>> = const { std::sync::Mutex::new(None) };
}

#[cfg(not(test))]
fn with_start_view<T>(f: impl FnOnce(&std::sync::Mutex<Option<ViewOptions>>) -> T) -> T {
    f(&START_VIEW)
}
#[cfg(test)]
fn with_start_view<T>(f: impl FnOnce(&std::sync::Mutex<Option<ViewOptions>>) -> T) -> T {
    START_VIEW.with(f)
}

pub fn start_view() -> ViewOptions {
    with_start_view(|start| start.lock().ok().and_then(|view| *view)).unwrap_or_default()
}

pub fn set_start_view(view: ViewOptions) {
    with_start_view(|start| {
        if let Ok(mut start) = start.lock() {
            *start = Some(view);
        }
    });
}

impl From<Whitespace> for ViewOptions {
    fn from(whitespace: Whitespace) -> Self {
        Self {
            whitespace,
            ignore_cr: false,
            ignore_blank_lines: false,
        }
    }
}

pub fn parse_whitespace(mode: &str) -> Result<Whitespace, String> {
    match mode {
        "exact" => Ok(Whitespace::Exact),
        "trailing" => Ok(Whitespace::Trailing),
        "amount" => Ok(Whitespace::Amount),
        "all" => Ok(Whitespace::All),
        other => Err(format!("unknown whitespace mode {other}")),
    }
}

pub fn whitespace_label(mode: Whitespace) -> &'static str {
    match mode {
        Whitespace::Exact => "exact",
        Whitespace::Trailing => "trailing",
        Whitespace::Amount => "amount",
        Whitespace::All => "all",
    }
}

/// The text with each line replaced by its view key, so two lines that differ
/// only by the ignored whitespace are equal. The line count and the line ends
/// stay (a last line without a line end keeps a marker), so the hunks index the same lines as the raw text.
fn normalized(text: &str, profile: &Profile) -> String {
    text.split_inclusive('\n')
        .map(|line| normalized_line(line, profile))
        .collect()
}

/// The key of a last line that has no line end and only ignored whitespace.
const ONLY_IGNORED: &str = "\u{1}";

fn normalized_line(line: &str, profile: &Profile) -> String {
    let key = profile.view_key(line);
    match (line.ends_with('\n'), key.is_empty()) {
        (true, _) => key + "\n",
        // A last line without a line end and with only ignored whitespace is
        // still a line: an empty key would drop it.
        (false, true) => ONLY_IGNORED.to_owned(),
        (false, false) => key,
    }
}

fn is_blank(line: &str) -> bool {
    line.trim_matches(|c: char| c.is_ascii_whitespace())
        .is_empty()
}

/// The lines of a text as the view compares them, one by one: a list of them can
/// take far more memory than the text. `skip_blank` drops every line that can be
/// blank in the view, so two texts that the view shows as equal never differ.
fn view_keys<'a>(
    text: &'a str,
    profile: &'a Profile,
    skip_blank: bool,
) -> impl Iterator<Item = String> + 'a {
    text.split_inclusive('\n').filter_map(move |line| {
        let key = normalized_line(line, profile);
        let blank = is_blank(line) || key.trim().is_empty() || key == ONLY_IGNORED;
        (!(skip_blank && blank)).then_some(key)
    })
}

/// The largest text whose blank lines are compared for a list of files. That
/// needs a whole diff, and a list has many files. A larger pair stays modified.
const MAX_BLANK_LINE_DIFF: usize = 8 * 1024 * 1024;

/// Does the view show two files with no difference? It decodes them and asks the
/// view itself when that is needed, so a list of files and the diff agree. A file
/// that is not valid text, or that has a NUL, is never equal: the view is about
/// text.
pub(crate) fn equal_in_view(base: &[u8], head: &[u8], options: ViewOptions) -> bool {
    let (base, head) = (decode(base, None), decode(head, None));
    if [&base, &head]
        .iter()
        .any(|d| d.first_error.is_some() || d.text.contains('\0'))
    {
        return false;
    }
    // The view refuses a longer text, so nothing can be said about it.
    if base.text.len().max(head.text.len()) > MAX_SIDE_BYTES {
        return false;
    }
    if base.text == head.text {
        return true;
    }
    let profile = Profile {
        whitespace: options.whitespace,
        ignore_cr_at_eol: options.ignore_cr,
        ..Profile::default()
    };
    // A cheap look first: most changed files differ here, and need no diff.
    let blank = options.ignore_blank_lines;
    if !view_keys(&base.text, &profile, blank).eq(view_keys(&head.text, &profile, blank)) {
        return false;
    }
    let same_lines =
        view_keys(&base.text, &profile, false).eq(view_keys(&head.text, &profile, false));
    if same_lines || !options.ignore_blank_lines {
        return same_lines;
    }
    // Only blank lines differ. Where the diff puts them decides whether the view
    // hides them all.
    if base.text.len().max(head.text.len()) > MAX_BLANK_LINE_DIFF {
        return false;
    }
    let input = CompareInput {
        base: base.text,
        head: head.text,
    };
    compare_view(input, options).is_ok_and(|c| c.hunks.iter().all(|h| h.ignored))
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SideInfo {
    pub label: String,
    pub encoding: String,
    /// None for pasted text, an empty string for automatic file decoding.
    pub encoding_override: Option<String>,
    /// The byte offset of the first invalid sequence, if any.
    pub first_error: Option<usize>,
}

/// The exact comparison of two texts, for the tests.
#[cfg(test)]
fn compare(input: CompareInput) -> Result<Comparison, String> {
    compare_view(input, ViewOptions::default())
}

/// The comparison for the view. With the exact mode the hunks are the canonical
/// hunks. Another mode diffs the normalized lines, which changes only what the
/// view shows as changed: the canonical diff, the anchors and a publication
/// stay on the raw text (Q82, ADR 0002).
pub fn compare_view(
    input: CompareInput,
    options: impl Into<ViewOptions>,
) -> Result<Comparison, String> {
    let options = options.into();
    if input.base.len() > MAX_SIDE_BYTES || input.head.len() > MAX_SIDE_BYTES {
        return Err(format!("a side is larger than {MAX_SIDE_BYTES} bytes"));
    }
    let raw = if options.whitespace == Whitespace::Exact && !options.ignore_cr {
        canonical_hunks(input.base.as_bytes(), input.head.as_bytes())
    } else {
        let profile = Profile {
            whitespace: options.whitespace,
            ignore_cr_at_eol: options.ignore_cr,
            ..Profile::default()
        };
        canonical_hunks(
            normalized(&input.base, &profile).as_bytes(),
            normalized(&input.head, &profile).as_bytes(),
        )
    };
    let base_lines: Vec<&str> = input.base.split_inclusive('\n').collect();
    let head_lines: Vec<&str> = input.head.split_inclusive('\n').collect();
    let blank = |lines: &[&str], r: &std::ops::Range<u32>| {
        lines
            .get(r.start as usize..r.end as usize)
            .is_some_and(|l| l.iter().all(|line| is_blank(line)))
    };
    let hunks = raw
        .into_iter()
        .map(|h| HunkDto {
            ignored: options.ignore_blank_lines
                && blank(&base_lines, &h.base)
                && blank(&head_lines, &h.head),
            base: Range {
                start: h.base.start,
                end: h.base.end,
            },
            head: Range {
                start: h.head.start,
                end: h.head.end,
            },
        })
        .collect();
    Ok(Comparison {
        path: None,
        only_line_endings: differ_in_line_endings(&input.base, &input.head),
        base: input.base,
        head: input.head,
        hunks,
        sides: Vec::new(),
        whitespace: whitespace_label(options.whitespace),
        ignore_cr: options.ignore_cr,
        ignore_blank_lines: options.ignore_blank_lines,
        notice: None,
        images: None,
        swapped: false,
    })
}

/// Do two texts differ, and only in the CR at the end of their lines?
fn differ_in_line_endings(base: &str, head: &str) -> bool {
    /// The text of a line, and whether it has an end.
    fn line(line: &str) -> (&str, bool) {
        line.strip_suffix("\r\n")
            .or_else(|| line.strip_suffix('\n'))
            .map_or((line, false), |text| (text, true))
    }
    let (left, right) = (base.split_inclusive('\n'), head.split_inclusive('\n'));
    base != head
        && (base.contains("\r\n") || head.contains("\r\n"))
        && left.map(line).eq(right.map(line))
}

/// The two inputs of the open comparison. Rust keeps the raw snapshots, so a
/// change of the encoding or of the order never rereads a file and never
/// changes a source. Each snapshot keeps its own source label.
#[derive(Clone)]
pub struct Session {
    left: Snapshot,
    right: Snapshot,
    left_encoding: Option<&'static Encoding>,
    right_encoding: Option<&'static Encoding>,
    whitespace: Whitespace,
    ignore_cr: bool,
    ignore_blank_lines: bool,
    /// The changed file of the repository that this comparison shows, so a live
    /// refresh can read it again. `None` for files and pasted text.
    repo_path: Option<String>,
    /// The sides were swapped, so a rebuilt session must swap too.
    swapped: bool,
    /// The listed path of a pair of the two folders of the tab (FD-02), so a live
    /// refresh can read it again. It cannot be saved as two files, because the tab
    /// shows the folders.
    folder_path: Option<String>,
    /// Why the pair shows no text.
    notice: Option<String>,
}

impl Session {
    pub fn new(left: Snapshot, right: Snapshot) -> Self {
        let view = start_view();
        Self {
            left,
            right,
            left_encoding: None,
            right_encoding: None,
            whitespace: view.whitespace,
            ignore_cr: view.ignore_cr,
            ignore_blank_lines: view.ignore_blank_lines,
            repo_path: None,
            swapped: false,
            folder_path: None,
            notice: None,
        }
    }

    /// A pair of two folders, with the view options of the folders. With a
    /// `notice`, the page shows that text and no comparison.
    pub fn in_folders(
        path: &str,
        left: Snapshot,
        right: Snapshot,
        view: ViewOptions,
        notice: Option<String>,
    ) -> Self {
        Self {
            whitespace: view.whitespace,
            ignore_cr: view.ignore_cr,
            ignore_blank_lines: view.ignore_blank_lines,
            folder_path: Some(path.to_owned()),
            notice,
            ..Self::new(left, right)
        }
    }

    pub fn with_repo_path(mut self, path: &str) -> Self {
        self.repo_path = Some(path.to_owned());
        self
    }

    pub fn folder_path(&self) -> Option<&str> {
        self.folder_path.as_deref()
    }

    pub fn repo_path(&self) -> Option<&str> {
        self.repo_path.as_deref()
    }

    /// The source labels of the two inputs: a file path, the label of a pasted
    /// text or a Git object. The tab title and the tab key are made from them.
    pub fn labels(&self) -> (String, String) {
        let label = |s: &Source| match s {
            Source::File(p) | Source::Text(p) | Source::GitObject(p) => p.clone(),
        };
        (label(self.left.source()), label(self.right.source()))
    }

    /// Are the two inputs files? Only files have a key to find a tab again.
    pub fn is_file_pair(&self) -> bool {
        matches!(self.left.source(), Source::File(_))
            && matches!(self.right.source(), Source::File(_))
    }

    /// The content identity of the two inputs, to tell if a refresh changed them.
    pub fn content_ids(&self) -> (String, String) {
        (self.left.id().to_hex(), self.right.id().to_hex())
    }

    /// Do both show the same inputs, whatever the view options are?
    pub fn same_inputs(&self, other: &Session) -> bool {
        self.notice == other.notice
            && self.labels() == other.labels()
            && self.content_ids() == other.content_ids()
    }

    /// Keep the view choices of an earlier session: the side order, the
    /// whitespace mode and the encodings of the two sides.
    pub fn keep_choices_of(&mut self, earlier: &Session) {
        // The orientation first: a swap moves the encodings with the files.
        if self.swapped != earlier.swapped {
            self.swap();
        }
        self.keep_view_of(earlier);
    }

    /// Keep the whitespace mode and the encodings of an earlier session that has
    /// its sides in the same order.
    pub fn keep_view_of(&mut self, earlier: &Session) {
        self.whitespace = earlier.whitespace;
        self.ignore_cr = earlier.ignore_cr;
        self.ignore_blank_lines = earlier.ignore_blank_lines;
        self.left_encoding = earlier.left_encoding;
        self.right_encoding = earlier.right_encoding;
    }

    /// The whitespace mode of the view. It never changes the snapshots.
    pub fn whitespace(&self) -> Whitespace {
        self.whitespace
    }

    pub fn set_whitespace(&mut self, mode: Whitespace) {
        self.whitespace = mode;
    }

    /// Whether the view ignores a CR at the end of a line. It never changes the snapshots.
    pub fn ignore_cr(&self) -> bool {
        self.ignore_cr
    }

    pub fn set_ignore_cr(&mut self, ignore: bool) {
        self.ignore_cr = ignore;
    }

    /// Whether the view marks a hunk of blank lines only as ignored. It never
    /// changes the snapshots, the canonical diff or the anchors.
    pub fn ignore_blank_lines(&self) -> bool {
        self.ignore_blank_lines
    }

    pub fn set_ignore_blank_lines(&mut self, ignore: bool) {
        self.ignore_blank_lines = ignore;
    }

    /// Select the legacy encoding of one side by its label. There is no
    /// heuristic detection. An empty label goes back to the default.
    pub fn set_encoding(&mut self, side: Side, label: &str) -> Result<(), String> {
        let (snapshot, selected) = match side {
            Side::Left => (&self.left, &mut self.left_encoding),
            Side::Right => (&self.right, &mut self.right_encoding),
        };
        if matches!(snapshot.source(), Source::Text(_)) {
            return Ok(());
        }
        let enc = if label.is_empty() {
            None
        } else {
            Some(legacy_encoding(label).ok_or_else(|| format!("unknown encoding {label}"))?)
        };
        *selected = enc;
        Ok(())
    }

    /// The two file inputs with their content identity, or `None` when a side
    /// is pasted text or a Git object, or in two folders. Only file inputs can be saved (C-08).
    pub fn file_inputs(
        &self,
    ) -> Option<(
        diffy_storage::sessions::SavedInput,
        diffy_storage::sessions::SavedInput,
    )> {
        if self.folder_path.is_some() {
            return None;
        }
        let input = |s: &Snapshot| match s.source() {
            Source::File(path) => Some(diffy_storage::sessions::SavedInput {
                source: path.clone(),
                content_id: s.id().to_hex(),
            }),
            _ => None,
        };
        Some((input(&self.left)?, input(&self.right)?))
    }

    /// The legacy encoding chosen for each side, as the label that
    /// `set_encoding` takes. An empty string is the automatic decoding.
    /// The newer version is on the left.
    pub fn is_swapped(&self) -> bool {
        self.swapped
    }

    pub fn encoding_labels(&self) -> (String, String) {
        let label = |e: Option<&'static Encoding>| {
            e.map_or_else(String::new, |e| e.name().to_ascii_lowercase())
        };
        (label(self.left_encoding), label(self.right_encoding))
    }

    /// Swap the sides. The sources and the encodings go with their inputs.
    pub fn swap(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
        std::mem::swap(&mut self.left_encoding, &mut self.right_encoding);
        self.swapped = !self.swapped;
    }

    /// The comparison. The text is decoded for the view and the canonical
    /// diff runs on the decoded text, so the hunks match the shown lines.
    pub fn comparison(&self) -> Result<Comparison, String> {
        let (base, left) = decode_side(&self.left, self.left_encoding)?;
        let (head, right) = decode_side(&self.right, self.right_encoding)?;
        let (mut notice, mut images) = (self.notice.clone(), None);
        if notice.is_none() && self.is_binary(&base, &head) {
            images = images_of([&self.left, &self.right]);
            notice = Some(self.binary_notice(images.is_some()));
        }
        let (base, head) = if notice.is_some() {
            (String::new(), String::new())
        } else {
            (base, head)
        };
        let mut comparison = compare_view(
            CompareInput { base, head },
            ViewOptions {
                whitespace: self.whitespace,
                ignore_cr: self.ignore_cr,
                ignore_blank_lines: self.ignore_blank_lines,
            },
        )?;
        comparison.sides = vec![left, right];
        comparison.notice = notice;
        comparison.images = images;
        comparison.swapped = self.swapped;
        comparison.path = self.repo_path().or(self.folder_path()).map(str::to_owned);
        Ok(comparison)
    }

    /// Whether a side is a file that is not text: it starts as only an image does, or
    /// it has a NUL after the decoding, in the sense of `equal_in_view`. A file in an old encoding stays a text,
    /// because the person can select its encoding. A pasted text is always a text.
    fn is_binary(&self, base: &str, head: &str) -> bool {
        let binary = |side: &Snapshot, text: &str| {
            !matches!(side.source(), Source::Text(_))
                && (text.contains('\0') || image_of(side).is_some_and(|i| i.is_never_text()))
        };
        binary(&self.left, base) || binary(&self.right, head)
    }

    /// What a binary file shows in place of a text.
    fn binary_notice(&self, image: bool) -> String {
        let notice = if image {
            "This is an image."
        } else {
            "This is a binary file, so it has no text to show."
        };
        // Two files have bytes to compare. The text of a side is not the bytes of a
        // file: a symbolic link shows its target, and a missing side its path.
        let no_file =
            |side: &Snapshot| matches!(side.source(), Source::Text(_)) || side.raw().is_empty();
        if no_file(&self.left) || no_file(&self.right) {
            return notice.to_owned();
        }
        let same = self.left.raw() == self.right.raw();
        let what = if same { "equal" } else { "different" };
        format!("{notice} The bytes of the two files are {what}.")
    }
}

fn decode_side(
    snapshot: &Snapshot,
    selected: Option<&'static Encoding>,
) -> Result<(String, SideInfo), String> {
    match snapshot.source() {
        Source::Text(label) => Ok((
            std::str::from_utf8(snapshot.raw())
                .map_err(|e| format!("invalid UTF-8 in pasted text: {e}"))?
                .to_owned(),
            SideInfo {
                label: label.clone(),
                encoding: Detected::Utf8.label().into(),
                encoding_override: None,
                first_error: None,
            },
        )),
        Source::File(label) | Source::GitObject(label) => {
            let decoded = decode(snapshot.raw(), selected);
            Ok((
                decoded.text,
                SideInfo {
                    label: label.clone(),
                    encoding: decoded.encoding.label().into(),
                    encoding_override: Some(
                        selected.map_or_else(String::new, |encoding| {
                            encoding.name().to_ascii_lowercase()
                        }),
                    ),
                    first_error: decoded.first_error,
                },
            ))
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

/// The open comparison, owned by Rust.
#[derive(Default)]
pub struct Open(pub Mutex<Option<Session>>);

/// The count of the opens of a repository file. A file that the person selects
/// while another file opens replaces that open (#509): the older open still
/// computes to its end, because a canonical diff is not stopped partway (Q92),
/// but it stores nothing. At most `FILE_OPEN_PLACES` opens compute at once
/// (bounded concurrency, spec section "Large input strategy"): a replaced open
/// that waits for a place stops without work.
#[derive(Default)]
pub struct FileOpens {
    count: AtomicU64,
    computing: Mutex<usize>,
    freed: std::sync::Condvar,
}

/// One replaced open and the newest open can compute at once.
const FILE_OPEN_PLACES: usize = 2;

/// A place to compute an open. Its drop frees the place, also after an error.
pub(crate) struct FileOpenPlace<'a>(&'a FileOpens);

impl Drop for FileOpenPlace<'_> {
    fn drop(&mut self) {
        let mut computing = self
            .0
            .computing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *computing -= 1;
        self.0.freed.notify_all();
    }
}

impl FileOpens {
    /// Start an open, and give its place in the order of the opens.
    pub(crate) fn start(&self) -> u64 {
        self.count.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// True when an open started after the open at place `mine`.
    pub(crate) fn superseded(&self, mine: u64) -> bool {
        self.count.load(Ordering::SeqCst) != mine
    }

    /// Wait for a place to compute, or `None` when `superseded` becomes true
    /// first. The wait checks again every 50 ms, because a tab switch tells
    /// no one.
    pub(crate) fn slot(&self, superseded: impl Fn() -> bool) -> Option<FileOpenPlace<'_>> {
        let mut computing = self
            .computing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if superseded() {
                return None;
            }
            if *computing < FILE_OPEN_PLACES {
                *computing += 1;
                return Some(FileOpenPlace(self));
            }
            computing = self
                .freed
                .wait_timeout(computing, std::time::Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}

pub(crate) fn with_session<T>(
    state: &Open,
    f: impl FnOnce(&mut Session) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    guard.as_mut().map(f).transpose()
}

/// Change the open session under its lock, then compute from a copy after the
/// lock is released (#475). A copy is cheap: the snapshots share their bytes.
/// So a long comparison does not make the other commands of the session wait.
/// `None` when no comparison is open. A failed change computes nothing.
pub(crate) fn change_and_compute<T>(
    state: &Open,
    change: impl FnOnce(&mut Session) -> Result<(), String>,
    compute: impl FnOnce(&Session) -> Result<T, String>,
) -> Result<Option<T>, String> {
    let copy = with_session(state, |s| {
        change(s)?;
        Ok(s.clone())
    })?;
    copy.as_ref().map(compute).transpose()
}

/// Run the work of a command on a worker thread (#475). A sync command runs on
/// the main thread, so a long comparison there freezes the window.
pub(crate) async fn off_main_thread<T: Send + 'static>(
    app: tauri::AppHandle,
    work: impl FnOnce(&tauri::AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let result = tauri::async_runtime::spawn_blocking(move || work(&app))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
    log_failure(&result);
    result
}

/// Log an operation that failed (H-01). A comparison that a newer one replaced
/// did not fail, so it is not logged. The error text names a path or a
/// reason, never file content.
pub(crate) fn log_failure<T>(result: &Result<T, String>) {
    if let Err(e) = result
        && e != SUPERSEDED
    {
        tracing::error!("an operation failed: {e}");
    }
}

/// The comparison of the open session after `change`, off the main thread and
/// outside the lock of the session.
async fn change_open(
    app: tauri::AppHandle,
    change: impl FnOnce(&mut Session) -> Result<(), String> + Send + 'static,
) -> Result<Option<Comparison>, String> {
    off_main_thread(app, |app| {
        use tauri::Manager;
        change_and_compute(&app.state::<Open>(), change, Session::comparison)
    })
    .await
}

#[tauri::command]
pub async fn current_comparison(app: tauri::AppHandle) -> Result<Option<Comparison>, String> {
    off_main_thread(app, |app| {
        use tauri::Manager;
        let open = change_and_compute(&app.state::<Open>(), |_| Ok(()), Session::comparison)?;
        Ok(open.or_else(|| crate::folders::nothing_selected(app)))
    })
    .await
}

/// Read the files of an open pair again, for a person who changed a file that did not
/// compare. A repository and two folders are watched, so they do not need it, and a
/// pasted text has no file. When a file cannot be read, the pair stays as it is.
fn read_pair_again(open: &Open) -> Result<(), String> {
    let Some(before) = with_session(open, |s| Ok(s.clone()))? else {
        return Ok(());
    };
    if !before.is_file_pair() || before.repo_path.is_some() || before.folder_path.is_some() {
        return Ok(());
    }
    let (left, right) = before.labels();
    let left = crate::files::read_named(left.as_ref())?;
    let right = crate::files::read_named(right.as_ref())?;
    with_session(open, |s| {
        // Another input can have opened during the read.
        if s.same_inputs(&before) {
            s.left = left;
            s.right = right;
        }
        Ok(())
    })?;
    Ok(())
}

#[tauri::command]
pub async fn read_again(app: tauri::AppHandle) -> Result<(), String> {
    off_main_thread(app, |app| {
        use tauri::Manager;
        read_pair_again(&app.state::<Open>())
    })
    .await
}

#[tauri::command]
pub async fn select_encoding(
    app: tauri::AppHandle,
    side: Side,
    label: String,
) -> Result<Option<Comparison>, String> {
    change_open(app, move |s| s.set_encoding(side, &label)).await
}

#[tauri::command]
pub async fn select_whitespace(
    app: tauri::AppHandle,
    mode: String,
) -> Result<Option<Comparison>, String> {
    let mode = parse_whitespace(&mode)?;
    crate::folders::change_view(&app, |v| v.whitespace = mode);
    change_open(app, move |s| {
        s.set_whitespace(mode);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn select_ignore_cr(
    app: tauri::AppHandle,
    ignore: bool,
) -> Result<Option<Comparison>, String> {
    crate::folders::change_view(&app, |v| v.ignore_cr = ignore);
    change_open(app, move |s| {
        s.set_ignore_cr(ignore);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn select_ignore_blank_lines(
    app: tauri::AppHandle,
    ignore: bool,
) -> Result<Option<Comparison>, String> {
    crate::folders::change_view(&app, |v| v.ignore_blank_lines = ignore);
    change_open(app, move |s| {
        s.set_ignore_blank_lines(ignore);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn swap_sides(app: tauri::AppHandle) -> Result<Option<Comparison>, String> {
    let swapped = crate::folders::swap(&app)? || crate::revisions::swap(&app)?;
    change_open(app, move |s| {
        if !swapped {
            s.swap();
        }
        Ok(())
    })
    .await
}

/// The repository of a `diffy <repo-path>` start. Rust owns it. The frontend
/// names a file only by its path inside the repository, and Rust checks it.
pub struct RepoState {
    /// A process-local identity that distinguishes reviews with overlapping finding IDs.
    pub review_key: u64,
    /// The path to reopen. A gix repository is not `Send`, so each command
    /// opens it again, isolated.
    pub root: std::path::PathBuf,
    /// What `HEAD` of the folder is on, as `revisions::branch_of` gives it.
    pub branch: Option<String>,
    pub files: Vec<ChangedFile>,
    /// The database of the review state. `None` until the app sets it.
    pub db: Option<std::path::PathBuf>,
    /// `Some` when the repository does not show the worktree against `HEAD`.
    pub revisions: Option<Revisions>,
    /// The old path of each renamed file, by its new path.
    pub renamed_from: std::collections::HashMap<String, String>,
    /// How the page names and orders the two sides.
    pub sides: crate::revisions::Sides,
    /// What the page shows of the review, for the live refresh.
    pub told: crate::review::Told,
    /// What the line counts of the page are from, for the live refresh.
    pub counted: crate::line_counts::Counted,
}

/// What the newer side is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// The full id of a commit.
    Commit(String),
    /// Another worktree of the repository. It is live, as the one of the newer side.
    Folder {
        before: std::path::PathBuf,
        /// The worktree of the newer side. Diffy can have a subfolder of it open.
        after: std::path::PathBuf,
        /// The Git folder that the two share. Another repository can take the place of a
        /// worktree that is gone.
        common: std::path::PathBuf,
    },
}

/// As the saved reviews and sessions name it.
impl std::fmt::Display for Base {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Commit(id) => f.write_str(id),
            Self::Folder { before, .. } => write!(f, "{}", before.display()),
        }
    }
}

/// A commit or a worktree that is compared with a commit (R-01) or with the worktree of
/// the repository. The ids are the full ids that the names had when the comparison
/// opened, so a branch that moves later does not change what is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revisions {
    pub base: Base,
    /// `None` for the worktree.
    pub head: Option<String>,
}

/// The changed files of a repository and the old path of each renamed one.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Scan {
    pub files: Vec<ChangedFile>,
    pub renamed_from: std::collections::HashMap<String, String>,
}

pub(crate) fn generated_attributes(
    repo: &Repo,
    paths: &[String],
) -> std::collections::HashMap<String, Option<bool>> {
    repo.linguist_generated(paths).unwrap_or_else(|e| {
        tracing::warn!("the attributes are not used: {e}");
        std::collections::HashMap::new()
    })
}

/// The full id of the commit that a person typed a name for.
fn commit_of(repo: &Repo, name: &str) -> Result<String, String> {
    let name = name.trim();
    repo.resolve_commit(name).map_err(|e| match e {
        diffy_git::GitError::UnknownRevision(_) => format!("No single commit matches {name}"),
        e => format!("{name}: {e}"),
    })
}

/// The changed files between two commits, with exact renames only (Q67). Without `head`,
/// the branch has no commit yet.
pub(crate) fn scan_commits(repo: &Repo, base: &str, head: Option<&str>) -> Result<Scan, String> {
    let changes = match head {
        Some(head) => repo.changes(base, head),
        None => repo.changes_to_unborn(base),
    }
    .map_err(|e| e.to_string())?;
    let paths: Vec<String> = changes.iter().map(|c| c.path.clone()).collect();
    let attributes = generated_attributes(repo, &paths);
    let mut scan = Scan::default();
    for c in changes {
        let status = match c.kind {
            diffy_git::ChangeKind::Added => Status::Added,
            diffy_git::ChangeKind::Deleted => Status::Deleted,
            diffy_git::ChangeKind::Modified => Status::Modified,
            diffy_git::ChangeKind::Renamed { from } => {
                scan.renamed_from.insert(c.path.clone(), from);
                Status::Renamed
            }
        };
        scan.files.push(ChangedFile {
            generated_attribute: attributes.get(&c.path).copied().flatten(),
            path: c.path,
            status,
            reviewed: false,
        });
    }
    Ok(scan)
}

/// The changed files between the commit `base` and the worktree: the changes of the
/// commits since `base`, joined with the changes that are not committed. Only a path
/// that changed in two of the three steps (the commits, the index and the worktree) is
/// read, because the changes can cancel each other out. A rename is found only when it is exact and
/// neither of its two files changed after the commit.
pub(crate) fn scan_since(root: &std::path::Path, base: &str) -> Result<Scan, String> {
    let repo = Repo::discover(root).map_err(|e| e.to_string())?;
    let entries = repo.worktree_status_by_path().map_err(|e| e.to_string())?;
    // Changed in the index and again in the worktree, and whether `HEAD` has the file.
    let mut twice: std::collections::BTreeMap<String, bool> = entries
        .iter()
        .filter(|e| e.staged.is_some() && (e.unstaged.is_some() || e.untracked))
        .map(|e| (e.path.clone(), e.staged != Some(WorktreeKind::Added)))
        .collect();
    // Not in the index and not listed as untracked: an ignored file can be there.
    let gone: std::collections::BTreeSet<String> = entries
        .iter()
        .filter(|e| e.staged == Some(WorktreeKind::Deleted) && !e.untracked)
        .map(|e| e.path.clone())
        .collect();
    let uncommitted = worktree_files(&repo, entries);
    let head = repo.head_commit().map_err(|e| e.to_string())?;
    let Scan {
        files,
        mut renamed_from,
    } = scan_commits(&repo, base, head.as_deref())?;
    let mut all: std::collections::BTreeMap<String, ChangedFile> = uncommitted
        .into_iter()
        .map(|f| (f.path.clone(), f))
        .collect();
    let mut committed = Vec::new();
    for file in files {
        let from = match renamed_from.get(&file.path) {
            Some(from) if all.contains_key(from) || all.contains_key(&file.path) => from.clone(),
            _ => {
                committed.push(file);
                continue;
            }
        };
        renamed_from.remove(&file.path);
        // The attribute of the old path is not known: the built-in list decides.
        committed.push(ChangedFile {
            path: from,
            status: Status::Deleted,
            generated_attribute: None,
            reviewed: false,
        });
        committed.push(ChangedFile {
            status: Status::Added,
            ..file
        });
    }
    for file in committed {
        if !all.contains_key(&file.path) {
            all.insert(file.path.clone(), file);
            continue;
        }
        twice.remove(&file.path);
        // It stays one until the person resolves it, whatever the commits did.
        if all[&file.path].status == Status::Conflict {
            continue;
        }
        let was_there = file.status != Status::Added;
        let status = if gone.contains(&file.path) {
            was_there.then_some(Status::Deleted)
        } else {
            status_since(&repo, base, &file.path, was_there)
        };
        match status {
            Some(status) => {
                all.insert(file.path.clone(), ChangedFile { status, ..file });
            }
            None => {
                all.remove(&file.path);
            }
        }
    }
    // No commit since `base` changed these, so `base` has what `HEAD` has.
    for (path, was_there) in twice {
        if all.get(&path).is_some_and(|f| f.status == Status::Conflict) {
            continue;
        }
        match status_since(&repo, base, &path, was_there) {
            Some(status) => {
                if let Some(file) = all.get_mut(&path) {
                    file.status = status;
                }
            }
            None => {
                all.remove(&path);
            }
        }
    }
    Ok(Scan {
        files: all.into_values().collect(),
        renamed_from,
    })
}

/// What happened since `base` to a file that changed more than once. `None` when it is as
/// it was. What cannot be read counts as changed.
fn status_since(repo: &Repo, base: &str, path: &str, was_there: bool) -> Option<Status> {
    let limit = MAX_SIDE_BYTES as u64;
    let module = (
        repo.submodule_commit(base, path).ok().flatten(),
        repo.submodule_commit_now(path).ok().flatten(),
    );
    let now = repo.read_worktree_file_up_to(path, limit);
    let is_there = module.1.is_some() || !matches!(now, Ok(None));
    match (was_there, is_there) {
        (false, false) => None,
        (false, true) => Some(Status::Added),
        (true, false) => Some(Status::Deleted),
        (true, true) => {
            let same = if module.0.is_some() || module.1.is_some() {
                module.0 == module.1
            } else {
                match (repo.read_file_up_to(base, path, limit), now) {
                    (Ok(Some(old)), Ok(Some(new))) => {
                        old == new
                            || repo
                                .stored_form(path, &new, limit)
                                .is_ok_and(|new| old == new)
                            || (is_lfs(repo, path)
                                && repo.lfs_worktree_unchanged(path, &old).unwrap_or(false))
                    }
                    (Ok(Some(old)), Err(diffy_git::GitError::TooLarge(_))) => {
                        is_lfs(repo, path)
                            && repo.lfs_worktree_unchanged(path, &old).unwrap_or(false)
                    }
                    _ => false,
                }
            };
            // The same content can have another mode, such as an executable file.
            let same = same
                && (module.0.is_some() || !repo.mode_changed_since(base, path).unwrap_or(true));
            (!same).then_some(Status::Modified)
        }
    }
}

/// What `git diff` shows for a submodule.
fn submodule_line(id: &str) -> Vec<u8> {
    format!("Subproject commit {id}\n").into_bytes()
}

/// The content of a file, or the commit of a submodule, in a commit. Empty without one.
fn commit_side(repo: &Repo, rev: Option<&str>, path: &str, limit: u64) -> Result<Vec<u8>, String> {
    let Some(rev) = rev else {
        return Ok(Vec::new());
    };
    if let Some(id) = repo.submodule_commit(rev, path).ok().flatten() {
        return Ok(submodule_line(&id));
    }
    repo.read_file_up_to(rev, path, limit)
        .map(Option::unwrap_or_default)
        .map_err(|e| e.to_string())
}

pub(crate) fn is_lfs(repo: &Repo, path: &str) -> bool {
    repo.filter_attribute(&[path.to_owned()])
        .is_ok_and(|f| f.get(path).and_then(|f| f.as_deref()) == Some("lfs"))
}

/// The changed files of the worktree of `root`, with the attribute that marks a
/// generated file (Q81). A repository whose attributes cannot be read lists its
/// files by the built-in list only.
pub(crate) fn scan_files(root: &std::path::Path) -> Result<Scan, String> {
    let repo = Repo::discover(root).map_err(|e| e.to_string())?;
    let entries = repo.worktree_status().map_err(|e| e.to_string())?;
    let renamed_from = entries
        .iter()
        .filter_map(|e| Some((e.path.clone(), e.renamed_from.clone()?)))
        .collect();
    Ok(Scan {
        files: worktree_files(&repo, entries),
        renamed_from,
    })
}

fn worktree_files(repo: &Repo, entries: Vec<diffy_git::WorktreeEntry>) -> Vec<ChangedFile> {
    let paths: Vec<String> = entries.iter().map(|e| e.path.clone()).collect();
    let attributes = generated_attributes(repo, &paths);
    let filters = repo.filter_attribute(&paths).unwrap_or_else(|e| {
        tracing::warn!("the filter attributes are not used: {e}");
        std::collections::HashMap::new()
    });
    entries
        .into_iter()
        // A file that Git stores with LFS is unchanged when the pointer of the
        // worktree file equals the stored pointer (Q63). Git reports it as
        // modified, because the worktree holds the content and not the pointer.
        .filter(|e| !lfs_file_is_unchanged(repo, &filters, e))
        .map(|e| {
            let kind = e.unstaged.or(e.staged);
            ChangedFile {
                generated_attribute: attributes.get(&e.path).copied().flatten(),
                path: e.path,
                status: if e.untracked {
                    Status::Added
                } else {
                    match kind {
                        Some(WorktreeKind::Added) => Status::Added,
                        Some(WorktreeKind::Deleted) => Status::Deleted,
                        Some(WorktreeKind::Renamed) => Status::Renamed,
                        Some(WorktreeKind::Conflict) => Status::Conflict,
                        // Also with an edit that is not staged.
                        _ if e.staged == Some(WorktreeKind::Added) => Status::Added,
                        _ if e.renamed_from.is_some() => Status::Renamed,
                        _ => Status::Modified,
                    }
                },
                reviewed: false,
            }
        })
        .collect()
}

/// Is this changed entry an LFS file whose content did not change (Q63)? Only a
/// tracked file that Git reports as modified can be: an added or a deleted file
/// is a change.
pub(crate) fn lfs_file_is_unchanged(
    repo: &Repo,
    filters: &std::collections::HashMap<String, Option<String>>,
    entry: &diffy_git::WorktreeEntry,
) -> bool {
    let is_lfs = filters.get(&entry.path).and_then(|f| f.as_deref()) == Some("lfs");
    if !is_lfs || entry.untracked || entry.staged.is_some() {
        return false;
    }
    if entry.unstaged != Some(WorktreeKind::Modified) {
        return false;
    }
    // A larger file is not a pointer, so it is not read.
    let limit = diffy_git::MAX_LFS_POINTER_BYTES;
    let Ok(Some(stored)) = repo.read_file_up_to("HEAD", &entry.path, limit) else {
        return false;
    };
    repo.lfs_worktree_unchanged(&entry.path, &stored)
        .unwrap_or(false)
}

/// The limitation of a file that a filter driver changes when Git reads it: the
/// content diff is not shown (Q63). `None` for a file without a filter. `base` is the
/// revision on the other side, if there is one, and the path that the file has there.
fn filter_limitation(repo: &Repo, base: Option<(&str, &str)>, path: &str) -> Option<String> {
    let filters = match repo.filter_attribute(&[path.to_owned()]) {
        Ok(filters) => filters,
        Err(e) => {
            tracing::warn!("the filter attribute of {path} is not used: {e}");
            return None;
        }
    };
    let name = filters.get(path)?.as_deref()?;
    if name == "lfs" {
        // A file that was committed before LFS tracking has a real blob in
        // `base`, so a content diff is still possible. An error means that it is
        // larger than a pointer or cannot be read: the open then says why.
        let stored = base.map_or(Ok(None), |(base, from)| {
            repo.read_file_up_to(base, from, diffy_git::MAX_LFS_POINTER_BYTES)
        });
        match stored {
            Ok(None) => {}
            Ok(Some(stored)) if diffy_git::is_lfs_pointer(&stored) => {}
            _ => return None,
        }
        Some(format!(
            "{path} is stored with Git LFS. Diffy compares the LFS pointer and shows no content diff."
        ))
    } else {
        Some(format!(
            "{path} has the filter driver {name}, which changes it when Git reads it. Diffy runs no filter and shows no content diff."
        ))
    }
}

/// The repositories of the two sides of a comparison.
pub struct Repos {
    pub after: Repo,
    /// The one of another worktree.
    pub before: Option<Repo>,
}

impl RepoState {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        static NEXT_REVIEW_KEY: AtomicU64 = AtomicU64::new(0);
        let root = path
            .canonicalize()
            .map_err(|e| format!("cannot resolve repository path {}: {e}", path.display()))?;
        let scan = scan_files(&root)?;
        Ok(Self {
            review_key: NEXT_REVIEW_KEY.fetch_add(1, Ordering::Relaxed),
            branch: crate::revisions::branch_of(&root),
            root,
            files: scan.files,
            db: None,
            revisions: None,
            renamed_from: scan.renamed_from,
            sides: crate::revisions::Sides::default(),
            told: crate::review::Told::default(),
            counted: crate::line_counts::Counted::default(),
        })
    }

    /// The comparison of two revisions of this repository: a new state with the
    /// same folder and database and its own review identity. The changed files
    /// come from the two trees, with exact renames only (Q67). It reads Git only.
    pub fn compare_revisions(&self, base: &str, head: &str) -> Result<Self, String> {
        let repo = Repo::discover(&self.root).map_err(|e| e.to_string())?;
        let (base, head) = (commit_of(&repo, base)?, commit_of(&repo, head)?);
        let scan = scan_commits(&repo, &base, Some(&head))?;
        Ok(self.with_revisions(Base::Commit(base), Some(head), scan))
    }

    /// The comparison of a commit with the worktree: the changes of the commits since
    /// then and the ones that are not committed.
    pub fn compare_since(&self, base: &str) -> Result<Self, String> {
        let repo = Repo::discover(&self.root).map_err(|e| e.to_string())?;
        let base = commit_of(&repo, base)?;
        let scan = scan_since(&self.root, &base)?;
        Ok(self.with_revisions(Base::Commit(base), None, scan))
    }

    /// The comparison of another worktree of the repository with the one of this state.
    pub fn compare_folder(&self, before: &std::path::Path) -> Result<Self, String> {
        let other = Repo::discover(before).map_err(|e| e.to_string())?;
        let own = Repo::discover(&self.root).map_err(|e| e.to_string())?;
        let root = |repo: &Repo, folder: &std::path::Path| {
            crate::copies::root_of(repo).unwrap_or_else(|| folder.to_owned())
        };
        let (before, after) = (root(&other, before), root(&own, &self.root));
        if before == after {
            return Err("a worktree is not compared with itself".to_owned());
        }
        let scan = crate::copies::scan(crate::copies::open_pair(&before, &after)?)?;
        let common = crate::copies::common_dir(&own).ok_or("the Git folder cannot be read")?;
        let base = Base::Folder {
            before,
            after,
            common,
        };
        Ok(self.with_revisions(base, None, scan))
    }

    fn with_revisions(&self, base: Base, head: Option<String>, scan: Scan) -> Self {
        static NEXT_REVIEW_KEY: AtomicU64 = AtomicU64::new(1 << 32);
        Self {
            review_key: NEXT_REVIEW_KEY.fetch_add(1, Ordering::Relaxed),
            root: self.root.clone(),
            branch: self.branch.clone(),
            files: scan.files,
            db: self.db.clone(),
            revisions: Some(Revisions { base, head }),
            renamed_from: scan.renamed_from,
            sides: crate::revisions::Sides::default(),
            told: crate::review::Told::default(),
            counted: crate::line_counts::Counted::default(),
        }
    }

    /// Apply the renames that the similarity search found (Q67): the added file
    /// becomes a renamed file that remembers its old path, and the deleted file
    /// leaves the list. It returns whether the list changed. Only a comparison of
    /// two revisions has renames to apply.
    pub fn apply_renames(&mut self, renames: &[(String, String)]) -> bool {
        if self.revisions.is_none() {
            return false;
        }
        let mut changed = false;
        for (from, to) in renames {
            let is =
                |f: &ChangedFile, path: &str, status: Status| f.path == path && f.status == status;
            // Both files must still be in the list as they were found.
            if !self.files.iter().any(|f| is(f, from, Status::Deleted))
                || !self.files.iter().any(|f| is(f, to, Status::Added))
            {
                continue;
            }
            self.files.retain(|f| !is(f, from, Status::Deleted));
            if let Some(file) = self.files.iter_mut().find(|f| is(f, to, Status::Added)) {
                file.status = Status::Renamed;
            }
            self.renamed_from.insert(to.clone(), from.clone());
            changed = true;
        }
        changed
    }

    /// The worktree comparison of this repository again, with the same folder and
    /// database.
    pub fn back_to_worktree(&self) -> Result<Self, String> {
        let mut state = Self::open(&self.root)?;
        state.db = self.db.clone();
        Ok(state)
    }

    /// The newer one of two commits that are compared. `None` when the worktree shows:
    /// two commits never change, and the worktree does.
    pub fn frozen_head(&self) -> Option<&str> {
        self.revisions.as_ref()?.head.as_deref()
    }

    /// The other worktree, when two are compared.
    pub fn before_folder(&self) -> Option<&std::path::Path> {
        self.two_folders().map(|[before, _]| before)
    }

    /// The worktrees of the older and the newer side, when two are compared.
    pub(crate) fn two_folders(&self) -> Option<[&std::path::Path; 2]> {
        match &self.revisions.as_ref()?.base {
            Base::Folder { before, after, .. } => Some([before, after]),
            Base::Commit(_) => None,
        }
    }

    /// Is this one of two worktrees that are compared still the one that it was? `Ok` for
    /// any folder without two of them.
    pub(crate) fn check_worktree(&self, folder: &std::path::Path) -> Result<(), String> {
        match self.revisions.as_ref().map(|r| &r.base) {
            Some(Base::Folder { common, .. }) => crate::copies::open_in(folder, common).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// The worktrees that are compared, the newer side first.
    pub fn folders(&self) -> impl Iterator<Item = &std::path::Path> {
        std::iter::once(self.review_root()).chain(self.before_folder())
    }

    /// The folder that reviews and sessions are saved with. Two worktrees are one pair,
    /// also when Diffy has a subfolder open. Each other comparison keeps the open folder.
    pub fn review_root(&self) -> &std::path::Path {
        self.two_folders().map_or(&*self.root, |[_, after]| after)
    }

    /// The repositories to read the two sides from, opened once for many files.
    pub fn repos(&self) -> Result<Repos, String> {
        Ok(match self.revisions.as_ref().map(|r| &r.base) {
            Some(Base::Folder {
                before,
                after,
                common,
            }) => Repos {
                after: crate::copies::open_in(after, common)?,
                before: Some(crate::copies::open_in(before, common)?),
            },
            _ => Repos {
                after: Repo::discover(&self.root).map_err(|e| e.to_string())?,
                before: None,
            },
        })
    }

    /// The path that a file has on the older side.
    pub(crate) fn path_before<'a>(&'a self, path: &'a str) -> &'a str {
        self.renamed_from.get(path).map_or(path, String::as_str)
    }

    fn is_added(&self, path: &str) -> bool {
        self.files
            .iter()
            .any(|f| f.path == path && f.status == Status::Added)
    }

    /// The file in the other worktree, and the line with its commit for a submodule.
    /// `None` when it does not exist there, or is ignored: that one is no part of it.
    fn read_before(
        &self,
        before: &Repo,
        path: &str,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, diffy_git::GitError> {
        let from = self.path_before(path);
        if self.is_added(path) || !before.lists(from)? {
            return Ok(None);
        }
        match before.submodule_commit_now(from).ok().flatten() {
            Some(id) => Ok(Some(submodule_line(&id))),
            None => before.read_worktree_file_up_to(from, limit),
        }
    }

    /// The bytes of a changed file on the head side: the file in the worktree, or
    /// the file in the head commit when two revisions are compared. A file that
    /// does not exist there has no bytes, and a submodule has the line with its commit.
    /// `None` when the file is too large to open: it is not read.
    pub fn current_bytes(&self, repo: &Repo, path: &str) -> Result<Option<Vec<u8>>, String> {
        let limit = MAX_SIDE_BYTES as u64;
        if let Some(id) = self.current_submodule(repo, path) {
            return Ok(Some(submodule_line(&id)));
        }
        match self.read_current(repo, path, limit) {
            Ok(bytes) => Ok(Some(bytes.unwrap_or_default())),
            Err(diffy_git::GitError::TooLarge(_)) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Git can list a path as deleted that is in the worktree: an ignored file took the
    /// place of the one that Git stored. Its content is not a part of the comparison.
    fn is_deleted(&self, path: &str) -> bool {
        self.files
            .iter()
            .any(|f| f.path == path && f.status == Status::Deleted)
    }

    /// With two worktrees, an ignored file is no part of its side. The list can be older
    /// than the rules.
    fn is_ignored_now(&self, repo: &Repo, path: &str) -> Result<bool, diffy_git::GitError> {
        Ok(self.two_folders().is_some() && !repo.lists(path)?)
    }

    /// The file on the head side, or `None` when it does not exist there.
    fn read_current(
        &self,
        repo: &Repo,
        path: &str,
        limit: u64,
    ) -> Result<Option<Vec<u8>>, diffy_git::GitError> {
        if self.is_deleted(path) || self.is_ignored_now(repo, path)? {
            return Ok(None);
        }
        match self.frozen_head() {
            Some(head) => repo.read_file_up_to(head, path, limit),
            None => repo.read_worktree_file_up_to(path, limit),
        }
    }

    fn current_submodule(&self, repo: &Repo, path: &str) -> Option<String> {
        if self.is_deleted(path) || self.is_ignored_now(repo, path).unwrap_or(true) {
            return None;
        }
        match self.frozen_head() {
            Some(head) => repo.submodule_commit(head, path),
            None => repo.submodule_commit_now(path),
        }
        .ok()
        .flatten()
    }

    /// What a review mark is for: the `current_bytes` of a file and what it is. With two
    /// worktrees, also the file of the other one, which can change too, and whether each is
    /// executable, because the list tells that. `None` when that one cannot be read. A missing file and a file with text have the identity that the
    /// saved marks have.
    pub fn identity(&self, repos: &Repos, path: &str, bytes: Vec<u8>) -> Option<ContentId> {
        let now = self.identity_now(&repos.after, path, bytes);
        let Some(before) = &repos.before else {
            return Some(now);
        };
        let from = self.path_before(path);
        let old = self.read_before(before, path, MAX_SIDE_BYTES as u64).ok()?;
        let kind: &[u8] = match &old {
            None => b"missing",
            Some(_) if before.submodule_commit_now(from).ok().flatten().is_some() => b"submodule",
            Some(_) if before.is_link(None, from).unwrap_or(false) => b"link",
            Some(_) => b"file",
        };
        let runs = [
            old.is_some() && before.is_executable(from).ok()?,
            !self.is_deleted(path) && repos.after.is_executable(path).ok()?,
        ];
        let old = [kind, b"\0", &old.unwrap_or_default()].concat();
        let id = |bytes| Snapshot::new(Source::File(path.to_owned()), bytes).id();
        let pair = format!("pair\0{runs:?}\0{}\0{}", id(old).to_hex(), now.to_hex());
        Some(id(pair.into_bytes()))
    }

    fn identity_now(&self, repo: &Repo, path: &str, bytes: Vec<u8>) -> ContentId {
        const KINDS: [&[u8]; 4] = [b"submodule\0", b"link\0", b"empty\0", b"file\0"];
        let [submodule, link, empty, file] = KINDS;
        let kind = if self.is_deleted(path) {
            b""
        } else if self.current_submodule(repo, path).is_some() {
            submodule
        } else if repo.is_link(self.frozen_head(), path).unwrap_or(false) {
            link
        } else if bytes.is_empty() {
            if matches!(self.read_current(repo, path, 0), Ok(None)) {
                b""
            } else {
                empty
            }
        } else if KINDS.iter().any(|kind| bytes.starts_with(kind)) {
            // No file can look like another kind.
            file
        } else {
            b""
        };
        Snapshot::new(Source::File(path.to_owned()), [kind, &bytes].concat()).id()
    }

    /// Read the changed files again. The review key and the database stay, so
    /// the review of the person carries on. It returns whether the list changed.
    #[cfg(test)]
    pub fn refresh(&mut self) -> Result<bool, String> {
        let scan = scan_files(&self.root)?;
        Ok(self.replace_files(scan))
    }

    /// Replace the changed files with a list that was read before. It returns
    /// whether the list changed.
    pub fn replace_files(&mut self, scan: Scan) -> bool {
        let changed = scan.files != self.files || scan.renamed_from != self.renamed_from;
        self.files = scan.files;
        self.renamed_from = scan.renamed_from;
        changed
    }

    /// The comparison of one changed file, in the order of the two sides.
    pub fn session_for(&self, path: &str) -> Result<Session, String> {
        self.listed(path)?;
        self.reread_session(path)
    }

    fn listed(&self, path: &str) -> Result<(), String> {
        if self.files.iter().any(|f| f.path == path) {
            Ok(())
        } else {
            Err(format!("{path} is not a changed file"))
        }
    }

    /// The same with another limit: a side that is larger is an error. The older
    /// version is always on the left.
    pub(crate) fn session_up_to(&self, path: &str, limit: u64) -> Result<Session, String> {
        self.listed(path)?;
        self.read_session(path, limit)
    }

    /// The same for the open file after a refresh, also when it has no change any more.
    pub(crate) fn reread_session(&self, path: &str) -> Result<Session, String> {
        let mut session = self.read_session(path, MAX_SIDE_BYTES as u64)?;
        if self.sides.flipped {
            session.swap();
        }
        Ok(session)
    }

    /// The file in the two worktrees. Both have it as it is on the disk, but with the line
    /// endings that Git stores.
    fn read_copies(
        &self,
        before: &Repo,
        after: &Repo,
        path: &str,
        limit: u64,
    ) -> Result<Session, String> {
        let error = |e: diffy_git::GitError| e.to_string();
        let from = self.path_before(path);
        let sides = |old: Vec<u8>, new: Vec<u8>| {
            Session::new(
                // The page tells the side of a repository by the name before the path.
                Snapshot::new(Source::GitObject(format!("worktree:{from}")), old),
                Snapshot::new(Source::File(path.to_owned()), new),
            )
            .with_repo_path(path)
        };
        let is_listed = self.listed(path).is_ok();
        // An ignored file is not read: it can be of any size.
        if !is_listed
            && !(before.lists(path).map_err(error)? && after.lists(path).map_err(error)?)
        {
            return Ok(sides(Vec::new(), Vec::new()));
        }
        let old = self.read_before(before, path, limit).map_err(error)?;
        let old = old.map(|old| before.stored_line_endings(from, old, limit));
        let new = match self.current_submodule(after, path) {
            Some(id) => Some(submodule_line(&id)),
            None => self
                .read_current(after, path, limit)
                .map_err(error)?
                .map(|new| after.stored_line_endings(path, new, limit)),
        };
        if is_listed {
            return Ok(sides(old.unwrap_or_default(), new.unwrap_or_default()));
        }
        // The file is the same on both sides, or on no side.
        let same = old.zip(new).map_or_else(Vec::new, |(old, _)| old);
        Ok(sides(same.clone(), same))
    }

    fn read_session(&self, path: &str, limit: u64) -> Result<Session, String> {
        let Repos {
            after: repo,
            before,
        } = self.repos()?;
        // A renamed file has its old path on the base side.
        let from = self.path_before(path);
        let short = crate::revisions::short;
        if let Some(before) = before {
            return self.read_copies(&before, &repo, path, limit);
        }
        let base_commit = match &self.revisions {
            Some(Revisions {
                base: Base::Commit(id),
                ..
            }) => Some(id.as_str()),
            _ => None,
        };
        if let Some(base_id) = base_commit
            && let Some(newer) = self.frozen_head()
        {
            // Two revisions: both sides come from the commits.
            let base = commit_side(&repo, Some(base_id), from, limit)?;
            let head = commit_side(&repo, Some(newer), path, limit)?;
            return Ok(Session::new(
                Snapshot::new(
                    diffy_comparison::Source::GitObject(format!("{}:{from}", short(base_id))),
                    base,
                ),
                Snapshot::new(
                    diffy_comparison::Source::GitObject(format!("{}:{path}", short(newer))),
                    head,
                ),
            )
            .with_repo_path(path));
        }
        let (base_rev, base_name) = match base_commit {
            Some(id) => (Some(id), short(id)),
            None => {
                // Before the first commit, every file is new.
                let head = repo.head_commit().map_err(|e| e.to_string())?;
                (head.map(|_| "HEAD"), "HEAD".to_owned())
            }
        };
        let base_label = diffy_comparison::Source::GitObject(format!("{base_name}:{from}"));
        if self.revisions.is_some() && self.listed(path).is_err() {
            // The file is as it was, or on no side. In the worktree can be an ignored
            // file that Git does not compare.
            let base = commit_side(&repo, base_rev, from, limit)?;
            return Ok(Session::new(
                Snapshot::new(base_label, base.clone()),
                Snapshot::new(diffy_comparison::Source::File(path.to_owned()), base),
            )
            .with_repo_path(path));
        }
        // A submodule is compared by its commit, as `git diff` shows it. A side
        // that is not a submodule keeps its own content: a submodule that was
        // replaced by a file, or a file by a submodule, shows both as they are.
        let old = base_rev.and_then(|rev| repo.submodule_commit(rev, from).ok().flatten());
        let new = self.current_submodule(&repo, path);
        if old.is_some() || new.is_some() {
            let base = commit_side(&repo, base_rev, from, limit)?;
            let head = match &new {
                Some(id) => submodule_line(id),
                None => self
                    .read_current(&repo, path, limit)
                    .map_err(|e| e.to_string())?
                    .unwrap_or_default(),
            };
            return Ok(Session::new(
                Snapshot::new(base_label, base),
                Snapshot::new(diffy_comparison::Source::File(path.to_owned()), head),
            )
            .with_repo_path(path));
        }
        if let Some(limitation) = filter_limitation(&repo, base_rev.map(|base| (base, from)), path)
        {
            return Err(limitation);
        }
        let base = commit_side(&repo, base_rev, from, limit)?;
        let head = self
            .read_current(&repo, path, limit)
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let head = repo.stored_line_endings(path, head, limit);
        Ok(Session::new(
            Snapshot::new(base_label, base),
            Snapshot::new(diffy_comparison::Source::File(path.to_owned()), head),
        )
        .with_repo_path(path))
    }
}

#[cfg(all(test, unix))]
mod repo_path_tests {
    use super::RepoState;
    use crate::testutil::git;
    use std::os::unix::fs::symlink;

    /// A sparse file takes no disk space. A file of any size must be refused before
    /// it fills the memory, on both sides and from the command line.
    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_read() {
        let d = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "one\n", "first");
        let large = |name: &str| {
            let path = d.path().join(name);
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(super::MAX_SIDE_BYTES as u64 + 1).unwrap();
            path
        };
        let path = large("committed.bin");
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "large"]);
        std::fs::write(&path, "small\n").unwrap();
        let path = large("new.bin");
        let state = RepoState::open(d.path()).unwrap();
        for name in ["committed.bin", "new.bin"] {
            let e = state.session_for(name).err().unwrap();
            assert!(e.contains("is larger than 67108864 bytes"), "{name}: {e}");
        }
        // A large file that was committed before LFS tracked it is no pointer.
        std::fs::write(d.path().join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        let state = RepoState::open(d.path()).unwrap();
        let e = state.session_for("committed.bin").err().unwrap();
        assert!(e.contains("is larger than 67108864 bytes"), "{e}");
        let e = crate::cli::read_snapshot(&path).unwrap_err().to_string();
        assert!(e.contains("is larger than 67108864 bytes"), "{e}");
    }

    #[test]
    fn repository_state_keeps_the_canonical_path_if_a_symlink_moves() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        git(&first, &["init", "-q", "-b", "main"]);
        git(&second, &["init", "-q", "-b", "main"]);

        let alias = temp.path().join("active");
        symlink(&first, &alias).unwrap();
        let state = RepoState::open(&alias).unwrap();

        std::fs::remove_file(&alias).unwrap();
        symlink(&second, &alias).unwrap();

        assert_eq!(state.root, first.canonicalize().unwrap());
        assert_ne!(state.root, alias.canonicalize().unwrap());
    }

    #[test]
    fn an_lfs_file_with_the_same_pointer_is_not_a_change_and_a_filter_file_has_no_diff() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(dir, &["init", "-q", "-b", "main"]);
        let content = vec![b'x'; 5000];
        std::fs::write(
            dir.join(".gitattributes"),
            "*.bin filter=lfs\n*.crypt filter=secret\n",
        )
        .unwrap();
        std::fs::write(dir.join("big.bin"), diffy_git::lfs_pointer(&content)).unwrap();
        std::fs::write(dir.join("kept.bin"), diffy_git::lfs_pointer(&content)).unwrap();
        std::fs::write(dir.join("s.crypt"), "one\n").unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "first"]);
        // big.bin is smudged to its content, kept.bin changes, the others change.
        std::fs::write(dir.join("big.bin"), &content).unwrap();
        std::fs::write(dir.join("kept.bin"), vec![b'y'; 5000]).unwrap();
        std::fs::write(dir.join("s.crypt"), "two\n").unwrap();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        let state = RepoState::open(dir).unwrap();
        let paths: Vec<&str> = state.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            ["a.txt", "kept.bin", "s.crypt"],
            "big.bin is unchanged"
        );
        // The changed LFS file and the filter file show a limitation, no diff.
        let lfs = state.session_for("kept.bin").err().unwrap();
        assert!(
            lfs.contains("Git LFS") && lfs.contains("no content diff"),
            "{lfs}"
        );
        let other = state.session_for("s.crypt").err().unwrap();
        assert!(other.contains("filter driver secret"), "{other}");
        // A file without a filter opens as before.
        assert!(state.session_for("a.txt").is_ok());
    }

    #[test]
    fn a_submodule_is_compared_by_its_commit_ids() {
        let temp = tempfile::tempdir().unwrap();
        let (inner, outer) = (temp.path().join("inner"), temp.path().join("outer"));
        std::fs::create_dir(&inner).unwrap();
        std::fs::create_dir(&outer).unwrap();
        git(&inner, &["init", "-q", "-b", "main"]);
        std::fs::write(inner.join("f"), "a\n").unwrap();
        git(&inner, &["add", "."]);
        git(&inner, &["commit", "-q", "-m", "i1"]);
        git(&outer, &["init", "-q", "-b", "main"]);
        git(
            &outer,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                inner.to_str().unwrap(),
                "sub",
            ],
        );
        git(&outer, &["commit", "-q", "-m", "s1"]);
        // The submodule moves to a new commit.
        std::fs::write(outer.join("sub/f"), "b\n").unwrap();
        git(&outer.join("sub"), &["commit", "-q", "-am", "i2"]);
        let state = RepoState::open(&outer).unwrap();
        assert_eq!(state.files.len(), 1);
        let session = state.session_for("sub").unwrap();
        let c = session.comparison().unwrap();
        assert!(c.base.starts_with("Subproject commit "), "{}", c.base);
        assert!(c.head.starts_with("Subproject commit "), "{}", c.head);
        assert_ne!(c.base, c.head);
        assert_eq!(c.hunks.len(), 1);

        // The move is committed: each comparison with the commit before it has it.
        git(&outer, &["commit", "-q", "-am", "s2"]);
        let clean = RepoState::open(&outer).unwrap();
        assert!(clean.files.is_empty());
        let compared = [
            clean.compare_since("HEAD~1").unwrap(),
            clean.compare_revisions("HEAD~1", "HEAD").unwrap(),
        ];
        let shown = |state: &RepoState| {
            let files: Vec<_> = state.files.iter().map(|f| (&*f.path, f.status)).collect();
            assert_eq!(files, [("sub", super::Status::Modified)]);
            let c = state.session_for("sub").unwrap().comparison().unwrap();
            (c.base, c.head)
        };
        for state in &compared {
            assert_eq!(shown(state), (c.base.clone(), c.head.clone()));
        }
        // A reviewed submodule needs a review again when it has another commit. Two
        // commits do not change.
        let marked = compared.map(|mut state| {
            state.db = Some(temp.path().join("review.db"));
            crate::review::mark_reviewed(&state, "sub").unwrap();
            state
        });
        let reviewed = |state: &RepoState| crate::review::reviewed_paths(state).unwrap().len();
        assert_eq!(marked.each_ref().map(reviewed), [1, 1]);
        std::fs::write(outer.join("sub/f"), "c\n").unwrap();
        git(&outer.join("sub"), &["commit", "-q", "-am", "i3"]);
        assert_eq!(marked.each_ref().map(reviewed), [0, 1]);
        git(&outer.join("sub"), &["checkout", "-q", "HEAD~1"]);
        assert_eq!(marked.each_ref().map(reviewed), [1, 1]);

        // A clone without its submodules has an empty folder in its place.
        std::fs::remove_dir_all(outer.join("sub")).unwrap();
        std::fs::create_dir(outer.join("sub")).unwrap();
        assert_eq!(
            shown(&clean.compare_since("HEAD~1").unwrap()),
            (c.base.clone(), c.head)
        );
        // There, the index says which commit it has.
        let stage = |id: &str| {
            let entry = format!("160000,{id},sub");
            git(&outer, &["update-index", "--cacheinfo", &entry]);
            clean.compare_since("HEAD~1").unwrap()
        };
        let other = "1".repeat(40);
        let line = format!("Subproject commit {other}\n");
        assert_eq!(shown(&stage(&other)), (c.base.clone(), line.clone()));
        let mut uncommitted = RepoState::open(&outer).unwrap();
        assert_eq!(shown(&uncommitted).1, line);
        uncommitted.db = Some(temp.path().join("uncommitted.db"));
        crate::review::mark_reviewed(&uncommitted, "sub").unwrap();
        assert_eq!(reviewed(&uncommitted), 1);
        stage(&"2".repeat(40));
        assert_eq!(reviewed(&uncommitted), 0);
        let first = git(&outer, &["rev-parse", "HEAD~1:sub"]);
        assert!(stage(&first).files.is_empty());

        // A submodule with another name and the same commit has no changed line.
        git(&outer, &["reset", "-q", "--hard"]);
        let entry = git(&outer, &["rev-parse", "HEAD:sub"]);
        git(&outer, &["rm", "-q", "--cached", "sub"]);
        let moved = format!("160000,{entry},moved");
        git(&outer, &["update-index", "--add", "--cacheinfo", &moved]);
        git(&outer, &["commit", "-q", "-m", "s3"]);
        std::fs::remove_dir(outer.join("sub")).unwrap();
        std::fs::create_dir(outer.join("moved")).unwrap();
        for state in [
            clean.compare_since("HEAD~1").unwrap(),
            clean.compare_revisions("HEAD~1", "HEAD").unwrap(),
        ] {
            let files: Vec<_> = state.files.iter().map(|f| (&*f.path, f.status)).collect();
            assert_eq!(files, [("moved", super::Status::Renamed)]);
            let c = state.session_for("moved").unwrap().comparison().unwrap();
            assert_eq!(c.base, format!("Subproject commit {entry}\n"));
            assert_eq!(c.base, c.head);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_change_of_the_mode_alone_is_a_change_since_a_commit() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("run"), "one\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c1"]);
        std::fs::write(p.join("run"), "two\n").unwrap();
        let mode = |bits| {
            std::fs::set_permissions(p.join("run"), std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(0o755);
        git(p, &["commit", "-q", "-am", "c2"]);
        std::fs::write(p.join("run"), "one\n").unwrap();
        let count = || {
            let state = RepoState::open(p).unwrap();
            state.compare_since("HEAD~1").unwrap().files.len()
        };
        assert_eq!(count(), 1);
        mode(0o644);
        assert_eq!(count(), 0);
    }

    /// Git stores the text of a link and never what is behind it.
    #[cfg(unix)]
    #[test]
    fn a_link_is_compared_by_its_text() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), "secret\n").unwrap();
        let p = d.path();
        let link = |to: &std::path::Path| {
            let _ = std::fs::remove_file(p.join("link"));
            symlink(to, p.join("link")).unwrap();
        };
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("a"), "content of a\n").unwrap();
        link("a".as_ref());
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "c1"]);
        link("b".as_ref());
        git(p, &["commit", "-q", "-am", "c2"]);

        // The link is as it was in the first commit, so only `HEAD` is different.
        link("a".as_ref());
        let now = RepoState::open(p).unwrap();
        let sides = |state: &RepoState| {
            let c = state.session_for("link").unwrap().comparison().unwrap();
            (c.base, c.head)
        };
        assert_eq!(sides(&now), ("b".to_owned(), "a".to_owned()));
        assert!(now.compare_since("HEAD~1").unwrap().files.is_empty());

        // A link out of the worktree shows where it leads, and nothing of that file.
        let secret = outside.path().join("secret");
        link(&secret);
        let text = secret.to_str().unwrap().to_owned();
        let since = now.compare_since("HEAD~1").unwrap();
        assert_eq!(sides(&since), ("a".to_owned(), text.clone()));
        assert_eq!(sides(&now).1, text);

        // A file with the text of a link is not the link that was reviewed, and the other
        // way round, in the worktree and between commits.
        let mut now = now;
        now.db = Some(outside.path().join("review.db"));
        let reviewed =
            |state: &RepoState| !crate::review::reviewed_paths(state).unwrap().is_empty();
        let report = |state: &RepoState| crate::review::overview_of(state).unwrap().files_reviewed;
        let plain = || {
            std::fs::remove_file(p.join("link")).unwrap();
            std::fs::write(p.join("link"), "target").unwrap();
        };
        plain();
        crate::review::mark_reviewed(&now, "link").unwrap();
        assert_eq!((reviewed(&now), report(&now)), (true, 1));
        link("target".as_ref());
        assert_eq!((reviewed(&now), report(&now)), (false, 0));
        crate::review::mark_reviewed(&now, "link").unwrap();
        assert_eq!((reviewed(&now), report(&now)), (true, 1));
        plain();
        assert!(!reviewed(&now));
        // Also not a file that has the identity of the link as its text.
        std::fs::write(p.join("link"), "link\0target").unwrap();
        assert!(!reviewed(&now));
    }

    /// Git does not list an ignored file, so the file that it stored is deleted.
    #[test]
    fn an_ignored_file_in_the_place_of_a_deleted_one_is_not_shown() {
        let d = tempfile::tempdir().unwrap();
        let db = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "stored\n", "first");
        let file = d.path().join("a.txt");
        let check = |mut state: RepoState| {
            state.db = Some(db.path().join("review.db"));
            let a = state.files.iter().find(|f| f.path == "a.txt").unwrap();
            assert_eq!(a.status, super::Status::Deleted);
            let c = state.session_for("a.txt").unwrap().comparison().unwrap();
            assert_eq!((&*c.base, &*c.head), ("stored\n", ""));
            crate::review::mark_reviewed(&state, "a.txt").unwrap();
            std::fs::write(&file, "another secret\n").unwrap();
            assert!(
                crate::review::reviewed_paths(&state)
                    .unwrap()
                    .contains("a.txt")
            );
            assert_eq!(
                crate::review::overview_of(&state).unwrap().files_reviewed,
                1
            );
        };
        std::fs::write(d.path().join(".gitignore"), "a.txt\n").unwrap();
        git(d.path(), &["rm", "-q", "--cached", "a.txt"]);
        std::fs::write(&file, "secret\n").unwrap();
        check(RepoState::open(d.path()).unwrap());
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "second"]);
        let now = RepoState::open(d.path()).unwrap();
        check(now.compare_since("HEAD~1").unwrap());

        // The same when a commit changed the file first and the index deletes it.
        git(d.path(), &["reset", "-q", "--hard", "HEAD~1"]);
        std::fs::write(&file, "changed\n").unwrap();
        git(d.path(), &["commit", "-q", "-am", "changed"]);
        std::fs::write(d.path().join(".gitignore"), "a.txt\n").unwrap();
        git(d.path(), &["rm", "-q", "--cached", "a.txt"]);
        let now = RepoState::open(d.path()).unwrap();
        check(now.compare_since("HEAD~1").unwrap());
    }

    #[test]
    fn another_line_ending_alone_is_no_change_since_a_commit() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        git(p, &["config", "core.autocrlf", "true"]);
        let commit = |text: &str, message: &str| {
            std::fs::write(p.join("a.txt"), text).unwrap();
            git(p, &["add", "."]);
            git(p, &["commit", "-q", "-m", message]);
        };
        commit("one\n", "first");
        commit("two\n", "second");
        let since = |text: &str| {
            std::fs::write(p.join("a.txt"), text).unwrap();
            let state = RepoState::open(p).unwrap();
            state.compare_since("HEAD~1").unwrap().files.len()
        };
        assert_eq!(since("one\r\n"), 0);
        assert_eq!(since("one\n"), 0);
        assert_eq!(since("one\r\nmore\r\n"), 1);
        // Without the setting, the line ending is content.
        git(p, &["config", "core.autocrlf", "false"]);
        assert_eq!(since("one\r\n"), 1);
    }

    #[test]
    fn a_file_outside_a_sparse_checkout_has_the_content_of_the_index() {
        let d = tempfile::tempdir().unwrap();
        let db = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        for folder in ["in", "out"] {
            std::fs::create_dir(p.join(folder)).unwrap();
            std::fs::write(p.join(folder).join("a.txt"), "one\n").unwrap();
        }
        symlink("one", p.join("out/link")).unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "first"]);
        std::fs::write(p.join("out/a.txt"), "two\n").unwrap();
        std::fs::remove_file(p.join("out/link")).unwrap();
        symlink("two", p.join("out/link")).unwrap();
        git(p, &["commit", "-q", "-am", "second"]);
        git(p, &["sparse-checkout", "set", "in"]);
        assert!(!p.join("out").exists());

        let now = RepoState::open(p).unwrap();
        assert!(now.files.is_empty());
        let mut since = now.compare_since("HEAD~1").unwrap();
        since.db = Some(db.path().join("review.db"));
        let sides = |path: &str| {
            let c = since.session_for(path).unwrap().comparison().unwrap();
            (c.base, c.head)
        };
        assert_eq!(since.files.len(), 2);
        assert_eq!(sides("out/a.txt"), ("one\n".to_owned(), "two\n".to_owned()));
        assert_eq!(sides("out/link"), ("one".to_owned(), "two".to_owned()));
        // The mark stays when the files come back.
        for path in ["out/a.txt", "out/link"] {
            crate::review::mark_reviewed(&since, path).unwrap();
        }
        git(p, &["sparse-checkout", "disable"]);
        assert!(p.join("out/a.txt").exists());
        assert_eq!(crate::review::reviewed_paths(&since).unwrap().len(), 2);
    }

    #[test]
    fn a_file_opens_before_the_first_commit() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        git(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "new\n").unwrap();
        std::fs::write(p.join("staged.txt"), "staged\n").unwrap();
        std::fs::write(p.join("large.bin"), "large\n").unwrap();
        std::fs::write(p.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        git(p, &["add", "staged.txt"]);
        let state = RepoState::open(p).unwrap();
        for (path, text) in [("a.txt", "new\n"), ("staged.txt", "staged\n")] {
            let c = state.session_for(path).unwrap().comparison().unwrap();
            assert_eq!((&*c.base, &*c.head), ("", text));
        }
        let limitation = state.session_for("large.bin").err().unwrap();
        assert!(limitation.contains("Git LFS"), "{limitation}");
    }

    #[test]
    fn a_deleted_file_is_not_the_empty_file_that_was_reviewed() {
        let d = tempfile::tempdir().unwrap();
        let db = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "one\n", "first");
        let file = d.path().join("a.txt");
        let now = || {
            let mut state = RepoState::open(d.path()).unwrap();
            state.db = Some(db.path().join("review.db"));
            state
        };
        let reviewed = |state: &RepoState| {
            let listed = crate::review::reviewed_paths(state).unwrap().len();
            let reported = crate::review::overview_of(state).unwrap().files_reviewed;
            assert_eq!(listed, reported);
            listed
        };
        std::fs::write(&file, "").unwrap();
        crate::review::mark_reviewed(&now(), "a.txt").unwrap();
        assert_eq!(reviewed(&now()), 1);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(reviewed(&now()), 0);
        crate::review::mark_reviewed(&now(), "a.txt").unwrap();
        assert_eq!(reviewed(&now()), 1);
        std::fs::write(&file, "").unwrap();
        assert_eq!(reviewed(&now()), 0);
    }

    #[test]
    fn a_folder_and_a_file_can_replace_each_other() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        let item = p.join("item");
        let commit = |message: &str| {
            git(p, &["add", "-A"]);
            git(p, &["commit", "-q", "--allow-empty", "-m", message]);
        };
        let folder = || {
            let _ = std::fs::remove_file(&item);
            std::fs::create_dir(&item).unwrap();
            std::fs::write(item.join("file.txt"), "inside\n").unwrap();
        };
        let file = || {
            std::fs::remove_dir_all(&item).unwrap();
            std::fs::write(&item, "one\ntwo\nthree\n").unwrap();
        };
        let check = |state: &RepoState, added: (&str, &str), deleted: (&str, &str)| {
            let status = |path: &str| state.files.iter().find(|f| f.path == path).unwrap().status;
            let sides = |path: &str| {
                let c = state.session_for(path).unwrap().comparison().unwrap();
                assert!(c.notice.is_none());
                (c.base, c.head)
            };
            assert_eq!(state.files.len(), 2);
            assert_eq!(status(added.0), super::Status::Added);
            assert_eq!(status(deleted.0), super::Status::Deleted);
            assert_eq!(sides(added.0), (String::new(), added.1.to_owned()));
            assert_eq!(sides(deleted.0), (deleted.1.to_owned(), String::new()));
        };
        let (flat, nested) = (("item", "one\ntwo\nthree\n"), ("item/file.txt", "inside\n"));
        git(p, &["init", "-q", "-b", "main"]);
        folder();
        commit("folder");
        file();
        check(&RepoState::open(p).unwrap(), flat, nested);
        commit("file");
        let state = RepoState::open(p).unwrap();
        check(&state.compare_since("HEAD~1").unwrap(), flat, nested);
        check(
            &state.compare_revisions("HEAD~1", "HEAD").unwrap(),
            flat,
            nested,
        );
        folder();
        check(&RepoState::open(p).unwrap(), nested, flat);
        commit("folder again");
        check(&state.compare_since("HEAD~1").unwrap(), nested, flat);
        check(
            &state.compare_revisions("HEAD~1", "HEAD").unwrap(),
            nested,
            flat,
        );
    }

    #[test]
    fn a_submodule_replaced_by_a_file_shows_the_file() {
        let temp = tempfile::tempdir().unwrap();
        let (inner, outer) = (temp.path().join("inner"), temp.path().join("outer"));
        std::fs::create_dir(&inner).unwrap();
        std::fs::create_dir(&outer).unwrap();
        git(&inner, &["init", "-q", "-b", "main"]);
        std::fs::write(inner.join("f"), "a\n").unwrap();
        git(&inner, &["add", "."]);
        git(&inner, &["commit", "-q", "-m", "i1"]);
        git(&outer, &["init", "-q", "-b", "main"]);
        git(
            &outer,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                inner.to_str().unwrap(),
                "sub",
            ],
        );
        git(&outer, &["commit", "-q", "-m", "s1"]);
        // The submodule folder is replaced by a plain file of the same name.
        std::fs::remove_dir_all(outer.join("sub")).unwrap();
        std::fs::write(outer.join("sub"), "now a file\n").unwrap();
        let state = RepoState::open(&outer).unwrap();
        let session = state.session_for("sub").unwrap();
        let c = session.comparison().unwrap();
        assert!(c.base.starts_with("Subproject commit "), "{}", c.base);
        assert_eq!(c.head, "now a file\n");
    }

    #[test]
    fn a_file_with_an_unusual_name_and_a_binary_file_open_in_the_repository() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(dir, &["init", "-q", "-b", "main"]);
        let names = [
            "with space.txt",
            "ünï-çødé.txt",
            "-dash.txt",
            "dir ü/in side.txt",
        ];
        for name in names {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "one\n").unwrap();
        }
        let binary: Vec<u8> = (0..=255u8).collect();
        std::fs::write(dir.join("blob.bin"), &binary).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "first"]);
        for name in names {
            std::fs::write(dir.join(name), "two\n").unwrap();
        }
        let mut changed = binary.clone();
        changed[7] = 0xff;
        std::fs::write(dir.join("blob.bin"), &changed).unwrap();
        let state = RepoState::open(dir).unwrap();
        assert_eq!(state.files.len(), 5);
        for name in names {
            let c = state.session_for(name).unwrap().comparison().unwrap();
            assert_eq!(
                (c.base.as_str(), c.head.as_str()),
                ("one\n", "two\n"),
                "{name}"
            );
            assert_eq!(c.hunks.len(), 1, "{name}");
        }
        // A binary file has a notice, and its bytes never show as text.
        let c = state.session_for("blob.bin").unwrap().comparison().unwrap();
        let notice = "This is a binary file, so it has no text to show. The bytes of the two files are different.";
        assert_eq!(c.notice.as_deref(), Some(notice));
        assert_eq!((c.base + &c.head, c.hunks.len()), (String::new(), 0));
    }

    /// #645: two versions of an image come with their size and their bytes.
    #[test]
    fn a_pair_of_images_has_both_pictures() {
        use crate::ipc::{ImageDto, MAX_IMAGE_BYTES, Session};
        use diffy_comparison::{Snapshot, Source};
        let png = |width: u32, height: u32, length: usize| {
            let mut raw = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            raw.extend(width.to_be_bytes());
            raw.extend(height.to_be_bytes());
            raw.resize(length, 0);
            raw
        };
        let file = |raw: &[u8]| Snapshot::new(Source::GitObject("HEAD:a".into()), raw.to_vec());
        let compared = |left, right| Session::new(left, right).comparison().unwrap();

        let c = compared(file(&png(2, 3, 24)), file(&png(4, 5, 27)));
        let notice = "This is an image. The bytes of the two files are different.";
        assert_eq!(c.notice.as_deref(), Some(notice));
        assert_eq!((c.base + &c.head, c.hunks.len()), (String::new(), 0));
        let [base, head] = c.images.unwrap();
        let first = ImageDto {
            size: Some((2, 3)),
            bytes: 24,
            url: Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAAD".into()),
        };
        assert_eq!(base, Some(first));
        let head = head.unwrap();
        assert_eq!((head.size, head.bytes), (Some((4, 5)), 27));

        // A new image has one side.
        let c = compared(file(b""), file(&png(2, 3, 24)));
        assert_eq!(c.notice.as_deref(), Some("This is an image."));
        assert!(matches!(c.images, Some([None, Some(_)])));

        // An image that would fill the memory is named, and the page does not get it.
        for large in [png(8001, 8000, 24), png(2, 3, MAX_IMAGE_BYTES + 1)] {
            let [_, head] = compared(file(b""), file(&large)).images.unwrap();
            assert_eq!(head.unwrap().url, None);
        }
        let [_, head] = compared(file(b""), file(&png(8000, 8000, MAX_IMAGE_BYTES)))
            .images
            .unwrap();
        assert!(head.unwrap().url.is_some());

        // A damaged version does not hide the good one.
        let c = compared(file(&png(2, 3, 24)), file(&png(4, 5, 24)[..12]));
        let [base, head] = c.images.unwrap();
        assert!(base.unwrap().url.is_some());
        let head = head.unwrap();
        assert_eq!((head.size, head.bytes, head.url), (None, 12, None));

        let c = compared(
            file(b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0"),
            file(&png(2, 3, 24)),
        );
        let [base, head] = c.images.unwrap();
        assert_eq!(
            (base.unwrap().size, head.unwrap().size),
            (None, Some((2, 3)))
        );

        // An animation counts with all its frames: 16 of 8000 x 8000 pixels.
        let mut animated = png(8000, 8000, 33);
        for frames in 1..=16 {
            animated.extend(b"\0\0\0\0fcTL-sum");
            let [_, head] = compared(file(b""), file(&animated)).images.unwrap();
            assert_eq!(head.unwrap().url.is_some(), frames <= 15, "{frames}");
        }

        // An image is one without a NUL too, and only in a file.
        let jpeg = b"\xff\xd8\xff\xc0\x01\x0b\x08\x01\x14\x01\x1e\x03";
        let c = compared(file(jpeg), file(b""));
        assert_eq!(
            c.images.unwrap()[0].as_ref().unwrap().size,
            Some((286, 276))
        );
        let link = Snapshot::new(Source::Text("Symbolic link: a".into()), b"GIF89a".to_vec());
        let c = compared(file(jpeg), link);
        assert!(matches!(c.images, Some([Some(_), None])));
        assert_eq!(c.notice.as_deref(), Some("This is an image."));

        // A text that starts like an image stays text.
        let c = compared(
            file(b"GIF89a format, version one\n"),
            file(b"BMP is one too\n"),
        );
        assert_eq!(c.notice, None);

        // Nor does any other content hide the good version.
        for other in [&b"BM\x46\0\0\0\0\0"[..], b"\x89PN", b"text"] {
            for swapped in [false, true] {
                let mut session = Session::new(file(&png(2, 3, 24)), file(other));
                if swapped {
                    session.swap();
                }
                let mut images = session.comparison().unwrap().images.unwrap();
                if swapped {
                    images.reverse();
                }
                let [image, rest] = images.map(Option::unwrap);
                assert!(image.url.is_some());
                assert_eq!((rest.size, rest.bytes, rest.url), (None, other.len(), None));
            }
        }
    }

    #[test]
    fn a_pair_with_a_binary_side_has_a_notice() {
        use crate::ipc::Session;
        use diffy_comparison::{Snapshot, Source};
        let file = |raw: &[u8]| Snapshot::new(Source::File("f".into()), raw.to_vec());
        let pasted = |raw: &[u8]| Snapshot::new(Source::Text("Pasted".into()), raw.to_vec());
        let none = "This is a binary file, so it has no text to show.";
        let equal = format!("{none} The bytes of the two files are equal.");
        let different = format!("{none} The bytes of the two files are different.");
        for (left, right, expected) in [
            (file(b"\0a"), file(b"\0a"), Some(equal)),
            (file(b"\0a"), file(b"text"), Some(different.clone())),
            (file(b"text"), file(b"\0a"), Some(different)),
            // A new or a deleted file has one side.
            (file(b""), file(b"\0a"), Some(none.to_owned())),
            // A text is not the bytes of a file, for example the target of a link.
            (file(b"\0a"), pasted(b"target"), Some(none.to_owned())),
            (pasted(b"target"), file(b"\0a"), Some(none.to_owned())),
            (file(b"a\n"), file(b"b\n"), None),
            // An old encoding and UTF-16 with its mark are text.
            (file(b"caf\xe9\n"), file(b"\xff\xfea\0"), None),
            (pasted(b"\0a"), pasted(b"\0b"), None),
        ] {
            let c = Session::new(left, right).comparison().unwrap();
            assert_eq!(c.notice, expected);
            assert_eq!(c.notice.is_none(), !c.base.is_empty(), "{:?}", c.notice);
            assert_eq!(c.notice.is_none(), !c.head.is_empty(), "{:?}", c.notice);
        }
    }

    #[test]
    fn a_new_lfs_file_is_listed_and_an_lfs_path_without_a_pointer_still_has_a_diff() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        git(dir, &["init", "-q", "-b", "main"]);
        // old.bin was committed as plain text, before the LFS attribute.
        std::fs::write(dir.join("old.bin"), "one\n").unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "first"]);
        std::fs::write(dir.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        std::fs::write(dir.join("old.bin"), "two\n").unwrap();
        std::fs::write(dir.join("new.bin"), "x").unwrap();
        let state = RepoState::open(dir).unwrap();
        let mut paths: Vec<&str> = state.files.iter().map(|f| f.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, [".gitattributes", "new.bin", "old.bin"]);
        // The new file has no stored blob: it shows the limitation. The old
        // file has a real blob in HEAD, so its diff opens.
        assert!(state.session_for("new.bin").is_err());
        assert!(state.session_for("old.bin").is_ok());
    }
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct FileDto {
    pub path: String,
    pub status: String,
    pub generated: bool,
    pub reviewed: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ListingDto {
    /// The two versions that a repository compares. Two folders have none.
    pub sides: Option<crate::revisions::SidesDto>,
    pub files: Vec<FileDto>,
    pub total: usize,
    pub hidden: usize,
    pub generated: usize,
    /// Each reviewed file, also one that a filter hides: it can be open.
    pub reviewed: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListInput {
    pub search: String,
    pub show_generated: bool,
    /// The user's glob patterns that mark a file as generated (Q81).
    #[serde(default)]
    pub generated_globs: Vec<String>,
    /// Only the files with this status: added, modified, deleted, renamed or conflict.
    /// Two folders also have identical, equivalent and unreadable files.
    #[serde(default)]
    pub status: Option<String>,
    /// Only the reviewed files (true) or only the files that are not (false).
    #[serde(default)]
    pub reviewed: Option<bool>,
}

pub(crate) fn parse_status(s: &str) -> Result<Status, String> {
    match s {
        "added" => Ok(Status::Added),
        "modified" => Ok(Status::Modified),
        "deleted" => Ok(Status::Deleted),
        "renamed" => Ok(Status::Renamed),
        "conflict" => Ok(Status::Conflict),
        "identical" => Ok(Status::Identical),
        "equivalent" => Ok(Status::Equivalent),
        "unreadable" => Ok(Status::Unreadable),
        other => Err(format!("unknown status {other}")),
    }
}

/// The most patterns, and the longest one, that a listing accepts.
const MAX_GLOBS: usize = 50;
const MAX_GLOB_CHARS: usize = 200;

/// The start of each error about the patterns, so the page can tell it from
/// another listing error.
pub const GLOB_ERROR_PREFIX: &str = "Generated file patterns: ";

/// One pattern as globset should read it. A leading `./` or `/` is dropped,
/// because a path in the listing is relative to the repository root, and a
/// trailing `/` means everything below that folder.
fn normalize_glob(g: &str) -> String {
    let g = g.strip_prefix("./").unwrap_or(g);
    let g = g.strip_prefix('/').unwrap_or(g);
    match g.strip_suffix('/') {
        Some(folder) => format!("{folder}/**"),
        None => g.to_owned(),
    }
}

/// The user's patterns, trimmed, normalized and checked. A blank line is
/// skipped. A bad pattern is an error that names it, so the page can say which
/// one to fix.
pub(crate) fn clean_globs(globs: &[String]) -> Result<Vec<String>, String> {
    let fail = |message: String| format!("{GLOB_ERROR_PREFIX}{message}");
    let trimmed: Vec<&str> = globs
        .iter()
        .map(|g| g.trim())
        .filter(|g| !g.is_empty())
        .collect();
    if trimmed.len() > MAX_GLOBS {
        return Err(fail(format!("at most {MAX_GLOBS} patterns are accepted")));
    }
    if trimmed.iter().any(|g| g.chars().count() > MAX_GLOB_CHARS) {
        return Err(fail(format!(
            "a pattern has more than {MAX_GLOB_CHARS} characters"
        )));
    }
    let kept: Vec<String> = trimmed.iter().map(|g| normalize_glob(g)).collect();
    // One build checks all patterns. Only a failure looks for the bad one.
    if GeneratedRules::new(&kept).is_err() {
        for (shown, g) in trimmed.iter().zip(&kept) {
            if let Err(e) = GeneratedRules::new(std::slice::from_ref(g)) {
                return Err(fail(format!("the pattern {shown} is not valid: {e}")));
            }
        }
    }
    Ok(kept)
}

pub fn list_files(
    files: &[ChangedFile],
    reviewed: &std::collections::HashSet<String>,
    input: &ListInput,
) -> Result<ListingDto, String> {
    let rules =
        GeneratedRules::new(&clean_globs(&input.generated_globs)?).map_err(|e| e.to_string())?;
    let filter = Filter {
        search: input.search.clone(),
        show_generated: input.show_generated,
        status: input.status.as_deref().map(parse_status).transpose()?,
        reviewed: input.reviewed,
    };
    // The reviewed mark lives in the review state, so the filter needs it on each file.
    let files: Vec<ChangedFile> = files
        .iter()
        .cloned()
        .map(|mut f| {
            f.reviewed = reviewed.contains(&f.path);
            f
        })
        .collect();
    let l = explorer::list(&files, &rules, &filter);
    Ok(ListingDto {
        sides: None,
        files: l
            .visible
            .iter()
            .map(|f| FileDto {
                path: f.path.clone(),
                status: format!("{:?}", f.status).to_lowercase(),
                generated: rules.is_generated(&f.path, f.generated_attribute),
                reviewed: reviewed.contains(&f.path),
            })
            .collect(),
        total: l.counts.total,
        hidden: l.counts.hidden,
        generated: l.counts.generated,
        reviewed: files
            .iter()
            .filter(|f| f.reviewed)
            .map(|f| f.path.clone())
            .collect(),
    })
}

#[derive(Default)]
pub struct Repository(pub Mutex<Option<RepoState>>);

/// The two versions that the open repository compares.
#[tauri::command]
pub fn repository_sides(
    state: tauri::State<'_, Repository>,
) -> Result<Option<crate::revisions::SidesDto>, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    Ok(guard.as_ref().map(crate::revisions::SidesDto::of))
}

#[tauri::command]
pub fn repository_files(
    state: tauri::State<'_, Repository>,
    input: ListInput,
) -> Result<Option<ListingDto>, String> {
    let mut guard = state
        .0
        .lock()
        .map_err(|_| "the repository is locked".to_owned())?;
    guard
        .as_mut()
        .map(|r| {
            // A review state that cannot load shows every file as not reviewed.
            let reviewed = crate::review::reviewed_paths(r).unwrap_or_default();
            let mut listing = list_files(&r.files, &reviewed, &input)?;
            listing.sides = Some(crate::revisions::SidesDto::of(r));
            r.told.reviewed = Some(reviewed);
            // The page asks for the counts of its rows again.
            r.counted = crate::line_counts::Counted::default();
            Ok(listing)
        })
        .transpose()
}

#[tauri::command]
pub async fn open_repository_file(
    app: tauri::AppHandle,
    path: String,
) -> Result<Option<Comparison>, String> {
    use tauri::Manager;
    // Take the place in the order of the opens before the work starts, so the
    // order follows the clicks.
    let mine = app.state::<FileOpens>().start();
    off_main_thread(app, move |app| {
        let tab_switched = crate::live::superseded_check(app);
        open_repository_file_in(
            &app.state::<Repository>(),
            &app.state::<Open>(),
            &app.state::<FileOpens>(),
            mine,
            &path,
            tab_switched,
        )
    })
    .await
}

/// Open a changed file of the repository as the current comparison. The
/// comparison is computed before the session is stored, outside both locks.
pub(crate) fn open_repository_file_in(
    repo: &Repository,
    open: &Open,
    opens: &FileOpens,
    mine: u64,
    path: &str,
    tab_switched: impl Fn() -> bool,
) -> Result<Option<Comparison>, String> {
    let superseded = || tab_switched() || opens.superseded(mine);
    // A replaced open that waits for a place reads and computes nothing.
    let Some(_place) = opens.slot(superseded) else {
        return Err(SUPERSEDED.to_owned());
    };
    let session = {
        let guard = repo
            .0
            .lock()
            .map_err(|_| "the repository is locked".to_owned())?;
        match guard.as_ref() {
            Some(r) => r.session_for(path)?,
            None => return Ok(None),
        }
    };
    let session = keep_whitespace(open, session)?;
    // The read can take a while for a large file: check again before the diff.
    if superseded() {
        return Err(SUPERSEDED.to_owned());
    }
    let comparison = session.comparison()?;
    store_unless_superseded(open, session, superseded)?;
    Ok(Some(comparison))
}

/// The error of an open that a newer open or a tab switch replaced.
pub(crate) const SUPERSEDED: &str = "another comparison opened meanwhile";

/// Store a newly opened session, unless another tab became the active one
/// while its comparison was computed outside the lock (#475). Then the new
/// tab keeps its comparison, and the error tells the page to read it again.
pub(crate) fn store_unless_superseded(
    open: &Open,
    session: Session,
    superseded: impl Fn() -> bool,
) -> Result<(), String> {
    let mut guard = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?;
    // A tab switch makes the generation stale before it changes the session,
    // so the check under the lock sees each switch that came first.
    if superseded() {
        return Err(SUPERSEDED.to_owned());
    }
    *guard = Some(session);
    Ok(())
}

/// A new comparison that the person opens keeps the whitespace mode that they
/// chose, so the mode of the page and of Rust cannot differ.
fn keep_whitespace(open: &Open, mut session: Session) -> Result<Session, String> {
    let kept = open
        .0
        .lock()
        .map_err(|_| "the session is locked".to_owned())?
        .as_ref()
        .map(|s| (s.whitespace(), s.ignore_cr(), s.ignore_blank_lines()));
    if let Some((mode, ignore_cr, ignore_blank)) = kept {
        session.set_whitespace(mode);
        session.set_ignore_cr(ignore_cr);
        session.set_ignore_blank_lines(ignore_blank);
    }
    Ok(session)
}

/// An error that the page reports. It goes to the standard error output, cut to
/// a short length, so a page that fails to run leaves a trace.
#[tauri::command]
pub fn report_ui_error(message: String) {
    tracing::error!(
        "the page failed: {}",
        message.chars().take(500).collect::<String>()
    );
}

/// Open two pasted texts as the current comparison. The texts become snapshots
/// with the sources "Pasted text (before)" and "Pasted text (after)", so the swap
/// works as for files. The size limit of the IPC applies.
pub fn open_text_session(input: CompareInput) -> Result<Session, String> {
    if input.base.len() > MAX_SIDE_BYTES || input.head.len() > MAX_SIDE_BYTES {
        return Err(format!("a side is larger than {MAX_SIDE_BYTES} bytes"));
    }
    Ok(Session::new(
        Snapshot::new(
            Source::Text("Pasted text (before)".into()),
            input.base.into_bytes(),
        ),
        Snapshot::new(
            Source::Text("Pasted text (after)".into()),
            input.head.into_bytes(),
        ),
    ))
}

#[tauri::command]
pub async fn open_text(app: tauri::AppHandle, input: CompareInput) -> Result<Comparison, String> {
    off_main_thread(app, move |app| {
        use tauri::Manager;
        let superseded = crate::live::superseded_check(app);
        let tabs = app.state::<crate::tabs::Tabs>();
        let folder = tabs.active_folder();
        let comparison = open_text_in(&app.state::<Open>(), input, superseded)?;
        // The texts replace the two folders of this tab. Another tab can be the
        // active one by now, so the folders are named.
        if folder.is_some_and(|folder| tabs.close_folder(&folder)) {
            crate::live::watch_active(app);
        }
        Ok(comparison)
    })
    .await
}

/// Open two pasted texts as the current comparison. The comparison is computed
/// before the session is stored, outside the lock.
pub(crate) fn open_text_in(
    state: &Open,
    input: CompareInput,
    superseded: impl Fn() -> bool,
) -> Result<Comparison, String> {
    let session = keep_whitespace(state, open_text_session(input)?)?;
    let comparison = session.comparison()?;
    store_unless_superseded(state, session, superseded)?;
    Ok(comparison)
}

#[cfg(test)]
mod tests {
    /// The timing of one comparison of a pair of files on disk, step by step:
    /// read, compare, and the JSON for the page (spec section 18: the 50 MB
    /// stress input). It is not part of the normal run. Make the pair with
    /// `python3 apps/desktop/ui/tools/proc_sample.py pair <folder>`, then:
    /// `DIFFY_PAIR=<folder> cargo test --release -p diffy-desktop -- --ignored --nocapture perf_comparison_of_a_pair`
    #[test]
    #[ignore = "a timing of a pair on disk, run it in release mode"]
    fn perf_comparison_of_a_pair() {
        let dir = std::path::PathBuf::from(
            std::env::var("DIFFY_PAIR").expect("DIFFY_PAIR: the folder of the pair"),
        );
        let t = std::time::Instant::now();
        let (l, r) =
            crate::cli::read_snapshots(&dir.join("left.txt"), &dir.join("right.txt")).unwrap();
        let read = t.elapsed();
        let c = super::Session::new(l, r).comparison().unwrap();
        let compared = t.elapsed();
        let json = serde_json::to_string(&c).unwrap();
        let serialized = t.elapsed();
        println!(
            "{{\"case\":\"comparison of a pair\",\"read_ms\":{},\"comparison_ms\":{},\"json_ms\":{},\"hunks\":{},\"json_mb\":{}}}",
            read.as_millis(),
            (compared - read).as_millis(),
            (serialized - compared).as_millis(),
            c.hunks.len(),
            json.len() / 1_000_000
        );
    }

    use super::*;
    use crate::testutil::git;

    #[test]
    fn a_file_with_a_merge_conflict_says_so_until_it_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::testutil::init_with_a_txt(root, "one\n", "first");
        git(root, &["checkout", "-q", "-b", "other"]);
        std::fs::write(root.join("a.txt"), "theirs\n").unwrap();
        git(root, &["commit", "-q", "-am", "theirs"]);
        git(root, &["checkout", "-q", "main"]);
        std::fs::write(root.join("a.txt"), "ours\n").unwrap();
        git(root, &["commit", "-q", "-am", "ours"]);
        // The merge fails, as it must.
        let merge = crate::testutil::git_output(root, &["merge", "-q", "other"]);
        assert!(!merge.status.success());

        let open = || RepoState::open(root).unwrap();
        let since = || open().compare_since("HEAD~1").unwrap();
        for state in [open(), since()] {
            let files: Vec<_> = state.files.iter().map(|f| (&*f.path, f.status)).collect();
            assert_eq!(files, [("a.txt", super::Status::Conflict)]);
            let c = state.session_for("a.txt").unwrap().comparison().unwrap();
            assert!(c.head.contains("<<<<<<<"), "{}", c.head);
        }

        std::fs::write(root.join("a.txt"), "both\n").unwrap();
        git(root, &["add", "a.txt"]);
        for state in [open(), since()] {
            assert_eq!(state.files[0].status, super::Status::Modified);
        }
    }
    use diffy_comparison::Source;

    fn hunk_count(base: &str, head: &str, mode: Whitespace) -> usize {
        compare_view(
            CompareInput {
                base: base.to_owned(),
                head: head.to_owned(),
            },
            mode,
        )
        .unwrap()
        .hunks
        .len()
    }

    #[test]
    fn each_whitespace_mode_hides_only_the_whitespace_it_ignores() {
        use Whitespace::*;
        // Trailing space.
        assert_eq!(hunk_count("x \ny\n", "x\ny\n", Exact), 1);
        assert_eq!(hunk_count("x \ny\n", "x\ny\n", Trailing), 0);
        // The amount of space inside a line.
        assert_eq!(hunk_count("a  b\n", "a b\n", Trailing), 1);
        assert_eq!(hunk_count("a  b\n", "a b\n", Amount), 0);
        // All space, also none against some.
        assert_eq!(hunk_count("a b\n", "ab\n", Amount), 1);
        assert_eq!(hunk_count("a b\n", "ab\n", All), 0);
        // A real change stays in every mode, and so does a missing final newline.
        for mode in [Exact, Trailing, Amount, All] {
            assert_eq!(hunk_count("a\nb\n", "a\nc\n", mode), 1, "{mode:?}");
            assert_eq!(hunk_count("a", "a\n", mode), 1, "{mode:?}");
        }
    }

    #[test]
    fn ignoring_a_cr_at_the_line_end_hides_only_the_line_end_difference() {
        let (lf, crlf) = ("a\nb\n", "a\r\nb\r\n");
        let hunks = |base: &str, head: &str, ignore_cr: bool| {
            compare_view(
                CompareInput {
                    base: base.into(),
                    head: head.into(),
                },
                ViewOptions {
                    whitespace: Whitespace::Exact,
                    ignore_cr,
                    ..ViewOptions::default()
                },
            )
            .unwrap()
        };
        // Exact: every line differs. Ignoring the CR: nothing differs.
        assert_eq!(hunks(lf, crlf, false).hunks.len(), 1);
        let ignored = hunks(lf, crlf, true);
        assert_eq!(ignored.hunks.len(), 0);
        assert!(ignored.ignore_cr);
        // The page still gets the raw text, with its CR.
        assert_eq!(ignored.head, crlf);
        // The page says why each line shows as changed, or why none does.
        for (base, head, only) in [
            (lf, crlf, true),
            (crlf, lf, true),
            (crlf, "a\r\nb\n", true),
            (lf, lf, false),
            (crlf, crlf, false),
            (lf, "a\r\nc\r\n", false),
            ("a", "a\n", false),
            ("a\rb\n", "ab\n", false),
        ] {
            for ignore_cr in [false, true] {
                let c = hunks(base, head, ignore_cr);
                assert_eq!(c.only_line_endings, only, "{base:?} {head:?}");
            }
        }
        // A real change, or a CR inside a line, stays.
        assert_eq!(hunks("a\nb\n", "a\r\nc\r\n", true).hunks.len(), 1);
        assert_eq!(hunks("a\rb\n", "ab\n", true).hunks.len(), 1);
        // The canonical diff of the raw bytes is unchanged by the option.
        assert_eq!(canonical_hunks(lf.as_bytes(), crlf.as_bytes()).len(), 1);
    }

    #[test]
    fn the_cr_option_handles_a_last_line_without_a_line_end_and_a_double_cr_and_other_modes() {
        let n = |base: &str, head: &str, whitespace: Whitespace, ignore_cr: bool| {
            compare_view(
                CompareInput {
                    base: base.into(),
                    head: head.into(),
                },
                ViewOptions {
                    whitespace,
                    ignore_cr,
                    ..ViewOptions::default()
                },
            )
            .unwrap()
            .hunks
            .len()
        };
        use Whitespace::*;
        // A last line "a\r" without a line end equals "a" when the CR is ignored.
        assert_eq!(n("x\na", "x\na\r", Exact, true), 0);
        assert_eq!(n("x\na", "x\na\r", Exact, false), 1);
        // A last line that is only a CR is still a line: it differs from no line.
        assert_eq!(n("x\n\r", "x\n", Exact, true), 1);
        assert_eq!(n("x\n\r", "x\n\r", Exact, true), 0);
        // Only one CR is ignored in the exact mode, and the trailing mode ignores both.
        assert_eq!(n("a\n", "a\r\r\n", Exact, true), 1);
        assert_eq!(n("a\n", "a\r\r\n", Trailing, true), 0);
        // With another mode the option adds nothing that the mode did not already do,
        // and the two together still show a real change.
        assert_eq!(n("a  b\n", "a b\r\n", Amount, true), 0);
        assert_eq!(n("a  b\n", "a c\r\n", Amount, true), 1);
    }

    /// #475: a long comparison must not hold the lock of the session, or every
    /// other command that reads the session waits for it.
    #[test]
    fn a_change_is_stored_and_the_comparison_runs_without_the_lock() {
        let l = Snapshot::new(Source::File("l".into()), b"a\n".to_vec());
        let r = Snapshot::new(Source::File("r".into()), b"b\n".to_vec());
        let open = Open(std::sync::Mutex::new(Some(Session::new(l, r))));
        let c = change_and_compute(
            &open,
            |s| {
                s.swap();
                Ok(())
            },
            |s| {
                assert!(
                    open.0.try_lock().is_ok(),
                    "the lock is held while computing"
                );
                s.comparison()
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("b\n", "a\n"));
        // The swap is kept in the stored session, not only in the copy.
        let stored = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(stored.base, "b\n");
    }

    #[test]
    fn a_change_of_no_session_computes_nothing() {
        let open = Open::default();
        let c = change_and_compute(&open, |_| Ok(()), |s| s.comparison()).unwrap();
        assert!(c.is_none());
    }

    #[test]
    fn a_failed_change_computes_nothing() {
        let l = Snapshot::new(Source::File("l".into()), b"a\n".to_vec());
        let open = Open(std::sync::Mutex::new(Some(Session::new(l.clone(), l))));
        let e = change_and_compute(
            &open,
            |s| s.set_encoding(Side::Left, "no-such-encoding"),
            |_| -> Result<(), String> { panic!("computed after a failed change") },
        )
        .unwrap_err();
        assert!(!e.is_empty());
    }

    /// #509: a file that the person selects while another file opens replaces
    /// that open. The older open is superseded and stores nothing.
    #[test]
    fn a_newer_file_open_supersedes_an_older_one() {
        let opens = FileOpens::default();
        let older = opens.start();
        assert!(
            !opens.superseded(older),
            "an open that nothing replaced is current"
        );
        let newer = opens.start();
        assert!(opens.superseded(older), "the older open is superseded");
        assert!(!opens.superseded(newer), "the newest open stays current");

        let l = Snapshot::new(Source::File("l".into()), b"new\n".to_vec());
        let open = Open(std::sync::Mutex::new(Some(Session::new(l.clone(), l))));
        let old = Snapshot::new(Source::File("o".into()), b"old\n".to_vec());
        let e = store_unless_superseded(&open, Session::new(old.clone(), old), || {
            opens.superseded(older)
        })
        .unwrap_err();
        assert!(e.contains("another comparison"), "{e}");
        let kept = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(kept.base, "new\n");
    }

    /// #514 review: at most two opens of a file compute at once. A superseded
    /// open that waits for a place gets none.
    #[test]
    fn at_most_two_file_opens_compute_at_once() {
        let opens = FileOpens::default();
        let first = opens.start();
        let second = opens.start();
        let a = opens.slot(|| false).expect("a first place");
        let b = opens.slot(|| false).expect("a second place");
        assert!(opens.superseded(first));
        // Both places are taken: a superseded open gets none and stops.
        assert!(opens.slot(|| opens.superseded(first)).is_none());
        drop(a);
        // A current open gets the place that is now free.
        let c = opens.slot(|| opens.superseded(second));
        assert!(c.is_some());
        drop((b, c));
    }

    /// #514 re-review: with both places taken, a third open waits, and gets a
    /// place when one is freed. A waiter that is replaced meanwhile gets none.
    #[test]
    fn a_third_file_open_waits_for_a_place() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc::channel;
        use std::time::Duration;
        // Plain threads and channels with a time limit: a broken wait fails
        // this test instead of hanging it (#518).
        let limit = Duration::from_secs(10);
        let opens = Arc::new(FileOpens::default());
        let a = opens.slot(|| false).unwrap();
        let b = opens.slot(|| false).unwrap();
        let replaced = Arc::new(AtomicBool::new(false));

        let (placed, waiter) = channel();
        let o = Arc::clone(&opens);
        std::thread::spawn(move || {
            let place = o.slot(|| false);
            placed.send(place.is_some()).unwrap();
        });
        let (stopped, gives_up) = channel();
        let (o, r) = (Arc::clone(&opens), Arc::clone(&replaced));
        std::thread::spawn(move || {
            let place = o.slot(|| r.load(Ordering::SeqCst));
            stopped.send(place.is_none()).unwrap();
        });

        assert!(
            waiter.recv_timeout(Duration::from_millis(150)).is_err(),
            "a third open waits while two compute"
        );
        replaced.store(true, Ordering::SeqCst);
        assert_eq!(
            gives_up.recv_timeout(limit),
            Ok(true),
            "a replaced waiter stops without a place"
        );
        assert!(waiter.try_recv().is_err(), "the waiter still waits");
        drop(a);
        assert_eq!(
            waiter.recv_timeout(limit),
            Ok(true),
            "the waiter gets the freed place"
        );
        drop(b);
    }

    /// #518: the command takes a place before it reads the file, holds it
    /// until it stores, and checks the order again before the diff.
    #[test]
    fn a_file_open_holds_a_place_while_it_computes() {
        let (dir, repo) = changed_repository();
        let open = Open::default();
        let opens = FileOpens::default();
        let seen = std::sync::Mutex::new(Vec::new());
        let mine = opens.start();
        // Each check of the order records the places in use. Inside `slot`
        // the lock of the places is held, so `try_lock` gives `None` there.
        let tab_switched = || {
            seen.lock()
                .unwrap()
                .push(opens.computing.try_lock().ok().map(|n| *n));
            false
        };
        open_repository_file_in(&repo, &open, &opens, mine, "a.txt", tab_switched)
            .unwrap()
            .unwrap();
        let seen = seen.into_inner().unwrap();
        // In the wait, before the diff, and in the store: one place in use.
        assert_eq!(seen, vec![None, Some(1), Some(1)], "{seen:?}");
        assert_eq!(*opens.computing.lock().unwrap(), 0, "the place is freed");
        drop(dir);
    }

    /// A Git repository whose `a.txt` changed from `a` to `b`.
    fn changed_repository() -> (tempfile::TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(root)
                    .env("GIT_AUTHOR_NAME", "t")
                    .env("GIT_AUTHOR_EMAIL", "t@t")
                    .env("GIT_COMMITTER_NAME", "t")
                    .env("GIT_COMMITTER_EMAIL", "t@t")
                    .status()
                    .unwrap()
                    .success()
            )
        };
        git(&["init", "-q"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        std::fs::write(root.join("a.txt"), "b\n").unwrap();
        let repo = Repository::default();
        *repo.0.lock().unwrap() = Some(RepoState::open(root).unwrap());
        (dir, repo)
    }

    /// #514 review: the command checks the order of the opens. An open that a
    /// later open replaced reads and computes nothing and stores nothing.
    #[test]
    fn a_replaced_file_open_computes_and_stores_nothing() {
        let (_dir, repo) = changed_repository();
        let l = Snapshot::new(Source::File("l".into()), b"kept\n".to_vec());
        let open = Open(std::sync::Mutex::new(Some(Session::new(l.clone(), l))));
        let opens = FileOpens::default();

        let older = opens.start();
        let _newer = opens.start();
        let e =
            open_repository_file_in(&repo, &open, &opens, older, "a.txt", || false).unwrap_err();
        assert!(e.contains("another comparison"), "{e}");
        let kept = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(kept.base, "kept\n");

        let newest = opens.start();
        let c = open_repository_file_in(&repo, &open, &opens, newest, "a.txt", || false)
            .unwrap()
            .unwrap();
        assert_eq!(c.head, "b\n");
        // A tab switch still supersedes the newest open.
        let last = opens.start();
        let e = open_repository_file_in(&repo, &open, &opens, last, "a.txt", || true).unwrap_err();
        assert!(e.contains("another comparison"), "{e}");
    }

    /// #475: an open computes outside the lock. A tab that another start opened
    /// meanwhile keeps its own comparison.
    #[test]
    fn an_open_that_another_tab_superseded_keeps_the_new_comparison() {
        let l = Snapshot::new(Source::File("l".into()), b"tab\n".to_vec());
        let open = Open(std::sync::Mutex::new(Some(Session::new(l.clone(), l))));
        let input = || CompareInput {
            base: "a\n".into(),
            head: "b\n".into(),
        };
        let e = open_text_in(&open, input(), || true).unwrap_err();
        assert!(e.contains("another comparison"), "{e}");
        let kept = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(kept.base, "tab\n");
        // An open that nothing superseded is stored.
        open_text_in(&open, input(), || false).unwrap();
        let stored = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(stored.base, "a\n");
    }

    #[test]
    fn a_newly_opened_text_keeps_the_cr_option_and_a_session_holds_it() {
        let l = Snapshot::new(diffy_comparison::Source::File("l".into()), b"a\n".to_vec());
        let r = Snapshot::new(diffy_comparison::Source::File("r".into()), b"a\n".to_vec());
        let mut first = Session::new(l, r);
        first.set_ignore_cr(true);
        let open = Open(std::sync::Mutex::new(Some(first)));
        let next = keep_whitespace(
            &open,
            open_text_session(CompareInput {
                base: "a\n".into(),
                head: "a\r\n".into(),
            })
            .unwrap(),
        )
        .unwrap();
        assert!(next.ignore_cr());
        assert_eq!(next.comparison().unwrap().hunks.len(), 0);
    }

    #[test]
    fn a_last_whitespace_only_line_without_a_line_end_keeps_its_place() {
        // Two lines each side: the second line changes from spaces to "b".
        let c = compare_view(
            CompareInput {
                base: "a\n  ".into(),
                head: "a\nb".into(),
            },
            Whitespace::All,
        )
        .unwrap();
        assert_eq!(c.hunks.len(), 1);
        let h = &c.hunks[0];
        assert_eq!(
            (h.base.start, h.base.end, h.head.start, h.head.end),
            (1, 2, 1, 2)
        );
        // Two such lines are equal, also with a different amount of space.
        assert_eq!(hunk_count("a\n  ", "a\n\t", Whitespace::All), 0);
    }

    #[test]
    fn a_whitespace_mode_changes_the_view_hunks_and_never_the_text_or_the_canonical_diff() {
        let (base, head) = ("a  b\nx\n", "a b\ny\n");
        let l = Snapshot::new(
            diffy_comparison::Source::File("l".into()),
            base.as_bytes().to_vec(),
        );
        let r = Snapshot::new(
            diffy_comparison::Source::File("r".into()),
            head.as_bytes().to_vec(),
        );
        let mut s = Session::new(l, r);
        let exact = s.comparison().unwrap();
        s.set_whitespace(Whitespace::Amount);
        let amount = s.comparison().unwrap();
        // The text is the raw text in both, and the line numbers of the hunks are the raw lines.
        assert_eq!((amount.base.as_str(), amount.head.as_str()), (base, head));
        assert_eq!(exact.hunks.len(), 1);
        assert_eq!(amount.hunks.len(), 1);
        assert_eq!(
            amount.hunks[0].base.start, 1,
            "only the second line is a change"
        );
        assert_eq!((exact.whitespace, amount.whitespace), ("exact", "amount"));
        // The canonical diff of the raw bytes is the same as before.
        assert_eq!(canonical_hunks(base.as_bytes(), head.as_bytes()).len(), 1);
        assert!(parse_whitespace("loose").is_err());
        for m in ["exact", "trailing", "amount", "all"] {
            assert_eq!(whitespace_label(parse_whitespace(m).unwrap()), m);
        }
    }

    #[test]
    fn a_newly_opened_text_keeps_the_whitespace_mode_of_the_open_comparison() {
        let l = Snapshot::new(diffy_comparison::Source::File("l".into()), b"a\n".to_vec());
        let r = Snapshot::new(diffy_comparison::Source::File("r".into()), b"a\n".to_vec());
        let mut first = Session::new(l, r);
        first.set_whitespace(Whitespace::All);
        let open = Open(std::sync::Mutex::new(Some(first)));
        let next = keep_whitespace(
            &open,
            open_text_session(CompareInput {
                base: "a b\n".into(),
                head: "ab\n".into(),
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(next.whitespace(), Whitespace::All);
        assert_eq!(next.comparison().unwrap().hunks.len(), 0);
        // With nothing open, the mode is exact.
        let none = Open::default();
        let fresh = keep_whitespace(
            &none,
            open_text_session(CompareInput {
                base: String::new(),
                head: String::new(),
            })
            .unwrap(),
        )
        .unwrap();
        assert_eq!(fresh.whitespace(), Whitespace::Exact);
    }

    #[test]
    fn two_snapshots_give_hunks_labels_and_encodings() {
        let l = Snapshot::new(Source::File("a.txt".into()), b"one\ntwo\n".to_vec());
        let r = Snapshot::new(
            Source::File("b.txt".into()),
            b"\xEF\xBB\xBFone\nTWO\n".to_vec(),
        );
        let c = Session::new(l, r).comparison().unwrap();
        assert_eq!(c.hunks.len(), 1);
        assert_eq!(
            (c.sides[0].label.as_str(), c.sides[0].encoding.as_str()),
            ("a.txt", "UTF-8")
        );
        assert_eq!(c.sides[1].encoding, "UTF-8 (BOM)");
        assert_eq!(c.head, "one\nTWO\n", "the BOM is not part of the text");
    }

    #[test]
    fn an_invalid_side_reports_its_error_and_still_compares() {
        let l = Snapshot::new(Source::File("a".into()), b"ab\xFF\n".to_vec());
        let r = Snapshot::new(Source::File("b".into()), b"ab\n".to_vec());
        let c = Session::new(l, r).comparison().unwrap();
        assert_eq!(c.sides[0].first_error, Some(2));
        assert_eq!(c.sides[1].first_error, None);
    }

    fn snaps(l: &[u8], r: &[u8]) -> Session {
        Session::new(
            Snapshot::new(Source::File("l".into()), l.to_vec()),
            Snapshot::new(Source::File("r".into()), r.to_vec()),
        )
    }

    #[test]
    fn a_pair_that_did_not_compare_opens_after_its_file_changed() {
        let d = tempfile::tempdir().unwrap();
        let (left, right) = (d.path().join("a.txt"), d.path().join("b.txt"));
        // In range on the disk, and over the limit as UTF-8: three bytes for each two.
        let mut large = vec![0xFF, 0xFE];
        large.extend([0x2D, 0x4E].repeat(MAX_SIDE_BYTES * 3 / 8));
        std::fs::write(&left, large).unwrap();
        std::fs::write(&right, "b\n").unwrap();
        let (l, r) = crate::cli::read_snapshots(&left, &right).unwrap();
        let open = Open(Mutex::new(Some(Session::new(l, r))));
        let compare = || change_and_compute(&open, |_| Ok(()), Session::comparison);
        assert!(compare().unwrap_err().contains("larger"));
        std::fs::write(&left, "a\n").unwrap();
        assert!(compare().is_err(), "Rust keeps the bytes");
        read_pair_again(&open).unwrap();
        assert_eq!(compare().unwrap().unwrap().base, "a\n");
        std::fs::remove_file(&right).unwrap();
        let error = read_pair_again(&open).unwrap_err();
        assert!(error.contains("b.txt"), "{error}");
        assert_eq!(compare().unwrap().unwrap().head, "b\n", "the pair stays");
    }

    #[test]
    fn a_legacy_encoding_is_selected_per_side_and_not_guessed() {
        let mut s = snaps(b"\xE8esky\n", b"\xE8esky\n");
        assert!(
            s.comparison().unwrap().sides[0].first_error.is_some(),
            "no guessing"
        );
        s.set_encoding(Side::Left, "windows-1250").unwrap();
        let c = s.comparison().unwrap();
        assert_eq!(c.base, "česky\n");
        assert_eq!(c.sides[0].encoding, "windows-1250");
        assert!(
            c.sides[1].first_error.is_some(),
            "the other side is unchanged"
        );
        assert!(s.set_encoding(Side::Left, "nope").is_err());
        s.set_encoding(Side::Left, "").unwrap();
        assert!(s.comparison().unwrap().sides[0].first_error.is_some());
    }

    #[test]
    fn swapping_keeps_each_source_with_its_input() {
        let mut s = snaps(b"a\n", b"b\n");
        s.swap();
        let c = s.comparison().unwrap();
        assert!(c.swapped, "the page finds the new version on the left");
        assert_eq!((c.base.as_str(), c.head.as_str()), ("b\n", "a\n"));
        assert_eq!(
            (c.sides[0].label.as_str(), c.sides[1].label.as_str()),
            ("r", "l")
        );
    }

    #[test]
    fn swapping_twice_gives_the_first_comparison() {
        let mut s = snaps(b"a\nb\n", b"a\nB\n");
        let first = s.comparison().unwrap();
        s.swap();
        s.swap();
        assert_eq!(s.comparison().unwrap(), first);
    }

    fn file(path: &str) -> ChangedFile {
        ChangedFile {
            path: path.into(),
            status: Status::Modified,
            generated_attribute: None,
            reviewed: false,
        }
    }

    #[test]
    fn a_repository_lists_changes_and_compares_head_with_the_worktree() {
        let d = tempfile::tempdir().unwrap();
        crate::testutil::init_with_a_txt(d.path(), "one\ntwo\n", "first");
        std::fs::write(d.path().join("a.txt"), "one\nTWO\n").unwrap();
        std::fs::write(d.path().join("new.txt"), "n\n").unwrap();

        let state = RepoState::open(d.path()).unwrap();
        let paths: Vec<_> = state.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["a.txt", "new.txt"]);
        let c = state.session_for("a.txt").unwrap().comparison().unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("one\ntwo\n", "one\nTWO\n")
        );
        assert_eq!(c.sides[0].label, "HEAD:a.txt");
        let c = state.session_for("new.txt").unwrap().comparison().unwrap();
        assert_eq!((c.base.as_str(), c.head.as_str()), ("", "n\n"));
        // The frontend can only open a changed file, and never a path outside.
        assert!(state.session_for("../secret").is_err());
        assert!(state.session_for("unchanged-or-unknown.txt").is_err());
    }

    #[test]
    fn the_attribute_decides_which_changed_files_are_generated() {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(d.path().join("keep.txt"), "x\n").unwrap();
        git(d.path(), &["add", "."]);
        git(d.path(), &["commit", "-q", "-m", "first"]);
        // gen.out is marked, Cargo.lock is un-marked, and the built-in list
        // would hide Cargo.lock without the attribute (Q81).
        std::fs::write(
            d.path().join(".gitattributes"),
            "gen.out linguist-generated\nCargo.lock -linguist-generated\n",
        )
        .unwrap();
        for name in ["gen.out", "Cargo.lock", "plain.rs"] {
            std::fs::write(d.path().join(name), "n\n").unwrap();
        }
        let state = RepoState::open(d.path()).unwrap();
        let none = std::collections::HashSet::new();
        let l = list_files(
            &state.files,
            &none,
            &ListInput {
                search: String::new(),
                show_generated: false,
                generated_globs: Vec::new(),
                status: None,
                reviewed: None,
            },
        )
        .unwrap();
        let mut shown: Vec<_> = l.files.iter().map(|f| f.path.as_str()).collect();
        shown.sort_unstable();
        assert_eq!(shown, vec![".gitattributes", "Cargo.lock", "plain.rs"]);
        assert_eq!((l.hidden, l.generated), (1, 1));
    }

    #[test]
    fn a_user_pattern_marks_a_file_generated_and_the_attribute_still_wins() {
        let mut marked = file("src/api.gen.ts");
        marked.generated_attribute = Some(false);
        let files = vec![
            file("src/a.rs"),
            file("src/b.gen.ts"),
            marked,
            file("dist/x.js"),
        ];
        let none = std::collections::HashSet::new();
        let input = |globs: &[&str]| ListInput {
            search: String::new(),
            show_generated: false,
            generated_globs: globs.iter().map(|g| (*g).to_owned()).collect(),
            status: None,
            reviewed: None,
        };
        let l = list_files(&files, &none, &input(&["*.gen.ts", "  ", "dist/**"])).unwrap();
        let mut shown: Vec<_> = l.files.iter().map(|f| f.path.as_str()).collect();
        shown.sort_unstable();
        // The unset attribute keeps api.gen.ts visible. The two patterns hide the others.
        assert_eq!(shown, vec!["src/a.rs", "src/api.gen.ts"]);
        assert_eq!((l.hidden, l.generated), (2, 2));
    }

    #[test]
    fn a_bad_or_too_many_patterns_are_an_error_that_names_the_problem() {
        let input = |globs: Vec<String>| ListInput {
            search: String::new(),
            show_generated: false,
            generated_globs: globs,
            status: None,
            reviewed: None,
        };
        let err = list_files(
            &[],
            &std::collections::HashSet::new(),
            &input(vec!["[".into()]),
        )
        .unwrap_err();
        assert!(err.starts_with(GLOB_ERROR_PREFIX), "{err}");
        assert!(err.contains("the pattern [ is not valid"), "{err}");
        let many = (0..=MAX_GLOBS).map(|i| format!("a{i}")).collect();
        assert!(list_files(&[], &std::collections::HashSet::new(), &input(many)).is_err());
        let long = vec!["a".repeat(MAX_GLOB_CHARS + 1)];
        assert!(list_files(&[], &std::collections::HashSet::new(), &input(long)).is_err());
    }

    #[test]
    fn common_pasted_patterns_are_read_as_the_user_means_them() {
        for (typed, shown) in [
            ("./dist/**", "dist/x.js"),
            ("/dist/**", "dist/x.js"),
            ("dist/", "dist/sub/x.js"),
            ("*.gen.ts", "src/a.gen.ts"),
        ] {
            let l = list_files(
                &[file(shown)],
                &std::collections::HashSet::new(),
                &ListInput {
                    search: String::new(),
                    show_generated: false,
                    generated_globs: vec![typed.to_owned()],
                    status: None,
                    reviewed: None,
                },
            )
            .unwrap();
            assert_eq!(l.generated, 1, "{typed} should mark {shown}");
        }
    }

    #[test]
    fn the_attribute_set_to_true_marks_a_file_without_a_pattern() {
        let mut f = file("src/a.rs");
        f.generated_attribute = Some(true);
        let l = list_files(
            &[f],
            &std::collections::HashSet::new(),
            &ListInput {
                search: String::new(),
                show_generated: false,
                generated_globs: Vec::new(),
                status: None,
                reviewed: None,
            },
        )
        .unwrap();
        assert_eq!((l.hidden, l.generated), (1, 1));
    }

    fn list_with(
        files: &[ChangedFile],
        reviewed: &[&str],
        status: Option<&str>,
        only_reviewed: Option<bool>,
    ) -> Result<ListingDto, String> {
        let reviewed = reviewed.iter().map(|p| (*p).to_owned()).collect();
        list_files(
            files,
            &reviewed,
            &ListInput {
                search: String::new(),
                show_generated: false,
                generated_globs: Vec::new(),
                status: status.map(str::to_owned),
                reviewed: only_reviewed,
            },
        )
    }

    #[test]
    fn the_status_and_reviewed_filters_hide_files_but_count_them() {
        let mut added = file("a.rs");
        added.status = Status::Added;
        let mut gone = file("b.rs");
        gone.status = Status::Deleted;
        let files = vec![added, gone, file("c.rs")];
        let paths = |l: &ListingDto| l.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();

        let l = list_with(&files, &[], Some("added"), None).unwrap();
        assert_eq!(
            (paths(&l), l.hidden, l.total),
            (vec!["a.rs".to_owned()], 2, 3)
        );
        let l = list_with(&files, &["c.rs"], None, Some(true)).unwrap();
        assert_eq!((paths(&l), l.hidden), (vec!["c.rs".to_owned()], 2));
        assert!(l.files[0].reviewed);
        let l = list_with(&files, &["c.rs"], None, Some(false)).unwrap();
        assert_eq!(paths(&l), vec!["a.rs".to_owned(), "b.rs".to_owned()]);
        // Both filters together.
        let l = list_with(&files, &["c.rs"], Some("modified"), Some(false)).unwrap();
        assert!(l.files.is_empty());
        assert_eq!(l.hidden, 3);
        assert!(list_with(&files, &[], Some("moved"), None).is_err());
    }

    #[test]
    fn the_page_input_with_null_filters_and_a_filter_with_a_generated_file() {
        // The page sends null for "all".
        let json = r#"{"search":"","show_generated":false,"generated_globs":[],"status":null,"reviewed":null}"#;
        let input: ListInput = serde_json::from_str(json).unwrap();
        assert!(input.status.is_none() && input.reviewed.is_none());
        // A missing field is the same, and an unknown field is refused.
        assert!(
            serde_json::from_str::<ListInput>(r#"{"search":"","show_generated":false}"#).is_ok()
        );
        assert!(
            serde_json::from_str::<ListInput>(r#"{"search":"","show_generated":false,"x":1}"#)
                .is_err()
        );
        // A generated file that the filter would hide anyway is counted once.
        let mut lock = file("Cargo.lock");
        lock.status = Status::Added;
        let files = vec![lock, file("a.rs")];
        let l = list_with(&files, &[], Some("added"), None).unwrap();
        assert_eq!(
            (l.files.len(), l.hidden, l.total, l.generated),
            (0, 2, 2, 1)
        );
    }

    #[test]
    fn the_listing_hides_generated_files_but_counts_them() {
        let files = vec![file("src/a.rs"), file("Cargo.lock")];
        let none = std::collections::HashSet::new();
        let l = list_files(
            &files,
            &none,
            &ListInput {
                search: String::new(),
                show_generated: false,
                generated_globs: Vec::new(),
                status: None,
                reviewed: None,
            },
        )
        .unwrap();
        assert_eq!(
            (l.files.len(), l.total, l.hidden, l.generated),
            (1, 2, 1, 1)
        );
        let l = list_files(
            &files,
            &none,
            &ListInput {
                search: "cargo".into(),
                show_generated: true,
                generated_globs: Vec::new(),
                status: None,
                reviewed: None,
            },
        )
        .unwrap();
        assert_eq!(l.files[0].path, "Cargo.lock");
        assert!(l.files[0].generated);
    }

    #[test]
    fn the_list_input_rejects_unknown_fields() {
        let ok: Result<ListInput, _> =
            serde_json::from_str(r#"{"search":"","show_generated":true}"#);
        assert!(ok.is_ok());
        assert!(
            serde_json::from_str::<ListInput>(r#"{"search":"","show_generated":true,"root":"/"}"#)
                .is_err()
        );
    }

    #[test]
    fn returns_the_canonical_hunks() {
        let c = compare(CompareInput {
            base: "a\nb\n".into(),
            head: "a\nB\n".into(),
        })
        .unwrap();
        assert_eq!(c.hunks.len(), 1);
        assert_eq!(c.hunks[0].base, Range { start: 1, end: 2 });
        assert_eq!(c.hunks[0].head, Range { start: 1, end: 2 });
    }

    #[test]
    fn rejects_an_input_that_is_too_large() {
        let big = "x".repeat(MAX_SIDE_BYTES + 1);
        assert!(
            compare(CompareInput {
                base: big,
                head: String::new()
            })
            .is_err()
        );
    }

    #[test]
    fn the_input_has_no_path_and_rejects_unknown_fields() {
        let ok: Result<CompareInput, _> = serde_json::from_str(r#"{"base":"a","head":"b"}"#);
        assert!(ok.is_ok());
        let path: Result<CompareInput, _> =
            serde_json::from_str(r#"{"base":"a","head":"b","path":"/etc/passwd"}"#);
        assert!(path.is_err());
    }

    #[test]
    fn pasted_text_opens_as_a_session_with_text_sources_and_swaps() {
        let mut s = open_text_session(CompareInput {
            base: "one\ntwo\n".into(),
            head: "one\nTWO\n".into(),
        })
        .unwrap();
        let c = s.comparison().unwrap();
        assert_eq!(c.hunks.len(), 1);
        assert_eq!(c.sides[0].label, "Pasted text (before)");
        assert_eq!(c.sides[1].label, "Pasted text (after)");
        s.swap();
        let c = s.comparison().unwrap();
        assert_eq!(
            (c.base.as_str(), c.head.as_str()),
            ("one\nTWO\n", "one\ntwo\n")
        );
        assert_eq!(c.sides[0].label, "Pasted text (after)");
    }

    #[test]
    fn pasted_text_preserves_unicode_when_selecting_a_legacy_encoding() {
        let mut session = open_text_session(CompareInput {
            base: "žluť\n".into(),
            head: "\u{feff}žluť\n".into(),
        })
        .unwrap();
        session.set_encoding(Side::Left, "windows-1252").unwrap();
        session.set_encoding(Side::Right, "windows-1252").unwrap();

        let comparison = session.comparison().unwrap();
        assert_eq!(comparison.base, "žluť\n");
        assert_eq!(comparison.head, "\u{feff}žluť\n");
        assert_eq!(comparison.hunks.len(), 1);
        assert!(
            comparison
                .sides
                .iter()
                .all(|side| { side.encoding == "UTF-8" && side.encoding_override.is_none() })
        );
    }

    #[test]
    fn pasted_text_over_the_limit_is_rejected_and_empty_text_is_fine() {
        let big = "x".repeat(MAX_SIDE_BYTES + 1);
        assert!(
            open_text_session(CompareInput {
                base: big,
                head: String::new()
            })
            .is_err()
        );
        let c = open_text_session(CompareInput {
            base: String::new(),
            head: String::new(),
        })
        .unwrap()
        .comparison()
        .unwrap();
        assert!(c.hunks.is_empty());
    }

    #[test]
    fn a_hunk_of_blank_lines_only_is_ignored_and_kept_for_alignment() {
        let view = |base: &str, head: &str, ignore_blank_lines: bool| {
            compare_view(
                CompareInput {
                    base: base.into(),
                    head: head.into(),
                },
                ViewOptions {
                    ignore_blank_lines,
                    ..ViewOptions::default()
                },
            )
            .unwrap()
        };
        // Blank lines are added, and a line changes: two hunks, one is blank only.
        let (base, head) = ("a\nb\nc\n", "a\n\n  \nb\nC\n");
        let off = view(base, head, false);
        assert_eq!(off.hunks.len(), 2);
        assert!(off.hunks.iter().all(|h| !h.ignored) && !off.ignore_blank_lines);
        let on = view(base, head, true);
        // The hunks are the same: the option marks, it does not remove.
        assert_eq!(on.hunks.len(), 2);
        assert!(on.ignore_blank_lines);
        assert_eq!(
            on.hunks.iter().map(|h| h.ignored).collect::<Vec<_>>(),
            vec![true, false]
        );
        // A removed blank line is ignored too, and a changed line next to a
        // blank one is not (its hunk has a non-blank line).
        assert!(view("a\n\nb\n", "a\nb\n", true).hunks[0].ignored);
        assert!(!view("a\n\nb\n", "a\nx\nb\n", true).hunks[0].ignored);
        // A blank line replaced by another blank line is ignored, one replaced
        // by text is not.
        assert!(view("a\n\nb\n", "a\n \nb\n", true).hunks[0].ignored);
        assert!(!view("a\n\nb\n", "a\nz\nb\n", true).hunks[0].ignored);
    }

    #[test]
    fn the_blank_lines_option_stays_with_the_session_and_a_refresh() {
        let l = Snapshot::new(Source::File("l".into()), b"a\n".to_vec());
        let r = Snapshot::new(Source::File("r".into()), b"a\n\n".to_vec());
        let mut first = Session::new(l.clone(), r.clone());
        assert!(!first.comparison().unwrap().hunks[0].ignored);
        first.set_ignore_blank_lines(true);
        assert!(first.comparison().unwrap().hunks[0].ignored);
        let mut next = Session::new(l, r);
        next.keep_choices_of(&first);
        assert!(next.ignore_blank_lines());
    }

    #[test]
    fn the_blank_rule_follows_git_and_works_with_other_view_options() {
        let view = |base: &str, head: &str, whitespace: Whitespace| {
            compare_view(
                CompareInput {
                    base: base.into(),
                    head: head.into(),
                },
                ViewOptions {
                    whitespace,
                    ignore_blank_lines: true,
                    ..ViewOptions::default()
                },
            )
            .unwrap()
        };
        // Only ASCII white space is blank, as for git: a no-break space is text.
        assert!(!view("a\n", "a\n\u{a0}\n", Whitespace::Exact).hunks[0].ignored);
        // A last line without a line end: blank text after the final newline.
        assert!(view("a\n", "a\n ", Whitespace::Exact).hunks[0].ignored);
        // With the amount mode the hunks come from normalized lines and still
        // index the same lines.
        let c = view("a\n \nb\n", "a\n\t\nB\n", Whitespace::Amount);
        assert_eq!(
            c.hunks.iter().map(|h| h.ignored).collect::<Vec<_>>(),
            [false]
        );
        // The sides swapped: a removed blank line is ignored like an added one.
        assert!(view("a\n\n\nb\n", "a\nb\n", Whitespace::Exact).hunks[0].ignored);
    }
}
