---
id: FR-110
title: "Gate pull-request changes on revision-bound specification evidence"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-016"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-060"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-072"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-073"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-075"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-077"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-078"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-104"
    type: references
---

# FR-110: Gate pull-request changes on revision-bound specification evidence

## Description

Tracked by Linear EA-286. Engineering Assurance evaluates a change against the
policy and requirement evidence selected from the protected base revision. A
required check is tied to one repository, pull request, base, head, policy,
tool and attempt. A candidate-authored result cannot establish its own origin.
The result is separate from human approval, which remains bound to the exact
head under FR-059 through FR-065. Private attribution and release readback
consume verified references to the same decision and do not turn missing
evidence into an approval.

## Behavior

- The trusted check collector SHALL resolve the repository, PR, protected base,
  exact head, check policy and attempt from authenticated source observations.
- The protected base policy SHALL select required validations and evidence
  checks for changed requirements, criteria, contracts and clauses. Impact and
  producer reports SHALL be matched to the same revision pair and verified
  origin. A report's contents SHALL NOT establish its own provenance.
- A complete empty selection SHALL return a passing result with its reason.
  Missing, stale, partial, unknown, unavailable, failed or wrong-subject
  required evidence SHALL return a blocking result with a stable reason code.
  Candidate policy changes SHALL be evaluated against the protected base
  policy and SHALL NOT weaken requirements for their own check.
- Candidate execution SHALL use a fixed approved tool plan in an isolated
  environment without private evidence or publication credentials. A trusted
  supervisor SHALL bind observed tool, policy, input tree, attempt, completion
  and output digest. The decision SHALL verify that binding before consuming
  output.
- The public check summary SHALL list unresolved check and attribution gaps,
  safe references and next evidence steps in deterministic order. An
  authorized private view MAY include private provenance details. Settled
  evidence remains available in the retained decision.
- A protected launch SHALL bind its run, authenticated initiating principal,
  approved instruction reference and digest, input and output revisions and
  tracker reference. Reported model identity SHALL remain explicitly
  producer-reported. PR opener or ref-updater identity alone SHALL NOT prove
  agent authorship or human initiation.
- Each checked head SHALL have an immutable decision. A later head or attempt
  SHALL supersede prior passing evidence for the current check. A post-merge
  receipt SHALL bind the verified PR head and merge-result commit and carry
  verified gate and attribution references. Release readback SHALL enumerate
  the protected first-parent interval independently of the receipt store and
  report missing or unknown coverage, including commits without change records.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-110-AC-1 | A changed requirement whose declared check fails blocks the exact head and the reviewer view names the unresolved criterion; a corrected new head gets a fresh passing decision and still requires eligible human approval for that head. | Test and hosted demonstration |
| FR-110-AC-2 | A complete empty selection passes with a reason, while an incomplete, stale, failed, unknown or unavailable required selection blocks with a stable reason. | Test |
| FR-110-AC-3 | A report without trusted origin, an attestation replayed for another subject/tool/policy/attempt, altered output bytes, or a wrong repository/base/head cannot pass. | Test |
| FR-110-AC-4 | Candidate changes to policy files cannot weaken the protected base selection or manufacture a successful result. | Test |
| FR-110-AC-5 | An instruction reference identifies the exact protected launch input; a changed model field is visible only as producer-reported; an untrusted identity claim, human ref updater, PR opener or bot review cannot establish human initiation or approval. | Test |
| FR-110-AC-6 | A superseded or wrong-repository receipt, an old-head approval, missing attribution, or rewrite without new protected observations remains blocked or explicitly unknown. | Test |
| FR-110-AC-7 | A failing required check is held by an independently protected required GitHub workflow in an adopting repository; a corrected current head can pass. | Hosted demonstration |
| FR-110-AC-8 | The squash merge result binds to its verified PR head and carries the immutable gate decision and private BOM/approval references into the receipt. | Test |
| FR-110-AC-9 | Release readback finds an in-scope merge with no receipt even when it has no change-assurance file, excludes an adjacent out-of-interval merge, and distinguishes verified receipts from unknown lifecycle evidence. | Test |
| FR-110-AC-10 | Public output contains only leak-checked references, receipt identity/digest and coverage status; authorized private output can display verified agent, reported model, instruction identity, initiating person and counted human approvers. | Test |

## Dependencies

- [FR-016](./FR-016-rust-onboarding-and-workflow.md) owns workflow
  invariant checks; [FR-019](./FR-019-bounded-producer-execution.md)
  owns bounded producer execution.
- [FR-059](./FR-059-source-adapter-interface-and-github-review-adapter.md)
  through [FR-065](./FR-065-workflow-roles-and-relation-to-signed-release-tags.md)
  own human approval.
- [FR-060](./FR-060-approval-binds-to-the-merged-head-commit.md) owns merged
  head binding. [FR-072](./FR-072-change-record-predicate.md),
  [FR-073](./FR-073-agent-bill-of-materials.md), and [FR-075](./FR-075-push-to-main-receipt-workflow.md)
  own private receipt inputs and publication. [FR-077](./FR-077-missing-receipt-check.md)
  and [FR-078](./FR-078-receipt-verify.md) own release coverage and
  receipt verification.
- [FR-104](./FR-104-agent-step-from-a-dispatch.md) owns the protected agent
  dispatch source. Quire and Quoin own their report payloads and producers;
  Dossier remains a private downstream consumer and is not a dependency of this
  repository's build or publication surface.
