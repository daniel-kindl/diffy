# ADR 0006: Remote providers use ureq for HTTP and keyring-core for tokens

Status: Superseded by ADR 0007
Affects: crates/diffy-remote

The owner answered the question which HTTP client and credential-store crates to add on 2026-12-02 with the words "go with your recommendations". The record is on [issue 147](https://github.com/daniel-kindl/diffy/issues/147#issuecomment-7353378099). It names `ureq` 3 and `keyring` 4. The agent then chose `keyring-core` with the store crates in place of `keyring` 4 (see Decision). That refinement is not yet confirmed by the owner, so the Status stays Proposed. It becomes Accepted when the owner confirms it on the issue.

## Context

The OneDev and GitHub providers need an HTTP client and the OS credential store (specification section 13, map decisions Q32 and Q86). HTTPS must check the certificate against the OS trust store. There is no option to skip the check. A token must never be in SQLite, a log or an error message. The rules are in `diffy-providers`, which has no I/O. The adapters need a place with the dependencies.

The workspace had no TLS stack. Tauri brings `reqwest` with no TLS feature.

## Options considered

- HTTP client `ureq` 3: blocking, small, and `rustls-platform-verifier` is a feature. It checks the certificate against the OS trust store. It has no async runtime.
- HTTP client `reqwest`: async, and larger. A TLS feature is also needed. It needs a runtime in the crate that has no runtime today.
- Credential store `keyring` 4 (`v1` mode): one call to the OS store. The OS store is set on the first use, with no way to give it a mock. A test on a runner with no Secret Service fails.
- Credential store `keyring-core` 1 with the store crates of each OS: the crate `keyring` itself advises this for an application. The store is a value, so a test gives it the mock store.

## Decision

- `diffy-remote` is the only crate with these dependencies. It implements the `Transport` and `CredentialStore` traits of `diffy-providers`.
- HTTP: `ureq` 3 with the `platform-verifier` feature and `rustls` with the `ring` provider. The code selects the OS trust store. The `rustls` feature of ureq is not used. It compiles the bundled web roots. Their license, CDLA-Permissive-2.0, is new to the dependency graph. The transport follows no redirect, so a token does not leave its host.
- Tokens: `keyring-core` 1 with `zbus-secret-service-keyring-store` on Linux, `apple-native-keyring-store` on macOS and `windows-native-keyring-store` on Windows. The entry is the service `diffy` and a key. The key of a OneDev server is its instance URL. The key of a GitHub account is `github:<user ID>`, with the numeric user ID (issue 142). An instance URL starts with `https://` or `http://`, so the two kinds of keys cannot be the same. This differs from the owner record on issue 147, which named `keyring` 4. `keyring` 4 is a wrapper of these crates, so the licenses and the stores are the same.

## Consequences

- A request through a proxy from the environment (`HTTP_PROXY`) is allowed. For `https` the proxy only tunnels the connection. For plain `http` the token is in clear text on the whole path, as the warning for a plain `http` instance says (Q86).
- All new packages have a license that ADR 0001 allows: MIT, Apache-2.0, ISC, BSD-3-Clause and `Apache-2.0 AND ISC` (ring). `webpki-root-certs` (CDLA-Permissive-2.0) is in the lock file, but only as a dependency for the `wasm32` target of `rustls-platform-verifier`. No Diffy target compiles it. A license check must use the build targets, or allow the license for that crate only.
- Code that needs a token in a test uses `keyring_core::mock`. No test needs a Secret Service, a network or a display.
- A Linux session with no Secret Service gives `StoreError::Unavailable`. The app must say so and keep no token (specification section 13).
- Not tested here: the certificate check itself, on a real HTTPS server, and the real OS stores. O-06 and the owner's hosts cover them.
