//! Structured logging (H-01, #543, spec section 13).
//!
//! Levels: trace and debug record diagnostic state changes. Info records the
//! lifecycle and the operations that the person sees. Warn records a
//! recoverable degradation. Error records a failed operation. No event is
//! written for each line of a file.
//!
//! The log goes to the standard error output and to `diffy.log` in the data
//! folder (A-01). The file has a size limit: at [`FILE_LIMIT`] bytes it moves
//! to `diffy.log.1`, which replaces the older copy. So the log takes at most
//! two times [`FILE_LIMIT`]. The log stays on the computer.
//!
//! The log never holds file content, a token or a sensitive header:
//!
//! - No event takes file content. An error text names a path or a reason.
//! - Each line is masked before it is written: known token prefixes and the
//!   values of sensitive headers become `[redacted]`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing::level_filters::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The name of the log file in the data folder.
pub const FILE_NAME: &str = "diffy.log";
/// The size at which the log file moves to `diffy.log.1`.
pub const FILE_LIMIT: u64 = 1024 * 1024;

const MASK: &str = "[redacted]";

const TOKEN_PREFIXES: &[&str] = &["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"];
const HEADERS: &[&str] = &["authorization", "cookie", "set-cookie", "x-api-key"];

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '/' | '=')
}

/// Mask the secrets in a piece of log text.
pub fn redact(input: &str) -> String {
    input.split_inclusive('\n').map(redact_line).collect()
}

fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut line = line.to_owned();
    // A sensitive header: mask all after the name and the separator.
    for h in HEADERS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(h) {
            let after = from + pos + h.len();
            let trimmed = line[after..].trim_start_matches(['"', '\'', ' ']);
            if trimmed.starts_with(':') || trimmed.starts_with('=') {
                let end = line[after..]
                    .find(['\n', '\r'])
                    .map_or(line.len(), |p| after + p);
                let sep = line[after..end]
                    .find([':', '='])
                    .map_or(after, |p| after + p + 1);
                line.replace_range(sep..end, &format!(" {MASK}"));
                return redact_tokens(&line);
            }
            from = after;
        }
    }
    redact_tokens(&line)
}

