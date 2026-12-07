---
id: FR-064
title: "Verify approval statements against the trusted CI workflow identity and the role policy"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-055"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-058"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-061"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/NFR-010"
    type: "references"
---

# FR-064: Verify approval statements against the trusted CI workflow identity and the role policy

## Description

Tracked by Linear PLAT-1685. Engineering Assurance owns the post-merge verification of approval statements
([FR-058](./FR-058-approval-statement-and-predicate.md)). A statement verifies when its signature is valid, the
signing identity matches the workflow-identity policy, the predicate type is the approval predicate, the statement
schema is satisfied, and the statement names the commit and the pull request that the caller asks about. The verifier
then evaluates the verified statements with the role evaluation function of
[FR-061](./FR-061-role-policy-and-distinct-individuals.md) against the policy of the protected base branch at the
commit the pull request merged onto, so the post-merge record is checked against the same policy that the pre-merge
review gate used.

Which workflow identity is trusted is configuration, not code. The workflow-identity policy is a closed-schema document
read from the protected base branch ([FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md)),
`.engineering-assurance/workflow-identities.json`, with `protocol`
`engineering-assurance.workflow-identities/v1` and the member `identities`: a list of entries whose `role` is one of
`statement_writer`, `record_publisher`, `release_attester`, `receipt_writer` or `execution_observer`. Every entry has `role`, `issuer`,
`repository`, `workflow_path` and `ref`, matched against the signing certificate's signer workflow (the workflow whose
code signed), its repository, path and ref. For `statement_writer`, `record_publisher` and
`execution_observer` ([FR-092](./FR-092-execution-observation-verify.md)) the workflow runs in the
repository itself and `ref` is the protected base branch's ref (`refs/heads/` followed by the branch name). An `execution_observer` entry that signs on a tag push instead carries `event` (the literal `push`) and `source_ref_prefix` (a literal prefix of the form `refs/tags/` followed by the tag prefix, such as `refs/tags/v`) and no `ref`: exactly one of `ref` and `source_ref_prefix` is present, and the signer ref of the certificate must start with that prefix, compared as literal text. For the
reusable workflows `release_attester` and `receipt_writer` the signer workflow is an Engineering Assurance workflow
called from another repository: `repository` and `workflow_path` name the Engineering Assurance reusable workflow, and
`ref` is the `refs/heads/` or `refs/tags/` ref at which callers pin it. These two entries also carry `source_repository`
(the repository that triggered the run, exact `owner/name`), `source_workflow_path` (the path of the caller workflow in that
repository), `provenance_workflow_path` (required, with no default: for `release_attester` only, the path of the workflow in that repository whose certificate signs the release execution provenance, read by `release-evidence-verify`; `source_workflow_path` is only the caller, read by `attestation-verify`), `event` (the literal `push`, the trigger event the certificate records) and exactly one of `source_ref` (an exact ref, the default
branch's `refs/heads/` ref for a `receipt_writer` entry that signs change receipts) and `source_ref_prefix` (a literal prefix of the form `refs/tags/`
followed by the tag prefix, for `release_attester`, whose release runs are triggered by a tag push, and for a `receipt_writer` entry that signs tag receipts, [FR-081](./FR-081-tag-receipt-on-approval-and-release-tag-push.md)). A policy may list both kinds of `receipt_writer` entry; a change receipt is verified only against an entry with `source_ref` and a tag receipt only against an entry with `source_ref_prefix`. Matching is exact
on every member, with no wildcard; a prefix is compared as literal text. A signing certificate whose signer ref or
source ref is a pull request ref, or any ref other than the listed one, matches no entry, so a workflow edited on a
pull request branch cannot sign a trusted statement. A statement signed by any other identity is
`untrusted_signer`.

The statement verifier is an internal Rust API used by the receipt-record path; it does not expose a separate command
or JSON result protocol. Its `ApprovalStatementResult` carries the aggregate status, an optional reason present only
for `unverifiable`, and the FR-061 role verdict. For a set of statements it reports the aggregate status defined by
FR-064-AC-20. It adds no cryptography
([NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md)).

The verifier reads the full statements from the private store ([FR-054](./FR-054-record-sink-interface-and-implementations.md)),
where the full private form is always kept for the `public_log` and `private_store` sinks. For a repository whose sink is
`none` nothing is retained, so post-merge verification returns `unverifiable` with the reason
`statements_not_retained`; the pre-merge review gate is unaffected because it reads the platform reviews.

