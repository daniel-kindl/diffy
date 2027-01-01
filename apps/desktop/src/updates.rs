//! In-app updates with the Tauri updater (spec section 17).
//!
//! - The updater checks the minisign signature with the public key of
//!   `tauri.conf.json` (`plugins.updater.pubkey`) before it writes a file (Q9,
//!   Q50). The same file turns on `requireSignedVersion` (Q73).
//! - Rust selects the channel and its endpoint (Q50, Q72). The page cannot
//!   select an endpoint.
//! - Before an install, Diffy stores the target version. At the next start, an
//!   older running version means that the update did not install (Q77).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_updater::UpdaterExt;

/// The fixed tag of the GitHub pre-release that holds the `latest.json` of the
/// pre-release channel (Q72).
pub const PRERELEASE_TAG: &str = "channel-prerelease";

const RELEASES: &str = "https://github.com/daniel-kindl/diffy/releases";

/// The file in the app data folder that holds the target version of an
/// install that started (Q77).
const PENDING_FILE: &str = "update-pending.txt";

/// A check waits at most this long for the server. The updater has no timeout
/// of its own (map line 103).
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// A download waits at most this long. The updater does not pass the check
/// timeout to the download, and a reqwest timeout covers the whole body, so
/// this bound is long enough for the AppImage (about 90 MB) on a slow line.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Prerelease,
}

/// The `latest.json` of a channel (Q72).
pub fn endpoint(channel: Channel) -> tauri::Url {
    let url = match channel {
        Channel::Stable => format!("{RELEASES}/latest/download/latest.json"),
        Channel::Prerelease => format!("{RELEASES}/download/{PRERELEASE_TAG}/latest.json"),
    };
    tauri::Url::parse(&url).expect("a fixed update URL")
}

/// The channel that this build checks, or the reason why it does not check.
///
/// - With no key, no build checks.
/// - Version 0.0.0 is a developer build, which has no channel.
/// - A v0.0.x build or a version with a pre-release part is on the pre-release
///   channel (Q36). Each other version is on the stable channel.
/// - `self_updating` is false for a Linux build that is not an AppImage: only
///   the AppImage can replace itself.
pub fn check_channel(
    version: &semver::Version,
    public_key: &str,
    self_updating: bool,
) -> Result<Channel, &'static str> {
    if public_key.trim().is_empty() {
        Err("This build has no update key.")
    } else if *version == semver::Version::new(0, 0, 0) {
        Err("A developer build does not check for updates.")
    } else if !self_updating {
        Err("Only the AppImage of Diffy updates itself.")
    } else if !version.pre.is_empty() || (version.major == 0 && version.minor == 0) {
        Ok(Channel::Prerelease)
    } else {
        Ok(Channel::Stable)
    }
}

/// Store the target version before the install starts (Q77).
pub fn store_pending(dir: &Path, target: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(PENDING_FILE), target)
}

/// Forget the stored target version.
pub fn clear_pending(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(PENDING_FILE));
}

/// What became of the update that the last run started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastUpdate {
    /// The running version is the target, or a newer one.
    Installed,
    /// The running version is older than this target (Q77).
    Failed(String),
}

/// Read and forget the stored target version, and compare it with the running
/// version.
pub fn take_last_update(dir: &Path, running: &semver::Version) -> Option<LastUpdate> {
    let path = dir.join(PENDING_FILE);
    let stored = std::fs::read_to_string(&path).ok()?;
    clear_pending(dir);
    let target = semver::Version::parse(stored.trim()).ok()?;
    Some(if target > *running {
        LastUpdate::Failed(target.to_string())
    } else {
        LastUpdate::Installed
    })
}

/// The installers of earlier updates that `temp` still holds, each with its
/// folder. On Windows the updater keeps the installer in
/// `<app>-<version>-updater-<random>`, starts it and exits, so nobody deletes
/// it. A newer version than the running one can belong to an install that
/// another copy of Diffy starts now, so it is not in the list.
fn old_installers(temp: &Path, app: &str, running: &semver::Version) -> Vec<(PathBuf, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (version, _) = name
                .strip_prefix(app)?
                .strip_prefix('-')?
                .rsplit_once("-updater-")?;
            if semver::Version::parse(version).ok()? > *running {
                return None;
            }
            // Not a link: `file_type` does not follow it.
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let folder = entry.path();
            let installer = folder.join(format!("{app}-{version}-installer.exe"));
            Some((folder, installer))
        })
        .collect()
}

