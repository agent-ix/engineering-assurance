<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Opt-in human review gate

The `review-gate` CLI evaluates approvals against a role policy from the pull
request's protected base revision. GitHub accounts are matched by numeric ID;
logins are display-only. Each required role must be covered by a distinct
eligible human. Policy-listed agents, GitHub bots, applications, unknown
accounts, and edited review bodies do not count. After an edited review, the
reviewer must submit a fresh review with its marker lines.

Copy [`examples/approval-policy.json`](../examples/approval-policy.json) to
`.engineering-assurance/approval-policy.json` and replace its fictional IDs
with the numeric GitHub user IDs for the repository's role holders. Every
policy individual must have at least one account, role names and individual
names use lowercase letters, digits, `_` and `-`, and each required role must
have at least one eligible individual. A person may hold multiple roles, but
one person can satisfy only one role in a single evaluation.

Review bodies must contain exactly one marker line of each form, at the start
of a line:

```text
Signed-off-meaning: reviewed the change for security impact
Role: security
```

The meaning is 1 to 256 UTF-8 bytes without control characters. A role must
appear in the reviewer's policy assignments. The review must be the reviewer's
latest submitted decision (`APPROVED`, `CHANGES_REQUESTED`, or `DISMISSED`) on
the current pull-request head.

## Opt in

The standalone review gate is enabled by repository variable
`EA_REVIEW_GATE_ENABLED=true`. `EA_MANAGED_SIGNERS_ENABLED=true` enables both
role review and managed signer verification, even when the standalone flag is
unset. Set either flag after installing the workflow and protected policy. The workflow requests
only `contents: read`, `checks: read` and `pull-requests: read`, and declares no signing or
identity-token permission. Its status check is
`review-gate / review-gate` from the GitHub Actions integration. Reusable
workflow callers should pin the workflow ref to an approved commit or release;
the optional `tool_ref` input defaults to `main` and exists to run a reviewed
candidate ref in the isolated sandbox.

[`examples/main-review-gate-ruleset.json`](../examples/main-review-gate-ruleset.json)
is a manually applied sandbox ruleset payload. It targets `main`, requires
the strict `review-gate / review-gate` status check from GitHub Actions, and
permits organization admins to bypass through pull requests.
`scripts/install-review-gate-ruleset.sh` is restricted to a
private `agent-ix/ea-109-sandbox-*` repo, defaults to a dry run, and requires
`--apply` to create or update that sandbox's ruleset. Applying a ruleset is an
explicit repository administration step. This project does not apply it to any
active repository; use it only where the approval policy is intended to block
merges until distinct eligible humans approve.

## Add, rotate or remove a release signer

Commit the initial allowed-signers file and its optional enrollment and
verifier-policy files through your protected review process. Then enable
`EA_MANAGED_SIGNERS_ENABLED=true`. In the adopting organization, use GitHub's
**Require workflows to pass before merging** rule to select the
workflow from a protected workflow repository. In that repository, put a
`pull_request` workflow that calls Engineering Assurance's reusable workflow.
Replace the two placeholders with the full commit ID of the approved
Engineering Assurance version.

```yaml
name: Required review gate
on: pull_request
permissions:
  contents: read
  pull-requests: read
  checks: read
jobs:
  review:
    uses: agent-ix/engineering-assurance/.github/workflows/review-gate.yml@APPROVED_COMMIT
    with:
      tool_ref: APPROVED_COMMIT
```

On the adopting branch, require up-to-date checks, dismiss stale reviews,
allow only squash merges and use an empty bypass list.

For each later update, commit the three policy files as needed on a pull
request branch based on the current protected branch. A signer whose key is
already listed in the protected policy signs the change. Read the base and head
commit ids and the head's three blob ids from Git:

```sh
git rev-parse origin/main HEAD
git rev-parse HEAD:.engineering-assurance/allowed_signers
git rev-parse HEAD:.engineering-assurance/allowed_signers.enrollment.json
git rev-parse HEAD:.engineering-assurance/allowed_signers.verifier-policy.json
```

Use the literal `absent` for an optional file that is absent from the head. Put
these trailers after a blank line in the approval tag message. Substitute the
complete commit and blob ids.

```text
Approve signer policy update

Approved-Record-Id: signer-policy:<base>:<head>
Approved-Record-Digest: git-blobs:<allowed_signers>:<enrollment>:<verifier_policy>
Signed-off-meaning: reviewed and authorized the signer policy update
```

Save the message to a file outside the repository. With the authorized signer's
Git SSH signing configuration, make and push the tag. Replace the example ids
in both commands before running them.

```sh
git tag -s -F ../signer-policy-approval.txt ea-signer-policy/BASE_ID/HEAD_ID HEAD_ID
git push origin refs/tags/ea-signer-policy/BASE_ID/HEAD_ID
```

