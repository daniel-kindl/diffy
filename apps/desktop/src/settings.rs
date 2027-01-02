//! The settings file `diffy.toml` in the data folder (A-02, #563).
//!
//! - A missing file means the defaults. Diffy writes the file only when a
//!   setting changes.
//! - A file that is not valid TOML, or a value that is not valid, does not
//!   stop the app: Diffy uses the default for that value and keeps a warning
//!   that names it. It does not write the file until a setting changes. A file
//!   that is not valid TOML is then kept as `diffy.toml.invalid` (or
//!   `diffy.toml.invalid.2`, and so on, so an older copy stays). A file that
//!   cannot be read is never written: a change then lasts for the run only.
//! - A write is atomic: a temporary file, then a rename.
//! - A key that Diffy does not know stays in the file, with its comments, so
//!   the setting of a newer version is not lost.
//!
//! Sessions, reviews and named view profiles stay in the database.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::intraline::parse_mode;
use crate::ipc::{GLOB_ERROR_PREFIX, ViewOptions, clean_globs, parse_whitespace, set_start_view};

use diffy_comparison::profile::{Profile, Whitespace};
use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item, Table, value};

/// The name of the settings file in the data folder.
pub const FILE_NAME: &str = "diffy.toml";

/// The settings of Diffy, with their defaults.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// `system`, `light` or `dark`.
    pub theme: String,
    /// The view at start: `side_by_side` or `unified`.
    pub view: String,
    /// The unchanged lines around a change when unchanged runs fold, 0 to 50.
    pub context_lines: u32,
    /// The marks inside a changed line: `off`, `word` or `character`.
    pub intraline: String,
    /// Whether long lines wrap: in files of prose (`text`), `always` or `never`.
    pub wrap: String,
    /// The next rows of a wrapped line start at its indent.
    pub wrap_indent: bool,
    /// Every line shows, also the unchanged ones far from a change.
    pub all_lines: bool,
    /// The whitespace that the view ignores: `exact` (none), `trailing`, `amount` or `all`.
    pub whitespace: String,
    /// A change of blank lines only is no change.
    pub ignore_blank_lines: bool,
    /// A CR at the end of a line is ignored.
    pub ignore_cr: bool,
    /// The patterns of generated files, one glob each.
    pub generated_globs: Vec<String>,
    /// The width of the file list in pixels, 220 to 900.
    pub list_width: u32,
    /// The keys of each action of `SHORTCUTS` that has other keys than the default.
    pub keys: BTreeMap<String, String>,
    /// Check for a newer version at start.
    pub check_updates: bool,
    /// `error`, `warn`, `info`, `debug` or `trace`.
    pub log_level: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            view: "side_by_side".into(),
            context_lines: 3,
            intraline: "word".into(),
            wrap: "always".into(),
            wrap_indent: true,
            all_lines: false,
            whitespace: "exact".into(),
            ignore_blank_lines: false,
            ignore_cr: false,
            generated_globs: Vec::new(),
            list_width: 288,
            keys: BTreeMap::new(),
            check_updates: true,
            log_level: "info".into(),
        }
    }
}

impl Settings {
    /// The options that a comparison starts with.
    pub fn view_options(&self) -> ViewOptions {
        ViewOptions {
            // The value was checked when it came in.
            whitespace: parse_whitespace(&self.whitespace).unwrap_or(Whitespace::Exact),
            ignore_cr: self.ignore_cr,
            ignore_blank_lines: self.ignore_blank_lines,
        }
    }

    /// The settings of the person in the shape of a view profile.
    pub fn profile(&self) -> Profile {
        let view = self.view_options();
        Profile {
            whitespace: view.whitespace,
            ignore_cr_at_eol: view.ignore_cr,
            ignore_blank_lines: view.ignore_blank_lines,
            intraline: parse_mode(&self.intraline).unwrap_or(Profile::default().intraline),
            collapse_unchanged: !self.all_lines,
            context_lines: self.context_lines,
            generated_globs: self.generated_globs.clone(),
            ..Profile::default()
        }
    }
}

const THEMES: &[&str] = &["system", "light", "dark"];
const VIEWS: &[&str] = &["side_by_side", "unified"];
const INTRALINE: &[&str] = &["off", "word", "character"];
const WRAPS: &[&str] = &["text", "always", "never"];
const WHITESPACE: &[&str] = &["exact", "trailing", "amount", "all"];
const LOG_LEVELS: &[&str] = &["error", "warn", "info", "debug", "trace"];
const MAX_CONTEXT_LINES: u32 = 50;
/// The same limits as in `listWidth.ts`.
const LIST_WIDTHS: std::ops::RangeInclusive<u32> = 220..=900;

/// The actions with keys that a person can change. `keys.ts` has the same ones with their
/// defaults.
const SHORTCUTS: [&str; 15] = [
    "next_change",
    "previous_change",
    "next_file",
    "previous_file",
    "mark_reviewed",
    "next_to_review",
    "add_finding",
    "copy_findings",
    "swap_sides",
    "one_column",
    "wrap_lines",
    "file_list",
    "new_comparison",
    "close_comparison",
    "settings",
];

