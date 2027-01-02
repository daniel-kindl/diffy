//! Command line parsing (C-09, Q24, Q74).
//!
//! `diffy <left> <right>` (two files or two folders), `diffy <repo-path>` and `git difftool` (which runs
//! `diffy <local> <remote>`). All are read-only. A second instance forwards
//! its arguments and its working folder, so relative paths resolve against the
//! folder it sends. Inputs are read into snapshots before the callback returns.

use diffy_comparison::{NULL_DEVICE, Snapshot, Source};
use std::path::{Path, PathBuf};

/// `<left> <right>` are two files or two folders.
pub const USAGE: &str = "usage: diffy [<left> <right> | <repo-path>]";

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    /// No argument: just open the app.
    Open,
    Files {
        left: PathBuf,
        right: PathBuf,
    },
    Folders {
        left: PathBuf,
        right: PathBuf,
    },
    Repository(PathBuf),
    Help,
    Version,
    /// The arguments are wrong, and the window of a Diffy that runs says so.
    Refused(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum CliError {
    TooManyArguments,
    UnknownOption(String),
    NotFound(PathBuf),
    /// One side is a file and the other a folder.
    MixedKinds,
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyArguments => f.write_str(USAGE),
            Self::UnknownOption(o) => write!(f, "unknown option {o}"),
            Self::NotFound(p) => write!(f, "{} does not exist", p.display()),
            Self::MixedKinds => f.write_str("compare two files or two folders, not one of each"),
        }
    }
}

impl std::error::Error for CliError {}

/// Parse the arguments after the program name. `cwd` is the working folder
/// of the process that was started: in an AppImage the start folder that
/// `start_folder` in `main.rs` finds (`OWD`, or `PWD` after extract-and-run),
/// or the folder that a second instance sends.
pub fn parse(args: &[String], cwd: &Path) -> Result<Launch, CliError> {
    let mut paths = Vec::new();
    for a in args {
        match a.as_str() {
            "-h" | "--help" => return Ok(Launch::Help),
            "-V" | "--version" => return Ok(Launch::Version),
            o if o.starts_with('-') && o.len() > 1 => {
                return Err(CliError::UnknownOption(o.into()));
            }
            p if is_null_device(p, cfg!(windows)) => paths.push(PathBuf::from(NULL_DEVICE)),
            p => paths.push(cwd.join(p)),
        }
    }
    for p in &paths {
        if p != Path::new(NULL_DEVICE) && !p.exists() {
            return Err(CliError::NotFound(p.clone()));
        }
    }
    match paths.len() {
        0 => Ok(Launch::Open),
        1 => {
            let p = paths.remove(0);
            // A file argument alone has nothing to compare it with.
            if p.is_dir() {
                Ok(Launch::Repository(p))
            } else {
                Err(CliError::TooManyArguments)
            }
        }
        2 => {
            let right = paths.remove(1);
            let left = paths.remove(0);
            match (left.is_dir(), right.is_dir()) {
                (false, false) => Ok(Launch::Files { left, right }),
                (true, true) => Ok(Launch::Folders { left, right }),
                _ => Err(CliError::MixedKinds),
            }
        }
        _ => Err(CliError::TooManyArguments),
    }
}

/// Is this argument the null device, which Git passes for a new or a deleted file?
/// Git for Windows gives `nul`. On Linux that is the name of a normal file.
fn is_null_device(argument: &str, windows: bool) -> bool {
    argument == NULL_DEVICE
        || windows && ["nul", r"\\.\nul"].contains(&argument.to_ascii_lowercase().as_str())
}

/// Read both files into snapshots, with the default Rust share mode. Call it
/// in the single instance callback, before it returns (Q74).
pub fn read_snapshots(left: &Path, right: &Path) -> std::io::Result<(Snapshot, Snapshot)> {
    Ok((read_snapshot(left)?, read_snapshot(right)?))
}