/// Delete the installers of earlier updates (#635). It deletes only the file
/// that the updater wrote, and its folder when nothing else is in it. An
/// installer that still runs cannot be deleted: a later start does it.
fn delete_old_installers(temp: &Path, app: &str, running: &semver::Version) {
    for (folder, installer) in old_installers(temp, app, running) {
        if let Err(e) = std::fs::remove_file(&installer)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::debug!("the installer of an earlier update stays: {e}");
            continue;
        }
        match std::fs::remove_dir(&folder) {
            Ok(()) => tracing::info!("deleted the installer of an earlier update"),
            Err(e) => tracing::debug!("the folder of an earlier update stays: {e}"),
        }
    }
}

/// At start, on Windows: delete the installers of earlier updates. The temp
/// folder can have many entries, so the start does not wait for this.
pub fn clean_up<R: Runtime>(app: &AppHandle<R>) {
    if cfg!(windows) {
        let info = app.package_info();
        let (name, running) = (info.name.clone(), info.version.clone());
        std::thread::spawn(move || delete_old_installers(&std::env::temp_dir(), &name, &running));
    }
}

/// What a check found, for the page. It has no release notes: the manifest is
/// not signed, so its text is not shown.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CheckResult {
    /// This build does not check.
    Disabled { reason: String },
    /// No newer version.
    Current,
    /// A newer version that the user can install.
    Available { version: String },
    /// The check failed, for example with no network. Nothing changed.
    Failed { message: String },
}

/// The update that the last check found, kept for the install, and what became
/// of the update before this start.
#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<tauri_plugin_updater::Update>>,
    last: Mutex<Option<LastUpdate>>,
}

impl Updates {
    /// At start: remember what became of the last update.
    fn note_last(&self, dir: Option<&Path>, running: &semver::Version) {
        let last = dir.and_then(|d| take_last_update(d, running));
        match &last {
            Some(LastUpdate::Failed(target)) => {
                tracing::warn!(target_version = %target, "the last update did not install");
            }
            Some(LastUpdate::Installed) => tracing::info!("the last update is installed"),
            None => {}
        }
        if let Ok(mut slot) = self.last.lock() {
            *slot = last;
        }
    }

    fn last(&self) -> Option<LastUpdate> {
        self.last.lock().ok().and_then(|s| s.clone())
    }

    fn not_installed(&self) -> Option<String> {
        match self.last()? {
            LastUpdate::Failed(target) => Some(target),
            LastUpdate::Installed => None,
        }
    }

    /// Check `url`, and keep a newer version for the install.
    async fn check<R: Runtime>(&self, app: &AppHandle<R>, url: tauri::Url) -> CheckResult {
        let built = app
            .updater_builder()
            .timeout(CHECK_TIMEOUT)
            .endpoints(vec![url])
            .and_then(|b| b.build());
        let result = match built {
            Ok(updater) => updater.check().await,
            Err(e) => Err(e),
        };
        match result {
            Ok(Some(mut update)) => {
                update.timeout = Some(DOWNLOAD_TIMEOUT);
                tracing::info!(version = %update.version, "update check: a newer version is available");
                let answer = CheckResult::Available {
                    version: update.version.clone(),
                };
                if let Ok(mut slot) = self.found.lock() {
                    *slot = Some(update);
                }
                answer
            }
            Ok(None) => {
                tracing::info!("update check: Diffy is up to date");
                CheckResult::Current
            }
            Err(e) => {
                tracing::warn!("the update check failed: {e}");
                CheckResult::Failed {
                    message: e.to_string(),
                }
            }
        }
    }

    /// The update that the last check found. The install uses it once.
    fn take_found(&self) -> Result<tauri_plugin_updater::Update, String> {
        self.found
            .lock()
            .map_err(|_| "The update state is not available.".to_string())?
            .take()
            .ok_or_else(|| "Check for updates first.".to_string())
    }
}

/// The minisign public key of the updater (Q9, Q36, Q52), from
/// `plugins.updater.pubkey` of `tauri.conf.json`. The key is set (#500). The
/// private key is in the secrets of the `release` environment, and the owner
/// keeps an offline backup. The release workflow fails when the private key is
/// not the pair of this key (`scripts/local/release.mjs`). A build with an empty
/// key does not check for updates.
fn configured_key(plugins: &tauri::utils::config::PluginConfig) -> String {
    plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .unwrap_or_default()
        .to_string()
}

/// The answer of a check at start when the setting turns it off, or `None`
/// when the check runs. A check that the person starts always runs.
fn skipped_at_start(manual: bool, at_start_on: bool) -> Option<CheckResult> {
    (!manual && !at_start_on).then(|| CheckResult::Disabled {
        reason: "The update check at start is off.".into(),
    })
}

