//! Named view profiles (C-04, Q82): save the current view settings under a name,
//! apply them later and delete them. A profile changes only the view: the
//! whitespace mode and the CR option of the open comparison, and the intraline
//! mode and the context collapse that the page keeps. It never changes the
//! canonical diff, the anchors or a publication.

use crate::intraline::parse_mode;
use crate::ipc::{Comparison, Open, parse_whitespace, whitespace_label, with_session};
use crate::sessions::{Db, clean_name, db_path, mode_label};
use diffy_comparison::profile::Profile;
use diffy_storage::profiles;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ProfileDto {
    pub name: String,
    pub whitespace: &'static str,
    pub ignore_cr: bool,
    pub ignore_blank_lines: bool,
    pub intraline: &'static str,
    pub collapse: bool,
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
}

/// What an applied profile gives the page: the comparison again (the whitespace
/// mode and the CR option are Rust's) and the two settings that the page keeps.
#[derive(Debug, Serialize)]
pub struct Applied {
    pub comparison: Option<Comparison>,
    pub intraline: &'static str,
    pub collapse: bool,
}

fn connect(db: &Path) -> Result<rusqlite::Connection, String> {
    diffy_storage::open(db).map_err(|e| e.to_string())
}

fn dto(p: &Profile) -> ProfileDto {
    ProfileDto {
        name: p.name.clone(),
        whitespace: whitespace_label(p.whitespace),
        ignore_cr: p.ignore_cr_at_eol,
        ignore_blank_lines: p.ignore_blank_lines,
        intraline: mode_label(p.intraline),
        collapse: p.collapse_unchanged,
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
    // The page lists the built-in profile as "Default settings".
    if name.eq_ignore_ascii_case("default") {
        return Err("the name Default is reserved for the default settings".to_owned());
    }
    // Every value is checked before the database is opened.
    let profile = Profile {
        name: name.to_owned(),
        whitespace: parse_whitespace(&input.whitespace)?,
        ignore_cr_at_eol: input.ignore_cr,
        ignore_blank_lines: input.ignore_blank_lines,
        intraline: parse_mode(&input.intraline)?,
        collapse_unchanged: input.collapse,
        ..Profile::default()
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

/// Apply a saved profile, or the default one for `None`, to the open comparison.
pub fn apply_in(open: &Open, db: Option<&Path>, name: Option<&str>) -> Result<Applied, String> {
    let profile = match name {
        None => Profile::default(),
        Some(name) => {
            let db = db.ok_or("the app has no data folder, so profiles cannot be read")?;
            profiles::get(&connect(db)?, name)
                .map_err(|e| e.to_string())?
                .ok_or("there is no such profile")?
        }
    };
    let comparison = with_session(open, |s| {
        s.set_whitespace(profile.whitespace);
        s.set_ignore_cr(profile.ignore_cr_at_eol);
        s.set_ignore_blank_lines(profile.ignore_blank_lines);
        s.comparison()
    })?;
    Ok(Applied {
        comparison,
        intraline: mode_label(profile.intraline),
        collapse: profile.collapse_unchanged,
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

#[tauri::command]
pub fn apply_profile(
    open: tauri::State<'_, Open>,
    db: tauri::State<'_, Db>,
    name: Option<String>,
) -> Result<Applied, String> {
    // The default profile needs no database.
    let path = if name.is_some() {
        Some(db_path(&db)?)
    } else {
        None
    };
    apply_in(&open, path.as_deref(), name.as_deref())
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
            // The built-in profile has this name in the page, in any case.
            SaveProfile {
                name: " DEFAULT ".into(),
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
        let applied = apply_in(&open, Some(&db), Some("quiet")).unwrap();
        let c = applied.comparison.unwrap();
        assert_eq!(
            (c.whitespace, c.ignore_cr, c.hunks.len()),
            ("amount", true, 0)
        );
        assert_eq!((applied.intraline, applied.collapse), ("character", false));
        // The default profile goes back to the exact view and needs no database.
        let back = apply_in(&open, None, None).unwrap();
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
        let e = apply_in(&open, None, Some("quiet")).unwrap_err();
        assert!(e.contains("no data folder"), "{e}");
    }

    #[test]
    fn an_unknown_profile_or_no_open_comparison_is_handled() {
        let d = tempfile::tempdir().unwrap();
        let db = d.path().join("db");
        save_in(&db, &input("quiet")).unwrap();
        let open = open_pair("a\n", "a\n");
        assert!(apply_in(&open, Some(&db), Some("missing")).is_err());
        // Nothing is open: the settings still come back, with no comparison.
        let none = Open::default();
        let applied = apply_in(&none, Some(&db), Some("quiet")).unwrap();
        assert!(applied.comparison.is_none());
        assert!(!applied.collapse);
    }
}
