//! The About page (A-04): what Diffy is, which build runs and where its data
//! is. The page opens a folder or a link only through a fixed target: it cannot
//! name a path or a URL.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::data::{Data, Mode};

const REPOSITORY: &str = "https://github.com/daniel-kindl/diffy";

/// The file of the database in the data folder.
pub const DATABASE: &str = "diffy.db";

/// The details of the build, set by `build.rs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Build {
    pub version: String,
    /// The full commit, or empty when the build had no Git.
    pub commit: String,
    /// The date of the build, `YYYY-MM-DD` (UTC).
    pub date: String,
    /// `release` (the release workflow), `ci` or `local`.
    pub kind: String,
}

impl Build {
    pub fn of_this_binary(version: String) -> Self {
        Build {
            version,
            commit: env!("DIFFY_BUILD_COMMIT").to_string(),
            date: env!("DIFFY_BUILD_DATE").to_string(),
            kind: env!("DIFFY_BUILD_KIND").to_string(),
        }
    }
}

/// The paths of the data of this run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Paths {
    pub mode: Mode,
    pub folder: PathBuf,
    pub database: PathBuf,
    pub settings: PathBuf,
    pub log: PathBuf,
}

impl Paths {
    pub fn in_folder(mode: Mode, folder: &Path) -> Self {
        Paths {
            mode,
            folder: folder.to_path_buf(),
            database: folder.join(DATABASE),
            settings: folder.join(crate::settings::FILE_NAME),
            log: folder.join(crate::logging::FILE_NAME),
        }
    }
}

/// Everything that the About page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct About {
    pub build: Build,
    pub os: String,
    pub arch: String,
    /// `stable` or `prerelease`, or `None` when this build does not check.
    pub channel: Option<String>,
    /// Why this build does not check for updates.
    pub channel_note: Option<String>,
    /// The data paths, or the reason why this run has no data folder.
    pub data: Result<Paths, String>,
}

/// The channel text of a check result.
pub fn channel_text(
    channel: Result<crate::updates::Channel, &str>,
) -> (Option<String>, Option<String>) {
    match channel {
        Ok(crate::updates::Channel::Stable) => (Some("stable".into()), None),
        Ok(crate::updates::Channel::Prerelease) => (Some("prerelease".into()), None),
        Err(reason) => (None, Some(reason.to_string())),
    }
}

#[tauri::command]
pub fn about(app: AppHandle, data: tauri::State<'_, Data>) -> About {
    let version = app.package_info().version.clone();
    let (channel, channel_note) = channel_text(crate::updates::channel_of(&app, &version));
    About {
        build: Build::of_this_binary(version.to_string()),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        channel,
        channel_note,
        data: data
            .0
            .as_ref()
            .map(|f| Paths::in_folder(f.mode, &f.path))
            .map_err(Clone::clone),
    }
}

/// A place in the data folder that the page can show in the file manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Folder,
    Database,
    Settings,
    Log,
}

/// The path that `place` shows, and whether it is a file to select in its
/// folder. A file that does not exist yet shows its folder.
pub fn place_target(paths: &Paths, place: Place) -> (PathBuf, bool) {
    let file = match place {
        Place::Folder => return (paths.folder.clone(), false),
        Place::Database => &paths.database,
        Place::Settings => &paths.settings,
        Place::Log => &paths.log,
    };
    if file.is_file() {
        (file.clone(), true)
    } else {
        (paths.folder.clone(), false)
    }
}

/// Show a place of the data folder in the file manager of the system.
#[tauri::command]
pub async fn open_place(
    app: AppHandle,
    data: tauri::State<'_, Data>,
    place: Place,
) -> Result<(), String> {
    let folder = data.0.as_ref().map_err(Clone::clone)?;
    let paths = Paths::in_folder(folder.mode, &folder.path);
    let (target, select) = place_target(&paths, place);
    let opened = in_the_background(move || {
        if select {
            app.opener()
                .reveal_item_in_dir(&target)
                .map_err(|e| e.to_string())
        } else {
            crate::outside::open(&app, &target.to_string_lossy())
        }
    });
    opened.await.map_err(|e| {
        tracing::warn!(?place, "the file manager did not open: {e}");
        format!("The file manager did not open: {e}")
    })
}

/// Run `open` where it can wait for another program without stopping the window.
async fn in_the_background(
    open: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(open)
        .await
        .map_err(|e| e.to_string())?
}

/// A page that the About page links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Repository,
    ReleaseNotes,
    Issues,
    License,
    Notices,
}

/// The fixed URL of each link.
pub fn link_url(link: Link) -> String {
    match link {
        Link::Repository => REPOSITORY.to_string(),
        Link::ReleaseNotes => format!("{REPOSITORY}/blob/main/docs/release-notes.md"),
        Link::Issues => format!("{REPOSITORY}/issues"),
        Link::License => format!("{REPOSITORY}/blob/main/README.md#license"),
        Link::Notices => format!("{REPOSITORY}/network/dependencies"),
    }
}

