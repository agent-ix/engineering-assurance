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
workflow engine's webhook, signed as quoin FR-248 describes. Both requirements are those of Quoin 0.46.0.

This workflow is the sender for Quoin 0.45.x and 0.46.x only. The command moved to Dossier in Quoin 0.47.0, and later
versions use the sender that comes with Dossier.

## Inputs

- `base` and `head`: the commits before and after the push.
- `scope`: the record directory (default `spec`).
- `quoin-version`: the exact `@agent-ix/quoin` version to install, 0.45.x or 0.46.x. The published releases
  before 0.45.1 have no `quoin events`, and the command moved to Dossier in Quoin 0.47.0.
- The secrets `events_url` (the engine's webhook URL) and `events_secret` (the shared signing secret).

## Behavior

- If `quoin-version` is an exact version other than 0.45.x or 0.46.x, then the workflow SHALL fail before it installs
  anything, with an error that starts with `record_events_quoin_version_unsupported` and names `quoin events` and Quoin
  0.46.0. The error SHALL also say that the command left Quoin in 0.47.0 and that later versions use the client sender
  delivered with the command.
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
| FR-105-AC-4 | The install step installs 0.45.1, 0.46.0 and 0.46.1. It refuses 0.4.5, 0.9.0, 0.43.0, 0.44.9, 0.47.0, 0.51.0, 0.100.0, 0.450.0, 1.45.0 and 1.46.0, and versions whose major or minor number is 2^64 more than a supported one, with `record_events_quoin_version_unsupported` and the sentence on the sender delivered with the command, and runs no npm command. | Test |
| FR-105-AC-5 | With the published Quoin 0.45.1 and 0.46.0 the report step writes the events of a commit range that adds a record. The published Quoin 0.43.0 and 0.51.0 have no `events` command, and the install step refuses both versions. | Test |
| FR-105-AC-6 | The workflow-engine guide names the Quoin version to pass as `quoin-version`, says that later versions use the sender delivered with the command, and says where to ask for it. | Inspection |

## Dependencies

- **Upstream**: `ix://agent-ix/quoin/FR-247` for the events and `ix://agent-ix/quoin/FR-248` for the signed delivery.
