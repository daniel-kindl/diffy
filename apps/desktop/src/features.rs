//! Which optional features this build of Diffy has. The page asks once at
//! start and hides the controls of a feature that is not built (Q96).

use serde::Serialize;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Features {
    /// GitHub and OneDev review: the Cargo feature `remote`.
    pub remote: bool,
}

pub fn app_features() -> Features {
    Features {
        remote: cfg!(feature = "remote"),
    }
}

#[tauri::command]
pub fn list_app_features() -> Features {
    app_features()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_learns_whether_the_remote_review_is_built() {
        assert_eq!(app_features().remote, cfg!(feature = "remote"));
    }

    #[test]
    fn the_answer_is_one_flag_for_each_feature() {
        let json = serde_json::to_value(app_features()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "remote": cfg!(feature = "remote") })
        );
    }
}
