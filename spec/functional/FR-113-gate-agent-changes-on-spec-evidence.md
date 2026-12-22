---
id: FR-113
title: "Gate pull-request changes on revision-bound specification evidence"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-016"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-052"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-060"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-072"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-073"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-074"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-075"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-077"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-078"
    type: references
---

# FR-113: Gate pull-request changes on revision-bound specification evidence

## Description

An adopting repository requires the review gate for every pull request,
including changes pushed by a human on behalf of a coding agent. The gate
combines the protected branch's specification checks with existing human
review policy. Agent attribution travels privately with the change receipt.

## Behavior

- The gate SHALL match each changed path, including both sides of a rename,
  to all applicable protected path prefixes. Each selected check SHALL have
  one completed successful result from its configured GitHub App on the
  current head. Missing coverage or incomplete source data SHALL block.
- The reviewer summary SHALL show only unresolved technical checks and
  outstanding human review requirements. Technical success SHALL NOT
  substitute for approval under FR-059 through FR-065.
  The GitHub job summary SHALL expose only unresolved check names, paths,
  roles and reason codes. The workflow SHALL keep session details and
  approval identities out of the summary, logs and public artifacts.
- A session opts into attribution when its facts contain any of
  `instruction`, `initiated_by`, `tracker_url` or `head_sha`. A session
  with none of these keys SHALL follow the ordinary FR-073 bill of
  materials and FR-074 receipt rules without an attribution claim.
- For an opted-in session, the producer SHALL require all four facts,
  a harness, a model and a matching Linear issue. Missing or invalid
  input or an unconfirmed merged head SHALL yield a failed receipt with
  `contract_missing`. An incomplete set of counted approvals SHALL yield
  a failed receipt with `approvals_incomplete`. The producer SHALL omit
  unverified attribution and retain the actual gate and test results.
- The private receipt for verified attribution SHALL retain the reported harness, model,
  instruction, initiating person and Linear reference for the merged head.
  Approval identities SHALL come from verified approval statements.
  The release reader SHALL resolve this private evidence for authorized users from
  the corresponding change record.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-113-AC-1 | A failed selected specification check holds the pull request. A corrected head with fresh passing checks and eligible reviews passes. Stale results and checks from another App cannot satisfy the gate. | Test |
| FR-113-AC-2 | With no reserved facts a session can pass without an attribution claim. With any reserved fact, a complete private receipt identifies the agent, model, instruction, initiator and approving humans. Incomplete attribution, a mismatched head or no counted approval produces a failed receipt without an unverified claim. | Test |
| FR-113-AC-3 | A reviewer sees unresolved checks and missing signoffs. Once both are satisfied, both lists are empty. | Test |
| FR-113-AC-4 | The release record links to the private evidence and its Linear issue without publishing private session details. | Test |

## Dependencies

- [FR-059](./FR-059-source-adapter-interface-and-github-review-adapter.md)
  supplies GitHub reviews for the checked head.
- [FR-073](./FR-073-agent-bom-in-cyclonedx-1-7.md) defines the session bill
  of materials. [FR-074](./FR-074-per-change-receipt-bundle-records-failures-too.md)
  and [FR-075](./FR-075-push-to-main-receipt-workflow.md) govern failed
  receipts and publication.
- [FR-052](./FR-052-release-history-since-the-previous-release.md) defines
  the issue reference for release history.