/// The keys that no action can have, as in `keys.ts`.
const FIXED_KEYS: &[&str] = &[
    "Ctrl+F",
    "Ctrl+G",
    "F6",
    "Ctrl+A",
    "Ctrl+C",
    "Ctrl+V",
    "Ctrl+X",
    "Ctrl+Y",
    "Ctrl+Shift+Z",
    "Ctrl+Z",
    "Alt+F4",
];

/// Whether `keys` is a shortcut, such as `F3`, `Shift+F3`, `Alt+Page Down` or `Ctrl+,`: a
/// function key, or Ctrl or Alt with another key. `keys.ts` has the same rule.
fn is_shortcut(keys: &str) -> bool {
    if FIXED_KEYS.contains(&keys) {
        return false;
    }
    let held = keys
        .strip_prefix("Ctrl+")
        .or_else(|| keys.strip_prefix("Alt+"));
    let key = held.unwrap_or(keys);
    let key = key.strip_prefix("Shift+").unwrap_or(key);
    if (1..=12).any(|n| key == format!("F{n}")) {
        return true;
    }
    let mut chars = key.chars();
    let character = matches!(
        (chars.next(), chars.next()),
        (Some(c), None) if c.is_ascii_graphic() && c != '+' && !c.is_ascii_lowercase()
    );
    held.is_some() && (character || key == "Page Up" || key == "Page Down")
}

/// One setting: its table and key in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Theme,
    View,
    ContextLines,
    Intraline,
    Wrap,
    WrapIndent,
    AllLines,
    Whitespace,
    IgnoreBlankLines,
    IgnoreCr,
    GeneratedGlobs,
    ListWidth,
    CheckUpdates,
    LogLevel,
    /// The keys of one action of `SHORTCUTS`.
    Shortcut(&'static str),
}

impl Key {
    const ALL: [Key; 14] = [
        Key::Theme,
        Key::View,
        Key::ContextLines,
        Key::Intraline,
        Key::Wrap,
        Key::WrapIndent,
        Key::AllLines,
        Key::Whitespace,
        Key::IgnoreBlankLines,
        Key::IgnoreCr,
        Key::GeneratedGlobs,
        Key::ListWidth,
        Key::CheckUpdates,
        Key::LogLevel,
    ];

    fn all() -> impl Iterator<Item = Key> {
        Key::ALL
            .into_iter()
            .chain(SHORTCUTS.into_iter().map(Key::Shortcut))
    }

    fn path(self) -> (&'static str, &'static str) {
        match self {
            Key::Theme => ("appearance", "theme"),
            Key::View => ("view", "mode"),
            Key::ContextLines => ("view", "context_lines"),
            Key::Intraline => ("view", "intraline"),
            Key::Wrap => ("view", "wrap"),
            Key::WrapIndent => ("view", "wrap_indent"),
            Key::AllLines => ("view", "all_lines"),
            Key::Whitespace => ("view", "whitespace"),
            Key::IgnoreBlankLines => ("view", "ignore_blank_lines"),
            Key::IgnoreCr => ("view", "ignore_cr"),
            Key::GeneratedGlobs => ("view", "generated_globs"),
            Key::ListWidth => ("view", "list_width"),
            Key::CheckUpdates => ("app", "check_updates"),
            Key::LogLevel => ("app", "log_level"),
            Key::Shortcut(action) => ("keys", action),
        }
    }

    fn name(self) -> String {
        let (table, key) = self.path();
        format!("{table}.{key}")
    }
}

fn one_of(v: &toml_edit::Value, allowed: &[&str]) -> Option<String> {
    v.as_str()
        .filter(|s| allowed.contains(s))
        .map(str::to_owned)
}

/// Read one value of the file into `settings`. `false` when it is not valid.
fn read_value(settings: &mut Settings, key: Key, v: &toml_edit::Value) -> bool {
    match key {
        Key::Theme => one_of(v, THEMES).map(|s| settings.theme = s).is_some(),
        Key::View => one_of(v, VIEWS).map(|s| settings.view = s).is_some(),
        Key::Intraline => one_of(v, INTRALINE)
            .map(|s| settings.intraline = s)
            .is_some(),
        Key::Wrap => one_of(v, WRAPS).map(|s| settings.wrap = s).is_some(),
        Key::Whitespace => one_of(v, WHITESPACE)
            .map(|s| settings.whitespace = s)
            .is_some(),
        Key::WrapIndent => v.as_bool().map(|b| settings.wrap_indent = b).is_some(),
        Key::AllLines => v.as_bool().map(|b| settings.all_lines = b).is_some(),
        Key::IgnoreBlankLines => v
            .as_bool()
            .map(|b| settings.ignore_blank_lines = b)
            .is_some(),
        Key::IgnoreCr => v.as_bool().map(|b| settings.ignore_cr = b).is_some(),
        Key::LogLevel => one_of(v, LOG_LEVELS)
            .map(|s| settings.log_level = s)
            .is_some(),
        Key::ContextLines => v
            .as_integer()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= MAX_CONTEXT_LINES)
            .map(|n| settings.context_lines = n)
            .is_some(),
        Key::ListWidth => v
            .as_integer()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| LIST_WIDTHS.contains(n))
            .map(|n| settings.list_width = n)
            .is_some(),
        Key::CheckUpdates => v.as_bool().map(|b| settings.check_updates = b).is_some(),
        Key::Shortcut(action) => v
            .as_str()
            .filter(|keys| is_shortcut(keys))
            .map(|keys| settings.keys.insert(action.to_owned(), keys.to_owned()))
            .is_some(),
        Key::GeneratedGlobs => v
            .as_array()
            .and_then(|a| {
                a.iter()
                    .map(|g| g.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            })
            .map(|g| settings.generated_globs = g)
            .is_some(),
    }
}

