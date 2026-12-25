---
id: FR-078
title: "Verify a receipt against the pinned workflow identity, the commit and the role policy"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-074"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-061"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-072"
    type: "references"
---

# FR-078: Verify a receipt against the pinned workflow identity, the commit and the role policy

## Description

Tracked by Linear EA-98. The `receipt-verify` command verifies the receipt of one commit and reports a status. It reads the note and identifies the three statements by predicate type and not by line position; a note with more than three lines is read in groups, one per verification summary: each summary names its change-record and test-result statements by digest, so a group is a summary plus the two statements whose digests it lists. [Groups of a note](#groups-of-a-note) defines which group is the receipt. It verifies each bundle's signature and checks that the signer matches the `receipt_writer` entry of [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md) on every member of that entry; it checks that the change-record subject is the requested commit and tree; it validates the predicate against its closed schema ([FR-072](./FR-072-change-record-predicate.md)); it checks that the summary's input digests match the other two statements; and it re-evaluates the approvals entries of the change record against the approval statements and the role policy of the protected base branch ([FR-061](./FR-061-role-policy-and-distinct-individuals.md)), so a record whose `approvals` claim a covered role that the statements do not support fails. The result is one JSON line `engineering-assurance.receipt-verify-result/v1` with `status` one of `verified`, `verified_failed` (a genuine failed receipt), `untrusted_signer`, `signature_invalid`, `wrong_subject`, `predicate_invalid`, `approvals_mismatch`, `unverified_group` or `unverifiable`, and `reason` only on `unverifiable`, one of `note_absent`, `note_unreadable`, `trust_root_unreadable` or `policy_unreadable`; the schema is closed. When a note holds more than one group and the status is neither `verified`, `verified_failed` nor `unverifiable`, the result also has `refused_groups`, with one object for each group the status rests on: `summary`, the SHA-256 of the canonical bytes of its summary statement as `sha256:<hex>`; `claimed_time`, the `timeVerified` of that summary, absent when it is not an RFC 3339 time; and `status`, why the group was refused. The claimed time of a group whose summary does not verify is not proven. A `verified` or `verified_failed` result over a signed test result that is not a clean pass under [FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md), such as `WARNED`, also has `test_results`, the predicate of that statement as signed; the status stays what it is. It adds no cryptography ([NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md)).

This requirement governs the existing `receipt-verify` command. The portable
client route reads a local Git note and uses receiver-supplied local trust
inputs as defined by [FR-114](./FR-114-portable-offline-verifier.md), without
invoking the GitHub-instance root provider of FR-101.

## Groups of a note

A summary is verified when its signature and its signer verify and it names the requested
commit. One function decides the groups of a note for every command that reads one:
`receipt-verify`, `receipt-missing`, `receipt-note` and the `receipt` and
`release-attestation` routes of `offline-verify`.

- When every summary is verified, the group with the latest `timeVerified` SHALL be the
  receipt, and its result SHALL be the result of the note. The receipt verifier SHALL NOT
  report an older group in its place. A verified summary whose time is not an RFC 3339
  time makes the result `predicate_invalid`.
- When some summaries are verified and another is not, the receipt verifier SHALL return
  `unverified_group` and name each group whose summary is not verified. The time such a
  summary states is not proven, so nothing shows that the group is older than the receipt.
- A summary that the trusted signer signed for another commit is a verified statement that
  the group is not a receipt of the requested commit. The receipt verifier SHALL set that
  group aside when another summary of the note is verified.
- When no summary is verified, the receipt verifier SHALL return the result of the group
  with the latest stated time.
- When two groups state the same latest time, or when the note holds two signed copies of
  a statement that the receipt names, the receipt verifier SHALL return a good result only
  when each of them gives it.
- Of the results of those groups and copies, a statement that does not verify or breaks its
  contract SHALL outrank approval statements that are missing or do not match, so that a
  command without approval statements reports the same refusal as one with them, in every
  order of the lines.

A person who can write the note can therefore stop a good receipt from verifying by adding
a group that does not verify. That is accepted: the check fails closed. A person who can
write the note can also remove a whole group, and no check of the note alone can see that.

## Behavior

- The receipt verifier SHALL verify the signature of each bundle through the delegated stack.
- The receipt verifier SHALL return `untrusted_signer` when the signer does not match the `receipt_writer` entry on every member.
- The receipt verifier SHALL return `wrong_subject` when the subject commit or tree differs from the requested commit.
- The receipt verifier SHALL reject a receipt statement whose subject lacks the SHA-256 of the raw commit object or carries another.
- The receipt verifier SHALL return `predicate_invalid` when the predicate breaks its closed schema.
- The receipt verifier SHALL return `predicate_invalid` when the summary `verificationResult` is not `PASSED` for a `passed` change record and `FAILED` for a `failed` one.
- The receipt verifier SHALL return `predicate_invalid` when the `result` of the Test Result contradicts its failed and warned tests.
- The receipt verifier SHALL return `approvals_mismatch` when an approvals entry claims a role that the verified statements do not cover.
- The receipt verifier SHALL return `approvals_mismatch` when the roles of the approvals entries are not exactly the roles that the role policy requires, for a `passed` and for a `failed` change record.
- The receipt verifier SHALL return `verified_failed` for a valid receipt whose status is `failed`.
- The receipt verifier SHALL return `unverifiable` with one reason of the closed set when the note or the trust inputs cannot be read.
- The receipt verifier SHALL NOT report `verified` for a receipt whose status is `failed`.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-078-AC-1 | The fixture receipt of a passing change yields `verified`, and of a failing change yields `verified_failed`. | Test |
| FR-078-AC-2 | A receipt signed by another workflow, by the change-receipt workflow from a pull request or tag source ref, or from another source repository, yields `untrusted_signer`. | Test |
| FR-078-AC-3 | A receipt copied to another commit yields `wrong_subject`; one with a changed byte yields `signature_invalid`; one with an extra predicate member yields `predicate_invalid`. | Test |
| FR-078-AC-4 | A change record that claims all roles `covered` while one approval statement is missing yields `approvals_mismatch`. | Test |
| FR-078-AC-5 | A missing note, an unparsable note, an unreadable trust root and an unreadable policy yield `unverifiable` with `note_absent`, `note_unreadable`, `trust_root_unreadable` and `policy_unreadable`, and a result with another reason fails the result schema. | Test |
| FR-078-AC-6 | A role policy changed on the pushed branch does not change the policy used. | Test |
| FR-078-AC-7 | A note holding two complete groups for one commit, with the lines in any order, verifies as the group of the verified summary with the latest `timeVerified`, each group being a summary plus the two statements its input digests name; a note whose lines are in a different order from the writer's verifies the same way; a note in which no summary verifies reports the result of the latest group. | Test |
| FR-078-AC-8 | With an older passed and a newer failed group, both intact, the result is `verified_failed`. With an invalid signature on the change record or on the test result of the newer group it is `signature_invalid`, in every order of the lines. The same damage to the older group leaves the result of the newer group. | Test |
| FR-078-AC-9 | With an invalid signature on the summary of one of two groups, older or newer, the result is `unverified_group` in every order of the lines. When that group is the only one, the result is `signature_invalid`. A group that the trusted signer signed for another commit does not change the result of the receipt. | Test |
| FR-078-AC-10 | Two groups with the same latest time, one passed and one failed, do not yield `verified` in any order of the lines, and neither does a receipt of which the note also holds a copy of a named statement with an invalid signature. When one of the two groups, or that copy, does not verify, the result is `signature_invalid` and names only the refused group, also without approval statements, in every order of the lines. | Test |
| FR-078-AC-11 | A refused result over more than one group names each group it rests on by summary digest, claimed time and status, and a result over one group, a good result and `unverifiable` have no `refused_groups`. | Test |
| FR-078-AC-12 | For a note whose newest group is refused, among them one of two groups with the latest time and a group of which the note holds a damaged copy of a statement, or that has an unverified group, `receipt-verify` and `offline-verify` give the same status and the same refused groups. `receipt-verify` has no approval statements to read, so for a sound newest group it returns `approvals_mismatch` when the group claims a covered role and otherwise `unverifiable` with `statements_not_retained`, never `verified`. `receipt-missing` lists the commit of a note with an unverified group, or whose newest group is refused, as `invalid_receipt`, and `receipt-note` does not count such a note as a stored receipt. | Test |
| FR-078-AC-13 | A receipt whose signed test result is `WARNED` stays `verified`, and its result holds that test result with the warned tests as `test_results`, as does a `verified_failed` one with its failed tests. A receipt with a clean `PASSED`, a refused one and an `unverifiable` one have no `test_results`. `receipt-verify` and `offline-verify` build the result with the same function. | Test |
| FR-078-AC-14 | A validly signed receipt whose summary says `PASSED` over a `failed` change record, or `FAILED` over a `passed` one, or whose Test Result says `PASSED` and names a failed test, yields `predicate_invalid`. | Test |
| FR-078-AC-15 | Under a policy that requires `engineer` only, a validly signed `passed` receipt that lists `engineer` as `covered` and `manager` as `missing` yields `approvals_mismatch`. Under a policy that requires `engineer` and `manager`, a validly signed `failed` receipt that lists `engineer` only yields `approvals_mismatch`. | Test |

## Dependencies

- **Upstream**: [FR-074](./FR-074-per-change-receipt-bundle-records-failures-too.md), [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [FR-061](./FR-061-role-policy-and-distinct-individuals.md), [FR-072](./FR-072-change-record-predicate.md), [NFR-010](../non-functional/NFR-010-no-cryptography-of-our-own.md).
- **Downstream**: [FR-077](./FR-077-missing-receipt-check.md).
