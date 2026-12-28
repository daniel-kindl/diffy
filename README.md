<img src="apps/desktop/icons/128x128.png" width="72" height="72" alt="">

# diffy

Diffy is a local-first diff viewer and code review workbench for Windows and Linux. It is for developers who supervise changes from humans and from AI coding agents. It works without Git, an account, internet access or an AI service.

## Status

v1.0.0 is the current release. You can compare two files, two folders, pasted text and the revisions of a Git repository, review a repository's changes with findings, keep the review, and export it as a Markdown or HTML report. Diffy is local only (map decisions Q96 and Q98): it has no GitHub or OneDev features. The repository has no code for them (ADR 0007). Each release has a Linux AppImage and a Windows installer. The installer has no Authenticode signature (map decision Q6). The plan is in [docs/maps/diffy-v0.1.md](docs/maps/diffy-v0.1.md), and the release notes are in [docs/release-notes.md](docs/release-notes.md).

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
- `diffy <repo-path>` opens a Git repository and lists its changed files. Select a file to compare it with `HEAD`. Diffy watches the folder: the list and the open file refresh when files change, and **Pause live** in the menu freezes what you see until you resume. The status shows live, paused, stale or error.
- `diffy` with no path opens the start screen. **New comparison** in the menu (**⋯**) opens it too.
  - **Open project** opens the folder of a Git repository, like `diffy <repo-path>`.
  - It has a half for each side, **Before** and **After**. Choose a **File** or a **Folder** in each half, in any order. When both sides are there, they open like a second `diffy <left> <right>`. A file and a folder do not compare, so the newer choice stays.
  - **Paste** compares two texts that you paste.
- `diffy --help` and `diffy --version` print the usage and the version.

Diffy does not change a file or a repository. It writes only its own data folder and a report file that you choose.

### Use with Git

`git difftool` passes two paths, so it works with `diffy <local> <remote>`. Set it up once, with the full path of the AppImage or of `diffy-desktop.exe` in place of `diffy`:

```sh
git config --global diff.tool diffy
git config --global difftool.diffy.cmd 'diffy "$LOCAL" "$REMOTE"'
git config --global difftool.prompt false
```

The older text is on the left and the text of the worktree is on the right. `git difftool` alone compares with the staged text, and `git difftool HEAD` compares with the last commit. A new or a deleted file has an empty side. Git waits for the command of each file: with no Diffy window open, it waits until you close the window. With one open, the file opens in a new tab and Git goes on.

### The window

The bar has the name of the open file, the number of changes with a button for the previous and the next one, and the menu (**⋯**). Below it are the two versions, **Before** and **After**, each with its source: the last commit, the working copy, a revision or the path. Removed text is red and marked `-`, and added text is green and marked `+`. The file list of a repository or of two folders is on the left. In a narrow window the comparison has one column, and the button **Files** opens the list.

The menu has the other actions: a new comparison, **One column** or **Side by side**, **Swap sides**, **Options**, **Compare revisions**, **Review**, **Sessions**, **Settings** and **About Diffy**. **Options** opens a panel beside the comparison, and **Review** a bar below it. **Sessions**, **Settings** and **About Diffy** open a page over the whole window. Escape closes the menu, the page, and the panel that has the focus. The status line at the bottom shows only when it has something to say, such as the live status, an error or an update.

When Diffy cannot compare the input of a tab, the tab gives the reason. **Try again** reads the files again.

### Tabs

The window has one tab for each comparison or review (Q25). The tabs show when there is more than one. **New comparison** opens an empty tab. **Close comparison** closes the active one, and the last tab is emptied instead of removed.

A second `diffy <left> <right>` or `diffy <repo-path>` opens its input in a new tab. If a tab already shows it, that tab is selected. A project, two files or two folders from the start screen open in the same way.

What you open from inside the window replaces what the active tab shows. That means pasted text, a restored session and a revision comparison. A tab in the background keeps its comparison and its review. Diffy watches the repository or the two folders of the active tab only, and reads it again when you select the tab.

Tabs are not saved with a session. The selected file of a tab is not remembered when you switch.

### Compare two folders

`diffy <old-folder> <new-folder>` and **Folders** on the start screen compare two folders, with or without Git. The file list shows every file of both folders as a tree, and each folder row has its counts. The status of a file is one of these:

- **Added**, **Deleted** or **Modified**. A binary file is compared by its bytes.
- **Identical**: the bytes are equal.
- **Equal, bytes differ**: the bytes differ, but the diff view shows no difference: only the encoding differs, or the whitespace, CR and blank line options hide the rest. A pair of more than 8 MiB that differs only in blank lines shows as modified. A change of these options compares the folders again.
- **Renamed**: only upper and lower case in the path changed. Windows only: other systems show such a pair as deleted and added.
- **Not compared**: Diffy cannot read the file or its folder, or it is not a regular file, such as a pipe.

