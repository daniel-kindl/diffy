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
/// this bound is long enough for the AppImage (about 113 MB) on a slow line.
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

/// Read and forget the stored target version. It returns the target if the
/// running version is older, so the update did not install (Q77).
pub fn take_failed_update(dir: &Path, running: &semver::Version) -> Option<String> {
    let path = dir.join(PENDING_FILE);
    let stored = std::fs::read_to_string(&path).ok()?;
    clear_pending(dir);
    let target = semver::Version::parse(stored.trim()).ok()?;
    (target > *running).then(|| target.to_string())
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

/// The update that the last check found, kept for the install, and the target
/// of an install that did not complete at the last start (Q77).
#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<tauri_plugin_updater::Update>>,
    not_installed: Mutex<Option<String>>,
}

impl Updates {
    /// At start: remember whether the last install did not complete (Q77).
    fn note_failed(&self, dir: Option<&Path>, running: &semver::Version) {
        let failed = dir.and_then(|d| take_failed_update(d, running));
        if let Some(target) = &failed {
            eprintln!("diffy: the update to {target} did not install");
        }
        if let Ok(mut slot) = self.not_installed.lock() {
            *slot = failed;
        }
    }

    fn not_installed(&self) -> Option<String> {
        self.not_installed.lock().ok().and_then(|s| s.clone())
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
                let answer = CheckResult::Available {
                    version: update.version.clone(),
                };
                if let Ok(mut slot) = self.found.lock() {
                    *slot = Some(update);
                }
                answer
            }
            Ok(None) => CheckResult::Current,
            Err(e) => {
                eprintln!("diffy: update check failed: {e}");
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

fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path().app_data_dir().ok()
}

/// Only the AppImage replaces itself on Linux. Windows uses the NSIS installer.
fn self_updating() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

/// At start: remember whether the last install did not complete (Q77).
pub fn note_failed_update<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Updates>()
        .note_failed(data_dir(app).as_deref(), &app.package_info().version);
}

/// The target version of an update that did not install at the last start, or
/// `None` (Q77).
#[tauri::command]
pub fn update_not_installed(updates: tauri::State<'_, Updates>) -> Option<String> {
    updates.not_installed()
}

/// Ask the channel of this build for a newer version. It never installs.
#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
    updates: tauri::State<'_, Updates>,
) -> Result<CheckResult, String> {
    let key = configured_key(&app.config().plugins);
    match check_channel(&app.package_info().version, &key, self_updating()) {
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
) -> Result<(), String> {
    let update = updates.take_found()?;
    let dir = data_dir(&app).ok_or_else(|| "Diffy has no data folder.".to_string())?;
    store_pending(&dir, &update.version).map_err(|e| e.to_string())?;
    match update.download_and_install(|_, _| {}, || {}).await {
        Ok(()) => app.restart(),
        Err(e) => {
            // The updater changed nothing (Q55), so there is nothing to report
            // at the next start.
            clear_pending(&dir);
            eprintln!("diffy: update to {} failed: {e}", update.version);
            Err(format!("The update did not install: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            take_failed_update(dir.path(), &v("0.0.2")),
            Some("0.0.3".to_string())
        );
        assert_eq!(take_failed_update(dir.path(), &v("0.0.2")), None);
    }

    #[test]
    fn an_update_that_installed_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        store_pending(dir.path(), "0.0.3").unwrap();
        assert_eq!(take_failed_update(dir.path(), &v("0.0.3")), None);
        assert!(!dir.path().join(PENDING_FILE).exists());
        store_pending(dir.path(), "0.0.3").unwrap();
        assert_eq!(take_failed_update(dir.path(), &v("0.0.4")), None);
    }

    #[test]
    fn no_stored_target_and_a_bad_file_report_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(take_failed_update(dir.path(), &v("0.0.2")), None);
        std::fs::write(dir.path().join(PENDING_FILE), "not a version").unwrap();
        assert_eq!(take_failed_update(dir.path(), &v("0.0.2")), None);
        assert!(!dir.path().join(PENDING_FILE).exists());
    }

    #[test]
    fn a_failed_install_forgets_the_target() {
        let dir = tempfile::tempdir().unwrap();
        store_pending(dir.path(), "0.0.3").unwrap();
        clear_pending(dir.path());
        assert_eq!(take_failed_update(dir.path(), &v("0.0.2")), None);
        clear_pending(dir.path());
    }

    #[test]
    fn the_state_keeps_the_update_that_did_not_install() {
        let dir = tempfile::tempdir().unwrap();
        let updates = Updates::default();
        assert_eq!(updates.not_installed(), None);
        store_pending(dir.path(), "0.0.3").unwrap();
        updates.note_failed(Some(dir.path()), &v("0.0.2"));
        assert_eq!(updates.not_installed(), Some("0.0.3".to_string()));
        // The next start without a stored target clears it.
        updates.note_failed(Some(dir.path()), &v("0.0.2"));
        assert_eq!(updates.not_installed(), None);
        // With no data folder there is nothing to report.
        updates.note_failed(None, &v("0.0.2"));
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