/// The value of one setting for the file. Keys that are the default have none.
fn file_value(settings: &Settings, key: Key) -> Item {
    match key {
        Key::Theme => value(settings.theme.as_str()),
        Key::View => value(settings.view.as_str()),
        Key::Intraline => value(settings.intraline.as_str()),
        Key::Wrap => value(settings.wrap.as_str()),
        Key::WrapIndent => value(settings.wrap_indent),
        Key::AllLines => value(settings.all_lines),
        Key::Whitespace => value(settings.whitespace.as_str()),
        Key::IgnoreBlankLines => value(settings.ignore_blank_lines),
        Key::IgnoreCr => value(settings.ignore_cr),
        Key::LogLevel => value(settings.log_level.as_str()),
        Key::ContextLines => value(i64::from(settings.context_lines)),
        Key::ListWidth => value(i64::from(settings.list_width)),
        Key::CheckUpdates => value(settings.check_updates),
        Key::Shortcut(action) => settings
            .keys
            .get(action)
            .map_or(Item::None, |keys| value(keys.as_str())),
        Key::GeneratedGlobs => {
            let mut a = toml_edit::Array::new();
            for g in &settings.generated_globs {
                a.push(g.as_str());
            }
            value(a)
        }
    }
}

/// Read the settings of `text`: the settings, the parsed document, and a
/// warning for each value that is not valid.
fn parse(text: &str) -> (Settings, Option<DocumentMut>, Vec<String>) {
    let mut settings = Settings::default();
    let doc = match text.parse::<DocumentMut>() {
        Ok(doc) => doc,
        Err(e) => {
            let reason = e.to_string().lines().next().unwrap_or_default().to_owned();
            return (
                settings,
                None,
                vec![format!(
                    "{FILE_NAME} is not valid TOML ({reason}). Diffy uses the default settings."
                )],
            );
        }
    };
    let mut warnings = Vec::new();
    for key in Key::all() {
        let (table, name) = key.path();
        let Some(item) = doc.get(table).and_then(|t| t.get(name)) else {
            continue;
        };
        let valid = item
            .as_value()
            .is_some_and(|v| read_value(&mut settings, key, v));
        if !valid {
            warnings.push(format!(
                "{FILE_NAME}: the value of {} is not valid. Diffy uses the default.",
                key.name()
            ));
        }
    }
    (settings, Some(doc), warnings)
}

/// A change of the settings from the page. A field that is `None` stays.
#[derive(Debug, Default, Deserialize)]
pub struct Change {
    pub theme: Option<String>,
    pub view: Option<String>,
    pub context_lines: Option<u32>,
    pub intraline: Option<String>,
    pub wrap: Option<String>,
    pub wrap_indent: Option<bool>,
    pub all_lines: Option<bool>,
    pub whitespace: Option<String>,
    pub ignore_blank_lines: Option<bool>,
    pub ignore_cr: Option<bool>,
    pub generated_globs: Option<Vec<String>>,
    pub list_width: Option<u32>,
    pub keys: Option<BTreeMap<String, String>>,
    pub check_updates: Option<bool>,
    pub log_level: Option<String>,
}