The platform reviewers approve that exact head under the protected role
policy. After the tag and reviews are available, open the failed **pull request**
run of the required workflow and select **Re-run failed jobs**. The CLI
alternative is `gh run rerun RUN_ID --failed`. GitHub reruns the original ref
and SHA, and the job fetches the tag, current branch and reviews again. The
organization rule starts runs when a pull request opens or reopens, or when
the head changes. An ordinary `pull_request_review` run can give feedback
independently of the required run. If the head or
protected base moved, update the proposal on the current base and collect a new
tag and fresh reviews for the new run.

The policy takes effect when the pull request is squash merged into the
protected branch. The live release workflow checks the current protected
policy. Reproducing an earlier verifier verdict requires the original
committed policy revision.

### Replace a key before it expires

An allowed-signers entry can carry `valid-after` and `valid-before` dates. A
time without a zone is UTC, whatever the zone of the runner is. The gate accepts
an approval only by a signer whose entry is valid when the gate runs. The date
in the tag does not change that. With a `cert-authority` entry, the signer's
certificate must be valid at that time too, and so must the second key of a tag
with a second signature. With short-lived certificates, the gate must therefore
run while the certificate is valid. A later run needs a new certificate and a new
tag.

Before the `valid-before` date of a key, open a signer change that adds the new
key. The old key can approve it. Merge the change while the old key is still
valid, because each run of the gate checks the dates again. Keep the old entry
with its `valid-before` date, so that releases signed with it still verify.

If the job log says that the check of the approving key did not finish
(`review_gate_signer_policy_signer_check_incomplete`), run the gate again. It
says nothing about the key.

If the job log says that an approving key is outside its validity dates now
(`review_gate_signer_policy_signer_not_current`), a new tag by the same key does
not help:

1. Have another signer whose entry is valid now make the approval tag. Replace
   the earlier tag, which has the same name. If your tag rules forbid that, push
   a new commit to the proposal and tag the new head.
2. If no listed key is valid now, no signer can approve a change. Unset
   `EA_MANAGED_SIGNERS_ENABLED`, commit a list with a valid key through the
   protected review process that you used for the initial list, and set the
   variable again. Keep a record of who decided this and why.

