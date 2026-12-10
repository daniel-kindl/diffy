# diffy

Diffy is a local-first diff viewer and code review workbench for Windows and Linux. It is for developers who supervise changes from humans and from AI coding agents. It works without Git, an account, internet access or an AI service.

## Status

Diffy is in early development and has no release. You can compare two files, pasted text and the revisions of a Git repository, review a repository's changes with findings, and keep the review. v0.1 is local only (map decision Q96): it has no GitHub or OneDev features. The repository also has GitHub and OneDev code for a later release. That code is described in [Remote review](#remote-review-not-in-v01). A default build does not contain it. The updater is built and has its public key. The release workflow is built, for the Linux AppImage and the Windows installer, but it has not run, so there is no release yet. The installer has no Authenticode signature (map decision Q6). The plan is in [docs/maps/diffy-v0.1.md](docs/maps/diffy-v0.1.md), and the draft release notes are in [docs/release-notes.md](docs/release-notes.md).

## Install and run

There is nothing to install yet. Each release, the first pre-release too, has a Linux AppImage and a Windows installer. See map decision Q11.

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

These builds are local only, as v0.1 is (map decision Q96). The Cargo feature `remote` adds the GitHub and OneDev review. See [Remote review](#remote-review-not-in-v01).

## Use

The binary is named `diffy-desktop` for now. The commands below call it `diffy`.

- `diffy <left> <right>` compares two files. Two folders are accepted by the parser but not compared yet: the window opens empty.
- `diffy <repo-path>` opens a Git repository and lists its changed files as a folder tree. Select a file to compare it with `HEAD`. Diffy watches the folder: the list and the open file refresh when files change, and **Pause live** freezes what you see until you resume. The status shows live, paused, stale or error.
- Select **Open files** to choose two files in the file dialogs of the system: first the base file (left), then the head file (right). Cancel either dialog to change nothing. The two files open like a second `diffy <left> <right>`.
- Select **Paste text** to compare two text inputs without opening files. Select a changed file again
  to mark it as reviewed or add a finding.
- `diffy --help` and `diffy --version` print the usage and the version.

Diffy only reads. It does not change a file or a repository.

### Tabs

The window has one tab for each comparison or review (Q25). **New tab** opens an empty tab. **Close tab** closes the active one, and the last tab is emptied instead of removed.

A second `diffy <left> <right>` or `diffy <repo-path>` opens its input in a new tab. If a tab already shows it, that tab is selected. Two files from **Open files** open in the same way.

What you open from inside the window replaces what the active tab shows. That means pasted text, a restored session and a revision comparison. A tab in the background keeps its comparison and its review. Diffy watches the repository of the active tab only, and reads it again when you select the tab.

Tabs are not saved with a session. The selected file of a tab is not remembered when you switch.

### Compare two revisions

In the file list, open **Compare revisions**, type a base and a head, and select **Compare**. A name can be a branch, a tag, a commit id or an expression such as `HEAD~2`. Diffy resolves each name to a commit when the comparison opens, so a branch that moves later does not change what you see. The list shows the changed files with exact renames first. A search then looks for renamed files that also have edits (at least half of the larger file in shared lines). You can stop it with **Stop looking for renames**. A search of more than 1,000,000 file pairs is skipped. **Back to the worktree** returns to the changes of the folder. A comparison of two revisions has its own review. A saved session keeps its two commits as the baseline, and a restore opens them again. If a commit is gone, the worktree shows and a note says so.

### View options

The bar shows the frequent actions: **Open files**, **Paste text**, **Swap sides**, the view and the context. The other settings are behind three buttons at the end of the bar: **Options** (whitespace, CR, blank lines, changes in a line, context lines, the encoding of each side and **Check for updates**), **Sessions** and **Profile**. A button opens its panel with a click, Enter or Space. Escape or a click outside closes it. The status bar at the bottom shows the two sources, the live status, the session messages and the update messages.

These settings change what the view shows. They never change the canonical diff, the anchors of a finding or a publication.

- **Whitespace**: exact, ignore trailing, ignore amount or ignore all.
- **Ignore CR at line end** and **Ignore blank lines**. A hunk of blank lines only stays in the list so the two sides stay aligned, and it is not marked.
- **Changes in a line**: words, characters or off.
- **Context**: collapse the unchanged lines or show all. **Context lines** sets how many unchanged lines stay around a change (0 to 50, 3 by default).
- **Profile**: save the settings under a name, apply them later and delete them. A profile holds the whitespace mode, the CR and blank-line options, the changes in a line and the context. It also holds whether generated files are listed, and your patterns for them. A session keeps the same settings.
- **Save session**: keep a comparison of two files, or a changed file of a repository with its review, and restore, rename or delete it later. A comparison of pasted text cannot be saved yet.

### Updates

Diffy checks for a newer version once at start, and again when you select **Options** > **Check for updates**. The check at start says something only when there is a newer version. Diffy never installs an update without your OK: select **Install and restart** in the status bar. Diffy downloads the update, checks its signature and the version that the signature names, and only then installs it (map decisions Q9, Q50 and Q73). On Linux, only the AppImage updates itself. A v0.0.x build uses the pre-release channel, and a release uses the stable channel (Q36, Q72). If an update did not install, Diffy says so at the next start (Q77).

### Files that Git filters, and submodules

Diffy runs no filter and no `git-lfs` program. A file that Git stores with LFS counts as unchanged when the pointer that Diffy builds from the worktree file equals the stored pointer. A changed LFS file, and a file with any other `filter` attribute, opens with a limitation and no content diff. A changed submodule opens as its two commit ids, as `git diff` shows it.

For a side, you can select a legacy encoding in **Options**. A byte order mark sets UTF-8 or UTF-16. With no mark and no selection, a file is UTF-8, and Diffy shows where invalid bytes start. Diffy never guesses an encoding. **Swap sides** swaps the sides, and each source stays with its input.

| Key | Action |
|---|---|
| F3, Alt+Down | Next change |
| Shift+F3, Alt+Up | Previous change |
| Ctrl+F or Cmd+F | Find |
| Ctrl+G or Cmd+G | Go to line |
| F6 | Switch the side |

Tab always moves the focus, so there is no keyboard trap.

In a Git review, select the findings you want and click **Copy selected findings as Markdown**. To copy all unresolved findings instead, click **Copy unresolved findings as Markdown**.

If clipboard access is blocked, Diffy shows the Markdown in a selectable field for manual copying.

Diffy highlights supported languages in the side-by-side and unified views. The head file name selects the language. JSON and unsupported file types use plain text. Highlighting does not change the diff.

## Remote review (not in v0.1)

The features in this section are not part of v0.1 (map decision Q96). The code is in the repository for a later release. A default build does not contain it, and the page has no **Servers** and no **Pull requests** button. To try it, build with the Cargo feature `remote`, for example `cargo run -p diffy-desktop --features tauri/custom-protocol,remote -- <repo-path>`. The OneDev features have not run against a real OneDev server in CI yet (#152), and the GitHub features have not run against GitHub yet.

### Servers

**Servers** adds a OneDev server with its address and an access token. Diffy asks the server for its version and for the user of the token, and the list shows both. Rules:

- The token is kept in the credential store of the system (Secret Service on Linux, Keychain on macOS, Credential Manager on Windows), under the address. It is never in the database, in a log or in an error text. If the system has no credential store, Diffy says so and keeps no token.
- An `https` address checks the certificate against the trust store of the system, and there is no option to skip the check. A custom certificate authority goes into the trust store of the system.
- A plain `http` address works only after you accept the warning that the token is sent in clear text. The list shows the warning for such a server.
- One account for each address, and any number of servers. Adding the same address again replaces its token.
- Diffy does not follow a redirect, so the token cannot go to another host.
- **Remove** needs a second click. It deletes the token and the entry.
- Diffy supports only the latest stable OneDev, and it was tested with OneDev 17.2.4. A server that is older, or whose version Diffy cannot read, is still added, but the list shows "Diffy supports only OneDev 17.2.4 or later." for it. Diffy does not ask the internet for the latest version.
- A server that rejects the token (401) is not added. A saved server that rejects its token later is shown as signed out, and the next good answer signs it in again.

### GitHub accounts

The **GitHub** part of **Servers** signs you in to GitHub with the device flow. Diffy has no client secret.

1. Press **Sign in to GitHub**. Diffy shows a code and the address `https://github.com/login/device`. The address is text, not a link: open it in your browser. **Copy code** copies the code.
2. Type the code on GitHub and authorize Diffy. Diffy asks for the scope `repo`.
3. Diffy waits for GitHub and then shows the account as selected. **Cancel sign-in**, or closing the dialog, stops the wait. Then nothing is stored. If the sign-in had already finished, Diffy says that the account is signed in. If the sign-in had already stopped with an error, Diffy shows that error. For example, the error can name an entry `github:<user ID>` that still holds the token: then sign in again, or delete that entry in the credential store.

Rules:

- The token is kept in the credential store of the system, under `github:<user ID>`. It is never in the database, in a log, in an error text or in the page. If the system has no credential store, Diffy says so before it asks GitHub for a code.
- You can sign in with more than one account. One account is selected. **Select** selects another account and then asks GitHub whether its token still works. If GitHub refuses the token (401), the account is shown as signed out: sign in again.
- Signing in with the same account again replaces its token.
- **Remove** needs a second click. It deletes the token and the account.
- The code expires after the time that GitHub gives, usually 15 minutes. Then sign in again.
- A token does not expire and Diffy does not refresh it. To end access, remove the account in Diffy and revoke the Diffy app in your GitHub settings.

**Pull requests** lists the pull requests of a GitHub repository or of a project on a OneDev server that you added. The server list starts with GitHub, and it names the GitHub account that is selected. For GitHub, type the repository as `owner/repository`, for example `octo-org/app`. For OneDev, choose the server and type the path of the project, for example `team/app`. Then choose whether only open pull requests are listed. The list shows the number, the title and the state, 100 at a time. **Next page** and **Previous page** move through them, and they keep the server, the project and the open choice of the list that is shown. Diffy asks the server with the token from the credential store, so the page never holds the token. A GitHub call uses the token of the selected account. If no account is selected, or the selected account is signed out, Diffy sends nothing and says that you must sign in or select an account in **Servers**. If GitHub refuses the token (401), the account is marked as signed out. A OneDev project path must name one project. A path that ends in `/` or has `*` or `?` is refused, because OneDev would match other projects too.

**Open**, next to a pull request, compares its changes in the repository that is open. The comparison goes from the merge base of the target head and the head to the head. In the usual case this is what OneDev compares. For GitHub, the target head is the base commit of the pull request. Open the repository first (`diffy <repo-path>`). Diffy never writes to a repository, so it does not fetch. If a commit of the pull request is not in the repository, Diffy says which one. Then you fetch it yourself. A commit id from the server must be a full id. Findings that you add to the review stay in Diffy. They are not sent to the server yet.

You can also paste the address of a pull request into the field at the top of the dialog and press **Open address**. A GitHub address looks like `https://github.com/<owner>/<repository>/pull/<number>`, and it needs no server in **Servers**. A sub page such as `/files`, a query and a fragment are accepted. A OneDev address looks like `https://server/team/app/~pulls/5`, and Diffy reads it against the servers that you added. Diffy sends nothing and uses no token to read an address. A OneDev address of a server that you did not add is refused, so no token can go to it. Then the pull request opens as it does with **Open**. The shape of the OneDev address is an assumption until a real OneDev confirms it.

**Check for new commits** appears after you open a pull request. It asks the server for the pull request again and compares its two commits with the ones that are shown. It changes nothing in the comparison, in your findings or on the server. If the server refuses the token, the server is marked as signed out, as it is when you open a pull request. If the pull request has new commits, the line in the revisions section names the new one. If only the target branch moved, the line says so. In both cases **Open new commits** appears. The commits must be in the repository that is open, so fetch first.

**Open new commits** reads the pull request again and opens its new commits as a new review. Diffy copies each finding of the old review into the new review. When the lines of a finding are the same in the new commits, the finding moves onto them. When its lines changed, or the file is gone, the finding stays on the old commits and the findings list shows it as **Outdated**. A renamed file is followed. The line in the revisions section says how many findings moved and how many are outdated. The old review stays in the database as it was. If the commits did not change, or a commit is not in the repository, nothing is changed. Each finding is copied once into a review. A copy remembers the finding that it started from. So if you open the same new commits again, or the pull request goes back to commits that you reviewed before, Diffy does not copy the finding again.

Diffy also remembers the last review of each pull request in each repository folder. When you open a newer head with **Open** in Pull requests, also after a restart, the line in the revisions section says how many findings of the last review this review does not have. Then **Carry findings** appears. Diffy does not carry them until you press it. The carry follows the same rules as **Open new commits**, and the open comparison does not change. If you do not press it, the offer comes back at each **Open** and each **Check for new commits** that finds no new commits, until nothing is left to carry. If you add findings to the new review instead, that review becomes the last review for the next head. Findings of a review in another folder are never offered.

**Publish findings** appears after you open a pull request. It shows the findings of this review that would be sent. Each has the file, the lines, the severity and the kind of comment: inline, or a pull request comment. OneDev decides only when Diffy sends a finding if it can show it at its lines. A finding on a line outside OneDev's diff goes as a pull request comment with the path and the lines. So the dialog says "inline comment if OneDev can place it, else a pull request comment". Nothing is sent when the dialog opens. Every finding is checked, except a finding that came from earlier commits. Such a finding can already be on the pull request, from a publish of the old review. So it is unchecked, and the dialog says so. Check it if you know that it is not on OneDev. The dialog also says when such a finding is outdated. Uncheck the findings that you do not want, then press **Publish**. Only that button sends. Resolved findings are never sent.

A finding that is already on the pull request is found by a hidden marker and is not sent again. So **Publish again** after a failure or a lost answer is safe. A finding that came from earlier commits is also looked for under the marker of each earlier review of the pull request in the same repository folder that published it. If it is there, Diffy does not send it, and the dialog says that it is on OneDev already. If such a review got no clear answer less than 2 minutes ago, Diffy does not send the finding and says when to publish again. Diffy knows only the reviews that are in its database: a review that was deleted, or made in another folder or on another computer, is not checked. If the server refuses the token, add a new token in Servers and publish again. A finding that changed after the preview is refused: open the dialog again.

The dialog names a finding that cannot be sent to OneDev, says why, and leaves it unchecked. Such a finding has text that leaves a code block (``` or ~~~) open, so the hidden marker after it would show. Diffy writes the severity and the kind before the first line of the note, so a note that starts with a code block leaves one open: start the note with a line of text. Diffy checks the text of the inline comment and the text of the pull request comment, because OneDev can refuse the inline comment. Before it sends, Diffy also checks that it finds the marker of the finding exactly once in the text.

Any change of the comparison hides the button, also a change that fails. This covers the revisions form, a tab, a swap and the whitespace and encoding settings. Open the pull request again to get it back. Diffy also checks the comparison itself, and refuses to publish for any other one.

If you close the dialog while a publish runs, its result is not shown. Open the dialog after a moment and press Publish again. Nothing is sent twice, and the dialog says so while the first publish still runs.

For a GitHub pull request, **Publish findings** sends one review. The dialog names the selected account, the pull request, the head commit, the event and the number of findings before anything is sent. It says where each finding goes. A finding is an inline comment when all its lines are on one side of the comparison, inside a change of the file and its 3 lines of context. Any other finding goes into the body of the review, with its file, its lines, its revision and the quoted lines. Choose the event: **Comment**, **Request changes** or **Approve**. None is chosen at first, and **Publish** stays off until you choose one. **Comment** sends with one press. **Request changes** and **Approve** need a second press: the first press arms the button, and an armed button times out after 8 seconds. If the pull request is your own, GitHub lets you only comment, so the dialog offers only **Comment** and says why.

Before Diffy sends a GitHub review, it reads the comments and the reviews of the pull request for the hidden markers of your account. A finding that is already there is not sent again. If Diffy cannot read them all, it sends nothing. Then it reads the pull request again. If the head moved, it sends nothing: check for new commits, then open the dialog again. If GitHub gives no answer, the result of each finding is unknown. Diffy does not send the review again by itself. Press **Publish again** and Diffy checks first. If GitHub refuses the review, nothing of it is published, and the dialog shows the reason. The dialog names a finding that cannot be sent, says why, and leaves it unchecked. Such a finding has a note that holds a Diffy marker (`<!-- diffy:`), or text that leaves a code block (``` or ~~~) open. Diffy writes the severity and the kind before the first line of the note, so a note that starts with a code block leaves one open: start the note with a line of text. Diffy changes each CRLF and each lone CR in the text to LF before it checks and sends the text, in a GitHub review and in a OneDev comment. Only spaces and tabs can follow the closing fence of a code block, as in CommonMark. After other white space, such as a no-break space (U+00A0), the code block stays open, for GitHub and for OneDev. Before it sends, Diffy also checks that it finds the marker of each finding exactly once in the review. If only another GitHub account has the marker of a finding, maybe from a Publish with that account, Diffy does not send that finding: a person must look.

Diffy also checks the revisions and the limits of GitHub:

- **New commits.** Just before the send, Diffy reads the pull request again. If the head moved (a push or a force push), or the base branch moved so that the merge base is another commit, it sends nothing. Check for new commits, then open the dialog again. If the head moves after the send, the result says that the comments may show as outdated on GitHub.
- **A lost answer.** If GitHub gives no clear answer (no answer, a server error, or a success with no review), Diffy stores the time. GitHub can still make the review after a slow answer. For 2 minutes after that time, **Publish again** reads the markers, and sends nothing that it does not find: the dialog says when to try again. After the 2 minutes, it sends the findings that it did not find, with the same hidden marker. **Check GitHub** reads the markers and says which findings are on GitHub. It never sends.
- **Carried findings.** A finding that was carried from earlier commits of the same pull request has a copy in each review that it was carried through. Diffy also looks for the marker of each copy, in each such review of the same repository folder that published. If one is there, Diffy does not send the finding again. If such a review got no clear answer less than 2 minutes ago, the finding waits. Diffy knows only the reviews that are in its database: a review that was deleted, or made in another folder or on another computer, is not checked.
- **Rate limits.** When GitHub says that the account is over its rate limit, Diffy sends no request with that account until GitHub's reset time, and says in how many minutes you can try again. Diffy never tries again by itself. Another account is not blocked. A restart forgets the limit, and the next request gets it from GitHub again.
- **Permissions.** A 403 shows GitHub's message, cut to 200 characters. A 403 for an organization with single sign-on (SAML) asks you to authorize the token for that organization. A 404 says that the pull request does not exist or that the account cannot see it. A 401 signs the account out.

The same dialog has a section for the review of the pull request. It shows your status: pending, approved or changes requested. If you are a reviewer, it has **Approve** and **Request changes**. The first press arms a button and the second press sends. A held key counts as one press. It can arm a button, but it never arms and sends in one gesture. An armed button times out after 8 seconds and nothing is sent. If you are not a reviewer, there are no buttons and the section says why. Diffy does not add you as a reviewer. It acts only on the pull request that is open, so you approve what you reviewed. If you already have that status, nothing is sent. After a failure, check the pull request on the server before you try again.

Limits of the remote review:

- Diffy does not fetch. To open a GitHub pull request, the open repository must have its head commit and its base commit. For a pull request from a fork, fetch the head first, for example with `git fetch origin pull/5/head`. The error message names the command.
- A GitHub review has not been published to GitHub yet (Q15). GitHub can compute other hunks than the canonical diff. If GitHub cannot place one inline comment, it refuses the whole review and nothing is published.

## Known limitations
- `git difftool` passes two paths, so it works with `diffy <local> <remote>`. Set it up once:

  ```sh
  git config --global diff.tool diffy
  git config --global difftool.diffy.cmd 'diffy "$LOCAL" "$REMOTE"'
  git config --global difftool.prompt false
  ```

  A test runs real `git difftool` with a recording command (Git 2.55, Linux). It checks that Diffy's parser and file reader accept what Git passes. The committed text is on the left and the worktree text is on the right. The test has not been run with the app itself. `git difftool` waits for the command of each file. With no Diffy window open, it waits until you close the window. With one open, the new command passes the files on and returns, as the single-instance design intends. That has not been tried.
- **Open files** has tests for what happens after the files are chosen, but nobody has used the real file dialog in the app window yet. That means the GTK dialog in the AppImage and the dialog on Windows. A pair from **Open files** starts with the default whitespace mode, as a pair from a second `diffy` does.
- The AppImage is about 113 MB and is not signed. There is no release on a channel yet, so **Check for updates** says that the check failed until the first pre-release exists. A build from source has the version of its commit, which is a release version on `main`. So a Windows build or an AppImage built from `main` checks the pre-release channel at each start, and a Linux build that is not an AppImage does not check. Only a build with version 0.0.0 skips the check as a developer build.
- The window has been built and started on Linux only. The Windows build compiles and its tests run in CI, and nobody has run the app there. Nobody has checked the screen reader, the keyboard focus and the forced colors in the real window. The page itself passes the axe-core check in both themes.
- The live status still reads "Live" while a comparison of two revisions is shown, though the two commits do not change.
- The first check of a large LFS file in the worktree reads the whole file and cannot be cancelled. The result is kept while the file does not change.
- The search for renamed files uses its own similarity measure. It agrees with Git on the tests, and it can differ on files with few or very long lines. It looks for renames only between two revisions, not in the worktree. Copies are not detected.
- The canonical diff matches `git diff --histogram`. On a large file with many scattered changes this algorithm is slow. See [the benchmarks](docs/benchmarks.md).

## Contribute

- Read [AGENTS.md](AGENTS.md). The project follows the [dkstack](https://github.com/daniel-kindl/dkstack) rules.
- Each change has one issue, one branch and one pull request. The pull request title is a conventional commit with 50 characters or fewer.
- Pull requests merge with squash only, after each required check passes and a reviewer approves. [AGENTS.md](AGENTS.md) lists the required checks.
- Report a vulnerability as [SECURITY.md](SECURITY.md) says.
- Only the owner releases. A pull request sets the version in the root `Cargo.toml`, `apps/desktop/tauri.conf.json` and `apps/desktop/ui/package.json`, and updates `Cargo.lock` and `package-lock.json` (a build and `npm install` do it). After it merges, the owner starts the `release` workflow on `main` and approves the `release` environment. The workflow builds the Linux AppImage and the Windows installer, signs both with the minisign key of the environment, checks each signature and signed version against the public key in `tauri.conf.json`, and publishes one release with both. Its `latest.json` lists both platforms, so the AppImage and the installed Windows app update from the same release. A v0.0.x version is a pre-release (map decision Q36). Each release, stable or not, replaces the `latest.json` of the `channel-prerelease` release, so an app on the pre-release channel gets the newest version, and a stable release also becomes the latest release with its own `latest.json` (Q72).
- If the publish job fails at the upload of `latest.json` to `channel-prerelease` after its three tries, the release and its tag exist, and the channel can have no `latest.json`. A new run of the job cannot repair it, because the version check refuses a version that has a tag. The owner repairs it by hand. Download the artifact `diffy-release-manifest` of the run: `gh run download <run id> -n diffy-release-manifest`. Then upload its `latest.json`: `gh release upload channel-prerelease latest.json --clobber`.
- Only the owner records GitHub fixtures, by hand, never in CI: `GH_TOKEN=<token of a test account> node scripts/local/record-github-fixtures.mjs <api path> <name>`. The script sends only GET to api.github.com, refuses to run when `CI` is set, keeps only the allowed headers and removes token-like strings. Read each file before you commit it.

## License

Diffy is licensed under either of these licenses, at your option:

- [MIT](LICENSE-MIT)
- [Apache-2.0](LICENSE-APACHE)

See [ADR 0001](docs/adr/0001-license-mit-or-apache-2.md).
