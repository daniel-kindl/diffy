# User guide

The [README](../README.md) says what Diffy is and how to install it. This page explains each part.

- [Open something](#open-something)
- [The window](#the-window)
- [Review changes](#review-changes)
- [Keyboard](#keyboard)
- [Compare two folders](#compare-two-folders)
- [Choose the versions](#choose-the-versions)
- [View options](#view-options)
- [Sessions](#sessions)
- [Use with Git](#use-with-git)
- [Images, binary files, LFS and submodules](#images-binary-files-lfs-and-submodules)
- [Updates](#updates)
- [Settings](#settings)
- [Data folder](#data-folder) and [log](#log)
- [Known limitations](release-notes.md#known-limitations)

## Open something

Start Diffy and select a project, or give it a path. The commands below call the program `diffy`: use the path of the AppImage, or of `diffy-desktop.exe` on Windows.

- `diffy <left> <right>` compares two files or [two folders](#compare-two-folders).
- `diffy <repo-path>` opens a Git repository and lists its changed files. The first file that is not reviewed opens, compared with `HEAD`. Select another file to open it. Diffy watches the folder: the list and the open file refresh when files change, and **Pause live** in the menu freezes what you see until you resume. The status shows live, paused, stale or error.
- `diffy` with no path opens the start screen. **New comparison** in the menu (**⋯**) opens it too.
  - The list has the last five projects that you opened, then the projects that Diffy finds, each with its worktrees below it. Type a part of the name, the folder or the branch, and press Enter or click one. It opens like `diffy <repo-path>`.
  - Diffy looks for Git repositories in your home folder, four folders deep, and beside your recent projects. It skips hidden folders, links, mounted drives and folders inside a repository. It shows a worktree wherever it is.
  - **Open folder** opens a repository that is not in the list.
  - It has a half for each side, **Before** and **After**. Choose a **File** or a **Folder** in each half, or drop one on it, in any order. When both sides are there, they open like a second `diffy <left> <right>`. A file and a folder do not compare, so the newer choice stays. **Swap sides** moves a choice to the other half.
  - **Paste** compares two texts that you paste.
- `diffy --help` and `diffy --version` print the usage and the version.

Diffy does not change a file or a repository. It writes only its own data folder and a report file that you choose.

## The window

The name of the project and its branch are above the file list. Above each side of the comparison, **Before** and **After** say where each side comes from: the last commit, the working copy, a revision or the path. In a repository, [choose the version](#choose-the-versions) there. **Swap sides** is the button between them. The bar above them has the name and the folder of the open file, the number of changes with a button for the previous and the next one, the next step of a review and the menu (**⋯**). Removed text is red and marked `-`, and added text is green and marked `+`. The file list of a repository or of two folders is on the left. The button beside the name of the project closes and opens it. Drag its edge to change its width, or select the edge and press the arrow keys. A double click sets the width back. **Settings** has the width too. In a narrow window the comparison has one column, and the list opens over it.

The menu has the other actions: a new comparison, **Sessions**, **Settings**, **What's new** and **About Diffy**. **Sessions**, **Settings**, **What's new** and **About Diffy** open a page over the whole window. Escape closes the menu and the page. The status line at the bottom shows only when it has something to say, such as the live status, an error or an update.

When Diffy cannot compare the input of a tab, the tab gives the reason. **Try again** reads the files again.

## Tabs

The window has one tab for each comparison or review. The tabs show when there is more than one. **New comparison** opens an empty tab. **Close comparison** closes the active one, and the last tab is emptied instead of removed. With a finding that is not saved, the first press shows the finding, and the second one closes the comparison without it. The close of the window does the same.

A second `diffy <left> <right>` or `diffy <repo-path>` opens its input in a new tab. If a tab already shows it, that tab is selected. A project, two files or two folders from the start screen open in the same way.

What you open from inside the window replaces what the active tab shows. That means pasted text, a restored session and a revision comparison. A tab in the background keeps its comparison and its review. Diffy watches the repository or the two folders of the active tab only, and reads it again when you select the tab.

Tabs are not saved with a session. The selected file of a tab is not remembered when you switch.

## Review changes

A repository always has its review. Each unresolved finding of a file shows below its line, and the list on the left has two tabs: **Files** and **Findings**.

The line below the tabs fills with the reviewed files and has their number. In **Files**, the files are under a heading for each folder. A red **!** marks a file with a merge conflict that is not resolved, and the filter can show only these. The reviewed files are under **Reviewed** at the end, which is closed at first. A search also finds them, each in its folder. A line above the list, such as **2 hidden files**, says how many files the filter hides. Select it to show them all. Each file has a ring that you fill to mark it as reviewed, the number of its unresolved findings and its added (`+`) and removed (`−`) lines, as `git diff --numstat` counts them: the whitespace options do not change them. A binary file and a file of more than 1 MiB have no count.

- **Mark reviewed** marks the open file as reviewed and opens the next file of the list that is not. After the last file it goes on at the start. The ring of a file marks it too, and takes the mark back. The file then keeps its place until you leave the list. A file that changes after the mark loses it.
- To add a finding, click **+** at a line, or select the lines on the **After** side and choose **Add finding** in the menu. After **Swap sides** the new version, and so the findings, are on the **Before** side. Write the notes, choose the severity and the category, and click **Save finding**. Escape closes the form and keeps the notes for the next finding. **Cancel** drops them.
- **Resolve** on a finding takes it away from the code.
- **Edit**, the pencil on a finding, opens it in the same form, where you change its notes, its severity and its category. Its lines stay. **Delete** in the form removes the finding: press it two times. A resolved finding must be reopened first.
- **Copy findings**, at the end of **Findings**, copies all unresolved findings as Markdown. Each one has its file, its lines, the text of the lines (20 at most) and the notes. It says whether the lines are of the working copy or of a commit.
- **Findings** has all findings under the names of their files. Click one to go to its lines. The button beside it resolves it. The resolved ones are in a group at the end, where you can reopen them.

If clipboard access is blocked, Diffy shows the Markdown in a field in **Findings**, for copying by hand.

Select **Export** > **Markdown** in **Findings** to save the whole review as one Markdown file. Choose the file in the save dialog. The report has the repository and what it compares, the export time (UTC), the overview, the review state of each changed file, and each finding with its file, lines, severity, category, state, notes and anchored text. Diffy does not save the report in the repository folder: choose a folder outside it. The copy of findings stays a short list for an agent. The report is the full record, and it puts notes and anchored text in code blocks, so their Markdown is not rendered.

Select **Export** > **HTML** to save the same report as one HTML page that opens in any browser. The page has no script and loads nothing from the network: its styles are inside the file, and it follows the light or dark theme of the system. Text from files and findings is shown as text, never as HTML.

## Keyboard

| Keys             | Action                              |
| ---------------- | ----------------------------------- |
| F3, Alt+Down     | Next change                         |
| Shift+F3, Alt+Up | Previous change                     |
| Alt+Page Down    | Next changed file                   |
| Alt+Page Up      | Previous changed file               |
| Alt+R            | Mark the file as reviewed or not    |
| Alt+N            | Next file that is not reviewed      |
| Alt+A            | Add a finding at the selected lines |
| Alt+C            | Copy findings                       |
| Alt+S            | Swap sides                          |
| Alt+1            | One column or side by side          |
| Alt+W            | Wrap long lines or not              |
| Ctrl+B           | Close or open the file list         |
| Ctrl+T           | New comparison                      |
| Ctrl+W           | Close comparison                    |
| Ctrl+,           | Settings                            |
| Ctrl+F           | Find                                |
| Ctrl+G           | Go to line                          |
| F6               | Switch the side                     |

To change the keys of an action, open **Shortcuts** in [Settings](#settings), select the keys and press other ones. Escape keeps the old ones. Keys that another action has are refused. A shortcut is a function key, or Ctrl or Alt with another key. Alt with an arrow, Ctrl+F, Ctrl+G and F6 stay as they are. Cmd works as Ctrl.

The file keys follow the order of the folders and stop at its ends. A reviewed file keeps its place in that order. They pass over the files of two folders that are identical or equal, and the ones that a filter hides. The review keys work in a repository.

Tab always moves the focus, so there is no keyboard trap.

## Compare two folders

`diffy <old-folder> <new-folder>` and a **Folder** in each half of the start screen compare two folders, with or without Git. The file list shows every file of both folders as a tree, and each folder row has its counts. The status of a file is one of these:

- **Added**, **Deleted** or **Modified**. A binary file is compared by its bytes.
- **Identical**: the bytes are equal.
- **Equal, bytes differ**: the bytes differ, but the diff view shows no difference: only the encoding differs, or the whitespace, CR and blank line options hide the rest. A pair of more than 8 MiB that differs only in blank lines shows as modified. A change of these options compares the folders again.
- **Renamed**: only upper and lower case in the path changed. Windows only: other systems show such a pair as deleted and added.
- **Not compared**: Diffy cannot read the file or its folder, or it is not a regular file, such as a pipe.

The search, the status filter and the generated-file patterns work as for a repository, and hidden files stay counted. An empty folder shows as a row of its own.

The first file with a difference opens when the comparison is complete. Select another file to open it, with the same view options. Diffy reads the file again at that moment.

- A file that only one folder has opens against an empty side.
- A symbolic link opens as the place it points to. A file that was not compared shows the reason.

These rules apply to the whole comparison:

- **Use .gitignore rules** is off at first. When it is on, the `.gitignore` files inside the two folders apply and `.git` is left out. A file is left out only when each side that has it ignores it.
- A symbolic link is compared by the place it points to. Diffy does not follow it.
- Diffy compares at most 100,000 files and folders on each side, and gives an error above that.
- **Stop comparing** ends a long comparison. **Compare again** reads every file again, and the open file too.
- Diffy watches both folders: the list and the open file refresh when files change, and **Pause live** and **Resume live** work as for a repository. A refresh reads a file again only when its size or its times changed. A comparison that you stopped does not refresh. When the refresh takes long, it comes less often.

## Choose the versions

In a repository, **Before** and **After** are lists of versions. Click one, or press Enter on it, and choose:

- **Review uncommitted work**: the last commit against the working copy. A project opens with this comparison. A file whose rename is staged shows against its old path, also with some edits.
- **Working copy**: the files in the folder now. When the repository has more than one worktree, each one is in the list with its branch, and Diffy finds them itself. Choosing another one shows the files of that folder.
- **Last commit**.
- A branch, a commit or a tag, the newest first.

Type to search the names, the messages and the ids of the newest 200 commits. An older commit or an expression such as `HEAD~2` also works: type it and press Enter.

When you choose a working copy for a side and the other side has it, the two change places.

Diffy resolves a name to a commit when you choose it, and shows its id beside the name. A branch that moves later does not change what you see. **Last commit** beside the working copy has no id: it follows your next commit.

**A commit and the working copy** show the commits since then together with the work that is not committed. The comparison is live. A file that a commit renamed without an edit, and that did not change after it, shows as renamed. Each other rename, also one that is only staged, shows as a deleted and an added file.

**Two working copies** show how the files of two worktrees differ now, committed or not. A file that a side ignores is no part of that side. Diffy follows both folders. Findings are on the lines of **After**. When the two change places, the findings and the review stay with their folder. The two have one review, also when you choose them in the other order another time. A reviewed file needs a new review when it changes in either folder. When one of the two worktrees is removed, Diffy says so, and you can choose another version in its place.

**Two commits** have no live status, because they do not change. The list shows the changed files with exact renames first. A search then looks for renamed files that also have edits (at least half of the larger file in shared lines). You can stop it with **Stop looking for renames**. The search reads 256 MiB at most: it leaves out a file that does not fit, and says that it may have missed some. A search of more than 1,000,000 file pairs is skipped.

Each pair of versions has its own review. A saved session keeps its versions, and a restore opens them again. If a commit is gone, the uncommitted work shows and a note says so. If a worktree is gone, nothing opens and a note says so.

## View options

**Comparison** in [Settings](#settings) has these options. They change what the view shows, in the open comparison and in the next ones. They never change the canonical diff or the anchors of a finding.

- **Layout**: the two sides side by side, or **One column** with the removed and the added lines. A narrow window starts with one column.
- **Wrap long lines**: always (the default), in text files or never. A text file is Markdown, plain text, reStructuredText, AsciiDoc, Org or TeX, or a file such as `README`.
- **Indent wrapped lines**: on by default. The next rows of a wrapped line start at the indent of the line. Turn it off if a screen reader reads the wrong rows of a wrapped line.
- **Show all lines**: the unchanged lines are not folded.
- **Lines around a change**: how many unchanged lines stay around a change (0 to 50, 3 by default). Click the folded lines, or press Enter on them, to show 20 lines more at each change.
- **Changes in a line**: words, characters or off. A line with less than half of its text in common has no marks.
- **Whitespace**: show its changes, ignore it at the end of a line, ignore the amount or ignore it.
- **Ignore blank lines** and **Ignore CR at the end of a line**. A line ending that Git converts itself, such as with `core.autocrlf`, never shows as a change. When only the line endings of a file differ, the count of its changes says so. A hunk of blank lines only stays in the list so the two sides stay aligned, and it is not marked.
- **Profile**: save the settings under a name, apply them later and delete them. **None** goes back to your settings. A profile changes the open comparison only. A profile holds the whitespace mode, the CR and blank-line options, the changes in a line and the context. It also holds whether generated files are listed, and your patterns for them. A session keeps the same settings.

## Sessions

Select **Sessions** in the menu. **Save current** keeps a comparison of two files, a comparison of two folders, or a changed file of a repository with its review. Each session in the list has **Open**, **Rename** and **Delete**. Press **Delete** two times. A session of two folders keeps the folders, the view settings, the filters of the list and the open file, if the list has it, and compares the folders again when you open it. If a folder is missing, Diffy says which one and opens nothing. An older version of Diffy lists such a session but cannot open it. A comparison of pasted text cannot be saved yet.

## Use with Git

`git difftool` passes two paths, so it works with `diffy <local> <remote>`. Set it up once, with the full path of the AppImage or of `diffy-desktop.exe` in place of `diffy`:

```sh
git config --global diff.tool diffy
git config --global difftool.diffy.cmd 'diffy "$LOCAL" "$REMOTE"'
git config --global difftool.prompt false
```

The older text is on the left and the text of the worktree is on the right. `git difftool` alone compares with the staged text, and `git difftool HEAD` compares with the last commit. A new or a deleted file has an empty side. Git waits for the command of each file: with no Diffy window open, it waits until you close the window. With one open, the file opens in a new tab and Git goes on.

## Images, binary files, LFS and submodules

Diffy runs no filter and no `git-lfs` program. A file that Git stores with LFS counts as unchanged when the pointer that Diffy builds from the worktree file equals the stored pointer. A changed LFS file, and a file with any other `filter` attribute, opens with a limitation and no content diff. A submodule counts as changed when another commit is checked out in it, and it opens as its two commit ids, as `git diff` shows it. Diffy does not read the files in a submodule: open its folder to see them.

A file with a NUL character is binary: Diffy shows a notice in place of its bytes and says, when both files have content, whether they are equal.

A PNG, JPEG, GIF, WebP or BMP file shows its two versions side by side, each with its size. Diffy knows the format from the content, not from the name. An image of more than 16 MiB or 64 million pixels, or an animation of more than 1,000 million pixels in all its frames, shows only its size, and a version that is damaged or is not an image says so. An SVG file is text.

A byte order mark sets UTF-8 or UTF-16. With no mark and no selection, a file is UTF-8, and Diffy shows where invalid bytes start. The encoding of a side shows below the name of the file when it is not UTF-8, when the file has invalid bytes or when it looks like a binary file. You can select a legacy encoding there. Diffy never guesses an encoding. **Swap sides** swaps the sides, and each source stays with its input.

Diffy highlights supported languages in the side-by-side and unified views. The head file name selects the language, or the base file name when `git difftool` shows a deleted file. JSON and unsupported file types use plain text. Highlighting does not change the diff.

## Updates

Diffy checks for a newer version once at start, and again when you select **Check for updates** in **About Diffy**. The check at start says something only when there is a newer version. Diffy never installs an update without your OK: select **Install and restart** in the status bar. Diffy downloads the update and shows how much is there, checks its signature and the version that the signature names, and only then installs it. On Linux, only the AppImage updates itself. A v0.0.x build uses the pre-release channel, and a release uses the stable channel. If the download breaks off or the signature does not match, Diffy keeps the installed version and shows the error in the status bar. On Linux, an AppImage that does not install is also put back. On Windows, the installer runs after Diffy closes, so the installer shows its own error. If an update did not install, Diffy says so at the next start.

At the first start after it installed an update, Diffy opens **What's new**. It has the changes of the installed version, with the fixes in one row that opens, and the earlier versions below. You find it in the menu at any time. A build that is not a release also shows the changes that are not released yet.

## About

Select **About Diffy** in the menu to see:

- The version, the build commit, the build date, and whether this is a release build or a local build.
- The license (Apache-2.0) and links to the repository, the release notes, the issue tracker, the license and the third-party notices. The notices link goes to the dependency graph of the repository on GitHub. Each link opens in your browser.
- The update channel, with **Check for updates**.
- The data mode and the paths of the data folder, the database, `diffy.toml` and the log. **Show** opens the folder in the file manager and selects the file when it exists.

**Copy** copies the version, the build, the system and the paths as text for a bug report. It holds no file content. A path can contain your user name.

## Data folder

Diffy keeps its database (`diffy.db`), which also has the paths of the recent projects, the copy of the database before a migration, its [settings](#settings) (`diffy.toml`), the state of an update and its [log](#log) in one data folder. Diffy never uploads them.

- By default, the data folder is the app data folder of the system: `~/.local/share/dev.diffy.app` on Linux, and `%APPDATA%\dev.diffy.app` on Windows.
- Portable mode: make a folder named `diffy-data` next to the app, then start Diffy. On Linux, put it next to the AppImage file. On Windows, put it next to `diffy-desktop.exe`, for example in `%LOCALAPPDATA%\Diffy`. Diffy then keeps its database, its settings, its update state and its log in that folder. It does not copy the data of the app data folder.
- An update keeps the `diffy-data` folder. The AppImage update replaces only the AppImage file, and the Windows installer removes only its own files.
- If Diffy cannot write to the `diffy-data` folder, it shows the reason in the status bar and saves no sessions, reviews or profiles until the next start. It does not use the app data folder in its place.
- The web view keeps its own files in the app data folder of the system, also in portable mode (on Windows, in `%LOCALAPPDATA%\dev.diffy.app`).

## Settings

Select **Settings** in the menu, or press Ctrl+, to change the settings. The page has four parts: **Comparison** with the [view options](#view-options), **Files** with the width of the file list and the patterns of generated files, **Shortcuts** with the [keys](#keyboard) of each action, and **App** with the theme, the update check, the log level and the data folder. Each change applies at once and is saved. A value that is not valid shows its error next to the field and is not saved. **Reset** sets the part that shows back to its defaults: press it two times.

Diffy keeps its settings in `diffy.toml` in its data folder. You can also edit the file by hand while Diffy is closed. Diffy reads it at start. A missing file or a missing key means the default.

```toml
[appearance]
theme = "system"            # system, light or dark

[view]
mode = "side_by_side"       # side_by_side or unified: the view at start
context_lines = 3           # 0 to 50: the unchanged lines around a change
intraline = "word"          # off, word or character: the changes in a line
wrap = "always"             # always, text or never: the wrap of long lines
wrap_indent = true          # false: the next rows of a wrapped line start at the left
all_lines = false           # true: the unchanged lines are not folded
whitespace = "exact"        # exact, trailing, amount or all: the whitespace to ignore
ignore_blank_lines = false  # ignore a change of blank lines only
ignore_cr = false           # ignore a CR at the end of a line
generated_globs = []        # patterns of generated files, for example ["dist/**"]
list_width = 288            # 220 to 900: the width of the file list in pixels

[keys]                      # the actions that have other keys than the default
# swap_sides = "Ctrl+Shift+S"

[app]
check_updates = true        # check for a newer version at start
log_level = "info"          # error, warn, info, debug or trace
```

- Diffy writes the file only when you change a setting or the width of the file list. It writes a temporary file and then renames it, so a crash does not leave half a file.
- A key that Diffy does not know, and each comment, stays in the file. Only the comments of a shortcut go away with it, when it gets its default keys back.
- A value that is not valid gets its default, and the status bar names it. A file that is not valid TOML gets the default settings. Diffy does not change the file until you change a setting. Then it keeps the old file as `diffy.toml.invalid` (or `diffy.toml.invalid.2` when that copy exists). A file that Diffy cannot read is never changed: a change then lasts until Diffy closes.
- A view profile or a restored session does not change the file.
- The names in `[keys]` are `next_change`, `previous_change`, `next_file`, `previous_file`, `mark_reviewed`, `next_to_review`, `add_finding`, `copy_findings`, `swap_sides`, `one_column`, `wrap_lines`, `file_list`, `new_comparison`, `close_comparison` and `settings`.
- A new log level applies at the next start. **App** also shows the [data folder](#data-folder).
- **Check for updates** always runs when you select it, also when `check_updates` is off.
- Saved sessions, reviews and view profiles stay in the database.
- Older versions kept the theme, the changes in a line and the patterns in the storage of the web view. A version from v0.1.0 on moves them, at its first start, into `diffy.toml`. A value that the file already has wins.

## Log

Diffy writes a log to `diffy.log` in its data folder (see [Data folder](#data-folder)). It also writes the same lines to the terminal. The log stays on your computer: Diffy never uploads it.

- The log records the start and the stop, the update checks, a database migration, an operation that failed, an error of the live refresh, and the place in the code of a panic. It records no line of a file and no file content. A line that looks like a token or a sensitive header is masked as `[redacted]`.
- The level is `log_level` in [`diffy.toml`](#settings). The default is info.
- At 1 MiB, the file moves to `diffy.log.1`, which replaces the older copy. So the log takes at most 2 MiB.
- If Diffy has no data folder, it writes the log to the terminal only.
