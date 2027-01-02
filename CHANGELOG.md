# Changelog

What is new in each version of Diffy. The app shows this list in **What's new**, and each release on GitHub gets its text from here.

Write one short sentence for each change, about what a person sees. Keep the headings of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.3.0] - 2027-01-02

Review uncommitted work in one click, compare any two versions, and find your projects without typing a path.

### Added

- Review the work that is not committed yet in one click.
- Choose any branch, commit, tag or worktree for **Before** and **After**.
- Compare the working copies of two worktrees, and Diffy follows both.
- Diffy finds your projects and their worktrees.
- Drop a file or a folder on **Before** or **After**, and swap the two.
- Close the file list with the button beside the name of the project, or with Ctrl+B.
- Edit or delete a saved finding.
- A file with a merge conflict has a red **!** in the list.
- The list says how many files the filter hides, and shows them with a click.
- The main actions have icons.
- **What's new** shows the changes of each version.
- Shortcuts for more actions. The menu shows them, and you can change them in **Settings**.

### Changed

- Review without a mode: findings show at their lines, and one button marks a file and opens the next.
- **Findings** is a tab beside the files, with **Copy findings** and **Export** at its end.
- The project is above the file list, and **Before** and **After** are above their sides, with no top bar.
- The first file that is not reviewed opens at once.
- The start screen is in the center, with the name, the folder and the branch of each project.
- A ring at the end of a row marks a reviewed file.
- The file list has a heading for each folder, folds reviewed files away, and can be wider.
- Long lines wrap by default and keep their indent, so you do not scroll sideways.
- **Settings** has every option in one page, and **Options** is gone. The encoding shows only when it is not UTF-8.
- **Swap sides** is between the two sides, and it stays for the next file.
- A check, a download and an install of an update show their progress.
- The search for renamed files is faster, most of all in a large repository.

### Fixed

- A tab that you select again has its file selected, so you can mark it as reviewed.
- Ctrl+W closes an empty tab.
- A path that does not exist gives an error in a Diffy that runs already.
- A worktree in the folder of another one is not in the list of changed files.
- A file with Windows line endings shows only its edited lines when Git converts the line endings.
- A file whose rename is staged shows against its old path, not as a new file.
- The counts in the file list do not depend on the whitespace options.
- The count of the changes says when only the line endings differ.
- A symbolic link shows where it leads, and not the file behind it.
- A file that took the place of a folder opens.
- A submodule that is not checked out shows the staged commit.
- A file opens before the first commit of a repository.
- A deleted file shows as deleted when an ignored file is in its place.
- The links of **About Diffy** are in the center, and **Show** is at the end of each row, also in **Settings**.
- A finding at a wrapped line comes fully into view.
- The scroll bar does not cover the rings of the file list, and the list does not jump when you mark a file.
- **Find** shows its icons, and the two sides stay level while it is open.
- Long line numbers in one column are not cut.
- The window stays smooth while you change its size with a very long file open.
- One column fits the window again after you make it narrower.
- An unknown version gives a short, clear message, and **No match** stands below the search of the projects.
- A file that is only in one of two folders does not show the folder of the other side beside its name.
- The names of the two versions show in full in a narrow window.
- One column has no line in front of **After**.
- **Close comparison** and the close of the window ask for a second press when a finding is not saved.

### Removed

- The dialog **Compare revisions**: **Before** and **After** replace it.
- **Copy selected as Markdown**: **Copy findings** copies all open findings.

## [1.2.0] - 2026-12-29

A review goes from file to file without detours, and long changes are easier to read.

### Added

- **Next unreviewed** opens the next file to review, and **Mark not reviewed** takes a mark back.
- The review has the shortcuts Alt+R, Alt+A and Alt+N.
- Long lines of text files wrap.
- Each finding is a card with a link to its code.
- The start screen lists your last five projects.
- The file list shows the changed lines and the open findings of each file.

### Changed

- **Review** is in the bar.
- The accent color is the violet of the logo.
- Folded lines open 20 at a time.
- A line that was written again has no marks on single words.
- Copied findings quote their lines.

### Fixed

