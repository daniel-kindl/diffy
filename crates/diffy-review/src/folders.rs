//! The pairs of two folders (FD-01, #539): the union of both trees, by path.
//!
//! It only looks at names. What makes a pair identical or changed is the content,
//! which the caller compares. A path has `/` between its parts on each system.

use crate::explorer::Status;
use std::collections::{BTreeMap, HashMap, HashSet};

/// One path of the union, with what each side has there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair<T> {
    /// The path on the head side, or on the base side when only that one has it.
    pub path: String,
    /// The path on the base side, when it differs in upper and lower case only.
    pub renamed_from: Option<String>,
    pub base: Option<T>,
    pub head: Option<T>,
}

/// Pair two lists of paths. With `fold_case`, as the file system of Windows has
/// it, a path that differs only in upper and lower case is the same file: the two
/// make one pair that remembers the old name. An exact name always wins, and a
/// name with more than one candidate is not guessed.
pub fn pair<T>(
    base: impl IntoIterator<Item = (String, T)>,
    head: impl IntoIterator<Item = (String, T)>,
    fold_case: bool,
) -> Vec<Pair<T>> {
    let mut pairs: BTreeMap<String, Pair<T>> = BTreeMap::new();
    for (path, item) in base {
        let pair = Pair {
            path: path.clone(),
            renamed_from: None,
            base: Some(item),
            head: None,
        };
        pairs.insert(path, pair);
    }
    for (path, item) in head {
        pairs
            .entry(path.clone())
            .or_insert(Pair {
                path,
                renamed_from: None,
                base: None,
                head: None,
            })
            .head = Some(item);
    }
    if fold_case {
        join_case_renames(&mut pairs);
    }
    pairs.into_values().collect()
}

fn join_case_renames<T>(pairs: &mut BTreeMap<String, Pair<T>>) {
    // The paths that one side alone has, by their folded name.
    let mut alone: HashMap<String, (Vec<String>, Vec<String>)> = HashMap::new();
    for p in pairs.values() {
        let sides = alone.entry(p.path.to_lowercase()).or_default();
        match (&p.base, &p.head) {
            (Some(_), None) => sides.0.push(p.path.clone()),
            (None, Some(_)) => sides.1.push(p.path.clone()),
            _ => {}
        }
    }
    for (old, new) in alone.into_values() {
        if let ([old], [new]) = (old.as_slice(), new.as_slice())
            && let Some(from) = pairs.remove(old)
            && let Some(to) = pairs.get_mut(new)
        {
            to.base = from.base;
            to.renamed_from = Some(from.path);
        }
    }
}

/// The status that the names alone give. `None` when both sides have the path
/// under the same name, so the content decides.
pub fn status_by_name<T>(pair: &Pair<T>) -> Option<Status> {
    match (&pair.base, &pair.head) {
        (Some(_), None) => Some(Status::Deleted),
        (None, Some(_)) => Some(Status::Added),
        _ if pair.renamed_from.is_some() => Some(Status::Renamed),
        _ => None,
    }
}

/// A folder with nothing listed below it on either side. The tree of the files
/// does not show it, so it is listed on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmptyFolder {
    pub path: String,
    pub status: Status,
}

