---
id: FR-075
title: "Write the receipt in a push-to-main workflow that runs no agent and keeps repository code out of the signing job"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-074"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-072"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-070"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/NFR-011"
    type: "references"
---

# FR-075: Write the receipt in a push-to-main workflow that runs no agent and keeps repository code out of the signing job

## Description

Tracked by Linear EA-98. The reusable workflow `change-receipt.yml` ([FR-070](./FR-070-release-and-receipt-workflow-files.md)) runs on every push to the default branch and writes the receipt of [FR-074](./FR-074-per-change-receipt-bundle-records-failures-too.md). There is no merge queue, so the receipt is the post-merge record, and the pre-merge decision is the review gate of [FR-065](./FR-065-workflow-roles-and-relation-to-signed-release-tags.md). Jobs, in order: `gates` re-runs each gate of the receipt policy on the pushed commit holding only `contents: read`, and hands the results to the next job as a workflow artifact; `record` then reads the policy documents from the protected base branch ([FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md)), reads the receipt input from the private store keyed by the pull request reference, finds and verifies the approval statements of the pull request under [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), evaluates the role policy ([FR-061](./FR-061-role-policy-and-distinct-individuals.md)), builds the change record and BOM, and signs, executing no code from the repository; `notes` stores and publishes the receipt ([FR-076](./FR-076-receipt-storage-in-git-notes.md)).

The receipt policy is `engineering-assurance.receipt-policy/v1` at `.engineering-assurance/receipt-policy.json`, a closed schema with `protocol`, `gates` (a list of `{name, argv}` commands), `adopted_at` (the first commit that needs a receipt) and `grace_minutes` (an integer from 0 to 1440, the time a receipt run may take before the commit counts as missing), and an optional closed member `tag_receipts` (`prefixes` and the optional `accepted_tags`) that [FR-081](./FR-081-tag-receipt-on-approval-and-release-tag-push.md) defines for tag receipts. The receipt input is a closed document `engineering-assurance.receipt-input/v1` that the ticket, coder and reviewer flow writes to the private store before the merge, holding the ticket, criteria, review results and session descriptor.

A direct push with no pull request, or a pull request with no receipt input, still gets a receipt: it is `failed` with `approvals_incomplete` or `contract_missing`. A repository on sink `none` fails with `receipt_private_store_required` ([FR-074](./FR-074-per-change-receipt-bundle-records-failures-too.md)). A failed receipt run does not revert, rewrite or reset the default branch. The subject is the pushed commit and tree, so a squash-merged change is covered by the merge commit.

One reader serves every command that reads this policy. A command that writes or checks change receipts needs `gates`, `adopted_at` and `grace_minutes`. A command that only reads `tag_receipts` accepts a policy without them, but refuses the same documents otherwise: a typing error in a member name must not read as a policy without that member.

## Behavior

- If the receipt policy is not a JSON object, has an unknown or repeated member, has a member with the value `null`, names no protocol or another one, or holds a value outside its bounds, then every command that reads it SHALL refuse it and SHALL NOT read the policy as one without the member.
- The receipt workflow SHALL run on push to the default branch.
- The receipt workflow SHALL read the receipt policy from the protected base branch.
- The receipt workflow SHALL re-run each gate listed in the receipt policy in a job that holds only `contents: read`.
- The receipt workflow SHALL hand the gate results to the signing job as a workflow artifact.
- The receipt workflow SHALL read the receipt input from the private store by the pull request reference.
- The receipt workflow SHALL verify the approval statements of the pull request and evaluate the role policy with the function of FR-061.
- The receipt workflow SHALL write a failed receipt for a push without a pull request.
- The receipt workflow SHALL skip a commit before `adopted_at` and write nothing for it.
- The receipt workflow SHALL NOT execute code from the repository under change in the signing job.
- The receipt workflow SHALL NOT run an agent in any job.
- The receipt workflow SHALL NOT revert, rewrite or reset the default branch when a receipt run fails.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-075-AC-1 | A fixture squash-merged pull request with three covering approval statements and a receipt input yields a passed receipt on the merge commit. | Test |
| FR-075-AC-2 | A push with no pull request yields a failed receipt with `approvals_incomplete`, and a pull request with no receipt input yields a failed receipt with `contract_missing`. | Test |
| FR-075-AC-3 | A gate that exits non-zero yields a failed receipt, and the default branch ref is unchanged by the failed run. | Test |
| FR-075-AC-4 | A receipt policy on the pushed branch that differs from the protected base branch's does not change the gates that run. | Test |
| FR-075-AC-5 | A commit before `adopted_at` gets no receipt and is not reported by the missing-receipt check. | Test |
| FR-075-AC-6 | A gate command in the fixture receipt policy that tries to read the signing token or run the signing tooling runs only in the `gates` job, which has neither, receives no secrets and runs on a GitHub-hosted or ephemeral runner. | Test |
| FR-075-AC-7 | A repository on sink `none` fails with `receipt_private_store_required` and no receipt is written. | Test |
| FR-075-AC-8 | The private store retains a receipt input immutably under its exact repository and pull-request key, and a lookup using another key returns no input. | Test |
| FR-075-AC-9 | With valid protected policies and gate evidence, the receipt producer reads receipt input and approvals from the configured private store and retains the private failed record before refusing an unavailable signer. | Test |
| FR-075-AC-10 | The policy reader refuses a misspelled `tag_receipts`, `tag-receipts`, a missing or other protocol, a repeated member, `tag_receipts` with the value `null`, an empty gate list and `grace_minutes` 1441, and the error names the unknown member. It accepts the protocol alone, and the change receipt commands refuse that document. | Test |

## Dependencies

- **Upstream**: [FR-074](./FR-074-per-change-receipt-bundle-records-failures-too.md), [FR-072](./FR-072-change-record-predicate.md), [FR-064](./FR-064-verify-approval-statement-with-workflow-identity-policy.md), [FR-061](./FR-061-role-policy-and-distinct-individuals.md), [FR-070](./FR-070-release-and-receipt-workflow-files.md), [FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md), [NFR-011](../non-functional/NFR-011-signing-jobs-run-no-agent.md).
- **Downstream**: [FR-077](./FR-077-missing-receipt-check.md).