fn redact_tokens(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    'outer: while let Some(c) = rest.chars().next() {
        for p in TOKEN_PREFIXES {
            if let Some(tail) = rest.strip_prefix(p) {
                let n: usize = tail
                    .chars()
                    .take_while(|c| is_token_char(*c))
                    .map(char::len_utf8)
                    .sum();
                out.push_str(MASK);
                rest = &tail[n..];
                continue 'outer;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The log file, with its size limit.
pub struct LogFile {
    path: PathBuf,
    limit: u64,
    file: Option<File>,
    size: u64,
}

impl LogFile {
    /// Open `path` to append, with the size limit `limit`.
    pub fn open(path: PathBuf, limit: u64) -> io::Result<Self> {
        let mut log = Self {
            path,
            limit,
            file: None,
            size: 0,
        };
        log.reopen()?;
        Ok(log)
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        self.size = file.metadata()?.len();
        self.file = Some(file);
        Ok(())
    }

    /// The path of the older copy: `diffy.log.1`.
    pub fn old_path(path: &Path) -> PathBuf {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".1");
        path.with_file_name(name)
    }

    /// Write one event. A full file first moves to the older copy. If the move
    /// fails, for example when another program holds the file on Windows, the
    /// event is added to the full file, and the next event tries again. A file
    /// that could not be opened is opened again first.
    fn write_event(&mut self, text: &[u8]) -> io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        if self.size > 0 && self.size + text.len() as u64 > self.limit {
            self.file = None;
            // A failed move is not an error: the full file takes the event.
            let _ = std::fs::rename(&self.path, Self::old_path(&self.path));
            self.reopen()?;
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("the log file is not open"))?;
        file.write_all(text)?;
        self.size += text.len() as u64;
        Ok(())
    }
}

/// Where the masked events go.
#[derive(Clone)]
enum Target {
    Stderr,
    File(Arc<Mutex<LogFile>>),
}

/// A writer for one event. It collects the event, then masks and writes it
/// when it is dropped, so one event is never split.
pub struct EventWriter {
    target: Target,
    pending: Vec<u8>,
}

impl Write for EventWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for EventWriter {
    fn drop(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let text = redact(&one_line(&String::from_utf8_lossy(&self.pending)));
        match &self.target {
            Target::Stderr => {
                let _ = io::stderr().write_all(text.as_bytes());
            }
            Target::File(file) => {
                if let Ok(mut file) = file.lock() {
                    // A log that cannot be written must not stop the app.
                    let _ = file.write_event(text.as_bytes());
                }
            }
        }
    }
}

/// Keep one event on one line: a line break or a carriage return in a value,
/// for example in a file name, becomes `\n` or `\r`. So a value cannot add a
/// line that looks like an event (CWE-117).
fn one_line(event: &str) -> String {
    let body = event.strip_suffix('\n').unwrap_or(event);
    let mut out = body.replace('\r', "\\r").replace('\n', "\\n");
    out.push('\n');
    out
}

/// Makes an [`EventWriter`] for each event.
#[derive(Clone)]
pub struct Writers(Target);

impl Writers {
    /// The writers for a log file.
    pub fn file(file: LogFile) -> Self {
        Self(Target::File(Arc::new(Mutex::new(file))))
    }
}

impl<'a> MakeWriter<'a> for Writers {
    type Writer = EventWriter;

    fn make_writer(&'a self) -> Self::Writer {
        EventWriter {
            target: self.0.clone(),
            pending: Vec::new(),
        }
    }
}

/// Start the log at `level`: to the standard error output, and to
/// `diffy.log` in `dir` when there is a data folder. It returns the path of the
/// log file, or `None` when there is no file. A second call does nothing.
pub fn init(dir: Option<&Path>, level: LevelFilter) -> Option<PathBuf> {
    let file = dir.and_then(|dir| {
        let path = dir.join(FILE_NAME);
        match LogFile::open(path.clone(), FILE_LIMIT) {
            Ok(file) => Some((path, file)),
            Err(e) => {
                eprintln!(
                    "diffy: the log file {} cannot be written: {e}",
                    path.display()
                );
                None
            }
        }
    });
    let stderr = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(Writers(Target::Stderr));
    let (path, file_layer) = match file {
        Some((path, file)) => (
            Some(path),
            Some(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(Writers::file(file)),
            ),
        ),
        None => (None, None),
    };
    let started = tracing_subscriber::registry()
        .with(level)
        .with(stderr)
        .with(file_layer)
        .try_init()
        .is_ok();
    if started {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            log_panic(info.location());
            default(info);
        }));
    }
    path.filter(|_| started)
}

