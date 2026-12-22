---
id: FR-105
title: "Deliver record events to a workflow engine after a push"
type: FR
relationships:
  - target: "ix://agent-ix/quoin/FR-247"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-248"
    type: "references"
---

# FR-105: Deliver record events to a workflow engine after a push

## Description

Tracked by Linear PLAT-2368. After a push, the reusable workflow `.github/workflows/record-events.yml` runs
`quoin events` between the commit before the push and the pushed commit (quoin FR-247) and posts the envelope to the
workflow engine's webhook, signed as quoin FR-248 describes.

## Inputs

- `base` and `head`: the commits before and after the push.
- `scope`: the record directory (default `spec`).
- `quoin-version`: the exact `@agent-ix/quoin` version to install.
- The secrets `events_url` (the engine's webhook URL) and `events_secret` (the shared signing secret).

## Behavior

- The workflow SHALL post only when the envelope holds at least one event.
- The body SHALL be posted byte for byte as `quoin events` wrote it, with `X-Quoin-Signature` set to `sha256=` and the
  lowercase hex HMAC-SHA256 of those bytes under `events_secret`.
- A failed delivery SHALL fail the run, so the push shows a failed check and the delivery can be re-run. Event ids are
  stable, so the engine can drop a repeated delivery.
- The job token SHALL be read-only, and inputs and secrets reach shells only through environment variables.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-105-AC-1 | The workflow is callable with base, head, scope, version and the two secrets, and its token is `contents: read` only. | Test |
| FR-105-AC-2 | The signature header is the HMAC-SHA256 of the exact posted file, and nothing is posted when there are no events. | Test |
| FR-105-AC-3 | No `run:` script interpolates an input, secret or event field with `${{ }}`. | Test |

## Dependencies

- **Upstream**: `ix://agent-ix/quoin/FR-247` for the events and `ix://agent-ix/quoin/FR-248` for the signed delivery.
