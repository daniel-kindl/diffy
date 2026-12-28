<p align="center">
  <img src="apps/desktop/icons/128x128@2x.png" width="96" height="96" alt="">
</p>

<h1 align="center">Diffy</h1>

<p align="center"><b>Your agent is “done.” Catch what it got wrong.</b></p>

<p align="center">
  <a href="https://github.com/daniel-kindl/diffy/releases/latest"><img src="https://img.shields.io/github/v/release/daniel-kindl/diffy?label=release&color=5b3df5" alt="Latest release"></a>
  <a href="https://github.com/daniel-kindl/diffy/releases"><img src="https://img.shields.io/github/downloads/daniel-kindl/diffy/total?color=5b3df5" alt="Downloads"></a>
  <a href="#install"><img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-5b3df5" alt="Platforms: Linux and Windows"></a>
  <a href="https://github.com/daniel-kindl/diffy/actions/workflows/rust.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/daniel-kindl/diffy/rust.yml?branch=main&label=rust" alt="Rust checks"></a>
  <a href="https://github.com/daniel-kindl/diffy/actions/workflows/ui.yml?query=branch%3Amain"><img src="https://img.shields.io/github/actions/workflow/status/daniel-kindl/diffy/ui.yml?branch=main&label=ui" alt="UI checks"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-5b3df5" alt="License: Apache-2.0"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/review-dark.png">
  <img src="docs/images/review-light.png" alt="Diffy with a change in price.ts: Before on the left, After on the right, and a finding below line 14 that says: A 20 % coupon takes off 20 times the price.">
</picture>

Diffy is a desktop app that shows a change as a simple before and after. Look at what an AI agent or a colleague did, write a finding at the line, and hand the findings back. Diffy follows the files, so you see the fix when it lands.

- **Free and open source.** No account and no telemetry.
- **On your computer.** Your files are never uploaded. Diffy works offline and goes online only for its own updates, and you can turn the check off.
- **Read only.** Diffy never changes your files or your repository.

## Install

| System | Download | Then |
|---|---|---|
| Linux | The AppImage from the [latest release](https://github.com/daniel-kindl/diffy/releases/latest) | Make it executable and start it |
| Windows | The installer from the [latest release](https://github.com/daniel-kindl/diffy/releases/latest) | Run it. It is not signed, so SmartScreen shows a warning |

Diffy tells you when there is a new version and installs it when you say so.

## Start

Select **Open project** and choose the folder of a Git repository. The changed files are on the left: click one to see it.

To write a finding, open **Review** in the menu (**⋯**) and click **+** at a line. **Copy findings** gives you a Markdown list that you can paste to your agent.

You can also start Diffy with a path:

```sh
diffy my-project           # the changes in a Git repository
diffy old.txt new.txt      # two files
diffy old-folder new-folder
```

`diffy` stands for the AppImage, or for `diffy-desktop.exe` on Windows.

## What it compares

- **Git repositories**: your changes since the last commit, or any two commits, branches or tags.
- **Files and folders**, with or without Git.
- **Images**: PNG, JPEG, GIF, WebP and BMP, side by side.
- **Pasted text.**

It also saves sessions, exports a review as Markdown or HTML, works as a [`git difftool`](docs/guide.md#use-with-git), and has a light and a dark theme. Every task works with the keyboard.

## Docs

- [Website](https://daniel-kindl.github.io/diffy/)
- [User guide](docs/guide.md)
- [Release notes](docs/release-notes.md) and [known limitations](docs/release-notes.md#known-limitations)
- [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md): build Diffy, run the checks and open a pull request
- [Security](SECURITY.md): report a vulnerability in private

## License

[Apache-2.0](LICENSE). The versions up to 1.0.0 are also under the MIT license.
