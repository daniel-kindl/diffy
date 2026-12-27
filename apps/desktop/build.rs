#[path = "build_info.rs"]
mod build_info;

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
    println!("cargo:rerun-if-changed=build_info.rs");
    record_build_info();
    println!("cargo:rerun-if-changed=windows-app-manifest.xml");
    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!("windows-app-manifest.xml"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("run the build script of Tauri");
}

/// The build details of the About page (A-04): the commit, the date and the
/// kind of the build (see `build_info::build_kind`).
fn record_build_info() {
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
    // A new commit gives the build new details. A path that does not exist
    // would make Cargo run this script at each build, so it is left out.
    for name in ["HEAD", "logs/HEAD"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name])
            .filter(|path| std::path::Path::new(path).exists())
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    let env = |name: &str| std::env::var(name).ok();
    let kind = build_info::build_kind(
        env("GITHUB_WORKFLOW_REF").as_deref(),
        env("GITHUB_ACTIONS").as_deref(),
        env("GITHUB_REF").as_deref(),
        env("GITHUB_EVENT_NAME").as_deref(),
    );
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
        build_info::civil_date(seconds / 86_400)
    );
    for name in [
        "GITHUB_WORKFLOW_REF",
        "GITHUB_ACTIONS",
        "GITHUB_REF",
        "GITHUB_EVENT_NAME",
        "SOURCE_DATE_EPOCH",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
}
