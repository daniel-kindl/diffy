# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
v0.1.0 is the first stable release. The versions before it were pre-releases. The [release notes](docs/release-notes.md) say what Diffy does and its known limitations.

## [Unreleased]

### Added

- **Before** and **After** of a repository are lists of versions with a search: the working copy, the last commit, branches, commits and tags.
- **Review uncommitted work** shows the work that is not committed and opens its review.
- A branch, a tag or a commit compares with the working copy. The comparison is live, has its own review and can be saved.
- The worktrees of a repository are in the list, with their branches.
- A button at the start of the bar, or Ctrl+B, closes and opens the file list.
- Diffy finds your projects and their worktrees. The start screen lists them with a search.
- The actions in the menu, the filter, the start screen and a finding have icons.
- Drop a file or a folder on **Before** or **After** on the start screen, and swap the two before they open.

### Changed

- The review of a repository is always there, without **Review** in the bar. One button marks a file as reviewed and opens the next, each file has a box for its mark, and **Findings** is a tab beside the files.
- Long lines wrap in every file by default, and not only in text files. **Wrap long lines** changes it, and a value that you chose stays.
- **Options** has groups, with a switch for each setting that is on or off. **One column** is in **Options** and not in the menu.
- **Swap sides** is between the two sides, and it stays for the next file of a repository.
- A check, a download and an install of an update show that they run, in the status bar and in **About Diffy**.

### Fixed

- A symbolic link shows where it leads, as in Git, and not the file behind it.
- A file in the place of a folder opens, and so do the files that were in the folder.
- A submodule that is not checked out shows the commit that is staged.
- A file opens before the first commit of a repository.
- A deleted file shows as deleted when an ignored file is in its place.
- The links of **About Diffy** are in the center.
- The card of a finding at a wrapped line comes fully into view when it gets the focus.

### Removed

- The dialog **Compare revisions**. The lists of versions replace it.
- **Copy selected as Markdown** for single findings. **Copy findings** copies all that are not resolved.

## [1.2.0] - 2026-12-29

A review goes from file to file without detours, long changes are easier to read, and the window has the violet of the logo. The database has no new migration.

### Added

