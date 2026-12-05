# Release notes

These are the draft notes for the first pre-release. Nothing is released yet. The first pre-release is a Linux AppImage (see map decision Q11).

## What it does

- Compares two files and two pasted texts, side by side or unified, with word and character changes inside a line. You open the two files from the command line or with **Open files**, which shows the file dialog of the system.
- Opens a Git repository, lists its changed files as a folder tree with search, status and reviewed filters, and hides generated files (they stay counted).
- Compares two revisions of a repository and finds renamed files that also have edits.
- Keeps a review: reviewed files, findings with anchors, a progress overview, and a Markdown copy of the findings for an agent.
- Opens the new commits of a OneDev pull request as a new review and carries the findings onto them. A finding whose lines changed stays on the old commits and is marked outdated. When you open a newer head with Open in Pull requests, also after a restart, Diffy offers to carry the findings of the last review, and **Carry findings** carries them. The Publish dialog leaves a carried finding unchecked, because it can already be on the pull request. A carried finding that an earlier review of the pull request in the same folder published is not sent again. The dialog also names a finding whose text leaves a code block open, and leaves it unchecked: Publish does not send it.
- Signs in to GitHub with the device flow, keeps more than one account and selects one. The token stays in the credential store of the system.
- Lists the pull requests of a GitHub repository with the selected account. You open one from the list, or paste its address, as a comparison in the open repository. The comparison goes from the merge base of the base commit and the head to the head. The Files changed view of GitHub shows the same changes. Check for new commits, Open new commits and Carry findings work for GitHub too.
- Shows the review discussions of an open GitHub pull request in the Discussions list, grouped by file. A discussion at the open head is marked at its lines. A head side discussion on an older commit moves to the head when its lines did not change. A base side discussion on another commit is always listed without lines. Otherwise the list says why it has no lines, for example "Outdated on GitHub". **Go to lines** opens the file at the lines. You can reply, resolve and reopen when GitHub lets your account do it. Each write needs two presses and names the account, the pull request and the lines. If GitHub gives no answer, Diffy reads again to check the result and never sends the write again by itself.
- Diffy publishes the findings that you choose to a GitHub pull request as one review, with the event that you choose: Comment, Request changes or Approve. The dialog names the account, the pull request, the head commit and the event before anything is sent. Each finding is an inline comment when GitHub can place it, or a section of the review body. A hidden marker on each finding stops a second copy. If GitHub gives no answer, Diffy checks first at the next Publish and never sends the review again by itself.
- Before it sends a GitHub review, Diffy checks for new commits on the head and the base branch. After a lost answer, it waits 2 minutes and reads the hidden markers before it sends again, with the same marker. **Check GitHub** reads the markers and never sends. A carried finding that any earlier review of the pull request in the same folder published is not sent again. When GitHub says that an account is over its rate limit, Diffy sends nothing with that account until the reset time and says in how many minutes to try again. A 403 for single sign-on, a 403 for a missing right and a 404 each have their own message.
- Watches the repository and refreshes. You can pause it.
- Saves and restores sessions (of two files, and of a changed file of a repository) and named view profiles.
- Reads only. It does not change a file or a repository.

## Known limitations

These are known and accepted for v0.1.

- **SmartScreen (Q6).** The Windows packages are not signed with Authenticode. Windows SmartScreen shows a warning when you run them. The owner decided not to apply for or pay for a certificate.
- **Cancel time for a large file (Q66).** A cancel can take up to 450 ms when the open file is 50 MB or more. The target of 250 ms holds for each other cancel.
- **A failed update install on Windows (Q77).** If you select Abort at the installer error dialog, start the app by hand. At the next start, Diffy says that the update did not install and offers a retry. This applies once the updater exists, and it does not exist yet.
- **Carried findings (Q88).** When Diffy cannot map the lines of a finding onto the new commits without doubt, the finding is marked outdated, also when a person would see where it went. Examples are a line that now occurs two times, and lines that were edited. The check against a real OneDev push is still open (issue 152).
- **Carry findings has no decline (Q94).** To refuse the offer, do not press Carry findings. The offer comes back at each Open and each Check for new commits of that pull request, until nothing is left to carry. If you add findings to the new review, that review becomes the last review for the next head.
- **GitHub pull requests are not checked against GitHub yet (Q15).** The tests use answers that are written from the GitHub REST docs, not recorded. The owner's live smoke test is still open. Diffy does not fetch: for a pull request from a fork, fetch `pull/<number>/head` first.
- **GitHub discussions are not checked against GitHub yet (Q15).** The tests use answers that are written from the GitHub REST and GraphQL docs. Diffy reads at most 3,000 review comments and 3,000 threads of a pull request. A thread that starts on the base side and ends on the head side is shown at its last line only. If GitHub gives no answer to a reply, Diffy finds the reply only when a new comment by your account has the same text. Diffy refuses a write after the comparison changed or after a failed read: refresh the discussions first.
- **The GitHub sync is not checked against GitHub yet (Q15).** The rate limit, single sign-on and server error answers are written by hand from the GitHub docs, not recorded. The message texts and the exact `X-GitHub-SSO` value are assumptions. The 2-minute quiet time after a lost answer is a choice, not a GitHub number. If Diffy cannot store the time of a lost answer, the next Publish still reads the markers first, but has no quiet time. If a person deletes a marker on GitHub, Diffy can send that finding again (ADR 0003). The rate limit is kept in memory only.
- **GitHub reviews are not checked against GitHub yet (Q15).** The tests use answers that are written from the GitHub REST docs. GitHub can compute other hunks than Diffy does. If GitHub cannot place one inline comment, it refuses the whole review and nothing is published. A finding that was carried from earlier commits is unchecked in the dialog, because it can already be on GitHub. A finding that Diffy cannot send is unchecked and the dialog says why: for example a note that holds a Diffy marker, or a note that leaves a code block (``` or ~~~) open. Only spaces and tabs can follow a closing fence: after other white space, such as U+00A0, the code block stays open. A note that starts with a code block also leaves one open, because Diffy writes the severity and the kind before the note: start the note with a line of text. If a comment or a review by another of your accounts has the marker of a finding, Diffy does not send that finding: a person must look.
- The Linux AppImage is not signed and has no updater.
- Two folders are not compared yet: the command line accepts them and the window opens empty.
- Nobody has run the app on Windows, and nobody has checked it with a screen reader in the real window. See [the README](../README.md#known-limitations) for the full list.

## Before the release

These steps of the release (issue 156) are still open and need the owner:

- Manual QA on the Windows notebook (Q10).
- The accessibility check with Orca on Fedora and NVDA on Windows (Q37).
- Each item of the release gate in the specification, section 20.
