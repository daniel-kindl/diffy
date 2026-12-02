//! OneDev instances and tokens (O-01, Q86).
//!
//! This module holds the rules only. The network and the OS credential store
//! sit behind the [`Transport`] and [`CredentialStore`] traits, so the rules
//! are tested without either. A token is only passed to the store and the
//! transport. It is never in an [`Account`], in a `Debug` output or in an
//! error. The response formats of the two calls are assumptions until O-06
//! runs against a real server.

use serde::Deserialize;
use std::collections::BTreeMap;

/// A normalised instance URL. One account belongs to one URL.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstanceUrl(String);

#[derive(Debug, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    /// Only `http` and `https` are allowed.
    Scheme,
    NoHost,
    /// A user name, a password, a query or a fragment in the URL.
    Extra,
}

impl InstanceUrl {
    pub fn parse(input: &str) -> Result<Self, UrlError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(UrlError::Empty);
        }
        let (scheme, rest) = input.split_once("://").ok_or(UrlError::Scheme)?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(UrlError::Scheme);
        }
        if rest.contains(['?', '#']) {
            return Err(UrlError::Extra);
        }
        let (host, path) = match rest.find('/') {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        if host.contains('@') {
            return Err(UrlError::Extra);
        }
        if host.is_empty() {
            return Err(UrlError::NoHost);
        }
        let path = path.trim_end_matches('/');
        Ok(Self(format!(
            "{scheme}://{}{path}",
            host.to_ascii_lowercase()
        )))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Plain `http` works only after an explicit warning (Q86).
    pub fn is_plain_http(&self) -> bool {
        self.0.starts_with("http://")
    }

    fn api(&self, path: &str) -> String {
        format!("{}/~api/{path}", self.0)
    }
}

pub struct Response {
    pub status: u16,
    pub body: String,
}

/// An HTTP GET with the token. HTTPS checks the certificate against the OS
/// trust store, and an implementation has no option to skip the check.
pub trait Transport {
    fn get(&self, url: &str, token: &str) -> Result<Response, String>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The credential store is not available (spec section 13).
    Unavailable(String),
}

/// The OS credential store. The key is the instance URL.
pub trait CredentialStore {
    fn save(&self, instance: &InstanceUrl, token: &str) -> Result<(), StoreError>;
    fn load(&self, instance: &InstanceUrl) -> Result<Option<String>, StoreError>;
    fn delete(&self, instance: &InstanceUrl) -> Result<(), StoreError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedIn,
    /// The server answered 401. The token stays stored until it is replaced.
    SignedOut,
}

/// What the dialog shows. It has no token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub instance: InstanceUrl,
    pub version: String,
    pub user: String,
    pub status: Status,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddError {
    Url(UrlError),
    /// The URL is plain `http` and the person did not accept the warning.
    PlainHttpNotAccepted,
    /// The server rejected the token (401). Nothing is stored.
    Unauthorized,
    /// The server answered with another status.
    Server(u16),
    /// The answer is not what OneDev sends, or the network failed.
    Unavailable(String),
    Store(StoreError),
}

#[derive(Deserialize)]
struct Me {
    name: String,
}

#[derive(Default)]
pub struct Accounts {
    list: BTreeMap<InstanceUrl, Account>,
}

impl Accounts {
    pub fn list(&self) -> Vec<&Account> {
        self.list.values().collect()
    }

    /// Check the token with the version call and the user call, then store it.
    /// A second add for the same URL replaces the account (Q86).
    pub fn add(
        &mut self,
        url: &str,
        token: &str,
        accept_plain_http: bool,
        transport: &dyn Transport,
        store: &dyn CredentialStore,
    ) -> Result<&Account, AddError> {
        let instance = InstanceUrl::parse(url).map_err(AddError::Url)?;
        if instance.is_plain_http() && !accept_plain_http {
            return Err(AddError::PlainHttpNotAccepted);
        }
        let version = call(transport, &instance.api("server/version"), token)?;
        let me = call(transport, &instance.api("users/me"), token)?;
        let me: Me = serde_json::from_str(&me.body)
            .map_err(|_| AddError::Unavailable("the user answer is not JSON".into()))?;
        store.save(&instance, token).map_err(AddError::Store)?;
        let account = Account {
            instance: instance.clone(),
            version: version.body.trim().trim_matches('"').to_string(),
            user: me.name,
            status: Status::SignedIn,
        };
        self.list.insert(instance.clone(), account);
        Ok(&self.list[&instance])
    }

    /// Any later call that gets a 401 reports it here. The instance is then
    /// signed out, not removed.
    pub fn mark_unauthorized(&mut self, instance: &InstanceUrl) {
        if let Some(a) = self.list.get_mut(instance) {
            a.status = Status::SignedOut;
        }
    }

    pub fn remove(
        &mut self,
        instance: &InstanceUrl,
        store: &dyn CredentialStore,
    ) -> Result<(), StoreError> {
        store.delete(instance)?;
        self.list.remove(instance);
        Ok(())
    }
}