The release attestation workflow and `gitlab-release-sign` follow the same rule:
they issue nothing for a release tag whose signer is not valid when they run. See
[issue a release while its key is valid](how-to-release.md#issue-a-release-while-its-key-is-valid).

A release or approval that was signed before the key expired still verifies with
`release-verify` and `approval-verify`. They check the key at the date in the
tag, and report that no independent source confirms this date. Their result does
not say that the signer may approve something today. To stop a key at once, for
example after a loss, remove its entry; a `valid-before` date is not enough,
because it does not stop a tag that claims an earlier date from verifying.

### Qualify the protected branch

For FR-109-AC-8, use an adopter test branch with the same required workflow and
branch rules described above. Open a signer-change pull request against that
branch. Keep only `EA_MANAGED_SIGNERS_ENABLED=true` during this check. Wait for
the required pull request run to fail with no tag and reviews, and confirm the
platform blocks the merge. Publish the signed tag and approve the same head
under the protected role policy. Rerun the failed required job and confirm the
new attempt succeeds before squash merging. Record the ruleset and workflow
source revision, pull request and reviewed head, run ID and both attempt
results, and the squash commit with its three policy blob IDs or absences.
Repository tests exercise the gate decisions and workflow configuration. This
adopter demonstration supplies the GitHub merge-enforcement evidence.

## Detecting deleted tags and protecting refs

A git tag can be deleted or moved, and a deleted tag leaves nothing in the tag
set to show it was ever there. The optional `tag_receipts` member of the receipt
policy (`.engineering-assurance/receipt-policy.json`, read from the protected
base branch) lists literal tag-name `prefixes`; the reusable workflow
`tag-receipt.yml`, called by `tag-receipt-push.yml` on every tag push, signs one
receipt for each pushed tag that starts with a prefix and stores it as one
Sigstore bundle per line of a git note on the tagged commit under
`refs/notes/assurance-tag-receipts`. A receipt records only what was pushed:
the ref, the tag object id, the commit, the platform's push time and the
`Approved-Record-Id` trailer values. The identity that signs it is a
`receipt_writer` entry of the workflow-identity policy with `source_ref_prefix`
(`refs/tags/` followed by the tag prefix).

`receipt-missing` compares the receipts with the current tags and lists a
`missing_tag` finding (`tag_absent` or `tag_changed`), a `tag_no_receipt`
finding for a current prefix tag whose object has no receipt, and an
`invalid_receipt` finding for a receipt that does not verify; the command exits
non-zero on any of them. `approval-trail` applies the
same comparison to the receipts that belong to one record (it takes a
`tag_receipts` request member naming the two policy files). A person records
acceptance of a specific finding, such as a release tag that predates adoption,
in the `accepted_tags` list of the `tag_receipts` member: each entry names the
`ref`, the `tag_object` (null accepts only an absent tag), `accepted_by` and
`reason`. A matched finding is reported as `accepted` and does not fail the
command.

Protection is platform setup that Engineering Assurance does not enforce, and
detection is what the tool tests. Two example ruleset payloads are applied
manually by the repository's operator, as the review-gate ruleset is:

- [`examples/tag-protection-ruleset.json`](../examples/tag-protection-ruleset.json)
  is a `tag` ruleset over `refs/tags/*` that forbids `deletion` and `update`, so
  no approval or release tag can be deleted or moved.
- [`examples/private-records-branch-ruleset.json`](../examples/private-records-branch-ruleset.json)
  is a `branch` ruleset over `refs/heads/engineering-assurance-private-records`
  that forbids `deletion` and `non_fast_forward`. That ref lives in the private
  store repository named in the sink configuration, so this ruleset is applied
  there.

Both payloads have an empty `bypass_actors` list: the bypass list names no person
who can sign approvals (no member of any role of the role policy) and no agent
account. A GitHub ruleset has exactly one target type, which is why there are two
payloads.

The notes refs, `refs/notes/assurance-receipts` and
`refs/notes/assurance-tag-receipts`, are neither branches nor tags, and no ruleset
can target them; for them detection is what exists. `receipt-missing` lists the
commit of a deleted change-receipt note as `no_note`. It lists the commit of a
rewritten note as `status_unknown` when the text no longer reads as a receipt,
and as `invalid_receipt` when it reads as one that does not verify. A note
replaced with another receipt that verifies for that commit is not detected. A
deleted tag note leaves its tag unreceipted (`tag_no_receipt`). A tag deleted at the same time as its receipt is
not detectable by the tool: that is a residual risk that a person accepts or
addresses with platform controls, in general terms by restricting who holds write
access. The identity that writes receipts needs only to create and fast-forward
the notes refs. A repository without these rulesets still gets detection from the
tag receipts and gets no protection.

The workflow uses GraphQL `lastEditedAt` and review edit-history metadata. If
that metadata cannot be read completely, it returns `unavailable`; it never
uses the current edited body as the submitted body. An edited approval is
ignored and must be resubmitted.

## Require specification checks for agent work

Set `EA_CHANGE_GATE_ENABLED=true` for [review-gate](../.github/workflows/review-gate.yml) in a
protected workflow repository. Pin `EA_SPEC_GATE_REF` to the reviewed
Engineering Assurance commit containing this gate. Require the workflow in
the target branch ruleset, with an up-to-date branch and no bypass actors.
Protect the workflow itself independently of the proposed change. A check
name alone cannot distinguish two workflows run by GitHub Actions. This
example covers every PR, including agent work pushed by a human.

Install the approval policy above. Copy
[the path policy](../examples/change-gate-policy.json) to
`.engineering-assurance/change-gate-policy.json`. Replace
the fictional App ID and check names with those of your dedicated GitHub
App running specification checks. The App must publish on the PR head
commit. The shared GitHub Actions App cannot identify a specific producer.
The gate reads GitHub's check results without running candidate code.

Every matching prefix adds a required check. The empty prefix applies
everywhere. A change under `src/` in the example needs both
`spec-validation` and `spec-conformance`. Renames count on both paths.
An uncovered path, incomplete file list, ambiguous result or pending check
holds the PR. Re-run the gate after the App completes if it finished later
than the gate. A new head needs fresh checks and reviews.

The job publishes only `review_summary`. A failed conformance check with
all roles covered shows one technical blocker and no human signoffs.
After the fix, only roles still awaiting review appear. The final status
test makes the required job fail until both lists are empty.

## Trace an agent change from a release

Use the same reviewed version of the receipt CLI as the gate and give its
trusted record job pull-request read access. Older pinned receipt binaries
do not validate attribution. Before merging, have the trusted producer
store the final reviewed head's private receipt input under its exact
`owner/repo#number`. In addition to the normal receipt fields, supply the
Linear ticket and these session details.

```json
{
  "ticket": {"kind": "linear_issue", "id": "DEMO-42"},
  "session": {
    "harness": "example-agent",
    "model": "example-model",
    "plugins": [],
    "mcp_servers": [],
    "facts": {
      "instruction": "dispatch-17/instruction-3",
      "initiated_by": "example-operator",
      "head_sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "tracker_url": "/example/issue/DEMO-42"
    }
  }
}
```

Use the canonical issue path relative to the Linear origin (`linear.app`),
`/<workspace>/issue/DEMO-42`, without a title slug or query string.

Under [FR-113](../spec/functional/FR-113-gate-agent-changes-on-spec-evidence.md),
any of these four facts opts the session into attribution and requires
all four. Sessions with none keep their ordinary bill of materials.
Invalid input or an unconfirmed head yields a failed receipt with
`contract_missing`. Missing approvals yield `approvals_incomplete`.
The failed receipt omits unverified attribution.
The producer reports the session and initiator. The receipt
checks the merged PR head against GitHub and takes approving people from
verified human approvals. For a release commit, use the receipt's Change
Record to locate the matching private record, verify its digest and read
`change_record.attribution` and `change_record.change_requests`. Keep the
instruction, model and identities in the private store.
