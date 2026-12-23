---
id: FR-067
title: "Attest a release only after the signed tag and the role policy verify"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-061"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-053"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-060"
    type: "references"
---

# FR-067: Attest a release only after the signed tag and the role policy verify

## Description

Tracked by Linear EA-97. The release attestation workflow attests a release only when the person-signed release tag verifies. It runs `release-verify` ([FR-047](./FR-047-release-record-and-signed-release-tag.md)), which runs the `approval-verify` verification of [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md), against an allowed-signers file read from the protected base branch ([FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md)); the file of the tag's own commit is not trusted. Only a `released` result lets the workflow write any statement or publish any record; any other status fails the workflow and writes nothing.

The workflow then evaluates the role policy ([FR-061](./FR-061-role-policy-and-distinct-individuals.md)). The role step is attestation workflow code and lives outside the release module, which reads no approval statement ([FR-065](./FR-065-workflow-roles-and-relation-to-signed-release-tags.md)). The signed tag stays the only release decision ([NFR-007](../non-functional/NFR-007-no-release-without-a-person.md)); the roles are an additional condition. The role step works as follows.

- The pull request is found from the statements, not from the tag: the statements to evaluate are those whose `merged_commit` equals the commit the tag peels to ([FR-060](./FR-060-approval-binds-to-the-merged-head-commit.md)). The tagged commit is the release commit of [FR-047](./FR-047-release-record-and-signed-release-tag.md), so a squash merge of the release pull request, or a rebase merge whose tip is the release commit, produces it and the tag must point at that merged commit, not at the pull request head. A merge-commit merge yields a commit with two parents, so `release-verify` reports `not_released` (`release_commit_not_child_of_baseline`) and nothing is attested. A rebase merge binds only the rebased tip; a tag on any other rebased commit finds no statements.
- If the source reports a merged pull request whose merge result is the tagged commit but no statements exist yet, the statement writer has not run: the result is `release_roles_statements_pending`, a retryable result, and nothing is written.
- If no merged pull request has the tagged commit as its merge result (a direct push, or a rebased commit that is not the tip), the result is `release_roles_no_pull_request`.
- If the source lookup of the merged pull request fails, the result is `release_roles_source_unavailable`, a retryable result, and nothing is written; a failed lookup is never reported as `release_roles_no_pull_request`.
- A repository whose resolved sink is `none` retains no approval statement, so this step does not read the pull request or the store. Its result is `role_status=not_retained`, read from the sink configuration on the protected base branch, and the signed release tag is the only approval (the baseline tier). The verification summary records the approval source `signed_tag` for it and `per_pr_statements` for every other repository.
- Otherwise the statements are verified under [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md) and evaluated with the function of [FR-061](./FR-061-role-policy-and-distinct-individuals.md); an unsatisfied evaluation, including `approval_role_unstaffed`, writes nothing and reports the evaluation's named result.

The `release-roles` command and the `attestation-verify` command run the same role evaluation; neither accepts a caller's verdict or statements. A private store that nothing was ever written to retains no statement, so it yields `release_roles_statements_pending`.

The verification summary names the tag in its resource and the release commit as a subject ([FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md)). A verifier that rereads the tag, and finds it altered, moved or re-signed by another key, gets a different `release-verify` result and rejects the set.

## Behavior