/// The setting "check for updates at start". On when there are no settings.
fn check_at_start<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<crate::settings::State>()
        .and_then(|s| s.0.lock().ok().map(|s| s.settings().check_updates))
        .unwrap_or(true)
}

/// The data folder of this run (A-01).
fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    crate::data::dir(app)
}

/// Only the AppImage replaces itself on Linux. Windows uses the NSIS installer.
fn self_updating() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

/// At start: remember what became of the last update (Q77).
pub fn note_last_update<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Updates>()
        .note_last(data_dir(app).as_deref(), &app.package_info().version);
}

/// The target version of an update that did not install at the last start, or
/// `None` (Q77).
#[tauri::command]
pub fn update_not_installed(updates: tauri::State<'_, Updates>) -> Option<String> {
    updates.not_installed()
}

/// Whether this is the first start after an update.
#[tauri::command]
pub fn update_installed(updates: tauri::State<'_, Updates>) -> bool {
    updates.last() == Some(LastUpdate::Installed)
}

/// The channel of this running build, or why it does not check (A-04).
pub fn channel_of<R: Runtime>(
    app: &AppHandle<R>,
    version: &semver::Version,
) -> Result<Channel, &'static str> {
    check_channel(
        version,
        &configured_key(&app.config().plugins),
        self_updating(),
    )
}

/// Ask the channel of this build for a newer version. It never installs.
#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
    updates: tauri::State<'_, Updates>,
    manual: bool,
) -> Result<CheckResult, String> {
    // The check at start follows the setting (A-02). A check that the person
    // starts always runs.
    if let Some(skipped) = skipped_at_start(manual, check_at_start(&app)) {
        return Ok(skipped);
    }
    match channel_of(&app, &app.package_info().version) {
        Err(reason) => Ok(CheckResult::Disabled {
            reason: reason.to_string(),
        }),
        Ok(channel) => Ok(updates.check(&app, endpoint(channel)).await),
    }
}

/// Download, check the signature of and install the update that the last check
/// found, then start the new version. The page asks the user first (spec
/// section 17). On Windows the updater starts the NSIS installer and the app
/// exits before this returns.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    updates: tauri::State<'_, Updates>,
    attempt: u32,
) -> Result<(), String> {
    let update = updates.take_found()?;
    let dir = data_dir(&app).ok_or_else(|| "Diffy has no data folder.".to_string())?;
    install(&dir, &update, |progress| {
        // The page only shows it: an update goes on without it.
        let _ = tauri::Emitter::emit(&app, "diffy-update-progress", Told { attempt, progress });
    })
    .await?;
    app.restart()
}

/// How far an install is, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum Progress {
    /// `percent` is `None` when the server does not say how large the update is.
    Downloading { percent: Option<u8> },
    /// The download is complete: the signature check and then the install.
    Installing,
}

/// A progress with the number that the page gave the install. An event can arrive after
/// the install failed, and then it must not count for the next one.
#[derive(Clone, Debug, serde::Serialize)]
struct Told {
    attempt: u32,
    #[serde(flatten)]
    progress: Progress,
}

/// Counts the bytes of a download. It gives a progress only when the percent changes,
/// so the page does not get one for each part of a large file.
#[derive(Default)]
struct Download {
    received: u64,
    told: Option<Progress>,
}

impl Download {
    fn add(&mut self, bytes: usize, total: Option<u64>) -> Option<Progress> {
        self.received = self.received.saturating_add(bytes as u64);
        let percent = total
            .filter(|total| *total > 0)
            .map(|total| (u128::from(self.received) * 100 / u128::from(total)).min(100))
            .and_then(|percent| u8::try_from(percent).ok());
        let now = Progress::Downloading { percent };
        (self.told.replace(now) != Some(now)).then_some(now)
    }
}

