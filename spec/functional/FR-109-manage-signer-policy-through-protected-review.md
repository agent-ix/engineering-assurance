---
id: FR-109
title: "Authorize signer policy changes through a signed approval and protected review"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-060"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-061"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-067"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-095"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-097"
    type: "references"
---

# FR-109: Authorize signer policy changes through a signed approval and protected review

## Description

Where managed signer changes are enabled, the protected review gate SHALL require a signed approval by a currently authorized signer and a satisfied role review before adding, rotating or removing release signing keys.

One policy comprises the committed `.engineering-assurance/allowed_signers` and
its optional `.enrollment.json` and `.verifier-policy.json` siblings. An adopter
establishes the initial policy under its protected review process before enabling
managed signer changes. The repository requires its trusted review workflow,
strict checks against the latest protected base, and squash-only pull request
merges without a bypass. The required workflow checks the exact merge preview.
GitHub records the reviewed head and squash result as distinct revisions, as in
[FR-060](./FR-060-approval-binds-to-the-merged-head-commit.md).

## Inputs

- The authenticated pull request's current head and platform reviews from the
  existing [FR-061](./FR-061-role-policy-and-distinct-individuals.md) gate.
- The full Git merge-preview commit id and the protected remote-tracking ref
  from the trusted workflow. That ref belongs to the source repository.
  The trusted workflow invokes `review-gate` with all three managed-mode
  arguments: `--managed-signers-repository` names the absolute checkout,
  `--protected-ref` names the remote-tracking ref under
  `refs/remotes/origin/`, and `--merge-preview` names the full commit id.
- An SSH-signed annotated approval tag at
  `refs/tags/ea-signer-policy/<base>/<head>` for each change. Here `base` and
  `head` are the full object ids of the protected base and the reviewed head.
  The tag targets the head commit directly. Its
  `Approved-Record-Id` is `signer-policy:<base>:<head>`. Its
  `Approved-Record-Digest` is
  `git-blobs:<allowed_signers>:<enrollment>:<verifier_policy>`. Each field
  is the full Git blob id from the head, with `absent` for a missing optional
  sibling. The signed tag carries the approval meaning required by
  [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md).

## Behavior

- Where managed signer changes are enabled, the gate SHALL check that the
  merge preview has the resolved protected base and the reviewed head as its
  first and second parents, respectively.
- If the head of a signer policy change lacks the resolved protected base in
  its history, then the gate SHALL refuse the change.
- If the proposed signer, enrollment or verifier-policy entry differs between
  the reviewed head and the merge preview, then the gate SHALL refuse the
  change. Entries are regular Git blobs or explicit absences for the optional
  siblings.
- When evaluating reviews in managed mode, the gate SHALL read the FR-061
  role policy from the captured protected base. Enabling managed signer changes
  enables the gate even when the standalone review gate flag is unset. The signed
  tag is a separate approval and fills no review role.
- When the proposed policy differs from the protected policy, the gate SHALL
  validate the captured proposed files under
  [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md),
  [FR-095](./FR-095-declared-authenticator-enrollment.md) and
  [FR-097](./FR-097-grade-signatures-by-algorithm-under-a-verifier-policy.md).
- When the proposed policy differs from the protected policy, the gate SHALL
  accept only an approved FR-041 result for the exact record id and digest
  under the capture from the protected base. The tag signer must be authorized
  by that capture.
- When the tag is an approved FR-041 result, the gate SHALL accept the approval
  only if the entry of its signer in the capture from the protected base is
  also valid at the time of the gate run, whatever date the tag claims. That
  time is the one host-clock sample of the run. The request carries no time.
  For a `cert-authority` entry, the certificate of the signer must also be valid
  at that time. An entry and a certificate without dates have no time limit.
  When the tag carries a second signature (FR-098), the entry of its key must
  also be valid at that time.
- The gate SHALL delegate that second judgment to `ssh-keygen -Y verify`, run
  for each of these signatures on the same tag object, signer and captured list
  with the time of the gate run as `verify-time`.
- The gate SHALL read a validity time without a zone as UTC (FR-037), so the
  zone of the runner does not change the answer.
- If that check cannot be prepared or completed, then the gate SHALL refuse with
  `review_gate_signer_policy_signer_check_incomplete` and tell the reader to run
  the gate again, because the check says nothing about the key.
- If the entry is not valid at the time of the gate run, then the gate SHALL
  refuse with `review_gate_signer_policy_signer_not_current`. This code differs from
  `review_gate_signer_policy_approval_required` because a new tag by the same
  key does not help.
