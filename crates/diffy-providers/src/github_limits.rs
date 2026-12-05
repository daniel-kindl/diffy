//! The rate limits and the permission errors of a GitHub answer (G-05).
//!
//! These are the rules only: they read the status, the kept headers and the
//! body of an answer, and send nothing. The rules come from the GitHub docs,
//! API version 2022-11-28:
//!
//! - Rate limits:
//!   <https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api>.
//!   A primary limit is a 403 or 429 with `x-ratelimit-remaining: 0`: do not
//!   send again before `x-ratelimit-reset` (UTC epoch seconds). A secondary
//!   limit with `retry-after` waits that many seconds; without it, at least
//!   one minute.
//! - Single sign-on:
//!   <https://docs.github.com/en/rest/authentication/authenticating-to-the-rest-api>.
//!   A 403 with an `X-GitHub-SSO` header: the organization needs the token to
//!   be authorized for single sign-on. Diffy does not show the URL of the
//!   header: the person opens the token settings on GitHub.
//!
//! Diffy never sends again by itself after a limit. It only says when the
//! person can try again.

use crate::github_pulls::{CallError, check_status};
use crate::transport::Response;

/// The wait of a secondary limit that gives no `retry-after`, in seconds.
pub const SECONDARY_WAIT: u64 = 60;
/// The longest wait that Diffy keeps, in seconds: a bad header cannot block
/// an account for longer than a day.
pub const MAX_WAIT: u64 = 24 * 60 * 60;

fn number(r: &Response, name: &str) -> Option<u64> {
    r.header(name)?.trim().parse().ok()
}

fn names_a_rate_limit(body: &str) -> bool {
    body.to_ascii_lowercase().contains("rate limit")
}

/// The UTC epoch second until which the account must send nothing, or
/// `None` when the answer sets no limit. `now` is the UTC epoch second now.
///
/// - `x-ratelimit-remaining: 0` waits until `x-ratelimit-reset`, also on a
///   200: the next request would be refused.
/// - A 403 or 429 with `retry-after` waits that many seconds.
/// - A 403 or 429 about a rate limit with neither waits [`SECONDARY_WAIT`].
///
/// When two rules apply, the later time wins. No wait is longer than
/// [`MAX_WAIT`].
pub fn limit_until(r: &Response, now: u64) -> Option<u64> {
    let refused = r.status == 403 || r.status == 429;
    let mut waits: Vec<u64> = Vec::new();
    if number(r, "x-ratelimit-remaining") == Some(0) {
        match number(r, "x-ratelimit-reset") {
            Some(reset) => waits.push(reset.max(now)),
            None if refused => waits.push(now + SECONDARY_WAIT),
            None => {}
        }
    }
    if refused && let Some(secs) = number(r, "retry-after") {
        waits.push(now.saturating_add(secs));
    }
    if waits.is_empty() && (r.status == 429 || (r.status == 403 && names_a_rate_limit(&r.body))) {
        waits.push(now + SECONDARY_WAIT);
    }
    let until = waits.into_iter().max();
    until.map(|u| u.min(now + MAX_WAIT))
}

/// Read the status of an answer with its headers. 200 is `Ok`.
///
/// - A 403 with an `X-GitHub-SSO` header is [`CallError::SingleSignOn`].
/// - A 403 or 429 that sets a limit (see [`limit_until`]) is
///   [`CallError::RateLimited`].
/// - Anything else is read as [`check_status`] reads it.
pub fn check_answer(r: &Response) -> Result<(), CallError> {
    if r.status == 403 && r.header("x-github-sso").is_some() {
        return Err(CallError::SingleSignOn);
    }
    if (r.status == 403 || r.status == 429) && limit_until(r, 0).is_some() {
        return Err(CallError::RateLimited);
    }
    check_status(r.status, &r.body)
}

