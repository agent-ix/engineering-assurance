---
id: FR-077
title: "List commits on the default branch that have no valid receipt and fail closed on unknown status"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-076"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-078"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-075"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-070"
    type: "references"
---

# FR-077: List commits on the default branch that have no valid receipt and fail closed on unknown status

## Description

Tracked by Linear EA-98. A commit pushed by a ruleset bypass, or a commit whose workflow failed to run, has no receipt, and nothing else would say so. There is no merge queue and no merge-time receipt check: the receipt is a post-merge record, and this check takes the place of a merge-time check as the detector. The `receipt-missing` command lists the first-parent commits of the default branch from `adopted_at` of the receipt policy ([FR-075](./FR-075-push-to-main-receipt-workflow.md)) that have no valid receipt, and exits non-zero when the list is not empty. Engineering Assurance records no receipts for its own main branch ([FR-070](./FR-070-release-and-receipt-workflow-files.md)), so it schedules no workflow for this command; an adopter that records receipts runs it. An `adopted_at` that is not on the first-parent history of the default branch is refused with `receipt_policy_adopted_at_invalid`. Each listed commit has a reason: `no_note` (no note under the notes ref), `invalid_receipt` (the receipt does not verify under [FR-078](./FR-078-receipt-verify.md)) or `status_unknown` (the note or the verification could not be read). A commit with unknown status counts as missing. A commit's age is measured from the time it became reachable from the default branch, as the platform's record of pushes to the default branch reports it (for GitHub, the repository activity record), independent of any workflow run, and never from the commit's author or committer date, which its author sets. A commit younger than `grace_minutes` of the policy is not listed, and a commit whose receipt run is still in progress is not listed only while it is within `grace_minutes`, so a stuck run cannot hide a commit. A commit whose push time cannot be found in that record is listed with the reason `status_unknown`. A valid receipt whose status is `failed` is not missing: it is listed separately as `failed_receipt`, so a recorded failure is visible without being called absent. When the protected receipt policy contains `tag_receipts`, the same command also lists the tag findings of [FR-082](./FR-082-detect-deleted-and-changed-tags-from-tag-receipts.md) (`tag_no_receipt`, `missing_tag`, `invalid_receipt`), and the command exits non-zero on those too. Every finding of the command carries `kind`, `change` for the commit findings of this requirement and `tag` for the tag findings of FR-082.

## Behavior

- The `receipt-missing` command SHALL list each first-parent commit from `adopted_at` that has no note under the notes ref with the reason `no_note`.
- The `receipt-missing` command SHALL list each commit whose receipt does not verify with the reason `invalid_receipt`.
- The `receipt-missing` command SHALL list a commit whose receipt cannot be read with the reason `status_unknown`.
- The `receipt-missing` command SHALL list a commit with a verified failed receipt as `failed_receipt` and not as missing.
- The `receipt-missing` command SHALL refuse an `adopted_at` that is not on the first-parent history with `receipt_policy_adopted_at_invalid`.
- The `receipt-missing` command SHALL measure a commit's age from the platform's record of pushes to the default branch and not from a workflow run or a commit date.
- The `receipt-missing` command SHALL list a commit whose push time cannot be found with the reason `status_unknown`.
- The `receipt-missing` command SHALL exclude a commit younger than `grace_minutes` and a commit whose receipt run is in progress within `grace_minutes`.
- The `receipt-missing` command SHALL exit non-zero when the list of missing commits is not empty.
- The `receipt-missing` command SHALL NOT list a commit before `adopted_at`.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-077-AC-1 | A fixture history of five commits, one without a note, one with a tampered note and one with an unreadable note, lists exactly those three with the reasons `no_note`, `invalid_receipt` and `status_unknown`. | Test |
| FR-077-AC-2 | A commit with a verified failed receipt is listed as `failed_receipt` and does not fail the command by itself. | Test |
| FR-077-AC-3 | A commit pushed by a ruleset bypass with no receipt is listed with `no_note`. | Test |
| FR-077-AC-4 | Commits before `adopted_at` are not listed, and an `adopted_at` on a side branch only is refused with `receipt_policy_adopted_at_invalid`. | Test |
| FR-077-AC-5 | A commit pushed within `grace_minutes`, and a commit whose receipt run is in progress within that window, are not listed; the same commit after the window with no note is listed, including a stuck run; a commit with a committer date far in the future is listed once the push time is older than the window. | Test |
| FR-077-AC-6 | An empty list makes the command succeed, and a non-empty list makes it exit non-zero. | Test |
| FR-077-AC-7 | A commit pushed by a ruleset bypass that triggered no workflow run is aged from the platform's push record and listed with `no_note` once older than `grace_minutes`; a commit absent from the push record is listed with `status_unknown`. | Test |

## Dependencies

- **Upstream**: [FR-076](./FR-076-receipt-storage-in-git-notes.md), [FR-078](./FR-078-receipt-verify.md), [FR-075](./FR-075-push-to-main-receipt-workflow.md), [FR-070](./FR-070-release-and-receipt-workflow-files.md).
