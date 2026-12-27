//! The one setting that Diffy takes from the Git settings of the computer and the
//! user: `core.autocrlf` (#614).
//!
//! Without it, a file that Git checked out with CRLF is not the file in the index.
//! Git for Windows turns it on for the computer. The setting holds only `true`,
//! `false` or `input`: it names no file and no command.

use gix::config::{File, Source, file, path::interpolate};
use std::ffi::OsString;

const KEY: &str = "core.autocrlf";

/// Reads one environment variable.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Give the repository the `core.autocrlf` of the computer and the user, as Git does.
/// The setting of the repository itself wins.
pub(crate) fn apply(repo: &mut gix::Repository, env: Env<'_>) {
    if auto_crlf(repo.config_snapshot().plumbing()).is_some() {
        return;
    }
    let Some(value) = read(repo, env).as_ref().and_then(auto_crlf) else {
        return;
    };
    // The key is valid, so this cannot fail. If it does, the default of Git stays.
    let _ = repo.config_snapshot_mut().set_raw_value(KEY, value);
}

/// The settings of the computer and the user. A file that cannot be read or parsed
/// gives `None`: it must not stop the review.
fn read(repo: &gix::Repository, env: Env<'_>) -> Option<File> {
    let files = [
        Source::GitInstallation,
        Source::System,
        Source::Git,
        Source::User,
    ]
    .into_iter()
    .filter_map(|source| {
        let path = source.storage_location(&mut |name| env(name))?;
        path.is_file().then_some(file::Metadata {
            path: Some(path),
            source,
            level: 0,
            trust: gix::sec::Trust::Full,
        })
    });
    let home = gix::path::env::home_dir();
    let branch = repo.head_name().ok().flatten();
    let options = file::init::Options {
        includes: file::includes::Options::follow(
            interpolate::Context {
                home_dir: home.as_deref(),
                home_for_user: Some(interpolate::home_for_user),
                ..Default::default()
            },
            file::includes::conditional::Context {
                git_dir: Some(repo.git_dir()),
                branch_name: branch.as_ref().map(AsRef::as_ref),
            },
        ),
        ..Default::default()
    };
    File::from_paths_metadata(files, options).ok().flatten()
}

fn auto_crlf(config: &File) -> Option<&'static str> {
    if let Ok(on) = config.boolean(KEY) {
        return on.map(|on| if on { "true" } else { "false" });
    }
    let value = config.string(KEY)?;
    value.eq_ignore_ascii_case(b"input").then_some("input")
}

#[cfg(test)]
mod tests {
    use crate::{Repo, WorktreeKind};
    use std::{ffi::OsString, fs, path::Path, process::Command};

