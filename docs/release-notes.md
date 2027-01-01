# Release notes

The [changelog](../CHANGELOG.md) says what is new in each version, and so do **What's new** in the menu and the [releases](https://github.com/daniel-kindl/diffy/releases) on GitHub. Each release has a Linux AppImage and a Windows installer. An installed v0.1.0 or later updates itself.

## Known limitations

These are known and accepted.

- **SmartScreen.** The Windows packages are not signed with Authenticode. Windows SmartScreen shows a warning when you run them. The owner decided not to apply for or pay for a certificate.
- **A replaced open still uses the CPU.** While a file opens, you can select another file, and Diffy shows it at once. The work of the first open is not stopped partway: a 50 MB file with many changes keeps one CPU core busy for about 30 s on the reference host, and Diffy then drops its result. At most two opens compute at once. If you select a third file while two large files still compute, Diffy shows "Comparing…" until one of them ends.
- **A failed update install on Windows.** If you select Abort at the installer error dialog, start the app by hand. At the next start, Diffy says that the update did not install and offers a retry.
- The Linux AppImage and the Windows installer have no OS code signature. Both update themselves from v0.0.2: install v0.0.1 by hand.
- **A console window on Windows 11 before 24H2 (#624).** A console window opens next to the app window. After an update it can cover the app.
- In a contrast theme, a changed line has no background. The gutter marks and the underline of the changed words show the change.
- In a window that is only about 240 px high, the panel of **Options** can go past the edge of the window. You can still scroll to each item.
- In a white contrast theme on Windows, the strip of the minimap stays white.
- Nobody has listened to the app with a screen reader. The names, the roles and the focus were checked through the accessibility interfaces of Windows and Linux. In the Linux AppImage of v1.0.0, the closed **Options**, **Sessions** and **Profile** buttons have a name but no role.

### Single features

- In the view with one column, folded lines do not open. Turn on **Show all lines** in **Options**, or use the view with two columns.
- A pair of files from the start screen starts with the default whitespace mode, as a pair from a second `diffy` does.
- The AppImage is about 90 MB and is not signed. A build from source has the version of its commit, which is a release version on `main`. So a Windows build or an AppImage built from `main` checks the channel of that version at the start, unless `check_updates` is off, and a Linux build that is not an AppImage does not check. Only a build with version 0.0.0 skips the check as a developer build.
- Diffy opens a file of 64 MiB at most, both on disk and as UTF-8 text. For a larger file it shows an error with the limit. In a review, a file that grows over the limit shows as not reviewed.
- The first check of a large LFS file in the worktree reads the whole file and cannot be cancelled. The result is kept while the file does not change.
- The search for renamed files uses its own similarity measure. It agrees with Git on the tests, and it can differ on files with few or very long lines. It looks for renames only between two revisions, not in the worktree. Copies are not detected.
- The canonical diff matches `git diff --histogram`. On a large file with many scattered changes this algorithm is slow. See [the benchmarks](benchmarks.md).

## Not checked

Nobody made these checks for v1.2.0. They are best effort and do not block a release. The [release gate of v1.0.0](release-gate-v1.0.md) has what was checked for that version.

- The speech of Orca, Narrator and NVDA.
- Typing with fcitx5 on Fedora.
- The focus of the window after a second start in a real KDE Wayland session.
- A clean Windows 11 machine, with WebView2 from the installer.
- A failed update install on Windows. Tests cover the retry at the next start.
- The HTML export of a review in the real window. Tests cover it.
- Scrolling in the real app window. The scroll was measured in headless Chromium and in WebKitGTK.
- Windows 11 before 24H2.
- The other performance targets on Windows, apart from the start.
