//! The one setting that Diffy takes from the Git settings of the computer and the
//! user: `core.autocrlf` (#614).
//!
//! Without it, a file that Git checked out with CRLF is not the file in the index.
//! Git for Windows turns it on for the computer. The setting holds only `true`,
//! `false` or `input`: it names no file and no command.

use gix::config::{File, Source, file, path::interpolate};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

const KEY: &str = "core.autocrlf";

/// Reads one environment variable.
pub(crate) type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Give the repository the `core.autocrlf` of the computer and the user, as Git does.
/// The setting of the repository itself wins. The value is written also then, because
/// gix does not know each spelling that Git accepts.
pub(crate) fn apply(repo: &mut gix::Repository, env: Env<'_>) {
    let own = auto_crlf(repo.config_snapshot().plumbing());
    let value = own.or_else(|| read(repo, env).as_ref().and_then(auto_crlf));
    let mut config = repo.config_snapshot_mut();
    // The last section wins. The names are valid, so this cannot fail. If it does, the
    // default of Git stays.
    let _ = config
        .new_section_with_meta("core", None, file::Metadata::api())
        .and_then(|mut core| {
            if let Some(value) = value {
                core.push("autocrlf", value)?;
            }
            // It protects a file that Git writes. In gix, it makes the status fail for a
            // file that Git lists as unchanged.
            core.push("safecrlf", "false").map(|_| ())
        });
}

/// The files with the settings of the computer and the user, the strongest last. Only
/// a full path counts: with an empty `HOME`, a relative one would name a file in the
/// current folder, which can be a repository of somebody else.
fn locations(env: Env<'_>) -> Vec<(Source, PathBuf)> {
    // As in Git, an empty `XDG_CONFIG_HOME` is not set.
    let env = |name: &str| env(name).filter(|v| name != "XDG_CONFIG_HOME" || !v.is_empty());
    [
        Source::GitInstallation,
        Source::System,
        Source::Git,
        Source::User,
    ]
    .into_iter()
    .filter_map(|source| Some((source, source.storage_location(&mut |name| env(name))?)))
    .filter(|(_, path)| path.is_absolute())
    .collect()
}

/// The settings of the computer and the user. A file that cannot be read or parsed
/// gives `None`: it must not stop the review.
fn read(repo: &gix::Repository, env: Env<'_>) -> Option<File> {
    let files = locations(env)
        .into_iter()
        .filter(|(_, path)| path.is_file())
        .map(|(source, path)| file::Metadata {
            path: Some(path),
            source,
            level: 0,
            trust: gix::sec::Trust::Full,
        });
    let home = gix::path::env::home_dir();
    let branch = repo.head_name().ok().flatten();
    let git_dir = without_verbatim_prefix(repo.git_dir());
    let options = file::init::Options {
        includes: file::includes::Options::follow(
            interpolate::Context {
                home_dir: home.as_deref(),
                home_for_user: Some(interpolate::home_for_user),
                ..Default::default()
            },
            file::includes::conditional::Context {
                git_dir: Some(&git_dir),
                branch_name: branch.as_ref().map(AsRef::as_ref),
            },
        ),
        ..Default::default()
    };
    File::from_paths_metadata(files, options).ok().flatten()
}