- **Copy findings** writes to the clipboard on Linux.
- A reviewed file that changes loses its mark at once.
- A message of the review goes away when you open another file.

## [1.1.0] - 2026-12-28

A new window with a simple before and after, findings below their lines, and images side by side.

### Added

- An image shows its two versions side by side.
- **Open project** opens a Git repository and lists its changed files.

### Changed

- Removed text is red in **Before**, and added text is green in **After**.
- One bar has the file name, the changes and one menu.
- Write a finding below its line: click **+** at the line.
- **Settings**, **About Diffy** and **Sessions** are pages that fill the window.
- The start screen has one half for **Before** and one for **After**.
- The changed files of a repository are a flat list.
- Diffy has a new logo.
- Diffy has one license, Apache-2.0. The versions up to 1.0.0 keep MIT OR Apache-2.0.

### Fixed

- The links and **Show** work in the AppImage.
- The heading of a binary file or an image no longer says "invalid bytes".
- A new or a deleted file in `git difftool` shows its name.
- A tab that cannot be compared says why and has **Try again**.
- A click on folded lines opens those lines.
- The review scrolls to its message after an export or an error.
- A deleted file in `git difftool` has syntax colors.
- On Windows, the title bar follows the theme of Diffy.
- On Windows, Diffy deletes the installers of earlier updates.
- A comparison of two revisions no longer says "Live".
- A binary file shows a notice in place of broken text.

## [1.0.0] - 2026-12-27

The first version with the complete local workbench: compare files, folders and repositories, review them and export a report.

### Fixed

- On Windows 11 24H2 and later, no console window opens.
- A file that differs only in the line endings of `core.autocrlf` is no longer listed.
- On Windows, `git difftool` opens a new or a deleted file.
- The keyboard focus goes back to **Options** after a dialog closes.
- A screen reader on Windows hears the names of the lists, and that the editors are read-only.
- The contrast themes of Windows show the borders and the marks.
- The panels scroll in a small window.

## [0.2.1] - 2026-12-27

Security fixes for repositories that somebody else made. Update to this version.

### Security

- Diffy refuses a repository with files that could stop it or fill the memory.
- Diffy refuses a repository that shows the files of another folder. A bare repository for dotfiles no longer opens.
- The settings `core.attributesFile` and `core.excludesFile` of a repository have no effect.
- The live review does not follow a link out of the repository.
- On Windows, Diffy refuses a repository that leads to a network path, which could get your credentials.

### Changed

- On Windows, the first window opens in the center and fits the screen.

### Fixed

- The status bar stays in view when the window gets shorter.
- On Windows, a path shows as `C:\work`, and not as `\\?\C:\work`.
- A message about a session goes away when another tab becomes active.
- A strange file name can no longer add Markdown to copied findings.
- `GIT_DIR` and `GIT_WORK_TREE` no longer change which repository opens.

## [0.2.0] - 2026-12-27

Export a review as a report, and compare two folders.

### Security

- A crafted repository can no longer run a program when you open it. Update to this version.

### Added

- Compare two folders, with or without Git.
- Save a comparison of two folders in a session. Version 0.1.0 cannot open it.
- Two folders refresh when their files change.
- Alt+Page Down and Alt+Page Up go to the next and the previous file.
- Export a review as Markdown or as one HTML page.

### Fixed

- A file of more than 64 MiB is refused before Diffy reads it.
- A name shows its hidden characters, so it cannot look like another one.
- A very large file no longer fills the memory in the search for renamed files.
- A repository with no open file no longer shows a sample text.
- A broken submodule no longer stops the list of the changed files.

## [0.1.0] - 2026-12-10

The first stable release.

### Added

- Diffy has an app icon.
- **About Diffy** shows the version, the license and the data paths.
- **Settings** has the appearance, the view and the app.
- The settings are in the file `diffy.toml`.
- A log file records problems, and no file content.
- Portable mode keeps the data in a folder next to the app.

## [0.0.3] - 2026-12-10

### Removed

- Database tables that nothing uses.

## [0.0.2] - 2026-12-10

A test of the update, with no change to the app.

## [0.0.1] - 2026-12-10

### Added

- The first pre-release, for Linux and Windows.
