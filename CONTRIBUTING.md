# Contributing

Bug reports and ideas are welcome as [issues](https://github.com/daniel-kindl/diffy/issues). **Copy** in **About Diffy** gives the version and the system for a report. Report a vulnerability in private, as [SECURITY.md](SECURITY.md) says.

## Build from source

On Linux you need:

- A stable Rust toolchain and Node.js 26.
- The WebKitGTK 4.1 development packages, for example `libwebkit2gtk-4.1-dev` on Ubuntu.

```sh
npm --prefix apps/desktop/ui ci
npm --prefix apps/desktop/ui run build
cargo run -p diffy-desktop --features tauri/custom-protocol -- <left> <right>
```

### AppImage

Run this from `apps/desktop`. The result is in `target/release/bundle/appimage`. The first build downloads the bundler tools.

```sh
ui/node_modules/.bin/tauri build --bundles appimage --config '{"bundle":{"active":true,"targets":["appimage"]},"build":{"beforeBuildCommand":""}}'
```

### Windows installer

You need, on Windows, a stable Rust toolchain with the MSVC build tools, Node.js 26, and WebView2 (Windows 11 has it). Build the page as above, then run this in Git Bash from `apps/desktop`. The command needs a POSIX shell: PowerShell and `cmd.exe` do not keep the quotes of the JSON. The result is in `target/release/bundle/nsis`. The CI workflow `nsis.yml` builds it, also in bash, on each push to `main` that changes a path in its filter, and keeps it as an artifact for 7 days. It is not signed.

```sh
ui/node_modules/.bin/tauri build --bundles nsis --config '{"bundle":{"active":true,"targets":["nsis"]},"build":{"beforeBuildCommand":""}}'
```

Without the `tauri/custom-protocol` feature, a debug build loads the development server instead of the built page.

## Checks

The commands and their times are in the Verification section of [AGENTS.md](AGENTS.md#verification). For a change of the page, run these in `apps/desktop/ui`:

```sh
npm run format
npm test
npm run build
```

For a change of the Rust code, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`.

## Pull requests

- Each change has one issue, one branch and one pull request. The pull request title is a conventional commit with 50 characters or fewer.
- Pull requests merge with squash only, after each required check passes and a reviewer approves. [AGENTS.md](AGENTS.md) lists the required checks.
- The body closes the issue and has an **Evidence** section. `node scripts/local/check-pr-body.mjs body.md` checks it.
- Read [AGENTS.md](AGENTS.md). The project follows the [dkstack](https://github.com/daniel-kindl/dkstack) rules.

## Where things are

- `crates/`: the comparison, the Git access, the review and the storage, in Rust.
- `apps/desktop/`: the Tauri app. Its page is in `apps/desktop/ui`, in TypeScript with Monaco.
- [PRODUCT.md](PRODUCT.md) and [DESIGN.md](DESIGN.md): what Diffy is for, and how it looks.
- [CONTEXT.md](CONTEXT.md): the terms of the code and the docs.
- [docs/adr/](docs/adr/): the decisions. [docs/maps/diffy-v0.1.md](docs/maps/diffy-v0.1.md) has the plan of v0.1 and its numbered decisions, such as Q36.
- [docs/benchmarks.md](docs/benchmarks.md): the measured performance.

## The app icon

The logo Fold comes from one SVG, `apps/desktop/icons-src/diffy.svg`. To change it, edit the SVG and the same drawing on the About page in `ui/index.html`, run `ui/node_modules/.bin/tauri icon icons-src/diffy.svg -o icons` in `apps/desktop`, and keep only the files that `bundle.icon` in `tauri.conf.json` lists: the tool also writes Android, iOS, macOS and Windows Store files that Diffy does not use.

## Release

The owner decides when to release. A pull request sets the version in the root `Cargo.toml`, `apps/desktop/tauri.conf.json` and `apps/desktop/ui/package.json`, and updates `Cargo.lock` and `package-lock.json` (a build and `npm install` do it). It also gives the changes under `[Unreleased]` in [CHANGELOG.md](CHANGELOG.md) the heading of the version, `## [1.3.0] - 2027-01-31`, with one or two sentences about the release below it. `## [Unreleased]` stays above it, with nothing below.

The changelog is the one text about a version: **What's new** in the app shows it, and the workflow makes the text of the GitHub release from it. See that text with `node scripts/local/release.mjs notes --version 1.3.0 --changelog CHANGELOG.md --base-url https://github.com/daniel-kindl/diffy/releases/download/v1.3.0 --out notes.md`. The workflow stops before the tag when the changelog has no text for the version.

After it merges, the owner, or an agent under the release rule in [AGENTS.md](AGENTS.md), starts the `release` workflow on `main`. No approval follows.

The workflow builds the Linux AppImage and the Windows installer, signs both with the minisign key of the environment, checks each signature and signed version against the public key in `tauri.conf.json`, and publishes one release with both. Its `latest.json` lists both platforms, so the AppImage and the installed Windows app update from the same release.

A v0.0.x version is a pre-release. Each release, stable or not, replaces the `latest.json` of the `channel-prerelease` release, so an app on the pre-release channel gets the newest version, and a stable release also becomes the latest release with its own `latest.json`.

If the publish job fails at the upload of `latest.json` to `channel-prerelease` after its three tries, the release and its tag exist, and the channel can have no `latest.json`. A new run of the job cannot repair it, because the version check refuses a version that has a tag. The owner repairs it by hand. Download the artifact `diffy-release-manifest` of the run: `gh run download <run id> -n diffy-release-manifest`. Then upload its `latest.json`: `gh release upload channel-prerelease latest.json --clobber`.