/// Read one file into a snapshot, with the default Rust share mode (Q75). The null
/// device is an empty file, and nothing opens it.
pub fn read_snapshot(path: &Path) -> std::io::Result<Snapshot> {
    let bytes = if path == Path::new(NULL_DEVICE) {
        Vec::new()
    } else {
        diffy_git::read_stable(path, crate::ipc::MAX_SIDE_BYTES as u64)?
    };
    Ok(Snapshot::new(
        Source::File(path.display().to_string()),
        bytes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "a\n").unwrap();
        fs::write(d.path().join("b.txt"), "b\n").unwrap();
        fs::create_dir(d.path().join("repo")).unwrap();
        fs::create_dir(d.path().join("repo2")).unwrap();
        d
    }

    #[test]
    fn no_argument_opens_the_app() {
        assert_eq!(parse(&[], Path::new("/")), Ok(Launch::Open));
    }

    #[test]
    fn two_files_compare_and_paths_resolve_against_the_sent_folder() {
        let d = tree();
        let got = parse(&args(&["a.txt", "b.txt"]), d.path()).unwrap();
        assert_eq!(
            got,
            Launch::Files {
                left: d.path().join("a.txt"),
                right: d.path().join("b.txt")
            }
        );
    }

    #[test]
    fn git_difftool_style_absolute_paths_work() {
        let d = tree();
        let a = d.path().join("a.txt").display().to_string();
        let b = d.path().join("b.txt").display().to_string();
        assert!(matches!(
            parse(&[a, b], Path::new("/elsewhere")),
            Ok(Launch::Files { .. })
        ));
    }

    /// Git gives the null device as the side of a new or a deleted file. Git for
    /// Windows changes the name to `nul` on the way to the program.
    #[test]
    fn the_null_device_of_git_is_an_empty_side() {
        let d = tree();
        let name = if cfg!(windows) { "nul" } else { NULL_DEVICE };
        for (given, on_the_left) in [([name, "a.txt"], true), (["a.txt", name], false)] {
            let launch = parse(&args(&given), d.path()).unwrap();
            let Launch::Files { left, right } = launch else {
                panic!("a file and the null device are a comparison of files");
            };
            let (l, r) = read_snapshots(&left, &right).unwrap();
            let (empty, file) = if on_the_left { (l, r) } else { (r, l) };
            assert_eq!((empty.raw(), file.raw()), (&b""[..], &b"a\n"[..]));
            assert_eq!(empty.source(), &Source::File(NULL_DEVICE.into()));
        }
    }

    #[test]
    fn only_windows_has_the_nul_names() {
        for name in ["nul", "NUL", r"\\.\nul"] {
            assert!(is_null_device(name, true), "{name}");
            assert!(!is_null_device(name, false), "{name}");
        }
        assert!(is_null_device("/dev/null", true) && is_null_device("/dev/null", false));
        assert!(!is_null_device("nul.txt", true) && !is_null_device(r"src\nul.txt", true));
    }

    #[test]
    fn one_folder_is_a_repository_and_two_folders_compare() {
        let d = tree();
        assert_eq!(
            parse(&args(&["repo"]), d.path()),
            Ok(Launch::Repository(d.path().join("repo")))
        );
        assert!(matches!(
            parse(&args(&["repo", "repo2"]), d.path()),
            Ok(Launch::Folders { .. })
        ));
    }

    #[test]
    fn errors_are_reported_not_guessed() {
        let d = tree();
        assert_eq!(
            parse(&args(&["a.txt", "repo"]), d.path()),
            Err(CliError::MixedKinds)
        );
        assert_eq!(
            parse(&args(&["a.txt"]), d.path()),
            Err(CliError::TooManyArguments)
        );
        assert_eq!(
            parse(&args(&["a", "b", "c"]), d.path()),
            Err(CliError::NotFound(d.path().join("a")))
        );
        assert_eq!(
            parse(&args(&["--nope"]), d.path()),
            Err(CliError::UnknownOption("--nope".into()))
        );
        assert_eq!(parse(&args(&["--help"]), d.path()), Ok(Launch::Help));
    }

    #[test]
    fn inputs_are_read_into_snapshots_and_the_files_stay_as_they_are() {
        let d = tree();
        let (l, r) = read_snapshots(&d.path().join("a.txt"), &d.path().join("b.txt")).unwrap();
        assert_eq!((l.raw(), r.raw()), (&b"a\n"[..], &b"b\n"[..]));
        assert_eq!(fs::read(d.path().join("a.txt")).unwrap(), b"a\n");
    }

    /// `diffy <(git show a:f) <(git show b:f)` passes two pipes. Each must give
    /// its whole content, not an empty file.
    #[cfg(unix)]
    #[test]
    fn two_pipes_are_read_with_their_content() {
        let d = tempfile::tempdir().unwrap();
        let mut paths = Vec::new();
        let mut writers = Vec::new();
        for (name, text) in [("left", "one\n"), ("right", "two\n")] {
            let fifo = d.path().join(name);
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            let f = fifo.clone();
            writers.push(std::thread::spawn(move || std::fs::write(f, text).unwrap()));
            paths.push(fifo);
        }
        let (l, r) = read_snapshots(&paths[0], &paths[1]).unwrap();
        assert_eq!((l.raw(), r.raw()), (&b"one\n"[..], &b"two\n"[..]));
        for w in writers {
            w.join().unwrap();
        }
    }

    /// Run real `git difftool` with a command that records its arguments, then
    /// give what git passed to the parser and the file reader. It shows that
    /// `diffy "$LOCAL" "$REMOTE"` gets two readable files: the committed text on
    /// the left and the worktree text on the right (C-09).
    #[cfg(unix)]
    #[test]
    fn git_difftool_passes_two_files_that_diffy_reads() {
        let d = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(d.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        fs::write(d.path().join("a.txt"), "one\ntwo\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "first"]);
        fs::write(d.path().join("a.txt"), "one\nTWO\n").unwrap();
        // The command copies the files that git gives it, as Diffy does before it
        // returns: git removes its temporary files when the command exits.
        let out = d.path().join("seen");
        fs::create_dir(&out).unwrap();
        let script = d.path().join("record.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$1\" \"$2\" > {0}/args\ncp \"$1\" {0}/left\ncp \"$2\" {0}/right\n",
                out.display()
            ),
        )
        .unwrap();
        git(&[
            "difftool",
            "--no-prompt",
            "-x",
            // Quoted, because git runs the command through the shell.
            &format!("sh '{}'", script.display()),
        ]);
        let args: Vec<String> = fs::read_to_string(out.join("args"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(args.len(), 2, "git passes the local and the remote path");
        // The copies are the files the command saw: the parser and the reader work on them.
        let copy = |n: &str| out.join(n).display().to_string();
        let launch = parse(&[copy("left"), copy("right")], d.path()).unwrap();
        let Launch::Files { left, right } = launch else {
            panic!("two files are a comparison of files");
        };
        let (l, r) = read_snapshots(&left, &right).unwrap();
        assert_eq!((l.raw(), r.raw()), (&b"one\ntwo\n"[..], &b"one\nTWO\n"[..]));
    }
}
