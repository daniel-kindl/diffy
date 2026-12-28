# ADR 0008: License Diffy as Apache-2.0

Status: Accepted. Supersedes [ADR 0001](0001-license-mit-or-apache-2.md)
Affects: **

## Context

Diffy had the dual license MIT OR Apache-2.0 (ADR 0001). The owner wants one license. The owner wrote all the code of Diffy. The other commits are dependency updates from Renovate, so no other person has to agree.

## Decision

Diffy uses Apache-2.0 only. The owner decided this on 2026-12-28.

## Consequences

- The repository has one `LICENSE` file, and `LICENSE-MIT` is gone.
- The versions up to 1.0.0 keep both licenses: a license that was given stays valid.
- The license allows the same uses and adds a patent grant. Software under GPL-2.0-only cannot take code from later versions.
- The rules of ADR 0001 for the licenses of dependencies stay.