fn call(t: &dyn Transport, url: &str, token: &str) -> Result<Response, AddError> {
    let r = t.get(url, token).map_err(AddError::Unavailable)?;
    match r.status {
        200 => Ok(r),
        401 => Err(AddError::Unauthorized),
        s => Err(AddError::Server(s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        version_status: u16,
        me_status: u16,
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn ok() -> Self {
            Self {
                version_status: 200,
                me_status: 200,
                ..Default::default()
            }
        }
    }

    impl Transport for Fake {
        fn get(&self, url: &str, token: &str) -> Result<Response, String> {
            self.calls.borrow_mut().push(format!("{url} {token}"));
            if url.ends_with("/server/version") {
                Ok(Response {
                    status: self.version_status,
                    body: "\"11.0.0\"\n".into(),
                })
            } else {
                Ok(Response {
                    status: self.me_status,
                    body: r#"{"id":1,"name":"ada"}"#.into(),
                })
            }
        }
    }

    #[derive(Default)]
    struct Mem {
        map: RefCell<BTreeMap<InstanceUrl, String>>,
        broken: bool,
    }

    impl CredentialStore for Mem {
        fn save(&self, i: &InstanceUrl, t: &str) -> Result<(), StoreError> {
            if self.broken {
                return Err(StoreError::Unavailable("no keyring".into()));
            }
            self.map.borrow_mut().insert(i.clone(), t.into());
            Ok(())
        }
        fn load(&self, i: &InstanceUrl) -> Result<Option<String>, StoreError> {
            Ok(self.map.borrow().get(i).cloned())
        }
        fn delete(&self, i: &InstanceUrl) -> Result<(), StoreError> {
            self.map.borrow_mut().remove(i);
            Ok(())
        }
    }

    #[test]
    fn a_url_is_normalised() {
        let u = InstanceUrl::parse("  HTTPS://Code.Example.com/od/ ").unwrap();
        assert_eq!(u.as_str(), "https://code.example.com/od");
        assert!(!u.is_plain_http());
        assert!(InstanceUrl::parse("http://h").unwrap().is_plain_http());
    }

    #[test]
    fn a_bad_url_is_refused() {
        let e = |s| InstanceUrl::parse(s).unwrap_err();
        assert_eq!(e(" "), UrlError::Empty);
        assert_eq!(e("ftp://h"), UrlError::Scheme);
        assert_eq!(e("h.example.com"), UrlError::Scheme);
        assert_eq!(e("https:///x"), UrlError::NoHost);
        assert_eq!(e("https://u:p@h"), UrlError::Extra);
        assert_eq!(e("https://h/?a=1"), UrlError::Extra);
        assert_eq!(e("https://h/#f"), UrlError::Extra);
    }

    #[test]
    fn add_checks_both_calls_and_stores_the_token_only_in_the_store() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        let a = accounts
            .add("https://h.example/", "tok", false, &t, &s)
            .unwrap();
        assert_eq!((a.version.as_str(), a.user.as_str()), ("11.0.0", "ada"));
        assert_eq!(a.status, Status::SignedIn);
        assert!(!format!("{a:?}").contains("tok"));
        assert_eq!(
            t.calls.borrow().as_slice(),
            [
                "https://h.example/~api/server/version tok",
                "https://h.example/~api/users/me tok"
            ]
        );
        let key = InstanceUrl::parse("https://h.example").unwrap();
        assert_eq!(s.load(&key).unwrap().as_deref(), Some("tok"));
    }

    #[test]
    fn plain_http_needs_the_warning_accepted() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        let r = accounts.add("http://h", "tok", false, &t, &s);
        assert_eq!(r.unwrap_err(), AddError::PlainHttpNotAccepted);
        assert!(t.calls.borrow().is_empty(), "no request before the OK");
        assert!(accounts.add("http://h", "tok", true, &t, &s).is_ok());
    }

    #[test]
    fn a_401_stores_nothing_and_adds_nothing() {
        let t = Fake {
            me_status: 401,
            version_status: 200,
            ..Default::default()
        };
        let (s, mut accounts) = (Mem::default(), Accounts::default());
        let r = accounts.add("https://h", "bad", false, &t, &s);
        assert_eq!(r.unwrap_err(), AddError::Unauthorized);
        assert!(s.map.borrow().is_empty() && accounts.list().is_empty());
    }

    #[test]
    fn another_status_and_an_unavailable_store_are_errors() {
        let t = Fake {
            version_status: 500,
            ..Default::default()
        };
        let mut accounts = Accounts::default();
        let r = accounts.add("https://h", "t", false, &t, &Mem::default());
        assert_eq!(r.unwrap_err(), AddError::Server(500));
        let broken = Mem {
            broken: true,
            ..Default::default()
        };
        let r = accounts.add("https://h", "t", false, &Fake::ok(), &broken);
        assert!(matches!(r.unwrap_err(), AddError::Store(_)));
        assert!(accounts.list().is_empty());
    }

    #[test]
    fn one_account_for_each_url_and_any_number_of_instances() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        accounts.add("https://a", "1", false, &t, &s).unwrap();
        accounts.add("https://A/", "2", false, &t, &s).unwrap();
        accounts.add("https://b", "3", false, &t, &s).unwrap();
        assert_eq!(accounts.list().len(), 2);
        let a = InstanceUrl::parse("https://a").unwrap();
        assert_eq!(s.load(&a).unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn a_401_later_signs_the_instance_out_and_remove_deletes_the_token() {
        let (t, s) = (Fake::ok(), Mem::default());
        let mut accounts = Accounts::default();
        accounts.add("https://a", "1", false, &t, &s).unwrap();
        let a = InstanceUrl::parse("https://a").unwrap();
        accounts.mark_unauthorized(&a);
        assert_eq!(accounts.list()[0].status, Status::SignedOut);
        accounts.remove(&a, &s).unwrap();
        assert!(accounts.list().is_empty() && s.load(&a).unwrap().is_none());
    }
}