For post-merge verification, the lookup target is the exact tuple of repository, merged pull-request reference and
merged commit. The read contract is specific to approval verification; it does not add a general-purpose record-list
operation to the sink interface. The concrete Git private store reads from the destination configured by FR-055 on
`refs/heads/engineering-assurance-private-records`. Its private-form path is
`records/<owner-hex>/<repository-hex>/<record-id>/private.json`, using the reversible lowercase UTF-8 hex encoding of
each exact source repository owner/name component defined by FR-054; the lookup reads only the subtree for the
requested repository, validates each `record-private/v1` file, and selects approval statements only when the statement
subject repository, pull-request reference and merged commit exactly match the requested tuple. It returns all matches
in ascending `record-id` order, with the statement bytes and the associated DSSE bundle read from the private form and
the final outcome read from the signed `outcome.json` defined in FR-054. Before trusting an outcome, the reader verifies
the exact canonical outcome-statement bytes and signature bundle through the delegated Sigstore verifier, then matches
the signer to a `record_publisher` identity in the protected-base-branch workflow-identity policy. A retained record
with a missing, malformed, altered, invalidly signed or untrusted outcome is a read failure; it is never assumed to be
published. It never searches the publishing repository's refs or receipt notes for private forms.

Out of scope: the git-signature `approval-verify` command of
[FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md), which this command does not replace.

## Behavior

- The statement verifier SHALL return `verified` only for a statement with a valid signature.
- The statement verifier SHALL bind a DSSE bundle to the bytes it is given only when they are its payload, through a subject digest of that statement.
- Under either transparency requirement the statement verifier SHALL require a certificate chain to the trusted root that is valid at a signed time, and a valid signature over the given bytes.
- Where a signer policy requires `public_log`, the statement verifier SHALL return `signature_invalid` for a bundle without a verified transparency-log entry or without a verified signed certificate timestamp.
- Where a signer policy requires `timestamp_only`, the statement verifier SHALL NOT require a transparency-log entry.
- Where a signer policy requires `timestamp_only` and a bundle verifies against only the certificate authorities and timestamp authorities that the trusted root names with the subject organization `GitHub, Inc.`, the statement verifier SHALL NOT require a signed certificate timestamp of it, which GitHub's Sigstore instance does not issue.
- The statement verifier SHALL NOT treat a certificate that a bundle carries as one of those authorities, whatever name that certificate bears.
- If a bundle does not verify against those authorities alone, then the statement verifier SHALL require a verified signed certificate timestamp under either transparency requirement.
- The statement verifier SHALL return `verified` only for a signing identity that matches a listed entry on every member.
- The statement verifier SHALL return `untrusted_signer` for a valid signature by an identity the policy does not list.
- The statement verifier SHALL return `untrusted_signer` for a listed workflow signed at a ref other than the listed ref.
- The statement verifier SHALL return `wrong_subject` when the statement's subject, pull request or merged commit
  differs from the caller's request.
- The statement verifier SHALL return `wrong_subject` for a subject that lacks the SHA-256 of the raw merged commit object or carries another.
- The statement verifier SHALL return `predicate_invalid` for a predicate that breaks the closed schema.
- The statement verifier SHALL return `unverifiable` with the reason `input_unreadable` when the verification inputs cannot be read.
- The statement verifier SHALL return `unverifiable` with the reason `publish_refused` for a statement the leak check refused, which the private store retains.
- The statement verifier SHALL read statements from the private store.
- The statement verifier SHALL return `unverifiable` with the reason `statements_not_retained` for a repository whose sink is `none`.
- The statement verifier SHALL retrieve the complete set of retained approval statements for the exact requested repository, merged pull-request reference and merged commit.
- Each retrieved result SHALL include the exact statement bytes, its associated signature bundle and its publish outcome.
- The statement verifier SHALL verify every matching statement with its associated signature bundle.
- The statement verifier SHALL NOT select a statement by storage order.
- Only statements whose status is `verified` SHALL contribute to the FR-061 evaluation.
- For a non-empty set of matching statements, the aggregate status SHALL be `verified` only when every statement status is `verified`.
- Otherwise, the aggregate status SHALL be the first present status in this fixed precedence order: `unverifiable`, `signature_invalid`, `untrusted_signer`, `wrong_subject`, `predicate_invalid`.
- When the aggregate status is `unverifiable`, the result SHALL carry the reason from a matching statement with that status.
- When matching statements have more than one `unverifiable` reason, the aggregate reason SHALL be the first present reason in this fixed precedence order: `input_unreadable`, `publish_refused`, `statements_not_retained`.
- The statement verifier SHALL return `unverifiable` with the reason `statements_not_retained` when the private store returns no retained matching statement.
- The statement verifier SHALL return `unverifiable` with the reason `input_unreadable` when the private-store read fails.
- The Git private-store reader SHALL read only the configured destination's fixed private-record ref and the subtree
  for the exact requested repository.
- The Git private-store reader SHALL reject a malformed private-form file or unreadable ref as a read failure.
- The Git private-store reader SHALL reject a missing or malformed outcome marker for a retained approval record as a
  read failure.
