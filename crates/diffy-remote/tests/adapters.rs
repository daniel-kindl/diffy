//! The adapters against a local HTTP server and the mock credential store.
//! No test needs a network, a display or a Secret Service.

use diffy_providers::credentials::CredentialKey;
use diffy_providers::onedev::{
    Accounts, AddError, CredentialStore, InstanceUrl, Status, StoreError, Transport,
};
use diffy_remote::{KeyringStore, SERVICE, UreqTransport};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

/// A server that answers `replies.len()` requests, one connection each, and
/// records the request head of each. `replies` are raw HTTP responses.
fn serve(replies: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let handle = thread::spawn(move || {
        for reply in replies {
            let (mut s, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            // A POST has a body after the head: read it by its Content-Length.
            let split = head
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map_or(head.len(), |i| i + 4);
            let text = String::from_utf8_lossy(&head[..split]).to_ascii_lowercase();
            let want: usize = text
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            while head.len() < split + want {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&buf[..n]);
            }
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&head).to_string());
            s.write_all(reply.as_bytes()).unwrap();
        }
    });
    (url, seen, handle)
}

fn http(status: &str, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn mock_store() -> KeyringStore {
    KeyringStore::with_store(keyring_core::mock::Store::new().unwrap())
}

#[test]
fn the_transport_sends_the_bearer_token_and_returns_status_and_body() {
    let (url, seen, server) = serve(vec![http("200 OK", "", "\"17.2.4\"")]);
    let r = UreqTransport::new()
        .get(&format!("{url}/~api/server/version"), "tok-123")
        .unwrap();
    server.join().unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "\"17.2.4\""));
    let head = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(
        head.starts_with("get /~api/server/version http/1.1"),
        "{head}"
    );
    assert!(head.contains("authorization: bearer tok-123"), "{head}");
}

#[test]
fn a_401_is_an_answer_not_an_error() {
    let (url, _, server) = serve(vec![http("401 Unauthorized", "", "no")]);
    let r = UreqTransport::new().get(&format!("{url}/x"), "t").unwrap();
    server.join().unwrap();
    assert_eq!((r.status, r.body.as_str()), (401, "no"));
}

#[test]
fn a_redirect_is_not_followed_so_the_token_stays_on_this_host() {
    // The second reply would be the target of the redirect. It must stay unused.
    let (url, seen, server) = serve(vec![http(
        "302 Found",
        "Location: http://127.0.0.1:1/elsewhere\r\n",
        "",
    )]);
    let r = UreqTransport::new().get(&format!("{url}/x"), "t").unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 302);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn an_unreachable_server_is_an_error_without_the_token() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = UreqTransport::new()
        .get(&format!("http://127.0.0.1:{port}/x"), "secret-token-xyz")
        .err()
        .expect("the connection must fail");
    assert!(!e.contains("secret-token-xyz"), "{e}");
}

#[test]
fn the_store_keeps_a_token_under_the_instance_url() {
    let store = mock_store();
    let a = InstanceUrl::parse("https://a.example").unwrap();
    let b = InstanceUrl::parse("https://b.example/od").unwrap();
    assert_eq!(store.load(&a.key()).unwrap(), None);
    store.save(&a.key(), "one").unwrap();
    store.save(&b.key(), "two").unwrap();
    assert_eq!(store.load(&a.key()).unwrap().as_deref(), Some("one"));
    store.save(&a.key(), "three").unwrap();
    assert_eq!(store.load(&a.key()).unwrap().as_deref(), Some("three"));
    assert_eq!(store.load(&b.key()).unwrap().as_deref(), Some("two"));
    store.delete(&a.key()).unwrap();
    assert_eq!(store.load(&a.key()).unwrap(), None);
    store.delete(&a.key()).unwrap();
    assert_eq!(SERVICE, "diffy");
}

#[test]
fn the_store_entry_is_service_and_instance_url() {
    let backing: Arc<keyring_core::api::CredentialStore> =
        keyring_core::mock::Store::new().unwrap();
    let store = KeyringStore::with_store(backing.clone());
    let i = InstanceUrl::parse("https://h.example").unwrap();
    store.save(&i.key(), "tok").unwrap();
    let entry = keyring_core::Entry::new_in_store(&backing, SERVICE, "https://h.example").unwrap();
    assert_eq!(entry.get_password().unwrap(), "tok");
}