/// The folders of the union that hold no file and no folder on either side.
pub fn empty_folders<T, U>(files: &[Pair<T>], folders: &[Pair<U>]) -> Vec<EmptyFolder> {
    let mut parents: HashSet<&str> = HashSet::new();
    let paths = files
        .iter()
        .flat_map(|f| [Some(&f.path), f.renamed_from.as_ref()])
        .chain(
            folders
                .iter()
                .flat_map(|f| [Some(&f.path), f.renamed_from.as_ref()]),
        );
    for path in paths.flatten() {
        let mut rest = path.as_str();
        while let Some((parent, _)) = rest.rsplit_once('/') {
            // The parents above one that is known are known too.
            if !parents.insert(parent) {
                break;
            }
            rest = parent;
        }
    }
    folders
        .iter()
        .filter(|f| !parents.contains(f.path.as_str()))
        .filter(|f| {
            f.renamed_from
                .as_ref()
                .is_none_or(|old| !parents.contains(old.as_str()))
        })
        .map(|f| EmptyFolder {
            path: f.path.clone(),
            status: status_by_name(f).unwrap_or(Status::Identical),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(paths: &[&str]) -> Vec<(String, ())> {
        paths.iter().map(|p| ((*p).to_owned(), ())).collect()
    }

    /// Each pair as its path, its old name and the status by name.
    fn paired(base: &[&str], head: &[&str], fold: bool) -> Vec<(String, String, Option<Status>)> {
        pair(side(base), side(head), fold)
            .iter()
            .map(|p| {
                (
                    p.path.clone(),
                    p.renamed_from.clone().unwrap_or_default(),
                    status_by_name(p),
                )
            })
            .collect()
    }

    fn row(path: &str, from: &str, status: Option<Status>) -> (String, String, Option<Status>) {
        (path.to_owned(), from.to_owned(), status)
    }

    #[test]
    fn the_union_has_each_path_once_in_path_order() {
        assert!(paired(&[], &[], false).is_empty());
        assert_eq!(
            paired(&["b", "a/x"], &["b", "ů/ž"], false),
            [
                row("a/x", "", Some(Status::Deleted)),
                row("b", "", None),
                row("ů/ž", "", Some(Status::Added)),
            ]
        );
    }

    #[test]
    fn a_case_only_rename_is_one_pair_only_when_the_case_folds() {
        assert_eq!(
            paired(&["Src/Readme.md"], &["src/README.md"], false),
            [
                row("Src/Readme.md", "", Some(Status::Deleted)),
                row("src/README.md", "", Some(Status::Added)),
            ]
        );
        assert_eq!(
            paired(&["Src/Readme.md"], &["src/README.md"], true),
            [row("src/README.md", "Src/Readme.md", Some(Status::Renamed))]
        );
        // Letters beyond ASCII fold too.
        assert_eq!(
            paired(&["ŽLUŤ"], &["žluť"], true),
            [row("žluť", "ŽLUŤ", Some(Status::Renamed))]
        );
    }

    #[test]
    fn an_exact_name_wins_and_an_unclear_case_rename_is_not_guessed() {
        assert_eq!(
            paired(&["a", "A"], &["a"], true),
            [row("A", "", Some(Status::Deleted)), row("a", "", None)]
        );
        assert_eq!(
            paired(&["ab", "aB"], &["AB"], true),
            [
                row("AB", "", Some(Status::Added)),
                row("aB", "", Some(Status::Deleted)),
                row("ab", "", Some(Status::Deleted)),
            ]
        );
    }

    #[test]
    fn only_a_folder_with_nothing_below_it_is_an_empty_folder() {
        let files = pair(side(&["a/b/f"]), side(&["renamed/f"]), true);
        let folders = pair(
            side(&["a", "a/b", "both", "old", "Renamed", "Case"]),
            side(&["both", "new", "new/inner", "renamed", "case"]),
            true,
        );
        let empty: Vec<(String, Status)> = empty_folders(&files, &folders)
            .into_iter()
            .map(|f| (f.path, f.status))
            .collect();
        assert_eq!(
            empty,
            [
                ("both".to_owned(), Status::Identical),
                ("case".to_owned(), Status::Renamed),
                ("new/inner".to_owned(), Status::Added),
                ("old".to_owned(), Status::Deleted),
            ]
        );
    }

    #[test]
    fn a_file_that_is_a_folder_on_the_other_side_gives_both() {
        let files = pair(side(&["x"]), side(&["x/f"]), false);
        assert_eq!(status_by_name(&files[0]), Some(Status::Deleted));
        assert_eq!(status_by_name(&files[1]), Some(Status::Added));
        assert!(empty_folders(&files, &pair(side(&[]), side(&["x"]), false)).is_empty());
    }
}