The search, the status filter and the generated-file patterns work as for a repository, and hidden files stay counted. An empty folder shows as a row of its own.

Select a file to open it in the side-by-side or unified view, with the same view options. Diffy reads the file again at that moment.

- A file that only one folder has opens against an empty side.
- A symbolic link opens as the place it points to. A file that was not compared shows the reason.

These rules apply to the whole comparison:

- **Use .gitignore rules** is off at first. When it is on, the `.gitignore` files inside the two folders apply and `.git` is left out. A file is left out only when each side that has it ignores it.
- A symbolic link is compared by the place it points to. Diffy does not follow it.
- Diffy compares at most 100,000 files and folders on each side, and gives an error above that.
- **Stop comparing** ends a long comparison. **Compare again** reads every file again, and the open file too.
- Diffy watches both folders: the list and the open file refresh when files change, and **Pause live** and **Resume live** work as for a repository. A refresh reads a file again only when its size or its times changed. A comparison that you stopped does not refresh. When the refresh takes long, it comes less often.

### Compare two revisions

Select **Compare revisions** in the menu, type the revision from before and the one from after, and select **Compare**. A name can be a branch, a tag, a commit id or an expression such as `HEAD~2`. Diffy resolves each name to a commit when the comparison opens, so a branch that moves later does not change what you see. There is no live status, because the two commits do not change. The list shows the changed files with exact renames first. A search then looks for renamed files that also have edits (at least half of the larger file in shared lines). You can stop it with **Stop looking for renames**. The search reads 256 MiB at most: it leaves out a file that does not fit, and says that it may have missed some. A search of more than 1,000,000 file pairs is skipped. **Show the worktree** in the same dialog returns to the changes of the folder. A comparison of two revisions has its own review. A saved session keeps its two commits as the baseline, and a restore opens them again. If a commit is gone, the worktree shows and a note says so.

### View options

Select **Options** in the menu. These settings change what the view shows. They never change the canonical diff or the anchors of a finding.

- **Whitespace**: exact, ignore trailing, ignore amount or ignore all.
- **Ignore CR at line end** and **Ignore blank lines**. A hunk of blank lines only stays in the list so the two sides stay aligned, and it is not marked.
- **Changes in a line**: words, characters or off.
- **Context lines**: how many unchanged lines stay around a change (0 to 50, 3 by default). **Show all lines** shows the rest too.
- **Profile**: save the settings under a name, apply them later and delete them. A profile holds the whitespace mode, the CR and blank-line options, the changes in a line and the context. It also holds whether generated files are listed, and your patterns for them. A session keeps the same settings.
- **Encoding before** and **Encoding after**: read a side in another encoding.

### Sessions

Select **Sessions** in the menu. **Save current** keeps a comparison of two files, a comparison of two folders, or a changed file of a repository with its review. Each session in the list has **Open**, **Rename** and **Delete**. Press **Delete** two times. A session of two folders keeps the folders, the view settings, the filters of the list and the open file, if the list has it, and compares the folders again when you open it. If a folder is missing, Diffy says which one and opens nothing. An older version of Diffy lists such a session but cannot open it. A comparison of pasted text cannot be saved yet.

### Updates

Diffy checks for a newer version once at start, and again when you select **Check for updates** in **About Diffy**. The check at start says something only when there is a newer version. Diffy never installs an update without your OK: select **Install and restart** in the status bar. Diffy downloads the update, checks its signature and the version that the signature names, and only then installs it (map decisions Q9, Q50 and Q73). On Linux, only the AppImage updates itself. A v0.0.x build uses the pre-release channel, and a release uses the stable channel (Q36, Q72). If the download breaks off or the signature does not match, Diffy keeps the installed version and shows the error in the status bar. On Linux, an AppImage that does not install is also put back. On Windows, the installer runs after Diffy closes, so the installer shows its own error. If an update did not install, Diffy says so at the next start (Q77).

### About

Select **About Diffy** in the menu to see:

- The version, the build commit, the build date, and whether this is a release build or a local build.
- The license (MIT OR Apache-2.0) and links to the repository, the release notes, the issue tracker, the license and the third-party notices. The notices link goes to the dependency graph of the repository on GitHub. Each link opens in your browser.
- The update channel, with **Check for updates**.
- The data mode and the paths of the data folder, the database, `diffy.toml` and the log. **Show** opens the folder in the file manager and selects the file when it exists.

**Copy** copies the version, the build, the system and the paths as text for a bug report. It holds no file content. A path can contain your user name.

### Data folder