#[test]
fn a_store_error_has_no_token() {
    let backing: Arc<keyring_core::api::CredentialStore> =
        keyring_core::mock::Store::new().unwrap();
    let store = KeyringStore::with_store(backing.clone());
    let i = InstanceUrl::parse("https://h.example").unwrap();
    store.save(&i.key(), "old").unwrap();
    let entry = keyring_core::Entry::new_in_store(&backing, SERVICE, "https://h.example").unwrap();
    entry
        .get_credential()
        .unwrap()
        .as_any()
        .downcast_ref::<keyring_core::mock::Cred>()
        .unwrap()
        .set_error(keyring_core::Error::NoStorageAccess("locked".into()));
    match store.save(&i.key(), "secret-token-xyz") {
        Err(StoreError::Unavailable(m)) => assert!(!m.contains("secret-token-xyz"), "{m}"),
        other => panic!("expected an unavailable store, got {other:?}"),
    }
}

#[test]
fn adding_an_account_over_http_stores_the_token_in_the_store() {
    let (url, seen, server) = serve(vec![
        http("200 OK", "", "\"17.2.4\""),
        http(
            "200 OK",
            "Content-Type: application/json\r\n",
            "{\"id\":1,\"name\":\"ada\"}",
        ),
    ]);
    let (transport, store) = (UreqTransport::new(), mock_store());
    let mut accounts = Accounts::default();
    let account = accounts
        .add(&url, "tok-9", true, &transport, &store)
        .unwrap()
        .clone();
    server.join().unwrap();
    assert_eq!(account.user, "ada");
    assert_eq!(account.version, "17.2.4");
    assert_eq!(account.status, Status::SignedIn);
    let key = InstanceUrl::parse(&url).unwrap();
    assert_eq!(store.load(&key.key()).unwrap().as_deref(), Some("tok-9"));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn a_401_from_a_real_request_stores_nothing() {
    let (url, _, server) = serve(vec![http("401 Unauthorized", "", "")]);
    let (transport, store) = (UreqTransport::new(), mock_store());
    let mut accounts = Accounts::default();
    let r = accounts.add(&url, "bad", true, &transport, &store);
    server.join().unwrap();
    assert_eq!(r.unwrap_err(), AddError::Unauthorized);
    assert_eq!(
        store
            .load(&InstanceUrl::parse(&url).unwrap().key())
            .unwrap(),
        None
    );
}

#[test]
fn a_body_that_ends_early_is_an_error_without_the_token() {
    // The head promises 100 bytes and the server closes after 5.
    let reply =
        "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort".to_string();
    let (url, _, server) = serve(vec![reply]);
    let e = UreqTransport::new()
        .get(&format!("{url}/x"), "secret-token-xyz")
        .err()
        .expect("a short body must be an error");
    server.join().unwrap();
    assert!(!e.contains("secret-token-xyz"), "{e}");
}

#[test]
fn a_json_post_sends_the_token_the_type_and_the_exact_body() {
    let (url, seen, server) = serve(vec![http("200 OK", "", "74")]);
    let body = r#"{"content":"a \"quoted\" note\n\n<!-- diffy:f=7 a=a1 -->"}"#;
    let r = UreqTransport::new()
        .post_json(&format!("{url}/~api/code-comments"), "tok-123", body)
        .unwrap();
    server.join().unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "74"));
    let req = seen.lock().unwrap()[0].clone();
    let lower = req.to_ascii_lowercase();
    assert!(
        lower.starts_with("post /~api/code-comments http/1.1"),
        "{req}"
    );
    assert!(lower.contains("authorization: bearer tok-123"), "{req}");
    assert!(lower.contains("content-type: application/json"), "{req}");
    assert!(req.ends_with(body), "the body is sent as it is: {req}");
}

