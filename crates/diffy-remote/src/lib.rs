//! The I/O of the remote providers: an HTTP transport and the OS credential
//! store (ADR 0006). The rules stay in `diffy-providers`, which has no I/O.
//!
//! - [`UreqTransport`] checks an HTTPS certificate against the OS trust store
//!   and has no option to skip the check (Q86). It never follows a redirect,
//!   so a token cannot reach another host.
//! - [`KeyringStore`] keeps a token in the OS credential store under a
//!   [`CredentialKey`]: the instance URL of a OneDev server, or
//!   `github:<user id>` of a GitHub account. A token is never in a log or an
//!   error message.

use diffy_providers::credentials::{CredentialKey, CredentialStore, StoreError};
use diffy_providers::transport::{KEPT_HEADERS, Response, Transport};
use keyring_core::api::CredentialStore as KeyringApi;
use std::sync::Arc;
use std::time::Duration;
use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// The service name of each entry in the credential store.
pub const SERVICE: &str = "diffy";

pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Config::builder()
            .tls_config(tls)
            // A 401 is an answer that the rules read, not an error.
            .http_status_as_error(false)
            // A redirect would send the token to the target of the redirect.
            .max_redirects(0)
            // The proxy comes from the environment, as ureq does by default. A
            // plain `http` instance is clear text on the whole path anyway (ADR 0006).
            .timeout_global(Some(Duration::from_secs(30)))
            // GitHub refuses a request with no User-Agent. The name says
            // nothing about the person or the system.
            .user_agent("diffy")
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

/// The status, the text and the kept headers of an answer. A redirect is an
/// answer too. Only the headers of [`KEPT_HEADERS`] are kept, and a value that
/// is not plain text is dropped: a cookie or another header never leaves here.
fn read(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Response, String> {
    let mut response = response.map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let mut kept = Vec::new();
    for (name, value) in response.headers() {
        if let (true, Ok(value)) = (KEPT_HEADERS.contains(&name.as_str()), value.to_str()) {
            kept.push((name.as_str().to_owned(), value.to_owned()));
        }
    }
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let mut answer = Response::new(status, body);
    for (name, value) in kept {
        answer = answer.with_header(&name, &value);
    }
    Ok(answer)
}

impl Transport for UreqTransport {
    fn get(&self, url: &str, token: &str) -> Result<Response, String> {
        self.get_with_headers(url, token, &[("Accept", "application/json")])
    }

    fn get_with_headers(
        &self,
        url: &str,
        token: &str,
        headers: &[(&str, &str)],
    ) -> Result<Response, String> {
        let mut request = self
            .agent
            .get(url)
            .header("Authorization", format!("Bearer {token}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        read(request.call())
    }

    fn post_json(&self, url: &str, token: &str, body: &str) -> Result<Response, String> {
        self.post_json_with_headers(url, token, body, &[("Accept", "application/json")])
    }

    fn post_json_with_headers(
        &self,
        url: &str,
        token: &str,
        body: &str,
        headers: &[(&str, &str)],
    ) -> Result<Response, String> {
        let mut request = self
            .agent
            .post(url)
            .header("Authorization", format!("Bearer {token}"));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        // The text of a ureq error names the URL and the cause, not the body.
        read(request.content_type("application/json").send(body))
    }

    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Response, String> {
        // No token: the device flow has none yet. The text of a ureq error
        // names the URL and the cause, not the body, so no field value is in it.
        read(
            self.agent
                .post(url)
                .header("Accept", "application/json")
                .send_form(fields.iter().copied()),
        )
    }
}

/// The OS credential store, or any `keyring-core` store (the tests use the
/// mock store). The entry is `(SERVICE, key)`.
pub struct KeyringStore {
    store: Arc<KeyringApi>,
}

impl KeyringStore {
    pub fn with_store(store: Arc<KeyringApi>) -> Self {
        Self { store }
    }

    /// The store of this OS: Secret Service on Linux, Keychain on macOS and
    /// Credential Manager on Windows. An error means that the store is not
    /// available, for example a Linux session with no Secret Service (spec
    /// section 13): the app then says so and keeps no token.
    pub fn native() -> Result<Self, StoreError> {
        native_store().map(|store| Self { store })
    }

    fn entry(&self, key: &CredentialKey) -> Result<keyring_core::Entry, StoreError> {
        keyring_core::Entry::new_in_store(&self.store, SERVICE, key.as_str()).map_err(map_err)
    }
}

/// The text of a `keyring-core` error holds no secret.
fn map_err(e: keyring_core::Error) -> StoreError {
    StoreError::Unavailable(e.to_string())
}

impl CredentialStore for KeyringStore {
    fn save(&self, key: &CredentialKey, token: &str) -> Result<(), StoreError> {
        self.entry(key)?.set_password(token).map_err(map_err)
    }

    fn load(&self, key: &CredentialKey) -> Result<Option<String>, StoreError> {
        match self.entry(key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), StoreError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

#[cfg(target_os = "macos")]
fn native_store() -> Result<Arc<KeyringApi>, StoreError> {
    let store: Arc<KeyringApi> =
        apple_native_keyring_store::keychain::Store::new().map_err(map_err)?;
    Ok(store)
}

#[cfg(target_os = "windows")]
fn native_store() -> Result<Arc<KeyringApi>, StoreError> {
    let store: Arc<KeyringApi> = windows_native_keyring_store::Store::new().map_err(map_err)?;
    Ok(store)
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn native_store() -> Result<Arc<KeyringApi>, StoreError> {
    let store: Arc<KeyringApi> =
        zbus_secret_service_keyring_store::Store::new().map_err(map_err)?;
    Ok(store)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
)))]
fn native_store() -> Result<Arc<KeyringApi>, StoreError> {
    Err(StoreError::Unavailable(
        "this OS has no credential store".into(),
    ))
}