/// The wait until `until`, in words: "in 1 minute", "in N minutes". A part
/// of a minute counts as a whole minute.
pub fn wait_words(until: u64, now: u64) -> String {
    let minutes = until.saturating_sub(now).div_ceil(60).max(1);
    if minutes == 1 {
        "in 1 minute".to_owned()
    } else {
        format!("in {minutes} minutes")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde::Deserialize;

    /// A fixture with its answer: `{provenance, status, headers, body}`.
    #[derive(Deserialize)]
    struct Envelope {
        provenance: String,
        status: u16,
        headers: std::collections::BTreeMap<String, String>,
        body: serde_json::Value,
    }

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/github");

    /// The answer of a fixture with headers.
    pub(crate) fn answer(name: &str) -> Response {
        let text = std::fs::read_to_string(format!("{DIR}/{name}")).unwrap();
        let e: Envelope = serde_json::from_str(&text).unwrap();
        let body = match e.body {
            serde_json::Value::String(s) => s,
            other => other.to_string(),
        };
        e.headers
            .iter()
            .fold(Response::new(e.status, body), |r, (n, v)| {
                r.with_header(n, v)
            })
    }

    const NOW: u64 = 1_767_225_000;

    #[test]
    fn remaining_zero_waits_until_reset() {
        let r = answer("limit-primary-403.json");
        assert_eq!(limit_until(&r, NOW), Some(1_767_225_600));
        assert_eq!(check_answer(&r), Err(CallError::RateLimited));
        // A 200 with nothing left: the next request would be refused.
        let ok = Response::new(200, "[]")
            .with_header("x-ratelimit-remaining", "0")
            .with_header("x-ratelimit-reset", "1767225100");
        assert_eq!(limit_until(&ok, NOW), Some(1_767_225_100));
        assert_eq!(check_answer(&ok), Ok(()));
        // A reset in the past does not wait in the past.
        let old = Response::new(403, "{}")
            .with_header("x-ratelimit-remaining", "0")
            .with_header("x-ratelimit-reset", "5");
        assert_eq!(limit_until(&old, NOW), Some(NOW));
    }

    #[test]
    fn retry_after_waits_those_seconds() {
        let r = answer("limit-secondary-retry-after-429.json");
        assert_eq!(limit_until(&r, NOW), Some(NOW + 30));
        assert_eq!(check_answer(&r), Err(CallError::RateLimited));
        // A retry-after on a 200 is not a limit.
        let ok = Response::new(200, "[]").with_header("retry-after", "30");
        assert_eq!(limit_until(&ok, NOW), None);
    }

    #[test]
    fn a_secondary_limit_without_retry_after_waits_one_minute() {
        let r = answer("limit-secondary-403.json");
        assert_eq!(limit_until(&r, NOW), Some(NOW + 60));
        assert_eq!(check_answer(&r), Err(CallError::RateLimited));
        assert_eq!(limit_until(&Response::new(429, "{}"), NOW), Some(NOW + 60));
    }

    #[test]
    fn the_later_wait_wins_and_no_wait_is_longer_than_a_day() {
        let r = Response::new(429, "{}")
            .with_header("retry-after", "900")
            .with_header("x-ratelimit-remaining", "0")
            .with_header("x-ratelimit-reset", &(NOW + 100).to_string());
        assert_eq!(limit_until(&r, NOW), Some(NOW + 900));
        let huge = Response::new(429, "{}").with_header("retry-after", "99999999");
        assert_eq!(limit_until(&huge, NOW), Some(NOW + MAX_WAIT));
        // Remaining zero with no reset on a refusal waits one minute.
        let no_reset = Response::new(403, "{}").with_header("x-ratelimit-remaining", "0");
        assert_eq!(limit_until(&no_reset, NOW), Some(NOW + 60));
        // A header that is not a number is no header.
        let bad = Response::new(200, "[]")
            .with_header("x-ratelimit-remaining", "zero")
            .with_header("x-ratelimit-reset", "soon");
        assert_eq!(limit_until(&bad, NOW), None);
        let bad_zero = Response::new(200, "[]").with_header("x-ratelimit-remaining", "0");
        assert_eq!(limit_until(&bad_zero, NOW), None);
    }

    #[test]
    fn a_403_without_limit_signals_is_a_permission_error() {
        let r = answer("forbidden-403.json");
        assert_eq!(limit_until(&r, NOW), None);
        assert_eq!(
            check_answer(&r),
            Err(CallError::Forbidden(Some(
                "Resource not accessible by personal access token".into()
            )))
        );
    }

    #[test]
    fn an_sso_header_asks_for_single_sign_on() {
        let r = answer("forbidden-sso-403.json");
        assert_eq!(check_answer(&r), Err(CallError::SingleSignOn));
        // On a 200 the header lists hidden organizations: not an error.
        let partial = Response::new(200, "[]")
            .with_header("x-github-sso", "partial-results; organizations=21955855");
        assert_eq!(check_answer(&partial), Ok(()));
    }

    #[test]
    fn a_404_says_the_account_may_not_see_it() {
        let r = Response::new(404, include_str!("../tests/fixtures/github/not-found.json"));
        assert_eq!(check_answer(&r), Err(CallError::NotFound));
        assert_eq!(
            check_answer(&Response::new(401, "{}")),
            Err(CallError::Unauthorized)
        );
        let r = answer("server-error-502.json");
        assert_eq!(check_answer(&r), Err(CallError::Status(502)));
    }

    #[test]
    fn the_wait_is_said_in_whole_minutes() {
        assert_eq!(wait_words(NOW + 1, NOW), "in 1 minute");
        assert_eq!(wait_words(NOW, NOW), "in 1 minute");
        assert_eq!(wait_words(NOW + 61, NOW), "in 2 minutes");
        assert_eq!(wait_words(NOW + 600, NOW), "in 10 minutes");
    }

    /// Text that looks like a GitHub token or an authorization header.
    pub(crate) fn token_like(text: &str) -> bool {
        let lower = text.to_ascii_lowercase();
        [
            "ghp_",
            "gho_",
            "ghu_",
            "ghs_",
            "ghr_",
            "github_pat_",
            "bearer ",
        ]
        .iter()
        .any(|p| lower.contains(p))
            || lower.contains("\"authorization\"")
            || lower.contains("authorization:")
    }

    #[test]
    fn every_fixture_names_its_provenance_and_has_no_token() {
        let readme = std::fs::read_to_string(format!("{DIR}/README.md")).unwrap();
        let mut seen = 0;
        for entry in std::fs::read_dir(DIR).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".json") {
                continue;
            }
            seen += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!token_like(&text), "{name} has token-like text");
            match serde_json::from_str::<Envelope>(&text) {
                // A fixture with headers names its source in the file.
                Ok(e) => {
                    let written = e
                        .provenance
                        .starts_with("hand-written from https://docs.github.com/")
                        && e.provenance.contains("not recorded");
                    let recorded = e.provenance.starts_with("recorded ")
                        && e.provenance.contains("by the owner");
                    assert!(written || recorded, "{name}: {}", e.provenance);
                    assert!(e.headers.keys().all(|k| *k == k.to_ascii_lowercase()));
                }
                // A plain body is named in the README, which gives its source.
                Err(_) => assert!(
                    readme.contains(&format!("`{name}`")),
                    "{name} is not in the README"
                ),
            }
        }
        assert!(seen >= 20, "{seen}");
    }
}