#[test]
fn a_406_on_a_post_is_an_answer_and_a_redirect_is_not_followed() {
    let (url, _, server) = serve(vec![http(
        "406 Not Acceptable",
        "",
        "Comment range must be within a diff hunk",
    )]);
    let r = UreqTransport::new()
        .post_json(&format!("{url}/x"), "t", "{}")
        .unwrap();
    server.join().unwrap();
    assert_eq!(
        (r.status, r.body.as_str()),
        (406, "Comment range must be within a diff hunk")
    );
    // A redirect of a POST would send the token and the body to another host.
    let (url, seen, server) = serve(vec![http(
        "307 Temporary Redirect",
        "Location: http://127.0.0.1:1/x\r\n",
        "",
    )]);
    let r = UreqTransport::new()
        .post_json(&format!("{url}/x"), "t", "{}")
        .unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 307);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_post_to_nowhere_is_an_error_without_the_token_or_the_body() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = UreqTransport::new()
        .post_json(
            &format!("http://127.0.0.1:{port}/x"),
            "secret-token-xyz",
            r#"{"content":"secret-body-abc"}"#,
        )
        .err()
        .expect("the connection must fail");
    assert!(
        !e.contains("secret-token-xyz") && !e.contains("secret-body-abc"),
        "{e}"
    );
}

#[test]
fn a_form_post_sends_no_token_and_asks_for_json() {
    let (url, seen, server) = serve(vec![http("200 OK", "", "{}")]);
    let r = UreqTransport::new()
        .post_form(
            &format!("{url}/login/device/code"),
            &[("client_id", "Ov23-test"), ("scope", "repo")],
        )
        .unwrap();
    server.join().unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, "{}"));
    let req = seen.lock().unwrap()[0].clone();
    let lower = req.to_ascii_lowercase();
    assert!(
        lower.starts_with("post /login/device/code http/1.1"),
        "{req}"
    );
    assert!(!lower.contains("authorization:"), "{req}");
    assert!(lower.contains("accept: application/json"), "{req}");
    assert!(
        lower.contains("content-type: application/x-www-form-urlencoded"),
        "{req}"
    );
    assert!(lower.contains("user-agent: diffy\r\n"), "{req}");
    assert!(req.ends_with("client_id=Ov23-test&scope=repo"), "{req}");
}

#[test]
fn a_form_post_redirect_is_not_followed() {
    let (url, seen, server) = serve(vec![http(
        "307 Temporary Redirect",
        "Location: http://127.0.0.1:1/x\r\n",
        "",
    )]);
    let r = UreqTransport::new()
        .post_form(&format!("{url}/x"), &[("device_code", "dc")])
        .unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 307);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_form_post_to_nowhere_is_an_error_without_the_fields() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = UreqTransport::new()
        .post_form(
            &format!("http://127.0.0.1:{port}/x"),
            &[("device_code", "secret-device-code")],
        )
        .err()
        .expect("the connection must fail");
    assert!(!e.contains("secret-device-code"), "{e}");
}

#[test]
fn a_get_with_headers_sends_them_with_the_token() {
    let (url, seen, server) = serve(vec![http("200 OK", "", "{}")]);
    let r = UreqTransport::new()
        .get_with_headers(
            &format!("{url}/user"),
            "tok-123",
            &diffy_providers::github_auth::api_headers(),
        )
        .unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 200);
    let lower = seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(lower.contains("authorization: bearer tok-123"), "{lower}");
    assert!(
        lower.contains("accept: application/vnd.github+json"),
        "{lower}"
    );
    assert!(
        !lower.contains("accept: application/json"),
        "one accept: {lower}"
    );
    assert!(
        lower.contains("x-github-api-version: 2022-11-28"),
        "{lower}"
    );
    assert!(lower.contains("user-agent: diffy\r\n"), "{lower}");
}

#[test]
fn a_github_key_and_an_instance_url_are_separate_entries() {
    let backing: Arc<keyring_core::api::CredentialStore> =
        keyring_core::mock::Store::new().unwrap();
    let store = KeyringStore::with_store(backing.clone());
    let github = CredentialKey::github(583231);
    let onedev = InstanceUrl::parse("https://h.example").unwrap().key();
    store.save(&github, "gh-token").unwrap();
    store.save(&onedev, "od-token").unwrap();
    assert_eq!(store.load(&github).unwrap().as_deref(), Some("gh-token"));
    assert_eq!(store.load(&onedev).unwrap().as_deref(), Some("od-token"));
    // The entry names stay readable for a person who looks in the OS store.
    let entry = keyring_core::Entry::new_in_store(&backing, SERVICE, "github:583231").unwrap();
    assert_eq!(entry.get_password().unwrap(), "gh-token");
    store.delete(&github).unwrap();
    assert_eq!(store.load(&github).unwrap(), None);
    assert_eq!(store.load(&onedev).unwrap().as_deref(), Some("od-token"));
}

