# Diffy

Diffy is a desktop app to compare files, folders and Git changes. A person reviews the changes, records findings and can publish them to a pull request.

## Language

### Comparison

**Snapshot**:
A fixed copy of one input at one moment, with its source and its content identity. A comparison reads snapshots, not live files.
_Avoid_: Capture, copy

**Comparison**:
The differences between a base snapshot and a head snapshot, under one comparison profile. It has the changed files and their canonical hunks.
_Avoid_: Compare, diff result

**Canonical diff**:
The diff that gives the canonical hunks. For the same input and the same options, its hunks match `git diff --histogram`. Anchors, checkpoints and publication use it. A view can show another diff.
_Avoid_: Real diff, Git diff

**Comparison profile**:
A named, reusable set of comparison options, for example the whitespace and line-ending options. A filter in a profile hides changes, but it never removes them.
_Avoid_: Preset, settings

### Review

**Review session**:
The local review of one repository or one pull request against one baseline. It holds the findings, the file review states and the checkpoints.
_Avoid_: Review job, session

**Baseline**:
The revision that a review session compares against. Examples are HEAD, a commit, a branch, the pull request base and the last reviewed snapshot.
_Avoid_: Reference point, target

**Checkpoint**:
A recorded point in a review session at which the person marks what is reviewed. A later re-review starts from the last checkpoint.
_Avoid_: Save point, milestone

**File review state**:
Whether a person has reviewed one file at its current content, as of a checkpoint. A change of the content makes the file need re-review.
_Avoid_: Viewed flag, seen

**Finding**:
A note of the reviewer on a range of lines in one file of one revision, with a severity, a category and text. It keeps its original position.
_Avoid_: Annotation, issue, remark

**Anchor**:
The range of lines that a finding points to, in one file of one revision, in canonical hunk coordinates. The anchor mapping moves it to a later revision or makes the finding outdated.
_Avoid_: Location, pin

**Outdated finding**:
A finding whose anchor Diffy cannot map to the current revision without ambiguity. It keeps its original anchor. The person must confirm a new one.
_Avoid_: Stale finding, orphaned finding

**Carried finding**:
A copy of a finding of an earlier review in the review of new commits of the same pull request. It has a new ID and keeps the key of the finding it came from. When its lines map, its anchor is on the new head. Otherwise it keeps its original anchor and is an outdated finding. The earlier review does not change.
_Avoid_: Migrated finding, moved finding, synced finding

**Last review**:
The review of the last pair of commits of a pull request, before the pair that is open, that has findings. Diffy stores one for each pull request and repository folder, and offers to carry its findings into the open review.
_Avoid_: Previous review, old session

### Publication

**Publication**:
One attempt to send findings of a review session to a pull request on a provider, and the reconciled result of that attempt.
_Avoid_: Push, sync, upload

**Unknown publication**:
A publication whose create call got no clear answer: no answer, a server error, or a success with no review. The review can be on the provider. Diffy stores the time, and for a quiet time of 2 minutes after it, a Publish reads the markers and sends nothing that it did not find.
_Avoid_: Failed publication, timeout

**Rate gate**:
The block of one GitHub account after GitHub said that it is over a rate limit. While it lasts, Diffy sends no request with that account. It is in memory only.
_Avoid_: Throttle, backoff

**Provider**:
A code hosting service with pull requests, where Diffy reads and publishes reviews. Diffy has code for GitHub and OneDev, but v0.1 ships no provider (Q96). Capabilities differ by provider, server version and permission.
_Avoid_: Forge, host, remote

**Discussion**:
A review thread of a pull request on a provider: its first comment and its replies (on OneDev, a code comment and its replies), on lines of one file, on a whole file, or with no line when it is outdated. Diffy places it on the open comparison or lists it with the reason. It is not a finding: Diffy does not store it.
_Avoid_: Remote finding, conversation

**Account**:
One identity that Diffy uses on a provider: a OneDev instance with its token, or a GitHub user that signed in. Its token is only in the credential store of the system. A GitHub account is known by its numeric user ID, and one GitHub account is selected.
_Avoid_: Login, credential, identity
