# diffy

Diffy is a local-first diff viewer and code review workbench for Windows and Linux. It is for developers who supervise changes from humans and from AI coding agents. It works without Git, an account, internet access or an AI service.

## Status

Diffy is in early development. v0.2.1 is the current release, and v0.1.0 is the first stable one. The v0.0.x pre-releases before it started with v0.0.1, from 2026-12-10. You can compare two files, two folders, pasted text and the revisions of a Git repository, review a repository's changes with findings, keep the review, and export it as a Markdown or HTML report. Diffy is local only (map decisions Q96 and Q98): it has no GitHub or OneDev features. The repository has no code for them (ADR 0007). The updater is built and has its public key. The release workflow publishes the Linux AppImage and the Windows installer. The installer has no Authenticode signature (map decision Q6). The plan is in [docs/maps/diffy-v0.1.md](docs/maps/diffy-v0.1.md), and the release notes are in [docs/release-notes.md](docs/release-notes.md).

## Install and run

Download the Linux AppImage or the Windows installer from the [releases page](https://github.com/daniel-kindl/diffy/releases). Each release has both (map decision Q11). Install v0.0.1 by hand. From v0.0.2, Diffy updates itself (Q36). A v0.0.x pre-release checks the pre-release channel, and a release from v0.1.0 checks the stable channel (Q72).

To build and run from source on Linux you need:

- A stable Rust toolchain and Node.js 24 (the version that was tested).
- The WebKitGTK 4.1 development packages, for example `libwebkit2gtk-4.1-dev` on Ubuntu.

```sh
npm --prefix apps/desktop/ui ci
npm --prefix apps/desktop/ui run build
cargo run -p diffy-desktop --features tauri/custom-protocol -- <left> <right>
```

To build an AppImage (Linux), run this from `apps/desktop`. The result is in `target/release/bundle/appimage`. The first build downloads the bundler tools.

```sh
ui/node_modules/.bin/tauri build --bundles appimage --config '{"bundle":{"active":true,"targets":["appimage"]}}'
```

To build the Windows installer (NSIS) you need, on Windows, a stable Rust toolchain with the MSVC build tools, Node.js 24, and WebView2 (Windows 11 has it). Build the page as above, then run this in Git Bash from `apps/desktop`. The command needs a POSIX shell: PowerShell and `cmd.exe` do not keep the quotes of the JSON. The result is in `target/release/bundle/nsis`. The CI workflow `nsis.yml` builds it, also in bash, on each push to `main` that changes a path in its filter, and keeps it as an artifact for 7 days. It is not signed (map decision Q6).

```sh
ui/node_modules/.bin/tauri build --bundles nsis --config '{"bundle":{"active":true,"targets":["nsis"]}}'
```

Without the `tauri/custom-protocol` feature, a debug build loads the development server instead of the built page.

These builds are local only, as each release is (map decisions Q96 and Q98).

## Use

The binary is named `diffy-desktop` for now. The commands below call it `diffy`.

- `diffy <left> <right>` compares two files or [two folders](#compare-two-folders).
- `diffy <repo-path>` opens a Git repository and lists its changed files as a folder tree. Select a file to compare it with `HEAD`. Diffy watches the folder: the list and the open file refresh when files change, and **Pause live** freezes what you see until you resume. The status shows live, paused, stale or error.
- Select **Open files** to choose two files in the file dialogs of the system: first the base file (left), then the head file (right). Cancel either dialog to change nothing. The two files open like a second `diffy <left> <right>`.
- Select **Open folders** to choose two folders in the same way.
- Select **Paste text** to compare two text inputs without opening files. Select a changed file again
  to mark it as reviewed or add a finding.
- `diffy --help` and `diffy --version` print the usage and the version.

Diffy does not change a file or a repository. It writes only its own data folder and a report file that you choose.

### Tabs

The window has one tab for each comparison or review (Q25). **New tab** opens an empty tab. **Close tab** closes the active one, and the last tab is emptied instead of removed.

A second `diffy <left> <right>` or `diffy <repo-path>` opens its input in a new tab. If a tab already shows it, that tab is selected. Two files from **Open files** and two folders from **Open folders** open in the same way.

What you open from inside the window replaces what the active tab shows. That means pasted text, a restored session and a revision comparison. A tab in the background keeps its comparison and its review. Diffy watches the repository or the two folders of the active tab only, and reads it again when you select the tab.

Tabs are not saved with a session. The selected file of a tab is not remembered when you switch.

### Compare two folders

`diffy <old-folder> <new-folder>` and **Open folders** compare two folders, with or without Git. The file list shows every file of both folders, and each folder row has its counts. The status of a file is one of these:

- **Added**, **Deleted** or **Modified**. A binary file is compared by its bytes.
- **Identical**: the bytes are equal.
- **Equal, bytes differ**: the bytes differ, but the diff view shows no difference: only the encoding differs, or the whitespace, CR and blank line options hide the rest. A pair of more than 8 MiB that differs only in blank lines shows as modified. A change of these options compares the folders again.
- **Renamed**: only upper and lower case in the path changed. Windows only: other systems show such a pair as deleted and added.
- **Not compared**: Diffy cannot read the file or its folder, or it is not a regular file, such as a pipe.

The search, the status filter and the generated-file patterns work as for a repository, and hidden files stay counted. An empty folder shows as a row of its own.

Select a file to open it in the side-by-side or unified view, with the same view options. Diffy reads the file again at that moment.

- A file that only one folder has opens against an empty side.
- A binary file shows a notice and no text: a file with a NUL character is binary. A file in a legacy encoding is text: select its encoding in **Options**.
- A symbolic link opens as the place it points to. A file that was not compared shows the reason.

These rules apply to the whole comparison:

- **Use .gitignore rules** is off at first. When it is on, the `.gitignore` files inside the two folders apply and `.git` is left out. A file is left out only when each side that has it ignores it.
- A symbolic link is compared by the place it points to. Diffy does not follow it.
- Diffy compares at most 100,000 files and folders on each side, and gives an error above that.
- **Stop comparing** ends a long comparison. **Compare again** reads every file again, and the open file too.
- Diffy watches both folders: the list and the open file refresh when files change, and **Pause live** and **Resume live** work as for a repository. A refresh reads a file again only when its size or its times changed. A comparison that you stopped does not refresh. When the refresh takes long, it comes less often.

### Compare two revisions

In the file list, open **Compare revisions**, type a base and a head, and select **Compare**. A name can be a branch, a tag, a commit id or an expression such as `HEAD~2`. Diffy resolves each name to a commit when the comparison opens, so a branch that moves later does not change what you see. The list shows the changed files with exact renames first. A search then looks for renamed files that also have edits (at least half of the larger file in shared lines). You can stop it with **Stop looking for renames**. The search reads 256 MiB at most: it leaves out a file that does not fit, and says that it may have missed some. A search of more than 1,000,000 file pairs is skipped. **Back to the worktree** returns to the changes of the folder. A comparison of two revisions has its own review. A saved session keeps its two commits as the baseline, and a restore opens them again. If a commit is gone, the worktree shows and a note says so.

### View options

The bar shows the frequent actions: **Open files**, **Open folders**, **Paste text**, **Swap sides**, the view and the context. The other settings are behind three buttons at the end of the bar: **Options** (whitespace, CR, blank lines, changes in a line, context lines, the encoding of each side and **Check for updates**), **Sessions** and **Profile**. A button opens its panel with a click, Enter or Space. Escape or a click outside closes it. The status bar at the bottom shows the two sources, the live status, the session messages and the update messages.

These settings change what the view shows. They never change the canonical diff or the anchors of a finding.

- **Whitespace**: exact, ignore trailing, ignore amount or ignore all.
- **Ignore CR at line end** and **Ignore blank lines**. A hunk of blank lines only stays in the list so the two sides stay aligned, and it is not marked.
- **Changes in a line**: words, characters or off.
- **Context**: collapse the unchanged lines or show all. **Context lines** sets how many unchanged lines stay around a change (0 to 50, 3 by default).
- **Profile**: save the settings under a name, apply them later and delete them. A profile holds the whitespace mode, the CR and blank-line options, the changes in a line and the context. It also holds whether generated files are listed, and your patterns for them. A session keeps the same settings.
- **Save session**: keep a comparison of two files, a comparison of two folders, or a changed file of a repository with its review, and restore, rename or delete it later. A session of two folders keeps the folders, the view settings, the filters of the list and the open file, if the list has it, and compares the folders again when you restore it. If a folder is missing, Diffy says which one and opens nothing. An older version of Diffy lists such a session but cannot open it. A comparison of pasted text cannot be saved yet.

### Updates

Diffy checks for a newer version once at start, and again when you select **Options** > **Check for updates**. The check at start says something only when there is a newer version. Diffy never installs an update without your OK: select **Install and restart** in the status bar. Diffy downloads the update, checks its signature and the version that the signature names, and only then installs it (map decisions Q9, Q50 and Q73). On Linux, only the AppImage updates itself. A v0.0.x build uses the pre-release channel, and a release uses the stable channel (Q36, Q72). If the download breaks off or the signature does not match, Diffy keeps the installed version and shows the error in the status bar. On Linux, an AppImage that does not install is also put back. On Windows, the installer runs after Diffy closes, so the installer shows its own error. If an update did not install, Diffy says so at the next start (Q77).

### About

Select **Options** > **About Diffy** to see:

- The version, the build commit, the build date, and whether this is a release build or a local build.
- The license (MIT OR Apache-2.0) and links to the repository, the release notes, the issue tracker, the license and the third-party notices. The notices link goes to the dependency graph of the repository on GitHub. Each link opens in your browser.
- The update channel, with **Check for updates**.
- The data mode and the paths of the data folder, the database, `diffy.toml` and the log. **Show** opens the folder in the file manager and selects the file when it exists.

**Copy details** copies the version, the build, the system and the paths as text for a bug report. It holds no file content. A path can contain your user name.

### Data folder

Diffy keeps its database (`diffy.db`), the copy of the database before a migration, its [settings](#settings) (`diffy.toml`), the state of an update and its [log](#log) in one data folder. Diffy never uploads them.

- By default, the data folder is the app data folder of the system: `~/.local/share/dev.diffy.app` on Linux, and `%APPDATA%\dev.diffy.app` on Windows.
- Portable mode: make a folder named `diffy-data` next to the app, then start Diffy. On Linux, put it next to the AppImage file. On Windows, put it next to `diffy-desktop.exe`, for example in `%LOCALAPPDATA%\Diffy`. Diffy then keeps its database, its settings, its update state and its log in that folder. It does not copy the data of the app data folder.
- An update keeps the `diffy-data` folder. The AppImage update replaces only the AppImage file, and the Windows installer removes only its own files.
- If Diffy cannot write to the `diffy-data` folder, it shows the reason in the status bar and saves no sessions, reviews or profiles until the next start. It does not use the app data folder in its place (Q101).
- The web view keeps its own files in the app data folder of the system, also in portable mode (on Windows, in `%LOCALAPPDATA%\dev.diffy.app`).

### Settings

Select **Options** > **Settings**, or press Ctrl+, to change the settings. The dialog has three sections: Appearance, View and App. Each change applies at once and is saved. A value that is not valid shows its error next to the field and is not saved. **Reset** sets a section back to its defaults: press it two times.

Diffy keeps its settings in `diffy.toml` in its data folder. You can also edit the file by hand while Diffy is closed. Diffy reads it at start. A missing file or a missing key means the default.

```toml
[appearance]
theme = "system"            # system, light or dark

[view]
mode = "side_by_side"       # side_by_side or unified: the view at start
context_lines = 3           # 0 to 50: the unchanged lines around a change
intraline = "word"          # off, word or character: the changes in a line
generated_globs = []        # patterns of generated files, for example ["dist/**"]

[app]
check_updates = true        # check for a newer version at start
log_level = "info"          # error, warn, info, debug or trace
```

- Diffy writes the file only when you change a setting: in the Settings dialog, or with the shortcuts that write the same settings (the theme button, **Changes in a line** and the generated-file patterns). It writes a temporary file and then renames it, so a crash does not leave half a file.
- A key that Diffy does not know, and each comment, stays in the file.
- A value that is not valid gets its default, and the status bar names it. A file that is not valid TOML gets the default settings. Diffy does not change the file until you change a setting. Then it keeps the old file as `diffy.toml.invalid` (or `diffy.toml.invalid.2` when that copy exists). A file that Diffy cannot read is never changed: a change then lasts until Diffy closes.
- The view and the context lines in the bar change the open comparison only. The Settings dialog changes the open comparison and the file, which sets them for a new start. A view profile or a restored session does not change the file.
- A new log level applies at the next start. The App section also shows the data folder and how to make the copy portable.
- **Check for updates** always runs when you select it, also when `check_updates` is off.
- Saved sessions, reviews and view profiles stay in the database.
- Older versions kept the theme, the changes in a line and the patterns in the storage of the web view. The first start of this version moves them into `diffy.toml`. A value that the file already has wins.

### Log

Diffy writes a log to `diffy.log` in its data folder (see [Data folder](#data-folder)). It also writes the same lines to the terminal. The log stays on your computer: Diffy never uploads it.

- The log records the start and the stop, the update checks, a database migration, an operation that failed, an error of the live refresh, and the place in the code of a crash. It records no line of a file and no file content. A line that looks like a token or a sensitive header is masked as `[redacted]`.
- The level is `log_level` in [`diffy.toml`](#settings). The default is info.
- At 1 MiB, the file moves to `diffy.log.1`, which replaces the older copy. So the log takes at most 2 MiB.
- If Diffy has no data folder, it writes the log to the terminal only.

### Files that Git filters, and submodules

Diffy runs no filter and no `git-lfs` program. A file that Git stores with LFS counts as unchanged when the pointer that Diffy builds from the worktree file equals the stored pointer. A changed LFS file, and a file with any other `filter` attribute, opens with a limitation and no content diff. A submodule counts as changed when another commit is checked out in it, and it opens as its two commit ids, as `git diff` shows it. Diffy does not read the files in a submodule: open its folder to see them.

For a side, you can select a legacy encoding in **Options**. A byte order mark sets UTF-8 or UTF-16. With no mark and no selection, a file is UTF-8, and Diffy shows where invalid bytes start. Diffy never guesses an encoding. **Swap sides** swaps the sides, and each source stays with its input.

| Key | Action |
|---|---|
| F3, Alt+Down | Next change |
| Shift+F3, Alt+Up | Previous change |
| Ctrl+F or Cmd+F | Find |
| Ctrl+G or Cmd+G | Go to line |
| F6 | Switch the side |
| Alt+Page Down | Next changed file |
| Alt+Page Up | Previous changed file |

The file keys follow the order of the file list and stop at its ends. They pass over the files of two folders that are identical or equal, and the ones that a filter hides.

Tab always moves the focus, so there is no keyboard trap.

In a Git review, select the findings you want and click **Copy selected findings as Markdown**. To copy all unresolved findings instead, click **Copy unresolved findings as Markdown**.

If clipboard access is blocked, Diffy shows the Markdown in a selectable field for manual copying.

Click **Export review as Markdown** to save the whole review as one Markdown file. Choose the file in the save dialog. The report has the repository and what it compares, the export time (UTC), the overview, the review state of each changed file, and each finding with its file, lines, severity, category, state, notes and anchored text. Diffy does not save the report in the repository folder: choose a folder outside it. The copy of findings stays a short list for an agent. The report is the full record, and it puts notes and anchored text in code blocks, so their Markdown is not rendered.

Click **Export review as HTML** to save the same report as one HTML page that opens in any browser. The page has no script and loads nothing from the network: its styles are inside the file, and it follows the light or dark theme of the system. Text from files and findings is shown as text, never as HTML.

Diffy highlights supported languages in the side-by-side and unified views. The head file name selects the language. JSON and unsupported file types use plain text. Highlighting does not change the diff.

## Known limitations
- `git difftool` passes two paths, so it works with `diffy <local> <remote>`. Set it up once:

  ```sh
  git config --global diff.tool diffy
  git config --global difftool.diffy.cmd 'diffy "$LOCAL" "$REMOTE"'
  git config --global difftool.prompt false
  ```

  A test runs real `git difftool` with a recording command (Git 2.55, Linux). It checks that Diffy's parser and file reader accept what Git passes. The committed text is on the left and the worktree text is on the right. `git difftool` waits for the command of each file. With no Diffy window open, it waits until you close the window. With one open, the new command passes the files on and returns, as the single-instance design intends. On Linux, this was run with the app window open on 2026-12-07: Git exited with 0, and the window showed the file in a new tab (#125). On Windows, both cases were run with 0.2.0 on 2026-12-27. The case with no window open has not been tried on Linux.
- **Export review as Markdown** and **Export review as HTML** were tried with the GTK save dialog of a Linux build on a virtual display (Ubuntu 22.04, 2026-12-12): save, cancel, and the refusal of a file in the repository. On Windows, the save and the refusal were tried in the real window with 0.2.0 (Windows 11, 2026-12-27), but not the cancel.
- **Open files** has tests for what happens after the files are chosen, but nobody has used its real file dialog in the app window yet. That means the GTK dialog in the AppImage and the dialog on Windows. A pair from **Open files** starts with the default whitespace mode, as a pair from a second `diffy` does.
- Only a pair of two folders shows a notice for a binary file: a binary file of a repository, or one that you open directly, still shows as text. The folder dialog of **Open folders** was used on Windows with 0.2.0. Nobody has used the GTK one in the AppImage yet.
- The AppImage is about 113 MB and is not signed. **Check for updates** looks for a newer version on the stable channel from v0.1.0. A build from source has the version of its commit, which is a release version on `main`. So a Windows build or an AppImage built from `main` checks the channel of that version at each start, and a Linux build that is not an AppImage does not check. Only a build with version 0.0.0 skips the check as a developer build.
- A check of 0.2.0 on Windows 11 on 2026-12-27 covered the update from 0.1.0, two files, two folders, a review with both exports, sessions and `git difftool`. The rest of the manual QA has not run there. On Windows 11 before 24H2, a console window opens next to the app window. After an update it can cover the app. Nobody has checked the screen reader, the keyboard focus and the forced colors in the real window. The page itself passes the axe-core check in both themes.
- The live status still reads "Live" while a comparison of two revisions is shown, though the two commits do not change.
- Diffy opens a file of 64 MiB at most, both on disk and as UTF-8 text. For a larger file it shows an error with the limit. In a review, a file that grows over the limit shows as not reviewed.
- The first check of a large LFS file in the worktree reads the whole file and cannot be cancelled. The result is kept while the file does not change.
- The search for renamed files uses its own similarity measure. It agrees with Git on the tests, and it can differ on files with few or very long lines. It looks for renames only between two revisions, not in the worktree. Copies are not detected.
- The canonical diff matches `git diff --histogram`. On a large file with many scattered changes this algorithm is slow. See [the benchmarks](docs/benchmarks.md).

## Contribute

- Read [AGENTS.md](AGENTS.md). The project follows the [dkstack](https://github.com/daniel-kindl/dkstack) rules.
- Each change has one issue, one branch and one pull request. The pull request title is a conventional commit with 50 characters or fewer.
- Pull requests merge with squash only, after each required check passes and a reviewer approves. [AGENTS.md](AGENTS.md) lists the required checks.
- Report a vulnerability as [SECURITY.md](SECURITY.md) says.
- The app icon comes from one SVG, `apps/desktop/icons-src/diffy.svg`, in the colors of `ui/src/tokens.css`. To change it, edit the SVG, run `ui/node_modules/.bin/tauri icon icons-src/diffy.svg -o icons` in `apps/desktop`, and keep only the files that `bundle.icon` in `tauri.conf.json` lists: the tool also writes Android, iOS, macOS and Windows Store files that Diffy does not use.
- The owner decides when to release. A pull request sets the version in the root `Cargo.toml`, `apps/desktop/tauri.conf.json` and `apps/desktop/ui/package.json`, and updates `Cargo.lock` and `package-lock.json` (a build and `npm install` do it). After it merges, the owner, or an agent under the release rule in [AGENTS.md](AGENTS.md), starts the `release` workflow on `main`. No approval follows. The workflow builds the Linux AppImage and the Windows installer, signs both with the minisign key of the environment, checks each signature and signed version against the public key in `tauri.conf.json`, and publishes one release with both. Its `latest.json` lists both platforms, so the AppImage and the installed Windows app update from the same release. A v0.0.x version is a pre-release (map decision Q36). Each release, stable or not, replaces the `latest.json` of the `channel-prerelease` release, so an app on the pre-release channel gets the newest version, and a stable release also becomes the latest release with its own `latest.json` (Q72).
- If the publish job fails at the upload of `latest.json` to `channel-prerelease` after its three tries, the release and its tag exist, and the channel can have no `latest.json`. A new run of the job cannot repair it, because the version check refuses a version that has a tag. The owner repairs it by hand. Download the artifact `diffy-release-manifest` of the run: `gh run download <run id> -n diffy-release-manifest`. Then upload its `latest.json`: `gh release upload channel-prerelease latest.json --clobber`.

## License

Diffy is licensed under either of these licenses, at your option:

- [MIT](LICENSE-MIT)
- [Apache-2.0](LICENSE-APACHE)

See [ADR 0001](docs/adr/0001-license-mit-or-apache-2.md).
