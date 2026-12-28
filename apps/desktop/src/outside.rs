//! Open a link or a folder in a program of the system, such as the browser.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

/// Open `target`, a URL or a path, with the program that the system has for it. It can wait
/// some seconds for the result: do not call it on the thread of the window.
pub fn open(app: &AppHandle, target: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if let Some(bundle) = appimage::of_this_program() {
        return appimage::open(&bundle, target);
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
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// A launcher that still runs after this time has opened the target: `xdg-open` can run as
    /// long as the program that it opens.
    const HANDED_OVER: Duration = Duration::from_secs(3);

    /// Set by the AppImage, but with no path of its folder.
    const OWN: [&str; 5] = [
        "APPIMAGE",
        "ARGV0",
        "GTK_THEME",
        "OWD",
        "PYTHONDONTWRITEBYTECODE",
    ];

    /// The folder of the AppImage that this program runs from. Another AppImage that started this
    /// program also leaves `APPDIR` in the environment.
    pub fn of_this_program() -> Option<OsString> {
        let bundle = std::env::var_os("APPDIR")?;
        let program = std::env::current_exe().ok()?;
        holds(Path::new(&bundle), &program).then_some(bundle)
    }

    pub fn holds(bundle: &Path, program: &Path) -> bool {
        match (bundle.canonicalize(), program.canonicalize()) {
            (Ok(bundle), Ok(program)) => program.starts_with(bundle),
            _ => false,
        }
    }

    pub fn open(bundle: &OsStr, target: &str) -> Result<(), String> {
        let environment: Vec<(OsString, OsString)> = std::env::vars_os()
            .filter_map(|(name, value)| {
                let value = of_the_system(bundle, &name, value)?;
                Some((name, value))
            })
            .collect();
        let mut launchers = open::commands(target);
        for launcher in &mut launchers {
            launcher.env_clear().envs(environment.iter().cloned());
        }
        launch(launchers, HANDED_OVER)
    }

    /// Start the first launcher that works. One that is missing or fails within `limit` gives the
    /// next one its turn; a later failure does not, because the target could open twice.
    pub fn launch(launchers: Vec<Command>, limit: Duration) -> Result<(), String> {
        let (sender, result) = mpsc::channel();
        // The thread also waits for the launcher that opened the target, so no zombie stays.
        std::thread::Builder::new()
            .name("open-outside".into())
            .spawn(move || {
                let start = Instant::now();
                let mut failures = Vec::new();
                for mut launcher in launchers {
                    let name = launcher.get_program().to_string_lossy().into_owned();
                    let status = launcher
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    let failure = match status {
                        Ok(status) if status.success() => {
                            let _ = sender.send(Ok(()));
                            return;
                        }
                        Ok(status) => format!("{name}: {status}"),
                        Err(e) => format!("{name}: {e}"),
                    };
                    tracing::warn!("a launcher failed: {failure}");
                    failures.push(failure);
                    if start.elapsed() >= limit {
                        return;
                    }
                }
                let _ = sender.send(Err(failures.join("; ")));
            })
            .map_err(|e| e.to_string())?;
        match result.recv_timeout(limit) {
            Ok(result) => result,
            // The launcher still runs.
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("no launcher gave a result".into()),
        }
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
    use super::appimage::{holds, launch, of_the_system};
    use std::ffi::OsStr;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const LONG: Duration = Duration::from_secs(60);

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn a_launcher_that_is_missing_or_fails_gives_the_next_one_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let mut works = shell("echo x >> opened");
        works.current_dir(dir.path());
        let mut after = shell("echo x >> opened");
        after.current_dir(dir.path());
        let missing = Command::new("/no/such/launcher");
        assert_eq!(
            launch(vec![missing, shell("exit 4"), works, after], LONG),
            Ok(())
        );
        let opened = std::fs::read_to_string(dir.path().join("opened")).unwrap();
        assert_eq!(opened, "x\n", "it opens once");
    }

    #[test]
    fn an_error_names_each_launcher_when_none_works() {
        let missing = Command::new("/no/such/launcher");
        let error = launch(vec![missing, shell("exit 4")], LONG).unwrap_err();
        assert!(error.contains("/no/such/launcher: "), "{error}");
        assert!(error.contains("sh: exit status: 4"), "{error}");
    }

    #[test]
    fn a_launcher_that_still_runs_has_opened_the_target() {
        let start = Instant::now();
        let limit = Duration::from_millis(50);
        assert_eq!(launch(vec![shell("sleep 5")], limit), Ok(()));
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn the_folder_of_another_appimage_does_not_hold_this_program() {
        let own = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let program = own.path().join("diffy-desktop");
        std::fs::write(&program, "").unwrap();
        assert!(holds(own.path(), &program));
        assert!(!holds(other.path(), &program));
        assert!(!holds(std::path::Path::new(""), &program));
    }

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