- The Git private-store reader SHALL reject an outcome whose signature is invalid or whose signer does not match a
  `record_publisher` entry in the protected-base-branch workflow-identity policy as a read failure.
- The Git private-store reader SHALL verify the exact UTF-8 bytes of the canonical outcome statement carried in
  `outcome.json`; it SHALL NOT parse and reserialize that statement before signature verification.
- The outcome signer and verifier SHALL use the delegated Sigstore libraries.
- The outcome signer and verifier SHALL NOT call a public transparency log.
- The Git private-store reader SHALL map an exact `published` outcome marker to `Published` and an exact `refused`
  marker to `Refused`.
- The Git private-store reader SHALL reject an outcome marker whose `sink` or `outcome` disagrees with the stored
  public-form state as a read failure.
- The Git private-store reader SHALL NOT return partial results from a failed tree or blob read.
- The Git private-store reader SHALL return every approval statement whose repository, merged pull-request reference
  and merged commit exactly match the query, in ascending record-ID order, without selecting by file or Git tree order.
- The statement verifier SHALL return `unverifiable` with the reason `publish_refused` for a retained matching statement whose publish outcome was refused, including a leak-check refusal.
- A statement with publish outcome `refused` SHALL NOT contribute to the FR-061 evaluation.
- The statement verifier SHALL evaluate the verified statements with the role evaluation function of FR-061.
- The statement verifier SHALL read the workflow-identity policy and the role policy from the protected base branch.
- The statement verifier SHALL NOT trust an identity named only inside the statement.
- The statement verifier SHALL NOT count a statement that is not `verified`.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-064-AC-1 | A statement signed by the fixture workflow identity listed in the policy at the listed ref, for the requested merged commit and pull request, yields `verified`. | Test |
| FR-064-AC-2 | The same statement checked under a policy that lists a different workflow identity yields `untrusted_signer`. | Test |
| FR-064-AC-3 | A statement with one changed byte yields `signature_invalid`. | Test |
| FR-064-AC-4 | A statement verified against a different merged commit or pull request yields `wrong_subject`. | Test |
| FR-064-AC-5 | A correctly signed statement with an extra predicate member or a wrong predicate type yields `predicate_invalid`. | Test |
| FR-064-AC-6 | A statement whose predicate names a workflow identity as `approver` and is signed by an untrusted identity yields `untrusted_signer`. | Test |
| FR-064-AC-7 | A missing statement file or unreadable trust root yields `unverifiable`. | Test |
| FR-064-AC-8 | A workflow-identity policy or role policy changed on the pull request branch does not change the document used. | Test |
| FR-064-AC-9 | The same workflow path signed at a pull request ref (`refs/pull/N/merge`) yields `untrusted_signer`, and a policy entry with a wildcard or unknown member is refused as invalid. | Test |
| FR-064-AC-10 | Statements for three roles from three individuals, all `verified`, yield the role verdict `satisfied`; with one statement `untrusted_signer`, the verdict is `unsatisfied` naming that role. | Test |
| FR-064-AC-11 | Statements published for a repository on the public sink are read from the private store and verify; for a repository on `none`, verification returns `unverifiable` with `statements_not_retained` while the review gate still returns its verdict. | Test |
| FR-064-AC-12 | A matching retained statement whose publish outcome is `refused` yields an `ApprovalStatementResult` with status `Unverifiable`, reason `PublishRefused`, and an unsatisfied role verdict; the refused statement is not sent to the verifier. | Unit Test |
| FR-064-AC-13 | A release statement signed by the `release_attester` workflow called from a tag push `refs/tags/v1.2.0` of the listed source repository verifies against an entry with `source_ref_prefix` `refs/tags/v`; the same signature from a pull request ref, a branch ref, another source repository or an unlisted signer ref yields `untrusted_signer`. | Test |
| FR-064-AC-14 | A change receipt signed by the `receipt_writer` workflow called from the listed source repository's default branch ref verifies against an entry with `source_ref`; the same signature from a tag ref, checked as a change receipt, yields `untrusted_signer`. | Test |
| FR-064-AC-15 | A release or receipt signed through the listed reusable workflow by a caller workflow at another path in the source repository, or from a run whose trigger event is `schedule`, `workflow_dispatch`, `issue_comment` or `pull_request_target`, yields `untrusted_signer`; an entry for these roles without `source_workflow_path` or `event`, or with an `event` other than `push`, is refused as invalid. | Test |
| FR-064-AC-27 | A `release_attester` workflow identity entry without `source_repository`, or with both `source_ref` and `source_ref_prefix`, is refused as invalid. | Test |
| FR-064-AC-28 | A `receipt_writer` workflow identity entry without `source_repository`, or with both `source_ref` and `source_ref_prefix`, is refused as invalid. | Test |
| FR-064-AC-31 | A `release_attester` entry carries `provenance_workflow_path` and no entry of another role does; an entry without it is refused as invalid. For one entry whose caller is `tag-attestation.yml` and whose provenance workflow is `native-release-build.yml`, the execution-provenance signer policy names `native-release-build.yml` and the release-statement source policy names `tag-attestation.yml`. | Test |
| FR-064-AC-30 | An `execution_observer` entry with `source_ref_prefix`, `event` `push` and no `ref` is accepted and matches the listed workflow at a signer ref that starts with the prefix, and only there: a branch ref, a pull request ref and a tag ref outside the prefix match nothing. An entry with both `ref` and `source_ref_prefix` is refused as invalid. | Test |
| FR-064-AC-16 | For a request naming one repository, merged pull-request reference and merged commit, the verifier retrieves every retained matching approval statement, including its exact statement bytes, associated signature bundle and publish outcome; with multiple matches it verifies every statement and does not choose one by storage order, and only `verified` statements contribute to the FR-061 role verdict. | Test |
| FR-064-AC-17 | A private-store lookup with no retained statement matching the exact repository, merged pull-request reference and merged commit yields `unverifiable` with reason `statements_not_retained`. | Test |
| FR-064-AC-18 | A private-store read failure yields `unverifiable` with reason `input_unreadable`. | Test |
| FR-064-AC-29 | A `receipt_writer` entry with `source_ref_prefix` and no `source_ref` is accepted as a tag receipt identity and never verifies a change receipt; a policy listing one `source_ref` entry and one `source_ref_prefix` entry for `receipt_writer` is valid. | Test |
| FR-064-AC-19 | A sole retained matching statement whose publish outcome was refused, including by the leak check, yields `unverifiable` with reason `publish_refused` and is not counted in the FR-061 role verdict. | Test |
| FR-064-AC-20 | For a non-empty matching set, the aggregate status is `verified` only when every statement verifies; otherwise it is the first present status in the fixed order `unverifiable`, `signature_invalid`, `untrusted_signer`, `wrong_subject`, `predicate_invalid`. Thus, one `verified` and one `untrusted_signer` statement produce aggregate `untrusted_signer`, while the role verdict counts only the verified statement; when multiple results are `unverifiable`, the result reason is the first present in the fixed order `input_unreadable`, `publish_refused`, `statements_not_retained`. | Test |
| FR-064-AC-21 | A Git private-store lookup reads the configured destination's fixed ref and returns every statement for the exact repository, merged pull request and merged commit, in ascending record-ID order; a statement with a different repository, pull request or commit is omitted. | Test |
| FR-064-AC-22 | A malformed private-form file, missing or malformed signed outcome, invalid outcome signature, untrusted outcome signer, or failed Git tree/blob read yields `unverifiable` with reason `input_unreadable` and returns no partial statement set; a readable store with no matching record yields `statements_not_retained`. | Test |
| FR-064-AC-23 | After the Git private-store round trip, the exact RFC 8785 approval-statement bytes, signature-bundle string, and verified final publish outcome are returned unchanged; the verifier accepts a published fixture statement and rejects a one-byte change. | Test |
| FR-064-AC-24 | Changing a well-formed stored outcome field or its bundle after signing makes the private-store read `unverifiable` with reason `input_unreadable`, even when the changed outcome remains structurally valid. | Test |
| FR-064-AC-25 | Publishing a correctly payload-bound receipt signature whose authenticated workflow identity differs from the protected `ReceiptWriter` policy is refused before the public record or log is written. | Test |
| FR-064-AC-32 | Under `timestamp_only` a bundle without a log entry, whose certificate chain ends at a certificate authority the trusted root names `GitHub, Inc.` and carries no signed certificate timestamp, passes the signature checks, also under a trusted root that holds another instance's authorities and certificate-transparency logs; an altered signature or payload, a missing or altered signed time, a root that did not issue the certificate, an unlisted signer or issuer and another subject are refused; a certificate whose chain ends at any other authority, and whose signed certificate timestamp cannot be verified, yields `signature_invalid`, with or without a log entry, also when the bundle supplies an intermediate named `GitHub, Inc.`. | Test |
| FR-064-AC-33 | Under `public_log` a bundle without a log entry, or whose signed certificate timestamp the trusted root cannot verify, yields `signature_invalid`; a logged bundle with a verified timestamp verifies, and refuses the same alterations, signers and subjects. | Test |

## Dependencies

- **Upstream**: [FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md),
  [FR-058](./FR-058-approval-statement-and-predicate.md),
  [FR-061](./FR-061-role-policy-and-distinct-individuals.md),
  [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).
- **Downstream**: the required-check and change-record requirements of EA-98.
