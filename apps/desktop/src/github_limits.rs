//! The rate gate of the GitHub accounts (G-05). It is in memory only.
//!
//! Each GitHub answer is read for a rate limit (see
//! `diffy_providers::github_limits`). A limit blocks that account until the
//! time that GitHub gave. While an account is blocked, Diffy sends no request
//! with its token and says when the person can try again. Diffy never tries
//! again by itself. Another account is not blocked.
//!
//! The gate is checked before each request, so a blocked request is never
//! sent and can never look like a lost answer. A restart clears the gate: the
//! first request after it gets the limit from GitHub again.

use diffy_providers::github_limits::{limit_until, wait_words};
use diffy_providers::transport::Response;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// The blocked accounts: the scope and the user ID, and the UTC epoch second
/// when the block ends.
static GATE: LazyLock<Mutex<HashMap<(String, u64), u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The scope of a gate: the database of the app. Two tests with their own
/// databases do not share a block.
pub(crate) fn scope(conn: &Connection) -> String {
    conn.path().unwrap_or_default().to_owned()
}

/// The UTC epoch second now.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Read an answer for a limit, and block the account until it ends. A later
/// block is kept when it ends after the new one.
pub(crate) fn record(scope: &str, user_id: u64, r: &Response, now: u64) {
    let Some(until) = limit_until(r, now) else {
        return;
    };
    let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
    let entry = gate.entry((scope.to_owned(), user_id)).or_insert(until);
    *entry = (*entry).max(until);
}

/// When the block of the account ends, or `None` when it is not blocked. A
/// block that ended is removed.
pub(crate) fn blocked_until(scope: &str, user_id: u64, now: u64) -> Option<u64> {
    let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
    let key = (scope.to_owned(), user_id);
    match gate.get(&key) {
        Some(&until) if until > now => Some(until),
        Some(_) => {
            gate.remove(&key);
            None
        }
        None => None,
    }
}

/// The text of a limit, for the person.
pub(crate) fn limited(login: &str, until: u64, now: u64) -> String {
    format!(
        "the GitHub rate limit of {login} is reached: try again {}. Diffy does not try again by itself",
        wait_words(until, now)
    )
}

/// `Err` with the text of the limit when the account is blocked: send nothing.
pub(crate) fn refuse(scope: &str, user_id: u64, login: &str, now: u64) -> Result<(), String> {
    match blocked_until(scope, user_id, now) {
        Some(until) => Err(limited(login, until, now)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_767_225_000;

    fn limit(reset: u64) -> Response {
        Response::new(403, "{}")
            .with_header("x-ratelimit-remaining", "0")
            .with_header("x-ratelimit-reset", &reset.to_string())
    }

    #[test]
    fn a_rate_limited_answer_blocks_the_account_until_the_reset() {
        let scope = "gate-test-1";
        assert_eq!(blocked_until(scope, 1, NOW), None);
        record(scope, 1, &Response::new(200, "[]"), NOW);
        assert_eq!(blocked_until(scope, 1, NOW), None, "no limit, no block");
        record(scope, 1, &limit(NOW + 600), NOW);
        assert_eq!(blocked_until(scope, 1, NOW), Some(NOW + 600));
        let e = refuse(scope, 1, "octocat", NOW).unwrap_err();
        assert!(e.contains("octocat") && e.contains("in 10 minutes"), "{e}");
        // A shorter limit later does not end the block early.
        record(scope, 1, &Response::new(429, "{}"), NOW);
        assert_eq!(blocked_until(scope, 1, NOW), Some(NOW + 600));
    }

    #[test]
    fn another_account_is_not_blocked() {
        let scope = "gate-test-2";
        record(scope, 1, &limit(NOW + 600), NOW);
        assert_eq!(blocked_until(scope, 2, NOW), None);
        assert!(refuse(scope, 2, "alice", NOW).is_ok());
        assert_eq!(blocked_until("gate-test-other", 1, NOW), None);
    }

    #[test]
    fn the_block_ends_at_the_reset_time() {
        let scope = "gate-test-3";
        record(scope, 1, &limit(NOW + 120), NOW);
        assert!(blocked_until(scope, 1, NOW + 119).is_some());
        assert_eq!(blocked_until(scope, 1, NOW + 120), None);
        assert!(refuse(scope, 1, "octocat", NOW + 120).is_ok());
        assert!(limited("octocat", NOW + 30, NOW).contains("in 1 minute"));
    }
}