Diffy keeps its database (`diffy.db`), the copy of the database before a migration, its [settings](#settings) (`diffy.toml`), the state of an update and its [log](#log) in one data folder. Diffy never uploads them.

- By default, the data folder is the app data folder of the system: `~/.local/share/dev.diffy.app` on Linux, and `%APPDATA%\dev.diffy.app` on Windows.
- Portable mode: make a folder named `diffy-data` next to the app, then start Diffy. On Linux, put it next to the AppImage file. On Windows, put it next to `diffy-desktop.exe`, for example in `%LOCALAPPDATA%\Diffy`. Diffy then keeps its database, its settings, its update state and its log in that folder. It does not copy the data of the app data folder.
- An update keeps the `diffy-data` folder. The AppImage update replaces only the AppImage file, and the Windows installer removes only its own files.
- If Diffy cannot write to the `diffy-data` folder, it shows the reason in the status bar and saves no sessions, reviews or profiles until the next start. It does not use the app data folder in its place (Q101).
- The web view keeps its own files in the app data folder of the system, also in portable mode (on Windows, in `%LOCALAPPDATA%\dev.diffy.app`).

### Settings

Select **Settings** in the menu, or press Ctrl+, to change the settings. The page has three sections: Appearance, Comparison and App. Each change applies at once and is saved. A value that is not valid shows its error next to the field and is not saved. **Reset** sets a section back to its defaults: press it two times.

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

- Diffy writes the file only when you change a setting: on the Settings page, or with the shortcuts that write the same settings (**Changes in a line** and the generated-file patterns). It writes a temporary file and then renames it, so a crash does not leave half a file.
- A key that Diffy does not know, and each comment, stays in the file.
- A value that is not valid gets its default, and the status bar names it. A file that is not valid TOML gets the default settings. Diffy does not change the file until you change a setting. Then it keeps the old file as `diffy.toml.invalid` (or `diffy.toml.invalid.2` when that copy exists). A file that Diffy cannot read is never changed: a change then lasts until Diffy closes.
- **One column** in the menu and the context lines in **Options** change the open comparison only. The Settings page changes the open comparison and the file, which sets them for a new start. A view profile or a restored session does not change the file.
- A new log level applies at the next start. The App section also shows the [data folder](#data-folder).
- **Check for updates** always runs when you select it, also when `check_updates` is off.
- Saved sessions, reviews and view profiles stay in the database.
- Older versions kept the theme, the changes in a line and the patterns in the storage of the web view. The first start of this version moves them into `diffy.toml`. A value that the file already has wins.

### Log

Diffy writes a log to `diffy.log` in its data folder (see [Data folder](#data-folder)). It also writes the same lines to the terminal. The log stays on your computer: Diffy never uploads it.

- The log records the start and the stop, the update checks, a database migration, an operation that failed, an error of the live refresh, and the place in the code of a panic. It records no line of a file and no file content. A line that looks like a token or a sensitive header is masked as `[redacted]`.
- The level is `log_level` in [`diffy.toml`](#settings). The default is info.
- At 1 MiB, the file moves to `diffy.log.1`, which replaces the older copy. So the log takes at most 2 MiB.
- If Diffy has no data folder, it writes the log to the terminal only.

### Files that Git filters, and submodules

Diffy runs no filter and no `git-lfs` program. A file that Git stores with LFS counts as unchanged when the pointer that Diffy builds from the worktree file equals the stored pointer. A changed LFS file, and a file with any other `filter` attribute, opens with a limitation and no content diff. A submodule counts as changed when another commit is checked out in it, and it opens as its two commit ids, as `git diff` shows it. Diffy does not read the files in a submodule: open its folder to see them.

A file with a NUL character is binary: Diffy shows a notice in place of its bytes and says, when both files have content, whether they are equal.

A PNG, JPEG, GIF, WebP or BMP file shows its two versions side by side, each with its size. Diffy knows the format from the content, not from the name. An image of more than 16 MiB or 64 million pixels, or an animation of more than 1,000 million pixels in all its frames, shows only its size, and a version that is damaged or is not an image says so. An SVG file is text.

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

In a repository, select **Review** in the menu. A bar opens below the comparison, and each unresolved finding of the file shows below its line.

- **Mark reviewed** marks the open file as reviewed.
- To add a finding, select its lines on the **After** side and click **Add finding**, or click **+** at a line. After **Swap sides** the new version, and so the findings, are on the **Before** side. Write the notes, choose the severity and the category, and click **Save finding**. Escape closes the form and keeps the notes for the next finding. **Cancel** drops them.
- **Resolve** on a finding takes it away from the code.
- **Copy findings** copies all unresolved findings as Markdown.
- **Findings** opens the list of all findings and the progress of the review. There you can reopen a finding, select findings for **Copy selected as Markdown**, and export the review.
- **Close review** hides the bar and the findings. They stay saved.

If clipboard access is blocked, Diffy shows the Markdown in a selectable field for manual copying.

Click **Export as Markdown** in **Findings** to save the whole review as one Markdown file. Choose the file in the save dialog. The report has the repository and what it compares, the export time (UTC), the overview, the review state of each changed file, and each finding with its file, lines, severity, category, state, notes and anchored text. Diffy does not save the report in the repository folder: choose a folder outside it. The copy of findings stays a short list for an agent. The report is the full record, and it puts notes and anchored text in code blocks, so their Markdown is not rendered.

Click **Export as HTML** to save the same report as one HTML page that opens in any browser. The page has no script and loads nothing from the network: its styles are inside the file, and it follows the light or dark theme of the system. Text from files and findings is shown as text, never as HTML.

Diffy highlights supported languages in the side-by-side and unified views. The head file name selects the language, or the base file name when `git difftool` shows a deleted file. JSON and unsupported file types use plain text. Highlighting does not change the diff.

## Known limitations

The [release notes](docs/release-notes.md#known-limitations) list the limits of the whole app and what nobody has checked. These are the limits of single features:

- A pair of files from the start screen starts with the default whitespace mode, as a pair from a second `diffy` does.
- The AppImage is about 90 MB and is not signed. A build from source has the version of its commit, which is a release version on `main`. So a Windows build or an AppImage built from `main` checks the channel of that version at the start, unless `check_updates` is off, and a Linux build that is not an AppImage does not check. Only a build with version 0.0.0 skips the check as a developer build.
- Diffy opens a file of 64 MiB at most, both on disk and as UTF-8 text. For a larger file it shows an error with the limit. In a review, a file that grows over the limit shows as not reviewed.
- The first check of a large LFS file in the worktree reads the whole file and cannot be cancelled. The result is kept while the file does not change.
- The search for renamed files uses its own similarity measure. It agrees with Git on the tests, and it can differ on files with few or very long lines. It looks for renames only between two revisions, not in the worktree. Copies are not detected.
- The canonical diff matches `git diff --histogram`. On a large file with many scattered changes this algorithm is slow. See [the benchmarks](docs/benchmarks.md).

## Contribute

- Read [AGENTS.md](AGENTS.md). The project follows the [dkstack](https://github.com/daniel-kindl/dkstack) rules.
- Each change has one issue, one branch and one pull request. The pull request title is a conventional commit with 50 characters or fewer.
- Pull requests merge with squash only, after each required check passes and a reviewer approves. [AGENTS.md](AGENTS.md) lists the required checks.
- Report a vulnerability as [SECURITY.md](SECURITY.md) says.
- The app icon, the logo Fold, comes from one SVG, `apps/desktop/icons-src/diffy.svg`. To change it, edit the SVG and the same drawing on the About page in `ui/index.html`, run `ui/node_modules/.bin/tauri icon icons-src/diffy.svg -o icons` in `apps/desktop`, and keep only the files that `bundle.icon` in `tauri.conf.json` lists: the tool also writes Android, iOS, macOS and Windows Store files that Diffy does not use.
- The owner decides when to release. A pull request sets the version in the root `Cargo.toml`, `apps/desktop/tauri.conf.json` and `apps/desktop/ui/package.json`, and updates `Cargo.lock` and `package-lock.json` (a build and `npm install` do it). After it merges, the owner, or an agent under the release rule in [AGENTS.md](AGENTS.md), starts the `release` workflow on `main`. No approval follows. The workflow builds the Linux AppImage and the Windows installer, signs both with the minisign key of the environment, checks each signature and signed version against the public key in `tauri.conf.json`, and publishes one release with both. Its `latest.json` lists both platforms, so the AppImage and the installed Windows app update from the same release. A v0.0.x version is a pre-release (map decision Q36). Each release, stable or not, replaces the `latest.json` of the `channel-prerelease` release, so an app on the pre-release channel gets the newest version, and a stable release also becomes the latest release with its own `latest.json` (Q72).
- If the publish job fails at the upload of `latest.json` to `channel-prerelease` after its three tries, the release and its tag exist, and the channel can have no `latest.json`. A new run of the job cannot repair it, because the version check refuses a version that has a tag. The owner repairs it by hand. Download the artifact `diffy-release-manifest` of the run: `gh run download <run id> -n diffy-release-manifest`. Then upload its `latest.json`: `gh release upload channel-prerelease latest.json --clobber`.

## License

Diffy is licensed under either of these licenses, at your option:

- [MIT](LICENSE-MIT)
- [Apache-2.0](LICENSE-APACHE)

See [ADR 0001](docs/adr/0001-license-mit-or-apache-2.md).