    /// A repository, and a file with the settings of the user.
    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        /// `lf.txt` and `crlf.txt` are committed with the line endings of their names,
        /// and then checked out as Git for Windows does it: both have CRLF. The time
        /// in the index is another one, so a status compares the content.
        fn new(user: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("repo")).unwrap();
            fs::write(dir.path().join("gitconfig"), "").unwrap();
            let f = Self { dir };
            f.git(&["init", "-q", "-b", "main"]);
            fs::write(f.repo().join("lf.txt"), "one\ntwo\n").unwrap();
            fs::write(f.repo().join("crlf.txt"), "one\r\ntwo\r\n").unwrap();
            f.git(&["add", "."]);
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
            f.git(&[&who[..], &["commit", "-q", "-m", "first"]].concat());
            fs::remove_file(f.repo().join("lf.txt")).unwrap();
            f.git(&["-c", "core.autocrlf=true", "checkout", "--", "lf.txt"]);
            for name in ["lf.txt", "crlf.txt"] {
                assert_eq!(fs::read(f.repo().join(name)).unwrap(), b"one\r\ntwo\r\n");
                write(&f.repo().join(name), "one\r\ntwo\r\n");
            }
            fs::write(f.dir.path().join("gitconfig"), user).unwrap();
            f
        }

        fn repo(&self) -> std::path::PathBuf {
            self.dir.path().join("repo")
        }

        fn git(&self, args: &[&str]) -> String {
            let out = Command::new("git")
                .args(args)
                .current_dir(self.repo())
                .env("GIT_CONFIG_GLOBAL", self.dir.path().join("gitconfig"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "git {args:?}: {error}");
            String::from_utf8(out.stdout).unwrap()
        }

        /// The modified files that Diffy lists. Git must list the same.
        fn modified(&self) -> Vec<String> {
            let global = self.dir.path().join("gitconfig");
            let env = |name: &str| match name {
                "GIT_CONFIG_GLOBAL" => Some(global.clone().into_os_string()),
                "GIT_CONFIG_NOSYSTEM" => Some(OsString::from("1")),
                _ => None,
            };
            let repo = Repo::discover_with(&self.repo(), &env).unwrap();
            let ours: Vec<String> = repo
                .worktree_status()
                .unwrap()
                .into_iter()
                .filter(|e| e.unstaged == Some(WorktreeKind::Modified))
                .map(|e| e.path)
                .collect();
            // After Diffy: `git status` can write the index, so Diffy would not compare.
            let git = self.git(&["--no-optional-locks", "status", "--porcelain"]);
            let theirs: Vec<&str> = git.lines().filter_map(|l| l.strip_prefix(" M ")).collect();
            assert_eq!(ours, theirs);
            ours
        }
    }

    fn write(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
        // Another time than in the index, so the content is compared.
        let time = std::time::SystemTime::now() - std::time::Duration::from_secs(100);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn a_file_with_only_other_line_endings_follows_the_setting_of_the_user() {
        for (user, listed) in [
            ("[core]\n\tautocrlf = true\n", false),
            ("[core]\n\tautocrlf\n", false),
            ("[core]\n\tautocrlf = input\n", false),
            ("[core]\n\tautocrlf = false\n", true),
            ("", true),
        ] {
            let f = Fixture::new(user);
            let expected: &[&str] = if listed { &["lf.txt"] } else { &[] };
            assert_eq!(f.modified(), expected, "{user:?}");
        }
    }

    #[test]
    fn a_file_with_another_text_is_still_listed() {
        let f = Fixture::new("[core]\n\tautocrlf = true\n");
        write(&f.repo().join("lf.txt"), "one\r\nTWO\r\n");
        assert_eq!(f.modified(), ["lf.txt"]);
    }

    #[test]
    fn the_setting_of_the_repository_wins() {
        let f = Fixture::new("[core]\n\tautocrlf = true\n");
        f.git(&["config", "core.autocrlf", "false"]);
        assert_eq!(f.modified(), ["lf.txt"]);
    }

    #[test]
    fn an_included_file_counts() {
        let f = Fixture::new("[include]\n\tpath = more\n");
        fs::write(f.dir.path().join("more"), "[core]\n\tautocrlf = true\n").unwrap();
        assert!(f.modified().is_empty());
    }

    /// Only `core.autocrlf` comes from the user. A filter of the user must not run.
    #[test]
    fn no_other_setting_of_the_user_applies() {
        let f = Fixture::new("[core]\n\tautocrlf = true\n");
        let ran = f.dir.path().join("ran");
        let command = format!("touch '{}'; cat", ran.display()).replace('\\', "/");
        let user = format!(
            "[core]\n\tautocrlf = true\n[filter \"evil\"]\n\tclean = \"{command}\"\n\trequired\n"
        );
        fs::write(f.repo().join(".gitattributes"), "*.txt filter=evil\n").unwrap();
        fs::write(f.dir.path().join("gitconfig"), user).unwrap();
        let global = f.dir.path().join("gitconfig");
        let env = |name: &str| (name == "GIT_CONFIG_GLOBAL").then(|| global.clone().into());
        let repo = Repo::discover_with(&f.repo(), &env).unwrap();
        repo.worktree_status().unwrap();
        let config = repo.inner.config_snapshot();
        assert!(config.plumbing().sections_by_name("filter").is_none());
        assert!(!ran.exists(), "the filter of the user ran");
    }

    #[test]
    fn a_broken_file_of_the_user_does_not_stop_the_review() {
        let f = Fixture::new("");
        let global = f.dir.path().join("gitconfig");
        fs::write(&global, "[core\nautocrlf = true").unwrap();
        let env = |name: &str| (name == "GIT_CONFIG_GLOBAL").then(|| global.clone().into());
        let repo = Repo::discover_with(&f.repo(), &env).unwrap();
        assert_eq!(repo.worktree_status().unwrap().len(), 1);
    }
}