#[test]
fn a_github_list_over_http_sends_the_api_headers_and_reads_the_page() {
    use diffy_providers::github_auth::{Endpoints, api_headers};
    use diffy_providers::github_pulls::{
        ListState, Repository, check_status, list_url, pull_requests_from_json,
    };
    let page = include_str!("../../diffy-providers/tests/fixtures/github/list-page.json");
    let (url, seen, server) = serve(vec![
        http("200 OK", "Content-Type: application/json\r\n", page),
        http(
            "301 Moved Permanently",
            "Location: http://127.0.0.1:1/repositories/1/pulls\r\n",
            r#"{"message":"Moved Permanently"}"#,
        ),
    ]);
    let endpoints = Endpoints::at(&url, &format!("{url}/api"));
    let repository = Repository::parse("Octo-Org/App").unwrap();
    let list = list_url(&endpoints, &repository, ListState::Open, 0).unwrap();
    let t = UreqTransport::new();
    let r = t.get_with_headers(&list, "tok-gh", &api_headers()).unwrap();
    assert_eq!(check_status(r.status, &r.body), Ok(()));
    let prs = pull_requests_from_json(&r.body, &repository).unwrap();
    assert_eq!(
        prs.iter().map(|p| p.reference.number).collect::<Vec<_>>(),
        [12, 9]
    );
    // A moved repository answers 301: the redirect is not followed.
    let r = t.get_with_headers(&list, "tok-gh", &api_headers()).unwrap();
    server.join().unwrap();
    assert_eq!(
        check_status(r.status, &r.body),
        Err(diffy_providers::github_pulls::CallError::Moved)
    );
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "the redirect target got nothing");
    let head = seen[0].to_ascii_lowercase();
    assert!(
        head.starts_with(
            "get /api/repos/octo-org/app/pulls?state=open&sort=created&direction=desc&per_page=100&page=1 http/1.1"
        ),
        "{head}"
    );
    assert!(head.contains("authorization: bearer tok-gh"), "{head}");
    assert!(
        head.contains("accept: application/vnd.github+json"),
        "{head}"
    );
    assert!(head.contains("x-github-api-version: 2022-11-28"), "{head}");
}

