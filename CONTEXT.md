# Diffy

Diffy is a desktop app to compare files, folders and Git changes. A person reviews the changes and records findings.

## Language

### Comparison

**Snapshot**:
A fixed copy of one input at one moment, with its source and its content identity. A comparison reads snapshots, not live files.
_Avoid_: Capture, copy

**Comparison**:
The differences between a base snapshot and a head snapshot, under one comparison profile. It has the changed files and their canonical hunks.
_Avoid_: Compare, diff result

**Folder comparison**:
A comparison of all the files of two folders, with or without Git. It lists every file of both folders, also the identical ones.
_Avoid_: Directory diff, folder diff

**Equal, bytes differ**:
The state of a file in a folder comparison whose bytes differ, but for which the diff view shows no difference: only the encoding differs, or the comparison options hide the rest.
_Avoid_: Identical, same

**Canonical diff**:
The diff that gives the canonical hunks. For the same input and the same options, its hunks match `git diff --histogram`. A view can show another diff.
_Avoid_: Real diff, Git diff

**Comparison profile**:
A named, reusable set of comparison options, for example the whitespace and line-ending options. A filter in a profile hides changes, but it never removes them.
_Avoid_: Preset, settings

### Review

**Review session**:
The local review of one repository against one baseline. It holds the findings and the file review states.
_Avoid_: Review job, session

**Baseline**:
The revision that a review session compares against. Examples are HEAD, a commit or a branch.
_Avoid_: Reference point, target

**File review state**:
Whether a person has reviewed one file at its current content. A change of the content makes the file need re-review.
_Avoid_: Viewed flag, seen

**Finding**:
A note of the reviewer on a range of lines in one file of one revision, with a severity, a category and text. It keeps its original position.
_Avoid_: Annotation, issue, remark

**Anchor**:
The range of lines that a finding points to, in one file of one revision, in canonical hunk coordinates. The anchor keeps the text of those lines, so Diffy can tell when that text is gone.
_Avoid_: Location, pin

**Outdated finding**:
A finding that Diffy can no longer find at its anchor. Its anchored text is no longer in the file, or its file is no longer changed. A finding from before the anchored text was stored is outdated when its lines are past the end of the file. It keeps its original anchor.
_Avoid_: Stale finding, orphaned finding