impl Change {
    /// Apply the change to `settings`. It returns the keys that changed, or the
    /// error of the first value that is not valid; then nothing changes.
    fn apply(self, settings: &mut Settings) -> Result<Vec<Key>, String> {
        fn check(name: &str, value: &str, allowed: &[&str]) -> Result<(), String> {
            if allowed.contains(&value) {
                Ok(())
            } else {
                Err(format!(
                    "{name} must be one of: {}. It is \"{value}\".",
                    allowed.join(", ")
                ))
            }
        }
        let mut next = settings.clone();
        let mut keys = Vec::new();
        if let Some(v) = self.theme {
            check("The theme", &v, THEMES)?;
            next.theme = v;
            keys.push(Key::Theme);
        }
        if let Some(v) = self.view {
            check("The view", &v, VIEWS)?;
            next.view = v;
            keys.push(Key::View);
        }
        if let Some(v) = self.intraline {
            check("The intraline mode", &v, INTRALINE)?;
            next.intraline = v;
            keys.push(Key::Intraline);
        }
        if let Some(v) = self.wrap {
            check("The wrap of long lines", &v, WRAPS)?;
            next.wrap = v;
            keys.push(Key::Wrap);
        }
        if let Some(v) = self.wrap_indent {
            next.wrap_indent = v;
            keys.push(Key::WrapIndent);
        }
        if let Some(v) = self.whitespace {
            check("The whitespace mode", &v, WHITESPACE)?;
            next.whitespace = v;
            keys.push(Key::Whitespace);
        }
        if let Some(v) = self.all_lines {
            next.all_lines = v;
            keys.push(Key::AllLines);
        }
        if let Some(v) = self.ignore_blank_lines {
            next.ignore_blank_lines = v;
            keys.push(Key::IgnoreBlankLines);
        }
        if let Some(v) = self.ignore_cr {
            next.ignore_cr = v;
            keys.push(Key::IgnoreCr);
        }
        if let Some(v) = self.log_level {
            check("The log level", &v, LOG_LEVELS)?;
            next.log_level = v;
            keys.push(Key::LogLevel);
        }
        if let Some(v) = self.context_lines {
            if v > MAX_CONTEXT_LINES {
                return Err(format!(
                    "The context lines must be 0 to {MAX_CONTEXT_LINES}. It is {v}."
                ));
            }
            next.context_lines = v;
            keys.push(Key::ContextLines);
        }
        if let Some(v) = self.list_width {
            if !LIST_WIDTHS.contains(&v) {
                return Err(format!(
                    "The width of the file list must be {} to {}. It is {v}.",
                    LIST_WIDTHS.start(),
                    LIST_WIDTHS.end()
                ));
            }
            next.list_width = v;
            keys.push(Key::ListWidth);
        }
        if let Some(v) = self.keys {
            for (action, shortcut) in &v {
                if !SHORTCUTS.contains(&action.as_str()) {
                    return Err(format!("There is no action \"{action}\" with keys."));
                }
                if !is_shortcut(shortcut) {
                    return Err(format!("\"{shortcut}\" cannot be the keys of an action."));
                }
            }
            next.keys = v;
            keys.extend(SHORTCUTS.into_iter().map(Key::Shortcut));
        }
        if let Some(v) = self.check_updates {
            next.check_updates = v;
            keys.push(Key::CheckUpdates);
        }
        if let Some(v) = self.generated_globs {
            // The file keeps the patterns as the person wrote them.
            clean_globs(&v)
                .map_err(|e| e.strip_prefix(GLOB_ERROR_PREFIX).unwrap_or(&e).to_owned())?;
            next.generated_globs = v
                .into_iter()
                .map(|g| g.trim().to_owned())
                .filter(|g| !g.is_empty())
                .collect();
            keys.push(Key::GeneratedGlobs);
        }
        *settings = next;
        Ok(keys)
    }
}

/// The settings of this run, and where they are kept.
#[derive(Debug)]
pub struct Store {
    /// The settings file, or `None` when the run has no data folder.
    path: Option<PathBuf>,
    /// The file as it was read, or `None` when it is missing or not valid TOML.
    doc: Option<DocumentMut>,
    /// The file exists, but it is not valid TOML.
    invalid: bool,
    /// The file exists, but it cannot be read. Diffy never writes it.
    unreadable: bool,
    settings: Settings,
    warnings: Vec<String>,
}

/// What the page gets: the settings and the warnings about the file.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub settings: Settings,
    pub warnings: Vec<String>,
}