/// `C:\work` for `\\?\C:\work`, and `\\server\share` for `\\?\UNC\server\share`. An
/// `includeIf "gitdir:C:/work/"` of the user does not match the long form, which
/// `canonicalize` gives on Windows.
fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(rest) = path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) else {
        return path.into();
    };
    match rest.strip_prefix(r"UNC\") {
        Some(share) => format!(r"\\{share}").into(),
        None if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        None => path.into(),
    }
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
    use std::{
        ffi::OsString,
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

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
            fs::write(dir.path().join("system"), "").unwrap();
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
                .env("GIT_CONFIG_SYSTEM", self.dir.path().join("system"))
                .env_remove("GIT_CONFIG_NOSYSTEM")
                .output()
                .unwrap();
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "git {args:?}: {error}");
            String::from_utf8(out.stdout).unwrap()
        }

        fn env(&self, name: &str) -> Option<OsString> {
            let file = match name {
                "GIT_CONFIG_GLOBAL" => "gitconfig",
                "GIT_CONFIG_SYSTEM" => "system",
                _ => return None,
            };
            Some(self.dir.path().join(file).into())
        }

        /// The modified files that Diffy lists. Git must list the same.
        fn modified(&self) -> Vec<String> {
            // As the app does it: on Windows, this path has the `\\?\` prefix.
            let root = self.repo().canonicalize().unwrap();
            let repo = Repo::discover_with(&root, &|name| self.env(name)).unwrap();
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
            ("[core]\n\tautocrlf = 1\n", false),
            ("[core]\n\tautocrlf = input\n", false),
            ("[core]\n\tautocrlf = INPUT\n", false),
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

    /// Git for Windows sets it in the settings of the computer.
    #[test]
    fn the_setting_of_the_computer_counts_and_the_user_wins() {
        let f = Fixture::new("");
        fs::write(f.dir.path().join("system"), "[core]\n\tautocrlf = true\n").unwrap();
        assert!(f.modified().is_empty());
        let user = "[core]\n\tautocrlf = false\n";
        fs::write(f.dir.path().join("gitconfig"), user).unwrap();
        assert_eq!(f.modified(), ["lf.txt"]);
    }

    /// gix alone ignores these two spellings.
    #[test]
    fn each_spelling_in_the_repository_counts() {
        for line in ["autocrlf", "autocrlf = INPUT"] {
            let f = Fixture::new("");
            let config = f.repo().join(".git/config");
            let text = fs::read_to_string(&config).unwrap();
            fs::write(&config, format!("{text}[core]\n\t{line}\n")).unwrap();
            assert!(f.modified().is_empty(), "{line}");
        }
    }

    #[test]
    fn a_repository_with_safecrlf_opens() {
        for (user, worktree) in [("true", "one\ntwo\n"), ("input", "one\r\ntwo\r\n")] {
            let f = Fixture::new(&format!("[core]\n\tautocrlf = {user}\n"));
            fs::remove_file(f.repo().join("lf.txt")).unwrap();
            let checkout = format!("core.autocrlf={}", worktree.contains('\r'));
            f.git(&["-c", &checkout, "checkout", "--", "lf.txt"]);
            write(&f.repo().join("lf.txt"), worktree);
            f.git(&["config", "core.safecrlf", "true"]);
            assert!(f.modified().is_empty(), "{user}");
        }
    }

    #[test]
    fn a_conditional_include_for_the_folder_counts() {
        let f = Fixture::new("");
        let folder = f.dir.path().canonicalize().unwrap();
        let folder = super::without_verbatim_prefix(&folder);
        let folder = folder.to_str().unwrap().replace('\\', "/");
        fs::write(f.dir.path().join("more"), "[core]\n\tautocrlf = true\n").unwrap();
        for (condition, matches) in [(folder.as_str(), true), ("/another/folder", false)] {
            let user = format!("[includeIf \"gitdir:{condition}/\"]\n\tpath = more\n");
            fs::write(f.dir.path().join("gitconfig"), user).unwrap();
            assert_eq!(f.modified().is_empty(), matches, "{condition}");
        }
    }

    #[test]
    fn only_a_full_path_names_a_file_of_the_user() {
        let home = tempfile::tempdir().unwrap();
        let user_files = |home: &Path, xdg: &Path| -> Vec<PathBuf> {
            super::locations(&|name| match name {
                "HOME" => Some(home.into()),
                "XDG_CONFIG_HOME" => Some(xdg.into()),
                "GIT_CONFIG_NOSYSTEM" => Some("1".into()),
                _ => None,
            })
            .into_iter()
            .map(|(_, path)| path)
            .collect()
        };
        let expected = [
            home.path().join("x/git/config"),
            home.path().join(".gitconfig"),
        ];
        assert_eq!(user_files(home.path(), &home.path().join("x")), expected);
        let expected = [
            home.path().join(".config/git/config"),
            home.path().join(".gitconfig"),
        ];
        assert_eq!(user_files(home.path(), Path::new("")), expected);
        let none: [PathBuf; 0] = [];
        assert_eq!(user_files(Path::new(""), Path::new("")), none);
    }

    #[test]
    fn a_long_windows_path_gets_its_usual_form() {
        for (long, usual) in [
            (r"\\?\C:\work", r"C:\work"),
            (r"\\?\UNC\server\share", r"\\server\share"),
            (r"\\?\Volume{0b1d-4c}\work", r"\\?\Volume{0b1d-4c}\work"),
            ("/work", "/work"),
        ] {
            let got = super::without_verbatim_prefix(Path::new(long));
            assert_eq!(got, Path::new(usual));
        }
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
        let repo = Repo::discover_with(&f.repo(), &|name| f.env(name)).unwrap();
        repo.worktree_status().unwrap();
        let config = repo.inner.config_snapshot();
        assert!(config.plumbing().sections_by_name("filter").is_none());
        assert!(!ran.exists(), "the filter of the user ran");
    }

    #[test]
    fn a_broken_file_of_the_user_does_not_stop_the_review() {
        let f = Fixture::new("");
        fs::write(f.dir.path().join("gitconfig"), "[core\nautocrlf = true").unwrap();
        let repo = Repo::discover_with(&f.repo(), &|name| f.env(name)).unwrap();
        assert_eq!(repo.worktree_status().unwrap().len(), 1);
    }
}
