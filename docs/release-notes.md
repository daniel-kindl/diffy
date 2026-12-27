# Release notes

These are the notes for v0.2.1 and the releases before it. v0.1.0 is the first stable release. The v0.0.x versions before it were pre-releases, from 2026-12-10. Each release has a Linux AppImage and a Windows installer (see map decision Q11).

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

These are known and accepted for v0.2.1 and the releases before it.

- **SmartScreen (Q6).** The Windows packages are not signed with Authenticode. Windows SmartScreen shows a warning when you run them. The owner decided not to apply for or pay for a certificate.
- **A replaced open still uses the CPU (Q66, Q92).** While a file opens, you can select another file, and Diffy shows it at once. The work of the first open is not stopped partway: a 50 MB file with many changes keeps one CPU core busy for about 30 s on the reference host, and Diffy then drops its result. At most two opens compute at once. If you select a third file while two large files still compute, Diffy shows "Comparing…" until one of them ends.
- **A failed update install on Windows (Q77).** If you select Abort at the installer error dialog, start the app by hand. At the next start, Diffy says that the update did not install and offers a retry.
- The Linux AppImage and the Windows installer have no OS code signature (Q6, Q11). Both update themselves from v0.0.2 (Q36): install v0.0.1 by hand.
- **A console window on Windows, in v0.2.1 and before (#624).** A console window opens next to the app window. After an update it can cover the app. A later version opens none on Windows 11 24H2 and later. An older Windows 11 still shows it.
- **The window on Windows, in v0.2.0 (#609).** On a small screen, the status bar starts behind the task bar. After Maximize, the status bar can be out of the window. v0.2.1 has the fix.
- The manual QA on Windows covered only a part of the app, and nobody has checked the app with a screen reader in the real window. See [the README](../README.md#known-limitations) for the full list.

## Release gate

The release gate of v0.1.0 passes, without the manual checks. [release-gate-v0.1.md](release-gate-v0.1.md) has the result of each item. The full gate applies to v0.1.0 (Q11). For v0.2.0, the checks of the CI passed, and the checks in [Not checked](#not-checked) did not run. For v0.2.1, the Rust tests passed on Linux and on Windows 11, without the timing tests, and the app opened a repository, a submodule and linked worktrees in the real window on Windows. The other manual checks did not run.

## Checked on Windows

These checks of v0.2.0 passed on Windows 11 on 2026-12-27, in the real window:

- The update from v0.1.0: the app restarted by itself, and a saved session was still there.
- Two files, and two folders with the folder dialog, the live refresh, save, and restore after a restart (#541).
- A review of a repository with a finding, and both exports with the save dialog (#536, #537).
- `git difftool`, with no window open and with one open (#125).

## Not checked

These manual checks did not run. They are best effort (map decision Q100), and they do not block the release.

- The manual QA on the Windows notebook (Q10), other than the checks above.
- Orca on Fedora and NVDA on Windows (Q37).
- Windows High Contrast.
- The features of the editor in WebView2, the engine of the Windows app, in the real window (Q58).
- Typing with fcitx5 as the KWin virtual keyboard on Fedora (Q57, Q78).
- The performance measurements on the Windows notebook (Q59, Q79).
- Scrolling in the real app window. The scroll was measured in headless Chromium and in WebKitGTK (`docs/benchmarks.md`).
- The real file dialog of **Open files**, and the GTK folder dialog of **Open folders** in the AppImage.
- A comparison of two folders in the KDE Wayland session. On Linux, the AppImage was tried on a virtual display on 2026-12-27: open a file, live refresh, save, and restore after a restart (#541).
- The focus of the window after a second start on KDE Wayland (#125).
- A failed NSIS install on Windows. Q77 and its tests cover the retry at the next start.
- The Settings and About dialogs in the real app window (#564, #565). The page and the stub backend were checked in WebKitGTK.
- **Show** and the links of the About page in a real file manager and browser (#565).
- A portable `diffy-data` folder and the log file in a real run of the AppImage and the Windows app (#562, #543).
- A hand-edited `diffy.toml`, and the move of the settings that the web view kept, in a real run of the app (#563).