#[test]
fn a_graphql_post_sends_the_token_json_and_github_headers() {
    use diffy_providers::github_auth::{Endpoints, api_headers};
    let (url, seen, server) = serve(vec![http("200 OK", "", r#"{"data":{}}"#)]);
    let endpoints = Endpoints::at(&url, &format!("{url}/api"));
    let body = r#"{"query":"query { viewer { login } }","variables":{"owner":"o"}}"#;
    let r = UreqTransport::new()
        .post_json_with_headers(&endpoints.graphql_url(), "tok-gh", body, &api_headers())
        .unwrap();
    server.join().unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, r#"{"data":{}}"#));
    let req = seen.lock().unwrap()[0].clone();
    let lower = req.to_ascii_lowercase();
    assert!(lower.starts_with("post /api/graphql http/1.1"), "{req}");
    assert!(lower.contains("authorization: bearer tok-gh"), "{req}");
    assert!(lower.contains("content-type: application/json"), "{req}");
    assert!(
        lower.contains("accept: application/vnd.github+json"),
        "{req}"
    );
    assert!(
        !lower.contains("accept: application/json"),
        "one accept: {req}"
    );
    assert!(lower.contains("x-github-api-version: 2022-11-28"), "{req}");
    assert!(req.ends_with(body), "the body is sent as it is: {req}");
}

#[test]
fn a_post_redirect_is_not_followed() {
    let (url, seen, server) = serve(vec![http(
        "307 Temporary Redirect",
        "Location: http://127.0.0.1:1/graphql\r\n",
        "",
    )]);
    let r = UreqTransport::new()
        .post_json_with_headers(&format!("{url}/graphql"), "t", "{}", &[("Accept", "x")])
        .unwrap();
    server.join().unwrap();
    assert_eq!(r.status, 307);
    assert_eq!(seen.lock().unwrap().len(), 1, "the target got nothing");
    // A failed connection names neither the token nor the body.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let e = UreqTransport::new()
        .post_json_with_headers(
            &format!("http://127.0.0.1:{port}/graphql"),
            "secret-token-xyz",
            r#"{"query":"secret-body-abc"}"#,
            &[],
        )
        .err()
        .expect("the connection must fail");
    assert!(
        !e.contains("secret-token-xyz") && !e.contains("secret-body-abc"),
        "{e}"
    );
}

#[test]
fn a_review_post_sends_the_token_and_github_headers_and_follows_no_redirect() {
    use diffy_providers::github_auth::{Endpoints, api_headers};
    use diffy_providers::github_pulls::Repository;
    use diffy_providers::github_review::create_url;
    let created = r#"{"id":80,"state":"COMMENTED"}"#;
    let (url, seen, server) = serve(vec![
        http("200 OK", "", created),
        http(
            "307 Temporary Redirect",
            "Location: http://127.0.0.1:1/elsewhere\r\n",
            "",
        ),
    ]);
    let endpoints = Endpoints::at(&url, &format!("{url}/api/"));
    let repo = Repository::parse("o/r").unwrap();
    let target = create_url(&endpoints, &repo, 5).unwrap();
    let body = r#"{"commit_id":"abc","event":"COMMENT","body":"Review from Diffy: 1 finding.","comments":[]}"#;
    let t = UreqTransport::new();
    let r = t
        .post_json_with_headers(&target, "tok-review", body, &api_headers())
        .unwrap();
    assert_eq!((r.status, r.body.as_str()), (200, created));
    // A redirect of the create call is an answer: the body does not go on.
    let r = t
        .post_json_with_headers(&target, "tok-review", body, &api_headers())
        .unwrap();
    assert_eq!(r.status, 307);
    server.join().unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "the redirect target got nothing");
    let lower = seen[0].to_ascii_lowercase();
    assert!(
        lower.starts_with("post /api/repos/o/r/pulls/5/reviews http/1.1"),
        "{lower}"
    );
    assert!(
        lower.contains("authorization: bearer tok-review"),
        "{lower}"
    );
    assert!(
        lower.contains("accept: application/vnd.github+json"),
        "{lower}"
    );
    assert!(
        lower.contains("x-github-api-version: 2022-11-28"),
        "{lower}"
    );
    assert!(seen[0].ends_with(body), "{}", seen[0]);
}

#[test]
fn only_the_allowed_headers_are_kept() {
    let extra = "Link: <https://api.github.com/x?page=2>; rel=\"next\"\r\n\
                 ETag: \"abc\"\r\n\
                 Retry-After: 30\r\n\
                 X-RateLimit-Limit: 5000\r\n\
                 X-RateLimit-Remaining: 0\r\n\
                 X-RateLimit-Reset: 1700000000\r\n\
                 X-RateLimit-Resource: core\r\n\
                 X-RateLimit-Used: 5000\r\n\
                 X-GitHub-SSO: required; url=https://github.com/orgs/o/sso?authorization_request=1\r\n\
                 Set-Cookie: session=secret\r\n\
                 X-OAuth-Scopes: repo\r\n";
    let (url, _, server) = serve(vec![http("403 Forbidden", extra, "{}")]);
    let r = UreqTransport::new().get(&format!("{url}/x"), "t").unwrap();
    server.join().unwrap();
    let mut names: Vec<String> = r.headers.iter().map(|(n, _)| n.clone()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "link",
            "retry-after",
            "x-github-sso",
            "x-ratelimit-limit",
            "x-ratelimit-remaining",
            "x-ratelimit-reset",
            "x-ratelimit-resource",
            "x-ratelimit-used",
        ]
    );
    assert_eq!(r.header("retry-after"), Some("30"));
    assert_eq!(r.header("set-cookie"), None, "a cookie is never kept");
    // Diffy does not use ETag (no cache on the safety path), so it is not kept.
    assert_eq!(r.header("etag"), None);
}

#[test]
fn a_header_name_matches_without_regard_to_case() {
    let (url, _, server) = serve(vec![http("200 OK", "x-RateLimit-REMAINING: 7\r\n", "[]")]);
    let r = UreqTransport::new().get(&format!("{url}/x"), "t").unwrap();
    server.join().unwrap();
    assert_eq!(r.header("X-RATELIMIT-remaining"), Some("7"));
    assert_eq!(r.header("x-ratelimit-remaining"), Some("7"));
}