/// Log the place of a panic. The app on Windows has no console (#624), so without this
/// nobody sees it. The message is left out: it can quote a part of a file.
fn log_panic(place: Option<&std::panic::Location<'_>>) {
    match place {
        Some(place) => tracing::error!("Diffy panicked at {place}"),
        None => tracing::error!("Diffy panicked"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn tokens_and_sensitive_headers_are_masked() {
        let line = "push failed: token ghp_AbC123/x= used, Authorization: Bearer abc\n";
        let out = redact(line);
        assert!(!out.contains("AbC123"), "{out}");
        assert!(!out.contains("Bearer"), "{out}");
        assert_eq!(
            out,
            "push failed: token [redacted] used, Authorization: [redacted]\n"
        );
        assert_eq!(
            redact("cookie=\"a=b\"\nnext github_pat_Z9 ok\n"),
            "cookie= [redacted]\nnext [redacted] ok\n"
        );
        // A word that only contains a header name stays.
        assert_eq!(redact("the cookies are fine\n"), "the cookies are fine\n");
        assert_eq!(redact("Grüße ghs_1 ü"), "Grüße [redacted] ü");
    }

    /// Run `log` with a subscriber that writes to a log file, and return the
    /// text of the file.
    pub(crate) fn logged(log: impl FnOnce()) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let writers = Writers::file(LogFile::open(path.clone(), FILE_LIMIT).unwrap());
        let subscriber = tracing_subscriber::registry().with(LevelFilter::INFO).with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(writers),
        );
        tracing::subscriber::with_default(subscriber, log);
        std::fs::read_to_string(&path).unwrap()
    }

    /// An event goes through the real subscriber stack into the file, masked.
    #[test]
    fn the_log_file_holds_no_token_and_no_sensitive_header() {
        let log = logged(|| {
            tracing::error!("upload failed: Authorization: Bearer xyz, token ghp_Q1w2E3");
            tracing::info!("comparison opened");
            tracing::debug!("not at this level");
        });
        assert!(log.contains("upload failed"), "{log}");
        assert!(log.contains("comparison opened"), "{log}");
        for leaked in ["Bearer", "xyz", "Q1w2E3", "not at this level"] {
            assert!(!log.contains(leaked), "{leaked} in {log}");
        }
        assert_eq!(log.lines().count(), 2, "{log}");
    }

    /// A value with a line break cannot add a line that looks like an event.
    #[test]
    fn a_line_break_in_a_value_stays_in_its_event() {
        let log = logged(|| {
            let path = "a.txt\n2026-12-10T00:00:00Z  INFO diffy_desktop: Diffy stopped\r";
            tracing::error!("an operation failed: {path} is not a changed file");
        });
        assert_eq!(log.lines().count(), 1, "{log}");
        assert!(log.contains("a.txt\\n2026"), "{log}");
        assert!(
            log.ends_with("Diffy stopped\\r is not a changed file\n"),
            "{log}"
        );
        assert_eq!(one_line("x"), "x\n");
    }

    #[test]
    fn a_panic_is_logged_with_its_place() {
        let log = logged(|| log_panic(Some(std::panic::Location::caller())));
        assert!(log.contains("ERROR"), "{log}");
        assert!(log.contains("Diffy panicked at "), "{log}");
        assert!(log.contains("logging.rs:"), "{log}");
    }

    /// A comparison that fails is logged with its reason, not with the text
    /// of the files. A comparison that a newer one replaced is not logged.
    #[test]
    fn a_failed_comparison_is_logged_without_file_content() {
        let content = "fn secret_source() {}\n";
        let large = content.repeat(crate::ipc::MAX_SIDE_BYTES / content.len() + 1);
        let log = logged(|| {
            let failed = crate::ipc::open_text_session(crate::ipc::CompareInput {
                base: large,
                head: content.to_owned(),
            })
            .map(|_| ());
            assert!(failed.is_err());
            crate::ipc::log_failure(&failed);
            crate::ipc::log_failure::<()>(&Err(crate::ipc::SUPERSEDED.to_owned()));
            crate::ipc::log_failure(&Ok(()));
        });
        assert!(log.contains("ERROR"), "{log}");
        assert!(
            log.contains("an operation failed: a side is larger than"),
            "{log}"
        );
        assert!(!log.contains("secret_source"), "{log}");
        assert_eq!(log.lines().count(), 1, "{log}");
    }

    #[test]
    fn a_full_log_file_moves_to_the_older_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "old line\n").unwrap();
        let mut log = LogFile::open(path.clone(), 20).unwrap();
        log.write_event(b"first 1234\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "old line\nfirst 1234\n"
        );
        // The next event does not fit: the file moves, and a new file starts.
        log.write_event(b"second 123\n").unwrap();
        let old = LogFile::old_path(&path);
        assert_eq!(
            std::fs::read_to_string(&old).unwrap(),
            "old line\nfirst 1234\n"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second 123\n");
        // Again: the older copy is replaced, so the log takes at most two files.
        log.write_event(b"third 1234\n").unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "second 123\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "third 1234\n");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        // A move that fails keeps the log: the event goes to the full file.
        let blocked = tempfile::tempdir().unwrap();
        let stuck_path = blocked.path().join(FILE_NAME);
        std::fs::create_dir_all(LogFile::old_path(&stuck_path).join("full")).unwrap();
        let mut stuck = LogFile::open(stuck_path.clone(), 20).unwrap();
        stuck.write_event(b"first 1234\n").unwrap();
        stuck.write_event(b"second 123\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&stuck_path).unwrap(),
            "first 1234\nsecond 123\n"
        );
        // A file that is not open is opened again.
        stuck.file = None;
        std::fs::remove_dir_all(LogFile::old_path(&stuck_path)).unwrap();
        stuck.write_event(b"third 1234\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&stuck_path).unwrap(),
            "third 1234\n"
        );
        assert_eq!(
            std::fs::read_to_string(LogFile::old_path(&stuck_path)).unwrap(),
            "first 1234\nsecond 123\n"
        );
        // One event larger than the limit is still written in one piece.
        log.write_event(&[b'x'; 30]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap().len(), 30);
    }

    #[test]
    fn a_log_file_that_cannot_be_opened_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in the place of the file.
        std::fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
        assert!(LogFile::open(dir.path().join(FILE_NAME), FILE_LIMIT).is_err());
    }
}