impl Store {
    /// Read the settings file in `dir`. A missing folder means the defaults.
    pub fn load(dir: Option<&Path>) -> Self {
        let path = dir.map(|d| d.join(FILE_NAME));
        let mut unreadable = false;
        let (settings, doc, warnings, invalid) = match path.as_deref().map(std::fs::read) {
            None => (Settings::default(), None, Vec::new(), false),
            Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                (Settings::default(), None, Vec::new(), false)
            }
            Some(Err(e)) => {
                unreadable = true;
                (
                    Settings::default(),
                    None,
                    vec![format!(
                        "{FILE_NAME} cannot be read ({e}). Diffy uses the default settings and does not change the file."
                    )],
                    false,
                )
            }
            Some(Ok(bytes)) => {
                let (settings, doc, warnings) = parse(&String::from_utf8_lossy(&bytes));
                let invalid = doc.is_none();
                (settings, doc, warnings, invalid)
            }
        };
        Self {
            path,
            doc,
            invalid,
            unreadable,
            settings,
            warnings,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn view(&self) -> View {
        View {
            settings: self.settings.clone(),
            warnings: self.warnings.clone(),
        }
    }

    /// Apply `change` and write the file. A value that is not valid changes
    /// nothing. Without a data folder the change lasts for this run only.
    pub fn change(&mut self, change: Change) -> Result<View, String> {
        let mut settings = self.settings.clone();
        let keys = change.apply(&mut settings)?;
        if keys.is_empty() {
            return Ok(self.view());
        }
        self.settings = settings;
        let names: Vec<String> = keys.iter().map(|k| k.name()).collect();
        self.warnings
            .retain(|w| !names.iter().any(|n| w.contains(&format!(" {n} "))));
        self.write(&keys)?;
        Ok(self.view())
    }

    /// The values that the page kept in its browser storage before this file
    /// existed. A value that the file already has wins. It returns `true`
    /// when the values are now kept, so the page can forget its copy.
    pub fn import(&mut self, old: Change) -> Result<bool, String> {
        // The person did not change a setting: a file that is not valid or
        // cannot be read stays as it is, and the page keeps its copy.
        if self.invalid || self.unreadable {
            return Ok(false);
        }
        let has = |key: Key| {
            let (table, name) = key.path();
            self.doc
                .as_ref()
                .and_then(|d| d.get(table))
                .and_then(|t| t.get(name))
                .is_some()
        };
        let change = Change {
            theme: old
                .theme
                .filter(|v| THEMES.contains(&v.as_str()) && !has(Key::Theme)),
            intraline: old
                .intraline
                .filter(|v| INTRALINE.contains(&v.as_str()) && !has(Key::Intraline)),
            generated_globs: old
                .generated_globs
                .filter(|v| clean_globs(v).is_ok() && !has(Key::GeneratedGlobs)),
            ..Change::default()
        };
        self.change(change)?;
        Ok(self.path.is_some())
    }

    /// Write the changed `keys` into the document, then the document to the
    /// file, atomically. Other keys and comments of the file stay.
    fn write(&mut self, keys: &[Key]) -> Result<(), String> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if self.unreadable {
            return Err(format!(
                "{FILE_NAME} cannot be read, so Diffy does not change it. The change lasts until Diffy closes."
            ));
        }
        if self.invalid {
            // Keep the file that was not valid, so no text of the person is
            // lost. An older kept copy stays too.
            let kept = (1..)
                .map(|n| {
                    let suffix = if n == 1 {
                        String::new()
                    } else {
                        format!(".{n}")
                    };
                    path.with_file_name(format!("{FILE_NAME}.invalid{suffix}"))
                })
                .find(|p| !p.exists())
                .unwrap_or_else(|| path.with_file_name(format!("{FILE_NAME}.invalid")));
            std::fs::rename(&path, &kept)
                .map_err(|e| format!("{FILE_NAME} was not changed: {e}"))?;
            self.invalid = false;
            self.warnings.retain(|w| !w.contains("is not valid TOML"));
            self.warnings.push(format!(
                "The {FILE_NAME} that was not valid TOML is kept as {}.",
                kept.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        let doc = self.doc.get_or_insert_with(DocumentMut::new);
        for key in keys {
            let (table, name) = key.path();
            let item = file_value(&self.settings, *key);
            if item.is_none() {
                if let Some(table) = doc.get_mut(table).and_then(Item::as_table_like_mut) {
                    table.remove(name);
                }
                continue;
            }
            let entry = doc
                .entry(table)
                .or_insert_with(|| Item::Table(Table::new()));
            if entry.as_table_like().is_none() {
                // A value in the place of the table: replace it.
                *entry = Item::Table(Table::new());
            }
            if let Some(table) = entry.as_table_like_mut() {
                // A value that is there gets the new one in its place, with its comments.
                match (table.get_mut(name).and_then(Item::as_value_mut), item) {
                    (Some(old), Item::Value(mut new)) => {
                        *new.decor_mut() = old.decor().clone();
                        *old = new;
                    }
                    (_, item) => {
                        table.insert(name, item);
                    }
                }
            }
        }
        write_atomic(&path, doc.to_string().as_bytes())
            .map_err(|e| format!("{FILE_NAME} was not saved: {e}"))
    }
}

/// Write `bytes` to a temporary file next to `path`, then rename it.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!("{FILE_NAME}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The settings of this run.
pub struct State(pub Mutex<Store>);

/// The log level of a setting, for `logging::init`.
pub fn log_level(name: &str) -> tracing::level_filters::LevelFilter {
    use tracing::level_filters::LevelFilter;
    match name {
        "error" => LevelFilter::ERROR,
        "warn" => LevelFilter::WARN,
        "debug" => LevelFilter::DEBUG,
        "trace" => LevelFilter::TRACE,
        _ => LevelFilter::INFO,
    }
}

/// The theme of the window for a theme setting. `None` follows the system.
fn window_theme(setting: &str) -> Option<tauri::Theme> {
    match setting {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    }
}

/// Give the title bar the theme of the page. Windows only: on Linux the title
/// bar belongs to the desktop, and it keeps the look of the other windows (#631).
pub fn apply_theme(app: &tauri::AppHandle, settings: &Settings) {
    if cfg!(windows) {
        app.set_theme(window_theme(&settings.theme));
    }
}

#[tauri::command]
pub fn get_settings(state: tauri::State<'_, State>) -> Result<View, String> {
    let store = state.0.lock().map_err(|e| e.to_string())?;
    Ok(store.view())
}

#[tauri::command]
pub fn change_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    change: Change,
) -> Result<View, String> {
    let mut store = state.0.lock().map_err(|e| e.to_string())?;
    let result = store.change(change).inspect_err(|e| tracing::warn!("{e}"));
    // A change that is not saved can still apply to this run.
    apply_theme(&app, store.settings());
    set_start_view(store.settings().view_options());
    result
}

#[tauri::command]
pub fn import_browser_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    old: Change,
) -> Result<bool, String> {
    let mut store = state.0.lock().map_err(|e| e.to_string())?;
    let result = store.import(old);
    // As in `change_settings`: an import that is not saved applies to this run.
    apply_theme(&app, store.settings());
    let kept = result?;
    if kept {
        tracing::info!("the settings of the browser storage moved to {FILE_NAME}");
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), text).unwrap();
        let store = Store::load(Some(dir.path()));
        (dir, store)
    }

    fn read(dir: &tempfile::TempDir) -> String {
        std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap()
    }

    #[test]
    fn the_window_has_the_theme_of_the_setting() {
        assert_eq!(window_theme("light"), Some(tauri::Theme::Light));
        assert_eq!(window_theme("dark"), Some(tauri::Theme::Dark));
        assert_eq!(window_theme(&Settings::default().theme), None);
    }

    #[test]
    fn a_missing_file_means_the_defaults_and_no_file_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::load(Some(dir.path()));
        assert_eq!(store.settings(), &Settings::default());
        // No line of code ends out of the window.
        assert_eq!(store.settings().wrap, "always");
        assert!(store.warnings().is_empty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        // Without a data folder too.
        let none = Store::load(None);
        assert_eq!(none.settings(), &Settings::default());
    }

    #[test]
    fn a_comparison_starts_with_the_settings() {
        let settings = Settings {
            whitespace: "amount".into(),
            ignore_cr: true,
            all_lines: true,
            intraline: "character".into(),
            context_lines: 7,
            ..Settings::default()
        };
        let view = settings.view_options();
        assert_eq!(
            (view.whitespace, view.ignore_cr, view.ignore_blank_lines),
            (Whitespace::Amount, true, false)
        );
        let profile = settings.profile();
        assert_eq!(profile.whitespace, Whitespace::Amount);
        assert_eq!(
            (profile.collapse_unchanged, profile.context_lines),
            (false, 7)
        );
        assert_eq!(profile.intraline, parse_mode("character").unwrap());
        // Without a setting, a comparison is as it was.
        assert_eq!(Settings::default().view_options(), ViewOptions::default());
        assert_eq!(Settings::default().profile(), Profile::default());
    }

    #[test]
    fn a_full_file_is_read() {
        let (_dir, store) = load(
            r#"
[appearance]
theme = "dark"

[view]
mode = "unified"
context_lines = 0
intraline = "character"
wrap = "never"
wrap_indent = false
all_lines = true
whitespace = "all"
ignore_blank_lines = true
ignore_cr = true
generated_globs = ["dist/**", "*.min.js"]
list_width = 400

[keys]
next_file = "Ctrl+Page Down"

[app]
check_updates = false
log_level = "debug"
"#,
        );
        assert!(store.warnings().is_empty(), "{:?}", store.warnings());
        assert_eq!(
            store.settings(),
            &Settings {
                theme: "dark".into(),
                view: "unified".into(),
                context_lines: 0,
                intraline: "character".into(),
                wrap: "never".into(),
                wrap_indent: false,
                all_lines: true,
                whitespace: "all".into(),
                ignore_blank_lines: true,
                ignore_cr: true,
                generated_globs: vec!["dist/**".into(), "*.min.js".into()],
                list_width: 400,
                keys: BTreeMap::from([("next_file".into(), "Ctrl+Page Down".into())]),
                check_updates: false,
                log_level: "debug".into(),
            }
        );
        assert_eq!(
            log_level(&store.settings().log_level),
            tracing::level_filters::LevelFilter::DEBUG
        );
    }

    #[test]
    fn a_wrap_that_the_person_chose_stays() {
        for wrap in WRAPS {
            let (_dir, store) = load(&format!("[view]\nwrap = \"{wrap}\"\n"));
            assert_eq!(store.settings().wrap, *wrap);
            assert!(store.warnings().is_empty(), "{:?}", store.warnings());
        }
        // The older default is still a choice.
        assert!(WRAPS.contains(&"text"));
    }

    #[test]
    fn a_value_that_is_not_valid_uses_its_default_and_is_named() {
        let (dir, store) = load(
            "[appearance]\ntheme = \"blue\"\n[view]\ncontext_lines = 99\nintraline = \"off\"\ngenerated_globs = [1]\nlist_width = 901\n[app]\ncheck_updates = \"yes\"\n",
        );
        let d = Settings::default();
        assert_eq!(store.settings().theme, d.theme);
        assert_eq!(store.settings().context_lines, d.context_lines);
        assert_eq!(store.settings().generated_globs, d.generated_globs);
        assert!(store.settings().check_updates);
        // A valid value next to them is still read.
        assert_eq!(store.settings().intraline, "off");
        let w = store.warnings().join("\n");
        for name in [
            "appearance.theme",
            "view.context_lines",
            "view.generated_globs",
            "view.list_width",
            "app.check_updates",
        ] {
            assert!(w.contains(name), "{name} in {w}");
        }
        assert_eq!(store.warnings().len(), 5);
        // The file is not written.
        assert!(read(&dir).contains("\"blue\""));
    }

    #[test]
    fn a_file_that_is_not_toml_uses_the_defaults_and_is_kept() {
        let (dir, mut store) = load("theme = = dark\n");
        assert_eq!(store.settings(), &Settings::default());
        assert!(
            store.warnings()[0].contains("not valid TOML"),
            "{:?}",
            store.warnings()
        );
        assert_eq!(read(&dir), "theme = = dark\n", "not written at load");
        // A change writes a new file and keeps the old text.
        store
            .change(Change {
                theme: Some("light".into()),
                ..Change::default()
            })
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("diffy.toml.invalid")).unwrap(),
            "theme = = dark\n"
        );
        assert_eq!(Store::load(Some(dir.path())).settings().theme, "light");
    }

    #[test]
    fn a_change_keeps_unknown_keys_and_comments_and_clears_its_warning() {
        let (dir, mut store) = load(
            "# my settings\n[appearance]\ntheme = \"blue\" # a typo\nfont = \"Iosevka\"\n\n[future]\nkey = 1\n",
        );
        assert_eq!(store.warnings().len(), 1);
        let view = store
            .change(Change {
                theme: Some("dark".into()),
                context_lines: Some(5),
                ..Change::default()
            })
            .unwrap();
        assert!(view.warnings.is_empty(), "{:?}", view.warnings);
        let text = read(&dir);
        for kept in ["# my settings", "font = \"Iosevka\"", "[future]", "key = 1"] {
            assert!(text.contains(kept), "{kept} in {text}");
        }
        let again = Store::load(Some(dir.path()));
        assert_eq!(again.settings().theme, "dark");
        assert_eq!(again.settings().context_lines, 5);
        assert!(again.warnings().is_empty());
        // No temporary file stays.
        assert!(!dir.path().join("diffy.toml.tmp").exists());
    }

    #[test]
    fn a_value_that_is_not_valid_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::load(Some(dir.path()));
        for bad in [
            Change {
                whitespace: Some("some".into()),
                ..Change::default()
            },
            Change {
                list_width: Some(901),
                ..Change::default()
            },
            Change {
                list_width: Some(219),
                ..Change::default()
            },
            Change {
                theme: Some("dark".into()),
                view: Some("tabs".into()),
                ..Change::default()
            },
            Change {
                context_lines: Some(51),
                ..Change::default()
            },
            Change {
                log_level: Some("loud".into()),
                ..Change::default()
            },
            Change {
                wrap: Some("sometimes".into()),
                ..Change::default()
            },
            Change {
                generated_globs: Some(vec!["dist/**".into(), "[".into()]),
                ..Change::default()
            },
        ] {
            assert!(store.change(bad).is_err());
        }
        assert_eq!(store.settings(), &Settings::default());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn the_keys_of_an_action_change_and_go_back() {
        let (dir, mut store) = load(
            "# mine\n[keys]\nswap_sides = \"Alt+X\" # other hand\nnext_change = \"J\"\nlater = \"?\"\n",
        );
        let keys = |store: &Store| store.settings().keys.clone();
        let one = |action: &str, keys: &str| BTreeMap::from([(action.into(), keys.into())]);
        assert_eq!(keys(&store), one("swap_sides", "Alt+X"));
        assert_eq!(
            store.warnings(),
            ["diffy.toml: the value of keys.next_change is not valid. Diffy uses the default."]
        );
        let change = |keys| Change {
            keys: Some(keys),
            ..Change::default()
        };
        store
            .change(change(one("mark_reviewed", "Ctrl+Shift+M")))
            .unwrap();
        assert!(store.warnings().is_empty());
        // The action that is not in the change has its default again.
        assert_eq!(
            read(&dir),
            "# mine\n[keys]\nlater = \"?\"\nmark_reviewed = \"Ctrl+Shift+M\"\n"
        );
        assert_eq!(
            keys(&Store::load(Some(dir.path()))),
            one("mark_reviewed", "Ctrl+Shift+M")
        );
        for bad in [one("fly", "Alt+X"), one("swap_sides", "X")] {
            assert!(store.change(change(bad)).is_err());
        }
        store.change(change(BTreeMap::new())).unwrap();
        assert!(!read(&dir).contains("mark_reviewed"));
    }

    #[test]
    fn a_change_keeps_the_comments_of_the_other_keys() {
        let (dir, mut store) = load(
            "[keys]\n# why\nnext_file = \"Ctrl+Page Down\" # big\nswap_sides = \"Alt+X\" # hand\n",
        );
        let mut keys = store.settings().keys.clone();
        keys.insert("swap_sides".into(), "Alt+Y".into());
        let change = Change {
            keys: Some(keys),
            ..Change::default()
        };
        store.change(change).unwrap();
        assert_eq!(
            read(&dir),
            "[keys]\n# why\nnext_file = \"Ctrl+Page Down\" # big\nswap_sides = \"Alt+Y\" # hand\n"
        );
    }

    #[test]
    fn a_reset_of_the_keys_adds_nothing_to_the_file() {
        let (dir, mut store) = load("[view]\nwrap = \"never\"\n");
        let change = Change {
            keys: Some(BTreeMap::new()),
            ..Change::default()
        };
        store.change(change).unwrap();
        assert_eq!(read(&dir), "[view]\nwrap = \"never\"\n");
    }

    #[test]
    fn a_shortcut_is_a_function_key_or_has_ctrl_or_alt() {
        for good in [
            "F1",
            "Shift+F12",
            "Ctrl+Shift+K",
            "Alt+.",
            "Alt+Shift+Page Up",
        ] {
            assert!(is_shortcut(good), "{good}");
        }
        for bad in [
            "",
            "A",
            "Shift+A",
            "F13",
            "F05",
            "Ctrl+Alt+A",
            "Ctrl+C",
            "Ctrl+a",
            "Ctrl++",
            "Alt+",
            "Tab",
        ] {
            assert!(!is_shortcut(bad), "{bad}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in the place of the file: each read fails, on each system.
        std::fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
        let mut store = Store::load(Some(dir.path()));
        assert_eq!(store.settings(), &Settings::default());
        assert!(
            store.warnings()[0].contains("cannot be read"),
            "{:?}",
            store.warnings()
        );
        assert!(
            !store
                .import(Change {
                    theme: Some("dark".into()),
                    ..Change::default()
                })
                .unwrap(),
            "the page keeps its copy"
        );
        let err = store
            .change(Change {
                theme: Some("light".into()),
                ..Change::default()
            })
            .unwrap_err();
        assert!(err.contains("does not change it"), "{err}");
        assert_eq!(store.settings().theme, "light", "for this run");
        assert!(dir.path().join(FILE_NAME).is_dir());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_import_at_start_leaves_a_file_that_is_not_toml() {
        let (dir, mut store) = load("theme = = dark\n");
        let kept = store
            .import(Change {
                theme: Some("dark".into()),
                ..Change::default()
            })
            .unwrap();
        assert!(!kept);
        assert_eq!(read(&dir), "theme = = dark\n");
        assert!(!dir.path().join("diffy.toml.invalid").exists());
    }

    #[test]
    fn an_older_kept_copy_stays() {
        let (dir, mut store) = load("second = = 2\n");
        std::fs::write(dir.path().join("diffy.toml.invalid"), "first = = 1\n").unwrap();
        let view = store
            .change(Change {
                theme: Some("dark".into()),
                ..Change::default()
            })
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("diffy.toml.invalid")).unwrap(),
            "first = = 1\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("diffy.toml.invalid.2")).unwrap(),
            "second = = 2\n"
        );
        // The old warning is gone, and the new one names the copy.
        assert_eq!(view.warnings.len(), 1, "{:?}", view.warnings);
        assert!(
            view.warnings[0].contains("diffy.toml.invalid.2"),
            "{:?}",
            view.warnings
        );
    }

    #[test]
    fn the_write_is_atomic() {
        let (dir, mut store) = load("[view]\nmode = \"unified\"\n");
        // A folder in the place of the temporary file: the write fails, and the
        // file keeps its old text.
        std::fs::create_dir(dir.path().join("diffy.toml.tmp")).unwrap();
        let err = store
            .change(Change {
                view: Some("side_by_side".into()),
                ..Change::default()
            })
            .unwrap_err();
        assert!(err.contains("was not saved"), "{err}");
        assert_eq!(read(&dir), "[view]\nmode = \"unified\"\n");
    }

    #[test]
    fn the_browser_values_move_once_and_the_file_wins() {
        let (dir, mut store) = load("[appearance]\ntheme = \"light\"\n");
        let kept = store
            .import(Change {
                theme: Some("dark".into()),
                intraline: Some("character".into()),
                generated_globs: Some(vec!["dist/**".into(), "  ".into()]),
                ..Change::default()
            })
            .unwrap();
        assert!(kept);
        let again = Store::load(Some(dir.path()));
        assert_eq!(again.settings().theme, "light", "the file wins");
        assert_eq!(again.settings().intraline, "character");
        assert_eq!(
            again.settings().generated_globs,
            vec!["dist/**".to_string()]
        );
        // A value that is not valid in the browser storage is dropped.
        let mut fresh = Store::load(Some(tempfile::tempdir().unwrap().path()));
        assert!(
            fresh
                .import(Change {
                    theme: Some("blue".into()),
                    ..Change::default()
                })
                .unwrap()
        );
        assert_eq!(fresh.settings().theme, "system");
        // Without a data folder the page keeps its copy.
        let mut none = Store::load(None);
        assert!(
            !none
                .import(Change {
                    theme: Some("dark".into()),
                    ..Change::default()
                })
                .unwrap()
        );
        assert_eq!(none.settings().theme, "dark", "for this run");
    }

    #[test]
    fn a_value_in_the_place_of_a_table_is_replaced() {
        let (dir, mut store) = load("view = 3\n");
        assert_eq!(
            store.warnings().len(),
            0,
            "an unknown shape is not a setting"
        );
        store
            .change(Change {
                view: Some("unified".into()),
                ..Change::default()
            })
            .unwrap();
        assert_eq!(Store::load(Some(dir.path())).settings().view, "unified");
    }

    #[test]
    fn the_page_gets_the_settings_and_the_warnings() {
        let view = Store::load(None).view();
        let json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["settings"]["view"], "side_by_side");
        assert_eq!(json["settings"]["context_lines"], 3);
        assert_eq!(json["settings"]["generated_globs"], serde_json::json!([]));
        assert_eq!(json["warnings"], serde_json::json!([]));
    }
}
