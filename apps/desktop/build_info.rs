// The build details of the About page (A-04). `build.rs` uses these functions,
// and the tests of `about.rs` include this file to test them.

/// The kind of a build from the environment of the build:
/// - `release`: the release workflow on `main`, started by hand. A reusable
///   workflow (`appimage.yml`, `nsis.yml`) sees the workflow, the ref and the
///   event of its caller.
/// - `ci`: each other build on GitHub Actions, for example the dry run of the
///   release workflow in a pull request.
/// - `local`: each other build.
pub fn build_kind(
    workflow_ref: Option<&str>,
    actions: Option<&str>,
    git_ref: Option<&str>,
    event: Option<&str>,
) -> &'static str {
    let release_workflow =
        workflow_ref.is_some_and(|r| r.contains("/.github/workflows/release.yml@"));
    if release_workflow && git_ref == Some("refs/heads/main") && event == Some("workflow_dispatch")
    {
        "release"
    } else if actions == Some("true") {
        "ci"
    } else {
        "local"
    }
}

/// The date `YYYY-MM-DD` (UTC) of a day count since 1970-01-01, after the
/// civil_from_days algorithm of Howard Hinnant.
pub fn civil_date(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}