/// Open a link in the browser of the system, not in the app window.
#[tauri::command]
pub async fn open_link(app: AppHandle, link: Link) -> Result<(), String> {
    let opened = in_the_background(move || crate::outside::open(&app, &link_url(link)));
    opened.await.map_err(|e| {
        tracing::warn!(?link, "the browser did not open: {e}");
        format!("The browser did not open: {e}")
    })
}

// The app uses `civil_date` for the time of a report; the tests use the rest.
#[path = "../build_info.rs"]
#[allow(dead_code)]
pub(crate) mod build_info;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::Channel;

    #[test]
    fn the_paths_are_in_the_data_folder() {
        let paths = Paths::in_folder(Mode::Portable, Path::new("/apps/diffy-data"));
        assert_eq!(paths.database, Path::new("/apps/diffy-data/diffy.db"));
        assert_eq!(paths.settings, Path::new("/apps/diffy-data/diffy.toml"));
        assert_eq!(paths.log, Path::new("/apps/diffy-data/diffy.log"));
        let json = serde_json::to_value(&paths).unwrap();
        assert_eq!(json["mode"], "portable");
        // Windows joins with a backslash: compare with the joined path.
        assert_eq!(json["log"], serde_json::to_value(&paths.log).unwrap());
    }

    #[test]
    fn a_file_is_selected_in_its_folder_only_when_it_exists() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_folder(Mode::AppData, dir.path());
        std::fs::write(&paths.log, "x").unwrap();
        assert_eq!(place_target(&paths, Place::Log), (paths.log.clone(), true));
        assert_eq!(
            place_target(&paths, Place::Database),
            (dir.path().to_path_buf(), false)
        );
        assert_eq!(
            place_target(&paths, Place::Folder),
            (dir.path().to_path_buf(), false)
        );
    }

    #[test]
    fn the_page_names_a_place_or_a_link_and_never_a_path() {
        let place: Place = serde_json::from_str("\"settings\"").unwrap();
        assert_eq!(place, Place::Settings);
        assert!(serde_json::from_str::<Place>("\"/etc/passwd\"").is_err());
        assert!(serde_json::from_str::<Link>("\"https://example.com\"").is_err());
        for link in [
            Link::Repository,
            Link::ReleaseNotes,
            Link::Issues,
            Link::License,
            Link::Notices,
        ] {
            assert!(link_url(link).starts_with("https://github.com/daniel-kindl/diffy"));
        }
        assert_eq!(
            link_url(Link::Issues),
            "https://github.com/daniel-kindl/diffy/issues"
        );
    }

    #[test]
    fn the_channel_or_the_reason_is_shown() {
        assert_eq!(
            channel_text(Ok(Channel::Prerelease)),
            (Some("prerelease".into()), None)
        );
        assert_eq!(
            channel_text(Ok(Channel::Stable)),
            (Some("stable".into()), None)
        );
        assert_eq!(
            channel_text(Err("A developer build does not check.")),
            (None, Some("A developer build does not check.".into()))
        );
    }

    #[test]
    fn the_build_details_are_set() {
        let build = Build::of_this_binary("1.2.3".into());
        assert_eq!(build.version, "1.2.3");
        assert!(["release", "ci", "local"].contains(&build.kind.as_str()));
        assert_eq!(build.date.len(), 10);
        assert!(build.commit.is_empty() || build.commit.len() == 40);
    }

    #[test]
    fn only_the_release_workflow_on_main_is_a_release_build() {
        use super::build_info::build_kind;
        let release = Some("daniel-kindl/diffy/.github/workflows/release.yml@refs/heads/main");
        let main = Some("refs/heads/main");
        let dispatch = Some("workflow_dispatch");
        let yes = Some("true");
        assert_eq!(build_kind(release, yes, main, dispatch), "release");
        // The dry run of a pull request and a run from another branch.
        assert_eq!(
            build_kind(
                release,
                yes,
                Some("refs/pull/9/merge"),
                Some("pull_request")
            ),
            "ci"
        );
        assert_eq!(
            build_kind(release, yes, Some("refs/heads/x"), dispatch),
            "ci"
        );
        // A run on main that a person did not start by hand.
        assert_eq!(build_kind(release, yes, main, Some("push")), "ci");
        // The AppImage build on a push to main is not a release.
        let appimage = Some("daniel-kindl/diffy/.github/workflows/appimage.yml@refs/heads/main");
        assert_eq!(build_kind(appimage, yes, main, Some("push")), "ci");
        assert_eq!(build_kind(None, None, None, None), "local");
    }

    #[test]
    fn the_build_date_is_the_civil_date() {
        use super::build_info::civil_date;
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(11_016), "2000-02-29");
        assert_eq!(civil_date(20_543), "2026-03-31");
        assert_eq!(civil_date(20_797), "2026-12-10");
        assert_eq!(civil_date(20_819), "2027-01-01");
    }
}