- The release attestation workflow SHALL run `release-verify` for the tag before writing any statement.
- When the release attestation workflow runs `release-verify`, it SHALL use a verified OpenSSH release at version 10.4 or later, so tags with a supported composite second signature can be verified.
- The release attestation workflow SHALL read the allowed-signers file from the protected base branch.
- The release attestation workflow and `attestation-verify` SHALL give `release-verify` the committed trust source `<base_commit>:<allowed_signers_path>`, never a copy of the file, so that the enrollment and the verifier policy beside it are captured under FR-095 and FR-097.
- The release attestation workflow SHALL set `require_current_signer` to `true` in its `release-verify` request, because an attestation authorizes a new action. The signer's entry then decides at the time of the run, whatever date the tag claims.
- The workflow SHALL also set `current_signer_for_seconds` to 3600 and pass the resulting `signer_current_until` to the signing jobs, because they sign later than the check runs. A key or certificate that ends within that hour is refused.
- When `release-verify` does not report `released`, the workflow SHALL show each reason with the explanation that `release-verify` writes for it (FR-047).
- Each job that signs, `attest` and `package`, SHALL refuse before any other step unless the verification step ran in the same run attempt, and SHALL tell the reader to re-run all jobs. A re-run of a single job or of the failed jobs keeps the outputs of the earlier `verify` job, whose signer may have expired or been removed from the list since.
- The same first step SHALL refuse when the clock is past `signer_current_until`, or when the verification step named no such time, and SHALL tell the reader to re-run all jobs. It compares values that the `verify` job wrote, so the signing jobs ([NFR-011](../non-functional/NFR-011-signing-jobs-run-no-agent.md)) need no checkout, policy or second verification.
- What stays open: a key that is removed from the list or revoked after the `verify` job is not detected within the same attempt, and the clock is read once, at the start of each signing job.
- The release attestation workflow SHALL give `release-verify` the address `<base_commit>:.engineering-assurance/release-meanings.json` as `approving_meanings`, so that the protected base branch says which meanings approve a release. The commit of the tag has no say in it.
- When `release-verify` reports `meaning_not_approving`, the workflow SHALL print the meaning, the accepted list, the file and what to add to it.
- When `release-verify` refuses, the workflow SHALL print its code and message.
- `release-meanings.json` MAY also hold `roles`, which gives for each role the meanings of an approval that approve. When it does, `release-roles` SHALL judge each retained approval statement of a required role by the list of that role, comparing the whole text. It SHALL refuse with `release_roles_meaning_not_approving`, naming the role, the approver and the meaning, when a meaning is not in the list, also when another approval covers the role; with `release_roles_approving_meanings_missing` when a required role has no list; and with `release_roles_approving_meanings_invalid` when the file cannot be read or used.
- Without the file or without `roles`, `release-roles` SHALL NOT judge the meaning of a role approval.
- When the role statements are satisfied, the `release-roles` result SHALL name the role, the approver and the meaning of each retained approval in `approvals`.
- The release attestation workflow SHALL print these approvals, and the code and message of a refusal.
- `attestation-verify` SHALL NOT set `approving_meanings` and SHALL NOT judge the meanings of the role approvals. It issues nothing; it states the meanings in its result (FR-068).
- `attestation-verify` SHALL NOT set `require_current_signer`, because it issues nothing and an attested release stays verifiable after the key of its signer expires.
- The release attestation workflow SHALL write nothing when `release-verify` reports a status other than `released`.
- When the released record binds an SBOM (FR-047), the `verify` job SHALL retain for the signing job the bytes of that file at the release commit, after they match the recorded digest and are a CycloneDX JSON document, and SHALL name the recorded digest in its outputs. Bytes that are not such a document SHALL fail the job with `release_sbom_invalid`.
- When the record binds an SBOM, the CycloneDX statement SHALL be made over those bytes and over no SBOM that the workflow generates. When it binds none, the statement SHALL be made over the SBOM of the `windows-sbom` job, and the `attest` job SHALL refuse before the first statement, with `release_sbom_invalid`, when that file is not a CycloneDX JSON document. The `attest` job SHALL refuse before the first statement when the retained bytes are absent or do not have the digest the `verify` job named.
- The `attest` job SHALL compute the subject list of the release files it downloaded and SHALL refuse before the first statement, with `release_artifact_subjects_differ`, when it is not the list the `verify` job retained.
- The release attestation workflow SHALL select the statements whose `merged_commit` equals the commit the tag peels to.
- The release attestation workflow SHALL report `not_retained` and write no failure for a repository whose resolved sink is `none`, without reading the pull request or the private store.
- The release attestation workflow SHALL evaluate the role policy over those statements with the evaluation function of FR-061.
- The release attestation workflow SHALL write nothing and report `release_roles_statements_pending` when the source reports a merged pull request for the tagged commit and no statement exists.
- The release attestation workflow SHALL write nothing and report `release_roles_no_pull_request` when no merged pull request has the tagged commit as its merge result.
- The release attestation workflow SHALL write nothing and report `release_roles_source_unavailable` when the source lookup of the merged pull request fails.
- The release attestation workflow SHALL write nothing and report `approval_role_unstaffed` naming the role when a required role is unstaffed.
- The release attestation workflow SHALL write nothing when the role evaluation is not `satisfied`.
- The release module SHALL NOT read an approval statement.
- The release attestation workflow SHALL NOT treat a satisfied role evaluation as the release decision.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-067-AC-1 | A fixture release with a tag signed by the record's decision owner, a squash-merged release pull request and a satisfied role evaluation yields the full attestation set. | Test |
| FR-067-AC-2 | The same release with an unsigned tag, a tag signed by an unmapped key, or a tag whose `Approved-Record-Digest` differs yields no statement and a failed workflow run reporting the `release-verify` status. | Test |
| FR-067-AC-3 | A release whose allowed-signers file is changed on the tag's commit but not on the protected base branch is verified against the base branch's file. | Test |
| FR-067-AC-4 | A release with a valid tag and a policy of three roles with two covered yields nothing and names the missing role; a policy that lists an unstaffed role yields `approval_role_unstaffed` naming it. | Test |
| FR-067-AC-5 | A tag pushed before the statement writer ran yields `release_roles_statements_pending`; after the statements exist the same run succeeds. | Test |
| FR-067-AC-6 | A tag on a commit pushed directly, and a tag on a rebased commit that is not the tip, yield `release_roles_no_pull_request`. | Test |
| FR-067-AC-7 | A source lookup that fails yields `release_roles_source_unavailable`, not `release_roles_no_pull_request`; after the source recovers the same run proceeds. | Test |
| FR-067-AC-8 | A tag pointing at the release pull request's head commit instead of the merged commit finds no statements and yields `release_roles_no_pull_request`; a release pull request merged by a merge commit yields `not_released` with `release_commit_not_child_of_baseline` and no statement; a rebase merge whose tip is the release commit and a squash merge each attest. | Test |
| FR-067-AC-9 | A fixture tag moved to another commit after attestation makes the verification of the set fail, and a satisfied role evaluation with no signed tag yields no statement. | Test |
| FR-067-AC-11 | For a repository on sink `none`, `release-roles` reports `not_retained` without a pull request lookup or a store read, and the role step passes `not_retained` on; for a repository on any other sink with no private store token it still fails with `release_roles_source_unavailable`. | Test |
| FR-067-AC-10 | Static inspection shows no code path of the release module reads an approval statement and that the role step is in the attestation workflow code (FR-065-AC-5). | Inspection |
| FR-067-AC-12 | A verifier policy committed beside the allowed-signers file at the protected base commit decides the `release-verify` result that `attestation-verify` and the workflow act on; a policy there that is a symlink or a directory is an error and never counts as absent. | Test |
| FR-067-AC-13 | When running `release-verify`, the release workflow verifies its OpenSSH tool release and uses version 10.4 or later. | Test |
| FR-067-AC-14 | The verification step of the workflow, run with the real `release-verify`, fails for a correctly signed tag with an earlier date whose signer's entry on the protected base has expired since, and names `signer_not_current` and what to do. It succeeds when that entry is valid now. The request of `attestation-verify` does not carry `require_current_signer`. | Test |
| FR-067-AC-15 | The verification step of the workflow, run with the real `release-verify` and no meanings file on the protected base, fails for a correctly signed release tag with the meaning `rejected: do not release` and prints that meaning, `meaning_not_approving`, the file and the member to add. It succeeds for `approved for release`. | Test |
| FR-067-AC-16 | The same step fails for a repository's own meaning without the file and when only the tagged commit has the file, and succeeds when the file on the protected base lists the meaning. A file there that is empty, malformed, has an unknown member or an empty list fails the step for `approved for release` too, and the step names the file. | Test |
| FR-067-AC-17 | The verification step fails for a tag with the current date by a key that has expired, and its log names `untrusted_signer`, the list and the validity dates. | Test |
| FR-067-AC-18 | The first step of `attest` and of `package` fails when the verification step ran in another run attempt, or wrote no attempt, and says to re-run all jobs. It succeeds when the attempt is the same. | Test |
| FR-067-AC-19 | The verification step fails for a tag whose signer's entry ends in 30 minutes, and its log names `signer_expires_soon`. When the entry ends in two hours it succeeds and writes an instant one hour after the check. The first step of `attest` and of `package` fails when the clock is past that instant or when it is missing, and says to re-run all jobs. It succeeds before that instant. | Test |
| FR-067-AC-20 | With `roles` in the meanings file of the protected base, `release-roles` refuses a retained approval with the meaning `rejected` with `release_roles_meaning_not_approving` and names the role and the meaning, also when a second approval of the role is listed; it refuses a required role without a list and a malformed file, each by its code; with a listed meaning it is `satisfied` and names role, approver and meaning. | Test |
| FR-067-AC-21 | Without the file, and with a file without `roles`, an approval with the meaning `rejected` satisfies its role and the result shows that meaning. | Test |
| FR-067-AC-22 | The verification step of the workflow, run with the real program on a release whose record binds an SBOM, retains exactly the committed bytes and outputs their digest; for a record without one it retains nothing and outputs an empty digest; for a record that binds bytes that are not a CycloneDX document the step fails and names `release_sbom_invalid`. | Test |
| FR-067-AC-23 | The check of the `attest` job selects the recorded SBOM when a digest is named and the generated one otherwise, and writes nothing when the recorded bytes are absent or changed, or, with `release_sbom_invalid`, when the generated one is not a CycloneDX JSON document. The CycloneDX statement step reads only the selected file. | Test |
| FR-067-AC-24 | The check of the `attest` job refuses with `release_artifact_subjects_differ` when a downloaded release file was changed, added or removed after the `verify` job listed them, and writes no SBOM for signing. | Test |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md), [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md), [FR-061](./FR-061-role-policy-and-distinct-individuals.md), [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [FR-053](./FR-053-snapshot-and-attestations-never-replace-the-decision.md), [FR-060](./FR-060-approval-binds-to-the-merged-head-commit.md), [NFR-007](../non-functional/NFR-007-no-release-without-a-person.md).
- **Downstream**: [FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md).
