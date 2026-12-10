fn main() {
    // Tauri embeds the frontend at compile time and needs the folder. A
    // plain `cargo build` or `cargo test` has no UI build, so a placeholder
    // page stands in. `npm run build` in `ui/` replaces it.
    let dist = std::path::Path::new("ui/dist");
    if !dist.join("index.html").exists() {
        std::fs::create_dir_all(dist).expect("create the placeholder UI folder");
        std::fs::write(
            dist.join("index.html"),
            "<!doctype html><title>Diffy</title><p>Run npm run build in apps/desktop/ui.</p>",
        )
        .expect("write the placeholder UI page");
    }
    println!("cargo:rerun-if-changed=ui/dist");
    build_info();
    tauri_build::build();
}

/// The build details of the About page (A-04): the commit, the date and the
/// kind of the build. A build of the release workflow is a release build (a
/// reusable workflow sees the workflow that called it in GITHUB_WORKFLOW_REF).
/// Each other build says that it is local or a CI build.
fn build_info() {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_default();
    // A new commit gives the build new details.
    for name in ["HEAD", "logs/HEAD"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let kind = match (
        std::env::var("GITHUB_WORKFLOW_REF"),
        std::env::var("GITHUB_ACTIONS"),
    ) {
        (Ok(r), _) if r.contains("/.github/workflows/release.yml@") => "release",
        (_, Ok(a)) if a == "true" => "ci",
        _ => "local",
    };
    let seconds = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        });
    println!("cargo:rustc-env=DIFFY_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=DIFFY_BUILD_KIND={kind}");
    println!(
        "cargo:rustc-env=DIFFY_BUILD_DATE={}",
        civil_date(seconds / 86_400)
    );
    for name in ["GITHUB_WORKFLOW_REF", "GITHUB_ACTIONS", "SOURCE_DATE_EPOCH"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
}

/// The date `YYYY-MM-DD` (UTC) of a day count since 1970-01-01, after the
/// civil_from_days algorithm of Howard Hinnant.
fn civil_date(days: u64) -> String {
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
