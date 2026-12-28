//! Open a link or a folder in a program of the system, such as the browser.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

/// Open `target`, a URL or a path, with the program that the system has for it.
pub fn open(app: &AppHandle, target: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if let Some(bundle) = std::env::var_os("APPDIR").filter(|dir| !dir.is_empty()) {
        return appimage::open(&bundle, target).map_err(|e| e.to_string());
    }
    app.opener()
        .open_url(target, None::<&str>)
        .map_err(|e| e.to_string())
}

/// An AppImage sets variables such as `LD_LIBRARY_PATH` to its own folder. A program of the
/// system that inherits them loads the libraries of the AppImage and stops at once (#665).
#[cfg(target_os = "linux")]
mod appimage {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::process::{Command, Stdio};

    /// Set by the AppImage, but with no path of its folder.
    const OWN: [&str; 5] = [
        "APPIMAGE",
        "ARGV0",
        "GTK_THEME",
        "OWD",
        "PYTHONDONTWRITEBYTECODE",
    ];

    pub fn open(bundle: &OsStr, target: &str) -> std::io::Result<()> {
        let mut command = Command::new("xdg-open");
        command
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_clear()
            .envs(std::env::vars_os().filter_map(|(name, value)| {
                let value = of_the_system(bundle, &name, value)?;
                Some((name, value))
            }));
        let mut child = command.spawn()?;
        // It can run as long as the program that it opens.
        std::thread::spawn(move || match child.wait() {
            Ok(status) if !status.success() => tracing::warn!("xdg-open ended with {status}"),
            Ok(_) => {}
            Err(e) => tracing::warn!("xdg-open did not end: {e}"),
        });
        Ok(())
    }

    /// The value of a variable without the paths in `bundle`, or `None` when nothing is left.
    pub fn of_the_system(bundle: &OsStr, name: &OsStr, value: OsString) -> Option<OsString> {
        if OWN.iter().any(|own| name == *own) {
            return None;
        }
        let bundle = bundle
            .as_bytes()
            .strip_suffix(b"/")
            .unwrap_or(bundle.as_bytes());
        let inside = |path: &[u8]| {
            path.strip_prefix(bundle)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
        };
        let paths: Vec<&[u8]> = value.as_bytes().split(|byte| *byte == b':').collect();
        if !paths.iter().any(|path| inside(path)) {
            return Some(value);
        }
        // The AppImage also leaves empty entries, which would mean the current folder.
        let kept: Vec<&[u8]> = paths
            .into_iter()
            .filter(|path| !path.is_empty() && !inside(path))
            .collect();
        (!kept.is_empty()).then(|| OsString::from_vec(kept.join(&b':')))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::appimage::of_the_system;
    use std::ffi::OsStr;

    fn cleaned(name: &str, value: &str) -> Option<String> {
        let bundle = OsStr::new("/tmp/.mount_Diffy.x");
        of_the_system(bundle, OsStr::new(name), value.into()).map(|v| v.into_string().unwrap())
    }

    #[test]
    fn a_program_of_the_system_gets_no_path_of_the_appimage() {
        // The values that the AppImage of 1.0.0 sets.
        for (name, value, expected) in [
            ("APPDIR", "/tmp/.mount_Diffy.x", None),
            ("APPIMAGE", "/home/a/Diffy.AppImage", None),
            ("GTK_THEME", "Adwaita:dark", None),
            ("GTK_PATH", "/tmp/.mount_Diffy.x//usr/lib/gtk-3.0", None),
            ("PYTHONHOME", "/tmp/.mount_Diffy.x/usr/", None),
            (
                "LD_LIBRARY_PATH",
                "/tmp/.mount_Diffy.x/usr/lib/:/tmp/.mount_Diffy.x/lib64/:",
                None,
            ),
            (
                "LD_LIBRARY_PATH",
                "/tmp/.mount_Diffy.x/usr/lib/:/opt/own/lib",
                Some("/opt/own/lib"),
            ),
            (
                "PATH",
                "/tmp/.mount_Diffy.x/usr/bin/:/home/a/bin:/usr/bin",
                Some("/home/a/bin:/usr/bin"),
            ),
        ] {
            assert_eq!(cleaned(name, value).as_deref(), expected, "{name}={value}");
        }
    }

    #[test]
    fn the_other_variables_stay_as_they_are() {
        for (name, value) in [
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_DATA_DIRS", "/usr/share::/usr/local/share"),
            ("EMPTY", ""),
            ("OTHER", "/tmp/.mount_Diffy.x2/usr"),
        ] {
            assert_eq!(cleaned(name, value).as_deref(), Some(value), "{name}");
        }
    }
}
