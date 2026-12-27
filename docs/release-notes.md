# Release notes

These are the notes for v1.0.0 and the releases before it. Each release has a Linux AppImage and a Windows installer (map decision Q11).

## New in v1.0.0

Diffy 1.0 is a stable local workbench: it compares files, folders and repositories, keeps a review and exports it as a report, and updates itself.

- On Windows, `git difftool` opens a new or a deleted file against an empty side (#620).
- On Windows 11 24H2 and later, no console window opens next to the app (#624).
- The keyboard focus, the names for a screen reader, contrast themes and small windows work better, above all on Windows (#621).
- A file that differs only in the line endings of `core.autocrlf` is no longer listed as modified (#614).

An installed v0.1.0 or later updates itself to v1.0.0. The database has no new migration after v0.1.0. The [changelog](../CHANGELOG.md) has the full list.

## New in v0.2.1

- Security: Diffy checks a repository before it opens it. In v0.2.0 and before, a crafted repository can stop Diffy or fill its memory, can show files of another folder as its own, and on Windows can make Windows send your credentials to a server. Update to get this fix.
- A repository that has its files in another folder on purpose, such as a bare repository for dotfiles, no longer opens.
- On Windows, the first window fits in the screen, the status bar stays in the window, and a path shows without `\\?\` (#609).

An installed v0.1.0 or v0.2.0 updates itself to v0.2.1. The database has no new migration.

## New in v0.2.0

- Export a review as a Markdown file or as one self-contained HTML page (#536, #537).
- Compare two folders, with or without Git (#539). You can open a file pair, save and restore the comparison in a session, and see changes to the files live (#540, #541).
- Security: the list of the changed files no longer runs the Git filters that a submodule configures (#604). In v0.1.0 and before, a crafted repository can run a program on your computer when you open it in Diffy. Update to get this fix. Diffy does not show edits inside a submodule.

An installed v0.1.0 updates itself to v0.2.0. The database has no new migration. v0.1.0 cannot open a session of two folders that v0.2.0 saved. The [changelog](../CHANGELOG.md) has the full list.

## What it does

- Compares two files and two pasted texts, side by side or unified, with word and character changes inside a line. You open the two files from the command line or with **Open files**, which shows the file dialog of the system.
- Opens a Git repository, lists its changed files as a folder tree with search, status and reviewed filters, and hides generated files (they stay counted). The list stays fast with tens of thousands of changed files.
- Compares two folders, with or without Git, and lists each file as added, deleted, modified, identical, or equal with different bytes.
- Compares two revisions of a repository and finds renamed files that also have edits.
- Keeps a review: reviewed files, findings with anchors, a progress overview, a Markdown copy of the findings for an agent, and an export of the whole review as Markdown or HTML.
- Watches the repository and refreshes. You can pause it.
- Saves and restores sessions (of two files, of two folders, and of a changed file of a repository) and named view profiles.
- Keeps the window responsive while it computes a long comparison, for example of two 50 MB files. The status says **Comparing…** until the result is shown.
- Keeps its data in one folder: the app data folder of the system, or a `diffy-data` folder next to the app (portable mode). The web view keeps its own files in the app data folder of the system, also in portable mode (see the [README](../README.md#data-folder)).
- Writes a log, `diffy.log`, in its data folder. The log holds no file content and stays on your computer.
- Has an About page (**Options** > **About Diffy**) with the version and build, the update channel, the data paths and **Copy details** for a bug report.
- Has a Settings dialog (**Options** > **Settings**, or Ctrl+,) for the theme, the view, the update check and the log level. Diffy keeps the settings in `diffy.toml` in its data folder.
- Reads only. It does not change a file or a repository.

Diffy is local only (map decisions Q96 and Q98). It has no GitHub or OneDev features: no sign-in, no servers, no pull requests, no discussions and no publishing. The code was removed from the repository (ADR 0007).

## Known limitations

These are known and accepted for v1.0.0.

- **SmartScreen (Q6).** The Windows packages are not signed with Authenticode. Windows SmartScreen shows a warning when you run them. The owner decided not to apply for or pay for a certificate.
- **A replaced open still uses the CPU (Q66, Q92).** While a file opens, you can select another file, and Diffy shows it at once. The work of the first open is not stopped partway: a 50 MB file with many changes keeps one CPU core busy for about 30 s on the reference host, and Diffy then drops its result. At most two opens compute at once. If you select a third file while two large files still compute, Diffy shows "Comparing…" until one of them ends.
- **A failed update install on Windows (Q77).** If you select Abort at the installer error dialog, start the app by hand. At the next start, Diffy says that the update did not install and offers a retry.
- The Linux AppImage and the Windows installer have no OS code signature (Q6, Q11). Both update themselves from v0.0.2 (Q36): install v0.0.1 by hand.
- **A console window on Windows 11 before 24H2 (#624).** A console window opens next to the app window. After an update it can cover the app.
- On Windows, the title bar follows the theme of the system, not the theme that you select in Diffy. Fixed after v1.0.0 (#631).
- In a contrast theme, a changed line has no background. The gutter marks and the underline of the changed words show the change.
- In a window that is only about 240 px high, the panel of **Options** can go past the edge of the window. You can still scroll to each item.
- When Diffy refuses to save a report, for example in the folder of the repository, the reason can be below the visible part of the side panel. Scroll the panel down to see it. Fixed after v1.0.0 (#627).
- In a white contrast theme on Windows, the strip of the minimap stays white.
- Nobody has listened to the app with a screen reader. The names, the roles and the focus were checked through the accessibility interfaces of Windows and Linux. In the Linux AppImage, the closed **Options**, **Sessions** and **Profile** buttons have a name but no role.
- The [README](../README.md#known-limitations) has the limits of the single features.

## Release gate

The release gate of v1.0.0 passes. [release-gate-v1.0.md](release-gate-v1.0.md) has the result of each item, and [release-gate-v0.1.md](release-gate-v0.1.md) has the gate of v0.1.0.

## Checked

An AI agent did these checks in the real window on 2026-12-27, with the keyboard and the accessibility interface of the system.

**Linux, the 1.0 candidate.** Ubuntu 22.04 with X11, in a container with a virtual display:

- A repository with live refresh, a reviewed file and a finding, both still there after a restart, and both exports.
- `git difftool` for a modified, a new and a deleted file, with a window open.
- Two folders with live refresh, and a saved session after a restart.
- The focus after the Settings and About dialogs.

KDE Wayland, in a virtual session on Bazzite: a repository, a reviewed file, the live refresh and a second start that opens in the running window.

**Linux, v0.2.1.** The updates from v0.1.0 and v0.2.0 with a saved session, a failed update install, a start with no network, pasted text, two revisions, the folder dialog, a view profile, the settings and the portable mode.

**Windows 11 26H2, the 1.0 candidate:**

- No console window after a start from the Start menu, from Explorer or from the installer. The usage and the errors show in cmd, PowerShell and Git Bash.
- `git difftool` for a modified, a new and a deleted file, with and without a window open.
- The focus after the dialogs, the names and the read-only state in UI Automation, and a black and a white contrast theme.
- Two files, pasted text, a repository with live refresh, a reviewed file and a finding, both exports, two folders, and a session, a profile and the theme after a restart.
- No error in the log after 22 starts.

**Windows 11, v0.2.1.** The updates from v0.1.0 to v0.2.0 and from v0.2.0 to v0.2.1 with a saved session, the settings and the portable mode.

## Not checked

These checks did not run. They are best effort (map decision Q100) and do not block the release.

- The speech of Orca, Narrator and NVDA (Q37).
- Typing with fcitx5 on Fedora (Q57, Q78).
- The focus of the window after a second start in a real KDE Wayland session (#125).
- A clean Windows 11 machine, with WebView2 from the installer.
- A failed update install on Windows. Q77 and its tests cover the retry at the next start.
- The file dialog of **Open files**.
- **Show** and the links of the About page in a real file manager and browser (#565).
- Scrolling in the real app window (Q59, Q79). The scroll was measured in headless Chromium and in WebKitGTK.
- Windows 11 before 24H2.
- The other performance targets on Windows, apart from the start.
