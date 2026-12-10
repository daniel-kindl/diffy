# ADR 0003: Publish findings as one review with hidden markers

Status: Superseded by ADR 0007
Affects: crates/diffy-providers/src/marker.rs, crates/diffy-providers/src/github_review.rs, crates/diffy-providers/src/onedev_publish.rs, apps/desktop/src/github_publish.rs, apps/desktop/src/publish.rs, docs/maps/diffy-v0.1.md

The owner decided this on 2026-11-24. The Status stays Proposed until M3a creates the provider crate. That pull request changes the Affects line to the provider paths and sets the Status to Accepted.

## Context

The publication lifecycle (specification section 07) requires reconciliation before a retry. A timeout is not proof of failure, and a retry must not make duplicate comments. Diffy must find its own published comments in the remote data. Comments that are already published stay on the provider after a format change, so the format is hard to reverse.

## Options considered

- Publish as one batched review, or publish each finding as a separate comment.
- Find own comments by a hidden HTML comment marker, by content match (path, line, body and author), or by a visible footer.

## Decision

- On GitHub, Diffy publishes the selected findings as the inline comments of one review. The user selects the review event explicitly: COMMENT, APPROVE or REQUEST_CHANGES.
- A provider with no batched review publishes each comment and each review action as a separate operation. Each operation is reconciled alone before a retry. Map question Q49 defines the OneDev operations and how Diffy confirms each one.
- Each published comment body ends with a hidden marker in this format: `<!-- diffy:f=<finding-id> a=<attempt-id> -->`.
- Reconciliation finds the comments by the marker before a retry.

See [the v0.1 map](../maps/diffy-v0.1.md), decisions Q33 and Q34.

## Consequences

- On GitHub, one review gives followers of the pull request one notification. A partial failure of a review must be reconciled as one unit.
- On OneDev, the marker confirms that a comment exists. It does not confirm a review action, for example an approval. Reconciliation must read the review state of the pull request for each review action.
- The marker contains only local IDs. It must not contain paths outside the repository, tokens or personal data.
- OneDev must render the marker invisibly. Map question Q49 verifies this. If OneDev shows the marker, the OneDev adapter needs a different marker, and this ADR gets an amendment.
- A user can edit or delete a marker on the provider. Reconciliation must handle a missing marker as an unknown result, not as a failure.