- **Mark not reviewed** takes the reviewed mark of a file back, and **Next unreviewed** opens the next file to review.
- The review has shortcuts: Alt+R marks the file, Alt+A adds a finding and Alt+N opens the next file to review.
- **Wrap long lines** in **Options** and in **Settings** wraps the lines of text files, of every file or of none. Text files, such as Markdown, wrap by default. The two sides stay level.
- A finding in **Findings** is a card with its severity, and its file and lines are a link to the code.
- The start screen lists the last five projects, and a click opens one (#688).
- The file list of a repository shows the added and removed lines and the unresolved findings of each file, and how many files are reviewed (#688).
- The bar shows the folder of the open file beside its name (#688).

### Changed

- **Review** is a button in the bar. Before, it was in the menu (#688).
- The accent color is the violet of the logo. Before, it was blue (#688).
- A click on folded lines shows 20 lines more at each change, and the change stays in its place. Before, it showed all of them and went to the first one.
- A line that was written again has no marks on its words: they marked everything but a few words that were equal by chance.
- The copied findings quote their lines, and they say when the lines are of the working copy. Before, they named only the last commit, which can have other lines.

### Fixed

- **Copy findings** and **Copy selected as Markdown** write to the clipboard on Linux. Before, Diffy said that the clipboard access failed and showed the Markdown to copy by hand.
- A file that changes after you marked it as reviewed loses its mark at once, also while another file is open. Before, the mark stayed until the list was read again. The count of the findings that no longer fit follows the file in the same way.
- A message of the review, such as "Marked as reviewed.", goes away when you open another file.

## [1.1.0] - 2026-12-28

A new window with a simple before and after, red and green sides, findings below their lines and images side by side. Diffy now has one license, Apache-2.0. The database has no new migration.

### Added

- An image shows its two versions side by side, each with its width, height and size (#645). It works for PNG, JPEG, GIF, WebP and BMP files in a repository, between two revisions, in two folders and in a pair of files.

### Changed

- Diffy has one license, Apache-2.0 (#670). The versions up to 1.0.0 keep MIT OR Apache-2.0.
- Diffy has a new logo: a letter D folded from one sheet, on violet (#659). The app icon and **About Diffy** show it.
- The window shows a simple before and after (#650). One bar has the file name, the changes and one menu (**⋯**) with every other action. The two versions have the headings **Before** and **After**. **Options** opens beside the comparison, and **Compare revisions** opens a dialog.
- **Settings**, **About Diffy**, **Sessions** and the comparison of pasted text are pages that fill the window (#651). Each saved session has its own **Open**, **Rename** and **Delete**.
- A review shows its findings below their lines (#652). Select the lines, or click **+** at a line, and write the finding there: no line number is typed. A bar has **Mark reviewed**, **Add finding**, **Copy findings** and **Close review**. **Findings** has the list, the progress and the exports.
- A changed line is red in **Before** and green in **After**, with the changed words in a darker tint (#669). Before, both sides were yellow.
- The headings of a repository file say **Last commit**, **Working copy** or the revision in place of the path (#669). The bar has the name of the file, and the tooltip has the full source.
- The card of a finding has the finding as its main text, its severity as a label, and **Resolve** as a button (#669).
- The changed files of a repository are a flat list, with the folder after the name (#650). Two folders keep their tree.
- The tabs show only with more than one comparison, and the status line only when it has something to say (#650). In a narrow window the comparison has one column.
- With no input, Diffy opens a start screen with a half for each side (#650, #651). Choose a file or a folder for **Before** and for **After**, in any order, or paste two texts. Before, it opened a sample. **Open project** there opens a Git repository and lists its changed files (#667).
- The theme button is gone (#650): change the theme in **Settings**. **Check for updates** is in **About Diffy** only.

### Fixed

- In the AppImage, the links of **About Diffy** and **Show** open the browser and the file manager (#665). Before, these programs got the libraries of the AppImage and stopped at once, with no message.
- The heading of an image no longer says "invalid bytes from offset 0" (#669).
- The headings of a binary file no longer say "invalid bytes from offset" (#678).
- A new or a deleted file in `git difftool` names the tab and a saved session with its own name, and the side without a file says **No file** (#678). Before, the tab said "null".
- When the input of a tab cannot be compared, the tab says why, and **Try again** reads the files again (#651). Before, the comparison of the tab before it stayed in the window.
- A click on a row of folded lines opens those lines also when a change before it has more lines on one side (#650).
- After an export, a copy or a failed action of the review panel, the panel scrolls to the message (#627). Before, the reason for a refused export could be out of view.
- A deleted file in `git difftool` has the syntax colors of its language (#629).
- On Windows, the title bar follows the theme that you select in Diffy (#631). Before, it always followed the theme of the system.
- On Windows, Diffy deletes the installers of earlier updates from the temp folder at the start (#635). Before, each update left about 7 MB there.
- A comparison of two revisions shows no live status and no **Pause live** button (#639). Before, the status said "Live", though two commits do not change.
- A binary file of a repository, or one that you open directly, shows a notice in place of its bytes, as in a comparison of two folders (#644). Before, it showed broken text.

## [1.0.0] - 2026-12-27

The first version with a complete local workbench: file, folder and repository comparison, reviews with reports, sessions and signed updates. The database has no new migration.

### Fixed

- Diffy opens no console window on Windows 11 24H2 and later (#624). In a terminal, the usage and the errors still show. An older Windows 11 still opens the console window. The log now records the place in the code of a panic after the start.
- A file that differs from Git only in the line endings that `core.autocrlf` makes is no longer listed as modified (#614). Diffy now takes this one setting from the Git settings of the computer and the user. Git for Windows turns it on for the computer.
- On Windows, `git difftool` opens a new or a deleted file against an empty side (#620). Before, it opened nothing. A saved session with such a side opens again, also on Linux.
- The message about an update that did not install ends its first sentence before "Nothing was changed." (#621).
- After **About** or **Settings** closes, the keyboard focus goes back to **Options** (#621).
- A screen reader on Windows hears that the comparison editors are read-only. The file list, the findings list, each finding and the About dialog have a name (#621).
- In a contrast theme of Windows, a primary button has a border, the open file and the focused editor have a mark, only the active tab has an underline, and the blank space between changes keeps its hatch (#621).
- The panel of **Options**, **Sessions** or **Profile** scrolls when a small window has no room for all of it (#621). Before, it went past the window.
- A harmless resize message of the browser engine is no longer an error in `diffy.log` (#621).

## [0.2.1] - 2026-12-27

Security fixes for repositories that somebody else made, and fixes for the window on Windows. Update to this version. The database has no new migration.

### Changed

- On Windows, the first window opens in the center of the screen and fits in its work area (#609). On Linux, the window system can decide this. Before, the status bar was behind the task bar on a small screen.

### Fixed

- When the window gets shorter, the editors follow and the status bar stays in the window (#609). Before, the editors kept their height and the page scrolled.
- On Windows, a path of a repository or of two folders shows as `C:\work`, not as `\\?\C:\work` (#609). This includes the reports.
- A message about a session goes away when another tab becomes active (#609).
- **Copy selected findings as Markdown** and **Copy unresolved findings as Markdown** keep each file name in its code span, on its line (#612). A line break or a hidden character in the name shows as `�`. Before, a name with a backtick or a line break could add other Markdown to the copy.
- `GIT_DIR` and `GIT_WORK_TREE` in the environment no longer change which repository opens. Diffy opens the repository of the folder.

### Security

- Diffy checks the files of a repository before it opens it. It refuses a repository with a pipe or a device in the place of a file that Git reads, or with a settings or rules file of more than 16 MiB, because the read of it could go on without an end or fill the memory.
- Diffy refuses a repository whose `core.worktree` setting names a folder that does not belong to it. A repository from somebody else could show the files of another folder. A submodule and a linked worktree open as before. A repository that has its files in another folder on purpose, such as a bare repository for dotfiles, no longer opens.
- The settings `core.attributesFile` and `core.excludesFile` of a repository have no effect, because they name a file outside it.
- The live review does not follow a link in the repository, so it does not watch folders outside it.
- On Windows, Diffy refuses a repository on a local drive that leads to a network path, also through a link in the worktree, because Windows would send the credentials of the user to that server.

## [0.2.0] - 2026-12-27

Report export and the comparison of two folders. An installed v0.1.0 updates itself to it on the stable channel (Q72). The database has no new migration.

### Added

- Compare two folders, with or without Git (#539): `diffy <old-folder> <new-folder>` or **Open folders**. The file list shows each file of both folders as added, deleted, modified, identical, or equal with different bytes, with the counts of each folder. The search and the filters work. `.gitignore` rules apply only when you turn them on. Select a file to open it in the diff view (#540). A binary file shows a notice and no text.
- Save and restore a comparison of two folders in a session, with the view settings, the filters and the open file (#541).
- Two folders refresh when their files change, with the pause and the status of the live review (#541).
- Go to the next or the previous changed file with Alt+Page Down and Alt+Page Up, in a repository and in two folders (#540).
- **Export review as Markdown**: save the whole review of a repository as one Markdown file that you choose in the save dialog (#536). The report has the repository and what it compares, the export time, the overview, the review state of each changed file, and each finding with its anchored text. Diffy refuses a file in the repository.
- **Export review as HTML**: save the same report as one self-contained HTML page (#537). It has no script, loads nothing from the network, follows the light or dark theme of the system, and shows text from files and findings only as text.

### Fixed

- A file of more than 64 MiB is refused before Diffy reads it (#594). Before, Diffy loaded the whole file and refused it after that, so a very large file could fill the memory.
- A file or folder name shows each hidden character, and each character that changes the direction of the text, as its code, for example `[U+202E]` (#596). Before, `invoice-<U+202E>txt.exe` looked like another name in the file list, the tabs and the list of saved sessions. The exported reports replace such a character with `�`.
- The search for renamed files checks the size of each file before it reads it (#598). It leaves out a file that does not fit in the rest of its 256 MiB, and goes on with the others. Before, one very large file could fill the memory.
- A repository tab with no open file says "Select a file in the list.", or that there are no changed files (#600). Before, it showed a sample text that looked like a change of the repository.
- A broken submodule no longer stops the whole list of the changed files (#604). The list follows `diff.ignoreSubmodules` and the `ignore` setting of a submodule, as Git does.

### Security

- The list of the changed files no longer runs the Git filters that a submodule configures (#604). Before, a crafted repository could run a program on your computer when you opened it in Diffy. Update to this version. Diffy still shows a submodule whose commit changed, and it does not show edits inside a submodule.

## [0.1.0] - 2026-12-10

The first stable release. It checks the stable channel for updates (Q72). An installed v0.0.x pre-release updates itself to it.

### Added

- An app icon in each size that the AppImage, the Windows installer and the window use. It replaces the blue square of the first builds (#575).
- An About page: **Options** > **About Diffy** (#565). It shows the version, the build commit and date, the license, the update channel and the data paths, opens a folder or a project link with a fixed target, and copies the details for a bug report.
- A Settings dialog: **Options** > **Settings**, or Ctrl+, (#564). It has the Appearance, View and App sections, saves each change at once, and resets a section after a second press.
- A settings file, `diffy.toml`, in the data folder (#563). It holds the theme, the view and the context lines at start, the changes in a line, the generated-file patterns, the update check at start and the log level. The values that the web view kept move into it once.
- A log file, `diffy.log`, in the data folder, with a size limit of 2 MiB (#543). It records no file content and masks tokens.
- Portable mode: when a folder named `diffy-data` is next to the app, Diffy keeps its database and its update state there (#562). If Diffy cannot write to that folder, it says so in the status bar and saves no sessions, reviews or profiles for the run.

## [0.0.3] - 2026-12-10

### Removed

- The database tables and the column that no code uses: the checkpoint tables and the tables of the removed remote review. Migration 9 drops them. The copy of the database that Diffy writes before a migration keeps them.

## [0.0.2] - 2026-12-10

### Changed

- No change to the app. v0.0.1 updates itself to this version (map decision Q36).

## [0.0.1] - 2026-12-10

### Added

- The first pre-release, with a Linux AppImage and a Windows installer.
