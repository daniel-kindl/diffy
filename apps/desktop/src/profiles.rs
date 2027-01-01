//! Named view profiles (C-04, Q82): save the current view settings under a name,
//! apply them later and delete them. A profile changes only the view: the
//! whitespace mode and the CR option of the open comparison, and the intraline
//! mode and the context collapse that the page keeps. It never changes the
//! canonical diff, the anchors or a publication.

use crate::intraline::parse_mode;
use crate::ipc::{
    Comparison, Open, Session, ViewOptions, change_and_compute, clean_globs, parse_whitespace,
    whitespace_label,
};
use crate::sessions::{Db, clean_name, connect, db_path, mode_label};
use diffy_comparison::profile::Profile;
use diffy_storage::profiles;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The most lines of context that a profile or a session keeps around a change.
pub const MAX_CONTEXT_LINES: u32 = 50;

pub(crate) fn default_context_lines() -> u32 {
    Profile::default().context_lines
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ProfileDto {
    pub name: String,
    pub whitespace: &'static str,
    pub ignore_cr: bool,
    pub ignore_blank_lines: bool,
    pub intraline: &'static str,
    pub collapse: bool,
    /// The unchanged lines that stay around a change when the unchanged runs fold.
    pub context_lines: u32,
    /// The generated files are listed, not folded away (they are counted either way).
    pub show_generated: bool,
    /// The user's glob patterns that mark a file as generated (Q81).
    pub generated_globs: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveProfile {
    pub name: String,
    pub whitespace: String,
    pub ignore_cr: bool,
    pub ignore_blank_lines: bool,
    pub intraline: String,
    pub collapse: bool,
    #[serde(default = "default_context_lines")]
    pub context_lines: u32,
    #[serde(default)]
    pub show_generated: bool,
    #[serde(default)]
    pub generated_globs: Vec<String>,
}

/// What an applied profile gives the page: the comparison again (the whitespace
/// mode and the CR option are Rust's) and the two settings that the page keeps.
#[derive(Debug, Serialize)]
pub struct Applied {
    pub comparison: Option<Comparison>,
    /// The options of the view, for the two folders of the active tab.
    #[serde(skip)]
    pub view: ViewOptions,
    pub intraline: &'static str,
    pub collapse: bool,
    pub context_lines: u32,
    pub show_generated: bool,
    pub generated_globs: Vec<String>,
}

fn dto(p: &Profile) -> ProfileDto {
    ProfileDto {
        name: p.name.clone(),
        whitespace: whitespace_label(p.whitespace),
        ignore_cr: p.ignore_cr_at_eol,
        ignore_blank_lines: p.ignore_blank_lines,
        intraline: mode_label(p.intraline),
        collapse: p.collapse_unchanged,
        context_lines: p.context_lines,
        show_generated: !p.collapse_generated,
        generated_globs: p.generated_globs.clone(),
    }
}

pub fn list_in(db: &Path) -> Result<Vec<ProfileDto>, String> {
    Ok(profiles::list(&connect(db)?)
        .map_err(|e| e.to_string())?
        .iter()
        .map(dto)
        .collect())
}

/// Save the settings under a name. A name is 1 to 100 characters, as for a session.
pub fn save_in(db: &Path, input: &SaveProfile) -> Result<(), String> {
    let name = clean_name(&input.name)?;
    // The page lists **None** for the settings of the person. An older version had
    // **Default** there.
    if ["none", "default"].contains(&name.to_ascii_lowercase().as_str()) {
        return Err(format!("the name {name} is reserved"));
    }
    // Every value is checked before the database is opened.
    if input.context_lines > MAX_CONTEXT_LINES {
        return Err(format!(
            "the context is 0 to {MAX_CONTEXT_LINES} lines, not {}",
            input.context_lines
        ));
    }
    let profile = Profile {
        context_lines: input.context_lines,
        collapse_generated: !input.show_generated,
        generated_globs: clean_globs(&input.generated_globs)?,
        name: name.to_owned(),
        whitespace: parse_whitespace(&input.whitespace)?,
        ignore_cr_at_eol: input.ignore_cr,
        ignore_blank_lines: input.ignore_blank_lines,
        intraline: parse_mode(&input.intraline)?,
        collapse_unchanged: input.collapse,
    };
    profiles::save(&connect(db)?, &profile).map_err(|e| e.to_string())
}

pub fn delete_in(db: &Path, name: &str) -> Result<(), String> {
    if profiles::delete(&connect(db)?, name).map_err(|e| e.to_string())? {
        Ok(())
    } else {
        Err("there is no such profile".to_owned())
    }
}

/// Apply a saved profile to the open comparison, or the settings of the person (`own`) for
/// `None`.
pub fn apply_in(
    open: &Open,
    db: Option<&Path>,
    name: Option<&str>,
    own: Profile,
) -> Result<Applied, String> {
    let profile = match name {
        None => own,
        Some(name) => {
            let db = db.ok_or("the app has no data folder, so profiles cannot be read")?;
            profiles::get(&connect(db)?, name)
                .map_err(|e| e.to_string())?
                .ok_or("there is no such profile")?
        }
    };
    let comparison = change_and_compute(
        open,
        |s| {
            s.set_whitespace(profile.whitespace);
            s.set_ignore_cr(profile.ignore_cr_at_eol);
            s.set_ignore_blank_lines(profile.ignore_blank_lines);
            Ok(())
        },
        Session::comparison,
    )?;
    Ok(Applied {
        comparison,
        view: ViewOptions {
            whitespace: profile.whitespace,
            ignore_cr: profile.ignore_cr_at_eol,
            ignore_blank_lines: profile.ignore_blank_lines,
        },
        intraline: mode_label(profile.intraline),
        collapse: profile.collapse_unchanged,
        context_lines: profile.context_lines,
        show_generated: !profile.collapse_generated,
        generated_globs: profile.generated_globs,
    })
}

#[tauri::command]
pub fn list_profiles(db: tauri::State<'_, Db>) -> Result<Vec<ProfileDto>, String> {
    list_in(&db_path(&db)?)
}

#[tauri::command]
pub fn save_profile(db: tauri::State<'_, Db>, input: SaveProfile) -> Result<(), String> {
    save_in(&db_path(&db)?, &input)
}

#[tauri::command]
pub fn delete_profile(db: tauri::State<'_, Db>, name: String) -> Result<(), String> {
    delete_in(&db_path(&db)?, &name)
}

/// Async, so the comparison runs off the main thread (#475).
#[tauri::command]
pub async fn apply_profile(app: tauri::AppHandle, name: Option<String>) -> Result<Applied, String> {
    crate::ipc::off_main_thread(app, move |app| {
        use tauri::Manager;
        // The settings of the person need no database.
        let path = if name.is_some() {
            Some(db_path(&app.state::<Db>())?)
        } else {
            None
        };
        let own = app
            .state::<crate::settings::State>()
            .0
            .lock()
            .map_err(|e| e.to_string())?
            .settings()
            .profile();
        let applied = apply_in(&app.state::<Open>(), path.as_deref(), name.as_deref(), own)?;
        crate::folders::change_view(app, |v| *v = applied.view);
        Ok(applied)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Session;
    use diffy_comparison::{Snapshot, Source};
    use std::sync::Mutex;

    fn open_pair(base: &str, head: &str) -> Open {
        let l = Snapshot::new(Source::File("l".into()), base.as_bytes().to_vec());
        let r = Snapshot::new(Source::File("r".into()), head.as_bytes().to_vec());
        Open(Mutex::new(Some(Session::new(l, r))))
    }

    fn input(name: &str) -> SaveProfile {
        SaveProfile {
            name: name.into(),
            whitespace: "amount".into(),
            ignore_cr: true,
            ignore_blank_lines: true,
            intraline: "character".into(),
            collapse: false,
            context_lines: 7,
            show_generated: true,
            generated_globs: vec!["  vendor/**  ".into(), "*.pb.go".into()],
        }
    }

    #[test]
    fn a_profile_is_saved_listed_and_deleted() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("db");
        save_in(&db, &input("  quiet  ")).unwrap();
        assert_eq!(
            list_in(&db).unwrap(),
            vec![ProfileDto {
                name: "quiet".into(),
                whitespace: "amount",
                ignore_cr: true,
                ignore_blank_lines: true,
                intraline: "character",
                collapse: false,
                context_lines: 7,
                show_generated: true,
                // The patterns are trimmed when they are saved.
                generated_globs: vec!["vendor/**".into(), "*.pb.go".into()],
            }]
        );
        delete_in(&db, "quiet").unwrap();
        assert!(list_in(&db).unwrap().is_empty());
        assert!(
            delete_in(&db, "quiet").is_err(),
            "a second delete finds nothing"
        );
    }

    #[test]
    fn a_bad_value_is_refused_before_anything_is_saved() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("never-created");
        for bad in [
            SaveProfile {
                name: "  ".into(),
                ..input("x")
            },
            SaveProfile {
                name: "x".repeat(101),
                ..input("x")
            },
            // The page has an entry with this name, in any case.
            SaveProfile {
                name: " NONE ".into(),
                ..input("x")
            },
            SaveProfile {
                name: "Default".into(),
                ..input("x")
            },
            SaveProfile {
                whitespace: "loose".into(),
                ..input("x")
            },
            SaveProfile {
                intraline: "words".into(),
                ..input("x")
            },
        ] {
            assert!(save_in(&db, &bad).is_err());
        }
        assert!(!db.exists(), "a refused save must not create the database");
    }

    #[test]
    fn applying_a_profile_sets_the_view_options_and_returns_the_settings() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("db");
        save_in(&db, &input("quiet")).unwrap();
        // The two files differ only by the amount of space and a CR.
        let open = open_pair("a  b\n", "a b\r\n");
        let before = open
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .comparison()
            .unwrap();
        assert_eq!(before.hunks.len(), 1);
        let applied = apply_in(&open, Some(&db), Some("quiet"), Profile::default()).unwrap();
        let c = applied.comparison.unwrap();
        assert_eq!(
            (c.whitespace, c.ignore_cr, c.hunks.len()),
            ("amount", true, 0)
        );
        assert_eq!((applied.intraline, applied.collapse), ("character", false));
        // None goes back to the settings of the person and needs no database.
        let own = Profile {
            whitespace: diffy_comparison::profile::Whitespace::All,
            context_lines: 9,
            ..Profile::default()
        };
        let back = apply_in(&open, None, None, own).unwrap();
        assert_eq!(back.comparison.unwrap().whitespace, "all");
        assert_eq!(back.context_lines, 9);
        let back = apply_in(&open, None, None, Profile::default()).unwrap();
        let c = back.comparison.unwrap();
        assert_eq!(
            (c.whitespace, c.ignore_cr, c.hunks.len()),
            ("exact", false, 1)
        );
        assert_eq!((back.intraline, back.collapse), ("word", true));
    }

    #[test]
    fn a_named_profile_needs_the_database() {
        let open = open_pair("a\n", "a\n");
        let e = apply_in(&open, None, Some("quiet"), Profile::default()).unwrap_err();
        assert!(e.contains("no data folder"), "{e}");
    }

    #[test]
    fn an_unknown_profile_or_no_open_comparison_is_handled() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("db");
        save_in(&db, &input("quiet")).unwrap();
        let open = open_pair("a\n", "a\n");
        assert!(apply_in(&open, Some(&db), Some("missing"), Profile::default()).is_err());
        // Nothing is open: the settings still come back, with no comparison.
        let none = Open::default();
        let applied = apply_in(&none, Some(&db), Some("quiet"), Profile::default()).unwrap();
        assert!(applied.comparison.is_none());
        assert!(!applied.collapse);
    }

    #[test]
    fn a_profile_holds_the_context_the_generated_files_and_the_patterns() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("db");
        save_in(&db, &input("wide")).unwrap();
        let open = open_pair("a\n", "b\n");
        let applied = apply_in(&open, Some(&db), Some("wide"), Profile::default()).unwrap();
        assert_eq!(applied.context_lines, 7);
        assert!(applied.show_generated);
        assert_eq!(applied.generated_globs, ["vendor/**", "*.pb.go"]);
        // The default profile is the plan's default: 3 lines, generated files folded.
        let back = apply_in(&open, None, None, Profile::default()).unwrap();
        assert_eq!(back.context_lines, 3);
        assert!(!back.show_generated);
        assert!(back.generated_globs.is_empty());
        // A profile from before these fields has the defaults: the JSON of a saved
        // profile that lacks them still loads (serde defaults on the domain type).
        let old: SaveProfile = serde_json::from_str(
            r#"{"name":"old","whitespace":"exact","ignore_cr":false,"ignore_blank_lines":false,"intraline":"word","collapse":true}"#,
        )
        .unwrap();
        assert_eq!((old.context_lines, old.show_generated), (3, false));
    }

    #[test]
    fn a_bad_context_or_pattern_is_refused_before_anything_is_saved() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("never-created");
        let too_wide = SaveProfile {
            context_lines: MAX_CONTEXT_LINES + 1,
            ..input("x")
        };
        assert!(save_in(&db, &too_wide).unwrap_err().contains("context"));
        let bad_pattern = SaveProfile {
            generated_globs: vec!["[".into()],
            ..input("x")
        };
        assert!(save_in(&db, &bad_pattern).is_err());
        assert!(!db.exists());
    }

    #[test]
    fn a_new_comparison_has_the_options_of_the_settings() {
        crate::ipc::set_start_view(ViewOptions {
            whitespace: diffy_comparison::profile::Whitespace::Amount,
            ignore_cr: true,
            ignore_blank_lines: true,
        });
        let open = open_pair("a  b\n", "a b\r\n");
        let guard = open.0.lock().unwrap();
        let c = guard.as_ref().unwrap().comparison().unwrap();
        assert_eq!(
            (c.whitespace, c.ignore_cr, c.ignore_blank_lines),
            ("amount", true, true)
        );
        assert!(c.hunks.is_empty());
    }
}
