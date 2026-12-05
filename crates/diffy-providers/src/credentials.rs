//! The OS credential store behind a trait, and the key of each entry.
//!
//! A OneDev token is kept under its instance URL, as before. A GitHub token is
//! kept under `github:<user id>`. An instance URL starts with `https://` or
//! `http://`, so the two kinds of keys never meet.

/// The name of one entry in the credential store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CredentialKey(String);

impl CredentialKey {
    /// The key of a GitHub account. The numeric user ID stays the same when
    /// the person changes the login name.
    pub fn github(user_id: u64) -> Self {
        Self(format!("github:{user_id}"))
    }

    /// The key of a OneDev instance: its normalised URL.
    pub(crate) fn instance(url: &str) -> Self {
        Self(url.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The credential store is not available (spec section 13).
    Unavailable(String),
}

/// The OS credential store. An implementation never puts a token in an error.
pub trait CredentialStore {
    fn save(&self, key: &CredentialKey, token: &str) -> Result<(), StoreError>;
    fn load(&self, key: &CredentialKey) -> Result<Option<String>, StoreError>;
    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_key_names_the_user_id() {
        assert_eq!(CredentialKey::github(583231).as_str(), "github:583231");
        assert_ne!(
            CredentialKey::github(1),
            CredentialKey::instance("https://github.com")
        );
    }
}
