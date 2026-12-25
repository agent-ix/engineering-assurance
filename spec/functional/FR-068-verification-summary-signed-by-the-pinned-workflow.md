---
id: FR-068
title: "Sign one verification summary of the release with a pinned Engineering Assurance reusable workflow"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-067"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-066"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/NFR-010"
    type: "references"
---

# FR-068: Sign one verification summary of the release with a pinned Engineering Assurance reusable workflow

## Description

Tracked by Linear EA-97. The release set contains one SLSA Verification Summary Attestation v1, signed by the Engineering Assurance reusable workflow `release-attestation.yml` ([FR-070](./FR-070-release-and-receipt-workflow-files.md)). The signing identity is the `release_attester` entry of the workflow-identity policy ([FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md)): the Engineering Assurance workflow at its pinned ref, called from the releasing repository by a tag push. A consumer verifies the set with the stock `gh attestation verify` and its `--signer-workflow` option naming that workflow, or with the Engineering Assurance `attestation-verify` command, which also performs the checks of this requirement.

The summary states what the workflow verified: the verifier id is the workflow identity, the time is the verification time, the resource is the repository at the release tag reference, the policy names the role policy of [FR-061](./FR-061-role-policy-and-distinct-individuals.md), the input attestations are the other three statements by digest (each `sha256` digest member is 64 lowercase hexadecimal characters computed over the RFC 8785 canonical bytes of the named JSON document), and the result is `PASSED` only when [FR-047](./FR-047-release-record-and-signed-release-tag.md) reported `released`, the role evaluation was satisfied (or the role step reported `not_retained` for a repository whose sink is `none`), the three input statements verified and the Test Result statement's result is `PASSED`. The `release-summary` command verifies the three bundles under the workflow identity and writes no summary when one does not verify or names other artifacts; its subjects are the artifacts those bundles name. The artifacts come from the caller's build and the reusable workflow does not build them ([FR-066](./FR-066-release-attestation-set-and-subjects.md)), so it cannot claim a build level: the list of verified levels is empty. The statement's subjects are the artifact files and the release commit as a git commit digest. The summary adds one member to the third-party predicate, `approvalSource`: `signed_tag` when the role step reported `not_retained` (the signed release tag is the approval, the baseline tier), and `per_pr_statements` when the roles were satisfied from retained per-pull-request approval statements (the regulated tier). A verifier takes the expected source from the repository's protected sink configuration and rejects a summary that names the other one. Signing uses the delegated stack of [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).

## Behavior

- The reusable workflow SHALL sign the verification summary with its own workflow identity.
- The reusable workflow SHALL set the result to `PASSED` only when `release-verify` reported `released`, the role evaluation was satisfied or reported `not_retained`, the three input statements verified and the Test Result is `PASSED`.
- The reusable workflow SHALL write no summary when an input statement does not verify or the three name different artifacts.
- The reusable workflow SHALL write no summary when an input was not signed from the releasing repository at the release tag.
- The reusable workflow SHALL leave the list of verified levels empty.
- The reusable workflow SHALL name the other three statements as input attestations by the digest of their RFC 8785 canonical bytes.
- The reusable workflow SHALL add the release commit as a subject by git commit digest.
- The attestation verifier SHALL reject a summary whose signing identity does not match the `release_attester` entry on every member.
- The attestation verifier SHALL reject a summary signed by the listed workflow from a source ref outside the listed tag prefix.
- The attestation verifier SHALL reject a summary whose `verificationResult` is not `PASSED`.
- The attestation verifier SHALL reject a release attestation set whose Test Result statement has a result other than `PASSED` or names a failed test, whatever result the summary states.
- The attestation verifier SHALL also reject a Test Result statement that has no result, has a result it does not know, or contradicts itself: a `PASSED` that names a warned test, and a list of failed or warned tests that is not a list.
- One function SHALL decide whether a Test Result is a clean pass, for the workflow that signs a summary and for every command that verifies a set: `attestation-verify`, the `release-attestation` route of `offline-verify`, and the check of a set signed under [FR-111](./FR-111-portable-release-provenance.md).
- The refusal SHALL state the result and name the failed tests: at most 20 names, each of at most 200 characters, control characters escaped, and the number of names left out.
- The caller SHALL invoke the reusable workflow at the same tag it passes as `ea_tooling_tag`, because the summary is refused for any other signer ref.
- The reusable workflow SHALL record the approval source in the `approvalSource` member of the verification summary predicate, `signed_tag` for `not_retained` and `per_pr_statements` otherwise.
- A verifier SHALL refuse a verification summary that names no `approvalSource` and SHALL say that the member is missing; summaries written before version 0.13.0 are not accepted.
- The reusable workflow SHALL NOT add any other member to the verification summary predicate.
- The `attestation-verify` result SHALL state in `approval` the approver and the meanings of the release tag, and in `role_approvals` the role, approver and meaning of each retained approval statement, so that `verified` is never read without them. It judges neither.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-068-AC-1 | The fixture summary verifies with the `attestation-verify` command and with a stand-in for `gh attestation verify --signer-workflow` naming the reusable workflow. | Test |
| FR-068-AC-2 | A summary with result `PASSED` is produced only when the release is released, the roles are satisfied and the Test Result is `PASSED`, over every combination; no summary is produced over an unverified input. | Property |
| FR-068-AC-3 | A summary signed by another workflow, by the listed workflow from a pull request ref or branch ref, or from another source repository, is rejected as `untrusted_signer`. | Test |
| FR-068-AC-4 | The summary's input attestations equal the digests of the canonical bytes of the three other statements, and changing one of them makes the verification fail. | Test |
| FR-068-AC-5 | The summary carries the release commit as a git commit subject and the tag reference in its resource, and the verifier fails it when the tag reference resolves to a different commit. | Test |
| FR-068-AC-6 | The summary carries no predicate member beyond those of the third-party schema, the `approvalSource` member and an empty level list. | Test |
| FR-068-AC-7 | A role status `not_retained` yields `PASSED` with `approvalSource` `signed_tag`; a role status `satisfied` yields `PASSED` with `per_pr_statements`; any other role status yields `FAILED`. `attestation-verify` accepts the first for a repository on sink `none` without a role re-check and rejects it for any other sink, and rejects `per_pr_statements` for sink `none`. | Test |
| FR-068-AC-8 | A validly signed set whose summary says `PASSED` is refused with `release_tests_not_passed`, by `attestation-verify` and by `offline-verify`, when its Test Result is `FAILED` with a failed test, `PASSED` with a failed test, `FAILED` without one, `WARNED`, `PASSED` with a warned test, an unknown result or none, or when its list of failed tests is not a list. The refusal states the result and names the failed tests within its bounds. The same set with a clean `PASSED` verifies. The summary builder states `PASSED` for the clean form only, and a provider-signed set with one of the other forms is refused. | Test |
| FR-068-AC-9 | For a release whose tag states `rejected`, `attestation-verify` answers `verified` and its result shows that meaning and the approver of the tag, and the role, approver and meaning of each retained approval. | Test |
| FR-068-AC-10 | A summary that names no `approvalSource`, as versions before 0.13.0 wrote it, is refused; `attestation-verify` and `offline-verify` report `release_summary_approval_source_missing`. | Test |
| FR-068-AC-11 | A summary whose `verificationResult` is `FAILED` is refused, although each other member is as expected. | Test |

## Dependencies

- **Upstream**: [FR-066](./FR-066-release-attestation-set-and-subjects.md), [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md), [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).
- **Downstream**: [FR-070](./FR-070-release-and-receipt-workflow-files.md), [FR-071](./FR-071-release-attestations-publish-through-the-sinks.md).