- When the temporary folder cannot hold the private copy of a captured signer
  list, the gate SHALL refuse with
  `review_gate_signer_policy_temporary_folder_unwritable` (FR-037), not report the
  policy files invalid.
- When the three policy entries are unchanged, the gate SHALL evaluate the
  role review without requiring a signer policy tag.
- When GitHub squash-merges the checked head into the protected base, the
  resulting tree becomes the active policy. A signature or review alone does
  not activate a change.
- When a live release attestation verifies a tag, it SHALL use the policy
  captured from the current protected base under
  [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md).
  An independent FR-047 verification against an explicit older committed
  source can reproduce its verdict. That verdict does not establish that the
  old policy was current when the release was accepted.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-109-AC-1 | A history that adds, rotates and removes a release signer advances the protected policy on each squash merge with a correctly bound approval from a prior-policy signer and a satisfied role review of the exact head. Each merge preview and squash result carries the entries the signer approved. | Test |
| FR-109-AC-2 | A missing approval tag, an unsigned tag, a new signing key that exists only in the proposed policy, a wrong tag target, or a tag whose record id or ordered blob digest binds different inputs refuses the change. | Test |
| FR-109-AC-3 | An absent role approval, an approval for an earlier head, or a role policy weakened in the candidate while the protected roles remain unsatisfied refuses the change. | Test |
| FR-109-AC-4 | A stale merge preview, a candidate without the current protected policy base, or a merge preview whose policy entries differ from the signed head refuses the change. | Test |
| FR-109-AC-5 | The gate rejects a proposed missing allowed-signers file, a symlink entry, or enrollment whose digest does not match the proposed allowed-signers bytes. An unchanged valid policy requires no tag. | Test |
| FR-109-AC-6 | Against the protected revision after a signer is removed, a release by that signer is refused even when its tag claims an earlier date. Explicit verification of an earlier release against the earlier protected revision still yields its prior verdict and policy commit. | Test |
| FR-109-AC-7 | The workflow uses immutable source inputs. Enabling managed signer changes runs both gate conditions regardless of the standalone review flag. A second evaluation of the same head and preview reads newly available approvals and changes the result from refused to satisfied. | Test |
| FR-109-AC-8 | On an adopting branch configured with the trusted required workflow and strict squash-only protection without bypass, a signer change fails and is blocked from merging before the signature and reviews are present. Rerunning the required pull request job after both approvals succeeds for the unchanged head and permits a squash merge whose tree contains the reviewed policy blobs. | Demonstration |
| FR-109-AC-9 | The adopter instructions identify the required workflow and trigger, pin the workflow and tool source, specify strict squash-only protection without bypass, and identify which run to rerun after the signature and exact-head role reviews arrive. | Inspection |
| FR-109-AC-10 | On git 2.35 or later, a correctly bound approval tag whose date lies inside the validity window of its signer's entry is refused with `review_gate_signer_policy_signer_not_current` when the gate runs outside that window: after `valid-before` with an earlier tag date, and before `valid-after` with a later tag date. With a tag date outside the window the change is refused with `review_gate_signer_policy_approval_required`. The CLI test reads the git version first and is skipped, not passed, on an older git. A test with a fixed evaluation time covers both ends of the window. The same holds for the validity dates of a certificate whose authority the list names. | Test |
| FR-109-AC-11 | A tag by a signer whose entry is valid when the gate runs is accepted with the current date and with a date some days earlier inside the window, and a tag by a signer whose entry has no dates is accepted. `approval-verify` and `release-verify` still accept, at its claimed date, a tag whose signer's entry has expired since. | Test |
| FR-109-AC-12 | An approval with the current date by a key whose `valid-before` passed an hour ago is refused, and one by a key whose `valid-before` is an hour ahead is accepted, with the zone of the gate set to UTC, west and east of it, with and without the suffix `Z`. | Test |
| FR-109-AC-13 | An approval whose second signature is by a key that expired after the tag date is refused with `review_gate_signer_policy_signer_not_current`, and accepted when that key is valid now. A gate run whose `ssh-keygen` cannot complete the check at the time of the run is refused with `review_gate_signer_policy_signer_check_incomplete`. | Test |

## Dependencies

- [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md)
  defines signed approval verification.
- [FR-061](./FR-061-role-policy-and-distinct-individuals.md) defines the
  independent review decision.
- [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md)
  defines the protected trust source for live issuance.
