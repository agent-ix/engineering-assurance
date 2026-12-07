---
id: FR-092
title: "Authenticate a signed execution observation and report the run that signed it"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/NFR-010"
    type: "references"
---

# FR-092: Authenticate a signed execution observation and report the run that signed it

## Description

A CI job records what it executed as an in-toto Statement v1 with predicate type
`application/vnd.agent-ix.execution-observation.v1+json`, and signs it with the GitHub attestation action. The
`execution-observation-verify` command is the only way a consumer accepts that record. It reads the
`execution_observer` entries of the workflow-identity policy
([FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md)) from the protected base branch,
verifies the Sigstore bundle with the delegated verifier
([NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md)), and reports the repository, workflow path,
ref, commit, run id, run attempt and event from the signing certificate, together with the signed predicate. The
consumer interprets the predicate; this command checks only its type and version.

The request protocol is `engineering-assurance.execution-observation-verify-request/v1` with the members
`repository` (local checkout), `github_repository`, `base_branch`, `bundle_path` and `subject_path`. The subject
document is the list of in-toto subjects, each a name and a SHA-256 digest, of the files the consumer holds; the
signed subjects must be exactly that list, which binds the observation to their content.

The result protocol is `engineering-assurance.execution-observation-verify-result/v1`. Its `status` is `verified`
or `refused`. A refusal carries one `reason`: `policy_unavailable`, `bundle_unreadable`, `bundle_invalid`,
`predicate_unsupported`, `subject_mismatch`, `signature_invalid`, `untrusted_signer`, `run_claims_invalid` or
`github_trust_root_unavailable` ([FR-101](./FR-101-github-instance-trusted-root.md)), and no other member. A request that is not the closed request is a command error.

## Behavior

- The command SHALL read the workflow-identity policy from the protected base branch and not from the worktree.
- The command SHALL trust only an `execution_observer` entry that names the repository itself, either at the base branch ref or, for a tag-push observation, with a `source_ref_prefix` that the certificate's signer ref starts with ([FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md)).
- The command SHALL refuse a bundle whose predicate type or predicate version it does not know.
- The command SHALL refuse a bundle whose subjects differ from the requested subjects.
- The command SHALL take the commit, run id, run attempt and event from the signing certificate and not from the predicate.
- The command SHALL refuse a certificate whose source repository, source ref or build configuration is not the listed workflow of the repository at the listed ref.
- The command SHALL refuse a certificate matched through `source_ref_prefix` whose trigger event is not `push`.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-092-AC-1 | A bundle signed by the listed observer yields `verified` with the certificate's repository, workflow path, ref, commit, run id, run attempt and event, and the signed predicate. | Test |
| FR-092-AC-2 | An unprotected base branch yields `policy_unavailable`; a signer the base branch does not list as `execution_observer` yields `untrusted_signer`; an invalid signature yields `signature_invalid`. | Test |
| FR-092-AC-3 | An unknown predicate type or version yields `predicate_unsupported`; other subjects yield `subject_mismatch`; a document that is not a signed bundle yields `bundle_invalid` and a missing one `bundle_unreadable`. | Test |
| FR-092-AC-4 | Certificate claims naming another repository or ref yield `untrusted_signer`; a missing commit or a run URI of another repository yields `run_claims_invalid`. | Test |
| FR-092-AC-5 | A bundle signed by the listed workflow at a tag ref under a `source_ref_prefix` entry, on a `push` event, yields `verified` with that tag ref; a branch ref, a pull request ref, a tag ref under another prefix and a non-`push` event yield `untrusted_signer`; an entry listing both `ref` and `source_ref_prefix` yields `policy_unavailable`; the base-branch form still verifies. | Test |

## Dependencies

- **Upstream**: [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).