/// Store the target version in `dir`, then download, check and install the
/// update. A failure changes nothing: the updater checks the signature before
/// it writes a file, and an AppImage that does not install is put back (Q50,
/// Q55). So the target is forgotten, and the next start reports nothing.
async fn install(
    dir: &Path,
    update: &tauri_plugin_updater::Update,
    tell: impl Fn(Progress),
) -> Result<(), String> {
    store_pending(dir, &update.version).map_err(|e| {
        tracing::error!("the update did not start: {e}");
        format!("The update did not start: {e}")
    })?;
    tracing::info!(version = %update.version, "update install started");
    let mut download = Download::default();
    update
        .download_and_install(
            |bytes, total| {
                if let Some(progress) = download.add(bytes, total) {
                    tell(progress);
                }
            },
            || tell(Progress::Installing),
        )
        .await
        .map_err(|e| {
            clear_pending(dir);
            tracing::error!(version = %update.version, "the update did not install: {e}");
            format!("The update did not install: {e}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_progress_names_its_install() {
        let told = |progress| {
            serde_json::to_value(Told {
                attempt: 2,
                progress,
            })
            .unwrap()
        };
        assert_eq!(
            told(Progress::Downloading { percent: Some(42) }),
            serde_json::json!({ "attempt": 2, "phase": "downloading", "percent": 42 })
        );
        assert_eq!(
            told(Progress::Installing),
            serde_json::json!({ "attempt": 2, "phase": "installing" })
        );
    }

    #[test]
    fn only_the_check_at_start_follows_the_setting() {
        assert!(skipped_at_start(false, false).is_some());
        assert_eq!(skipped_at_start(true, false), None, "a manual check runs");
        assert_eq!(skipped_at_start(false, true), None);
        assert_eq!(skipped_at_start(true, true), None);
    }

    #[test]
    fn the_installers_of_earlier_updates_are_deleted() {
        let temp = tempfile::tempdir().unwrap();
        let folder = |name: &str, files: &[&str]| {
            let path = temp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            for file in files {
                std::fs::write(path.join(file), "x").unwrap();
            }
            path
        };
        let older = folder("Diffy-0.2.0-updater-aB3", &["Diffy-0.2.0-installer.exe"]);
        let same = folder("Diffy-1.0.0-updater-w70", &["Diffy-1.0.0-installer.exe"]);
        let empty = folder("Diffy-0.2.1-updater-c", &[]);
        let more = folder(
            "Diffy-0.1.0-updater-d",
            &["Diffy-0.1.0-installer.exe", "notes.txt"],
        );
        let newer = folder("Diffy-1.1.0-updater-e", &["Diffy-1.1.0-installer.exe"]);
        let other = folder("Diffyx-0.2.0-updater-f", &["Diffyx-0.2.0-installer.exe"]);
        let no_version = folder("Diffy-old-updater-g", &["Diffy-old-installer.exe"]);
        let file = temp.path().join("Diffy-0.2.0-updater-h");
        std::fs::write(&file, "x").unwrap();

        delete_old_installers(temp.path(), "Diffy", &semver::Version::new(1, 0, 0));

        assert!(!older.exists() && !same.exists() && !empty.exists());
        assert!(more.join("notes.txt").exists(), "a file of somebody else");
        assert!(newer.join("Diffy-1.1.0-installer.exe").exists());
        assert!(other.join("Diffyx-0.2.0-installer.exe").exists());
        assert!(no_version.join("Diffy-old-installer.exe").exists());
        assert!(file.exists());

        #[cfg(unix)]
        {
            // A link to a folder is not a folder of the updater.
            let target = tempfile::tempdir().unwrap();
            let installer = target.path().join("Diffy-0.2.0-installer.exe");
            std::fs::write(&installer, "x").unwrap();
            let link = temp.path().join("Diffy-0.2.0-updater-i");
            std::os::unix::fs::symlink(target.path(), &link).unwrap();
            delete_old_installers(temp.path(), "Diffy", &semver::Version::new(1, 0, 0));
            assert!(installer.exists());
        }

        // A temp folder that cannot be read is no error.
        delete_old_installers(
            &temp.path().join("no"),
            "Diffy",
            &semver::Version::new(1, 0, 0),
        );
    }

    #[test]
    fn the_check_at_start_follows_the_setting() {
        let app = tauri::test::mock_app();
        assert!(check_at_start(app.handle()), "on without settings");
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(crate::settings::FILE_NAME),
            "[app]\ncheck_updates = false\n",
        )
        .unwrap();
        app.manage(crate::settings::State(Mutex::new(
            crate::settings::Store::load(Some(dir.path())),
        )));
        assert!(!check_at_start(app.handle()));
    }

    /// A-01: the update file of Q77 is read from the selected data folder,
    /// here a portable folder.
    #[test]
    fn the_update_file_is_in_the_selected_data_folder() {
        let folder = tempfile::tempdir().unwrap();
        let portable = folder.path().join(crate::data::PORTABLE_DIR);
        let app = tauri::test::mock_app();
        app.manage(Updates::default());
        app.manage(crate::data::Data(Ok(crate::data::Folder {
            mode: crate::data::Mode::Portable,
            path: portable.clone(),
        })));
        assert_eq!(data_dir(app.handle()), Some(portable.clone()));
        store_pending(&portable, "99.0.0").unwrap();
        note_last_update(app.handle());
        assert_eq!(
            app.state::<Updates>().not_installed().as_deref(),
            Some("99.0.0")
        );
        assert!(
            !portable.join(PENDING_FILE).exists(),
            "the file is read once"
        );

        // Without a data folder, there is no update file.
        let none = tauri::test::mock_app();
        none.manage(crate::data::Data(Err("no folder".into())));
        assert_eq!(data_dir(none.handle()), None);
    }

    fn v(s: &str) -> semver::Version {
        semver::Version::parse(s).unwrap()
    }

    #[test]
    fn a_dogfood_build_is_on_the_prerelease_channel() {
        for version in ["0.0.1", "0.0.7", "0.1.0-rc.1", "1.2.0-beta.2"] {
            assert_eq!(
                check_channel(&v(version), "k", true),
                Ok(Channel::Prerelease)
            );
        }
    }

    #[test]
    fn a_release_is_on_the_stable_channel() {
        for version in ["0.1.0", "0.2.3", "1.0.0"] {
            assert_eq!(check_channel(&v(version), "k", true), Ok(Channel::Stable));
        }
    }

    #[test]
    fn each_channel_has_its_own_manifest() {
        assert_eq!(
            endpoint(Channel::Stable).as_str(),
            "https://github.com/daniel-kindl/diffy/releases/latest/download/latest.json"
        );
        assert_eq!(
            endpoint(Channel::Prerelease).as_str(),
            "https://github.com/daniel-kindl/diffy/releases/download/channel-prerelease/latest.json"
        );
    }

    #[test]
    fn a_build_without_the_key_does_not_check() {
        for key in ["", "  \n"] {
            assert_eq!(
                check_channel(&v("0.0.1"), key, true),
                Err("This build has no update key.")
            );
        }
    }

    #[test]
    fn a_developer_build_does_not_check() {
        assert_eq!(
            check_channel(&v("0.0.0"), "k", true),
            Err("A developer build does not check for updates.")
        );
    }

    #[test]
    fn only_a_self_updating_package_checks() {
        assert_eq!(
            check_channel(&v("0.0.1"), "k", false),
            Err("Only the AppImage of Diffy updates itself.")
        );
    }

    fn conf() -> serde_json::Value {
        serde_json::from_str(include_str!("../tauri.conf.json")).unwrap()
    }

    #[test]
    fn the_key_is_empty_or_a_minisign_public_key() {
        use base64::Engine;
        let key = conf()["plugins"]["updater"]["pubkey"]
            .as_str()
            .expect("the updater config has a pubkey")
            .to_string();
        if key.is_empty() {
            return;
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&key)
            .expect("the key is the base64 text of `tauri signer generate`");
        let text = String::from_utf8(decoded).unwrap();
        let mut lines = text.lines();
        assert!(
            lines
                .next()
                .unwrap_or_default()
                .starts_with("untrusted comment: minisign public key")
        );
        // The key line: the algorithm `Ed`, the 8 bytes of the key ID and the
        // 32 bytes of the Ed25519 key.
        let key = base64::engine::general_purpose::STANDARD
            .decode(lines.next().unwrap_or_default())
            .expect("the key line is base64");
        assert_eq!(key.len(), 42, "the key line has 42 bytes");
        assert_eq!(
            &key[..2],
            b"Ed",
            "the key line starts with the algorithm Ed"
        );
    }

    #[test]
    fn the_key_is_read_from_the_updater_config() {
        let mut plugins = tauri::utils::config::PluginConfig::default();
        assert_eq!(configured_key(&plugins), "");
        plugins.0.insert(
            "updater".into(),
            serde_json::json!({ "pubkey": "a-key", "endpoints": [] }),
        );
        assert_eq!(configured_key(&plugins), "a-key");
        plugins
            .0
            .insert("updater".into(), serde_json::json!({ "pubkey": 1 }));
        assert_eq!(configured_key(&plugins), "");
    }

    #[test]
    fn an_update_that_did_not_install_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        store_pending(dir.path(), "0.0.3").unwrap();
        assert_eq!(
            take_last_update(dir.path(), &v("0.0.2")),
            Some(LastUpdate::Failed("0.0.3".to_string()))
        );
        assert_eq!(take_last_update(dir.path(), &v("0.0.2")), None);
    }

    #[test]
    fn an_update_that_installed_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        store_pending(dir.path(), "0.0.3").unwrap();
        let installed = Some(LastUpdate::Installed);
        assert_eq!(take_last_update(dir.path(), &v("0.0.3")), installed);
        assert!(!dir.path().join(PENDING_FILE).exists());
        store_pending(dir.path(), "0.0.3").unwrap();
        assert_eq!(take_last_update(dir.path(), &v("0.0.4")), installed);
        assert_eq!(take_last_update(dir.path(), &v("0.0.4")), None);
    }

    #[test]
    fn no_stored_target_and_a_bad_file_report_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(take_last_update(dir.path(), &v("0.0.2")), None);
        std::fs::write(dir.path().join(PENDING_FILE), "not a version").unwrap();
        assert_eq!(take_last_update(dir.path(), &v("0.0.2")), None);
        assert!(!dir.path().join(PENDING_FILE).exists());
    }

    #[test]
    fn a_failed_install_forgets_the_target() {
        let dir = tempfile::tempdir().unwrap();
        store_pending(dir.path(), "0.0.3").unwrap();
        clear_pending(dir.path());
        assert_eq!(take_last_update(dir.path(), &v("0.0.2")), None);
        clear_pending(dir.path());
    }

    #[test]
    fn the_state_keeps_what_became_of_the_update() {
        let dir = tempfile::tempdir().unwrap();
        let updates = Updates::default();
        assert_eq!(updates.not_installed(), None);
        store_pending(dir.path(), "0.0.3").unwrap();
        updates.note_last(Some(dir.path()), &v("0.0.2"));
        assert_eq!(updates.not_installed(), Some("0.0.3".to_string()));
        assert_eq!(
            updates.last(),
            Some(LastUpdate::Failed("0.0.3".to_string()))
        );
        store_pending(dir.path(), "0.0.3").unwrap();
        updates.note_last(Some(dir.path()), &v("0.0.3"));
        assert_eq!(updates.not_installed(), None);
        assert_eq!(updates.last(), Some(LastUpdate::Installed));
        // The next start without a stored target clears it.
        updates.note_last(Some(dir.path()), &v("0.0.2"));
        assert_eq!(updates.last(), None);
        // With no data folder there is nothing to report.
        updates.note_last(None, &v("0.0.2"));
        assert_eq!(updates.not_installed(), None);
    }

    #[test]
    fn an_install_needs_a_check_first() {
        assert_eq!(
            Updates::default().take_found().err().as_deref(),
            Some("Check for updates first.")
        );
    }

    /// A mock app with the updater plugin and the configuration of
    /// `tauri.conf.json`.
    fn app_with_updater() -> tauri::App<tauri::test::MockRuntime> {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), conf["plugins"]["updater"].clone());
        tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .expect("the updater plugin accepts the configuration")
    }

    #[test]
    fn a_check_that_cannot_reach_the_server_fails_and_keeps_nothing() {
        let app = app_with_updater();
        let updates = Updates::default();
        // Port 9 on the loopback address: nothing answers, and nothing leaves
        // the machine.
        let url = tauri::Url::parse("https://127.0.0.1:9/latest.json").unwrap();
        let result = tauri::async_runtime::block_on(updates.check(app.handle(), url));
        assert!(matches!(result, CheckResult::Failed { .. }), "{result:?}");
        assert!(updates.take_found().is_err());
    }

    // Recovery of an install (spec section 17, Q55). The tests sign their
    // packages with a throwaway key, made with the same CLI command as the
    // release workflow:
    //   tauri signer generate --ci -p '' -w test.key
    //   tauri signer sign -f test.key -p '' --app-version 99.0.0 <package>
    // Only the public key and the signatures are here. The private key is not
    // kept.

    /// The public key of the throwaway test key.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDlBMkExQzI4OENGMzE3RTQKUldUa0YvT01LQndxbWxFQzhhMjRUY052WTdQemdPc0h1dmROUnUrZkY4OEFuNmh2WGt6ZkxWdVQK";

    /// The signature of `elf_package()` for version 99.0.0.
    const ELF_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUa0YvT01LQndxbXRuMHEyOGdyTHlTMXNpdzJEeERZY0gxeTdMSmROcXk4SnFvZUtYaFFXWE9GRGFjMFl5YXJ1dnlvd0ZlR1A5S2I0NThyTmFwQVdRRVBPNjhqaDF0OXdRPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2ODk5NDgzCWZpbGU6ZWxmLmJpbgl2ZXJzaW9uOjk5LjAuMApxd2ZLZVVVUXRwcXkyZUgvQTZWeC8zOWo5TEtMM1h6dlFneEgrSkZteDNJdkttYUh6OGViYTFzTVNHZzVUUlpHS2NvKzQzM3pqNFZBS0hYUy9YWm1CUT09Cg==";

    /// The signature of `NOT_AN_APPIMAGE` for version 99.0.0.
    const NOT_AN_APPIMAGE_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUa0YvT01LQndxbW5mM3RTNjVJK2RtOWJXUlZqZkRUNmdCV0JLc0NPN2UvVCtQRE9CT3pvbGk1ZDhodGlSaXVtRlU4QVlyV0tqd3pjdm5sUEd4N1RUYWF2RWVWbkxPV3dZPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2ODk5NDg0CWZpbGU6bm90ZWxmLmJpbgl2ZXJzaW9uOjk5LjAuMApzZHpoSFdZaTZKQmpjV3lSVllpa09zSzFtbHhsTnVEVVIxWmRxdWhhS1lzQStEaFQ5OENVQjJVNGpJMEFSbkt4ZlpiVVg1a0NZeWNQMDArQm80NmRBZz09Cg==";

    /// A package that is signed, but that is not an AppImage.
    #[cfg(target_os = "linux")]
    const NOT_AN_APPIMAGE: &[u8] = b"not an AppImage";

    /// The installed app that an update replaces.
    const INSTALLED: &[u8] = b"\x7fELF installed app";

    /// The smallest package that the updater takes as an AppImage: an ELF header.
    fn elf_package() -> Vec<u8> {
        let mut p = b"\x7fELF new AppImage".to_vec();
        p.resize(64, 0);
        p
    }

    /// An HTTP answer with the whole body.
    fn ok(body: &[u8]) -> Vec<u8> {
        let mut r = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        r.extend_from_slice(body);
        r
    }

    /// A server on the loopback address that gives `answer` to each request,
    /// then closes the connection. It returns the package URL and the count of
    /// requests. Nothing leaves the machine.
    fn serve(answer: Vec<u8>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/package", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                counted.fetch_add(1, Ordering::SeqCst);
                // Read the request head before the answer.
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = s.write_all(&answer);
            }
        });
        (url, hits)
    }

    /// An update to 99.0.0 from `url`, signed with `signature`. It installs to
    /// `exe` and checks with the test key.
    fn test_update(
        app: &tauri::App<tauri::test::MockRuntime>,
        exe: &Path,
        url: &str,
        signature: &str,
    ) -> tauri_plugin_updater::Update {
        let updater = app
            .handle()
            .updater_builder()
            .pubkey(TEST_KEY)
            .executable_path(exe)
            .target("test-target")
            .no_proxy()
            // Nothing answers on port 9 of the loopback address.
            .endpoints(vec![
                tauri::Url::parse("https://127.0.0.1:9/latest.json").unwrap(),
            ])
            .unwrap()
            .build()
            .unwrap();
        // The app always checks before an install (`take_found`). The check
        // also sets up TLS for the download, so the test checks first too.
        let _ = tauri::async_runtime::block_on(updater.check());
        updater
            .restore_update(serde_json::json!({
                "version": "99.0.0",
                "platforms": { "test-target": { "url": url, "signature": signature } }
            }))
            .unwrap()
            .expect("99.0.0 is newer than the mock app")
    }

    /// A data folder and an installed app, in one temporary folder.
    fn installed() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let exe = root.path().join("app.AppImage");
        std::fs::write(&exe, INSTALLED).unwrap();
        (root, data, exe)
    }

    /// After a failed install, the app is as it was and no target is stored,
    /// so the next start reports nothing.
    fn assert_unchanged(data: &Path, exe: &Path) {
        assert_eq!(std::fs::read(exe).unwrap(), INSTALLED);
        assert!(!data.join(PENDING_FILE).exists());
        assert_eq!(take_last_update(data, &v("0.0.0")), None);
    }

    #[test]
    fn a_download_tells_each_percent_one_time() {
        let mut download = Download::default();
        let percent = |p| Some(Progress::Downloading { percent: Some(p) });
        assert_eq!(download.add(0, Some(1000)), percent(0));
        assert_eq!(download.add(9, Some(1000)), None);
        assert_eq!(download.add(1, Some(1000)), percent(1));
        assert_eq!(download.add(5000, Some(1000)), percent(100));
        // A server that does not say the size, or says 0.
        let mut download = Download::default();
        let unknown = Some(Progress::Downloading { percent: None });
        assert_eq!(download.add(10, None), unknown);
        assert_eq!(download.add(10, Some(0)), None);
        let json = serde_json::to_value(Progress::Downloading { percent: Some(7) }).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "phase": "downloading", "percent": 7 })
        );
    }

    #[test]
    fn a_download_that_breaks_off_installs_nothing() {
        let app = app_with_updater();
        let (_root, data, exe) = installed();
        // The server announces 1,000 bytes, sends 10 and closes.
        let mut answer =
            b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n".to_vec();
        answer.extend_from_slice(&elf_package()[..10]);
        let (url, hits) = serve(answer);
        let update = test_update(&app, &exe, &url, ELF_SIGNATURE);
        let result = tauri::async_runtime::block_on(install(&data, &update, |_| {}));
        assert!(result.is_err(), "{result:?}");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_unchanged(&data, &exe);
    }

    #[test]
    fn a_package_with_a_wrong_signature_installs_nothing() {
        let app = app_with_updater();
        let (_root, data, exe) = installed();
        // A whole package, but the signature is of another package.
        let (url, hits) = serve(ok(&elf_package()));
        let update = test_update(&app, &exe, &url, NOT_AN_APPIMAGE_SIGNATURE);
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |progress| told.borrow_mut().push(progress);
        let message = tauri::async_runtime::block_on(install(&data, &update, tell)).unwrap_err();
        let percent = Some(100);
        assert_eq!(
            told.into_inner()[..],
            [Progress::Downloading { percent }, Progress::Installing]
        );
        assert!(
            message.starts_with("The update did not install: "),
            "{message}"
        );
        assert!(message.to_lowercase().contains("signature"), "{message}");
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_unchanged(&data, &exe);
    }

    #[test]
    fn a_data_folder_that_cannot_be_written_stops_the_update_before_the_download() {
        let app = app_with_updater();
        let (root, _data, exe) = installed();
        // A file where the data folder must be: no folder and no file can be
        // made in it, on each system.
        let data = root.path().join("not-a-folder");
        std::fs::write(&data, b"").unwrap();
        let (url, hits) = serve(ok(&elf_package()));
        let update = test_update(&app, &exe, &url, ELF_SIGNATURE);
        let message = tauri::async_runtime::block_on(install(&data, &update, |_| {})).unwrap_err();
        assert!(
            message.starts_with("The update did not start: "),
            "{message}"
        );
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(&exe).unwrap(), INSTALLED);
    }

    // On Windows a signed package would start the real NSIS installer and end
    // the test process, so the install itself is tested on Linux only. Q77
    // covers a failed install on Windows.

    #[test]
    #[cfg(target_os = "linux")]
    fn a_failed_install_keeps_the_old_app() {
        let app = app_with_updater();
        let (_root, data, exe) = installed();
        // The signature is correct, but the package is not an AppImage.
        let (url, _hits) = serve(ok(NOT_AN_APPIMAGE));
        let update = test_update(&app, &exe, &url, NOT_AN_APPIMAGE_SIGNATURE);
        assert!(tauri::async_runtime::block_on(install(&data, &update, |_| {})).is_err());
        assert_unchanged(&data, &exe);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_signed_appimage_installs_and_keeps_the_target_for_the_next_start() {
        let app = app_with_updater();
        let (_root, data, exe) = installed();
        let (url, _hits) = serve(ok(&elf_package()));
        let update = test_update(&app, &exe, &url, ELF_SIGNATURE);
        tauri::async_runtime::block_on(install(&data, &update, |_| {})).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), elf_package());
        // The target stays stored for the next start (Q77).
        assert_eq!(
            std::fs::read_to_string(data.join(PENDING_FILE)).unwrap(),
            "99.0.0"
        );
        // The new version starts and finds its own version: the update is installed.
        assert_eq!(
            take_last_update(&data, &v("99.0.0")),
            Some(LastUpdate::Installed)
        );
    }

    #[test]
    fn the_page_gets_a_tagged_result() {
        let json = |r: CheckResult| serde_json::to_value(r).unwrap();
        assert_eq!(
            json(CheckResult::Current),
            serde_json::json!({ "state": "current" })
        );
        assert_eq!(
            json(CheckResult::Available {
                version: "0.0.3".into(),
            }),
            serde_json::json!({ "state": "available", "version": "0.0.3" })
        );
        assert_eq!(
            json(CheckResult::Disabled { reason: "r".into() }),
            serde_json::json!({ "state": "disabled", "reason": "r" })
        );
        assert_eq!(
            json(CheckResult::Failed {
                message: "m".into()
            }),
            serde_json::json!({ "state": "failed", "message": "m" })
        );
    }

    #[test]
    fn the_config_requires_the_signed_version_and_sets_no_endpoint() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &conf["plugins"]["updater"];
        assert_eq!(updater["requireSignedVersion"], true);
        assert_eq!(updater["endpoints"], serde_json::json!([]));
        assert_eq!(updater["windows"]["installMode"], "passive");
        for unsafe_option in [
            "dangerousInsecureTransportProtocol",
            "dangerousAcceptInvalidCerts",
            "dangerousAcceptInvalidHostnames",
            "allowDowngrades",
        ] {
            assert!(updater.get(unsafe_option).is_none(), "{unsafe_option}");
        }
        // A build without the private key must still work (appimage.yml).
        assert!(conf["bundle"].get("createUpdaterArtifacts").is_none());
    }
}
