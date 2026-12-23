---
id: FR-047
title: "Verify a Release as a named person's signed release tag on a one-parent release commit"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-027"
    type: "references"
---

# FR-047: Verify a Release as a named person's signed release tag on a one-parent release commit

## Description

Engineering Assurance SHALL provide a `Release` archetype and a `release-verify`
command. A Release is the repository at one commit, the baseline commit, plus a
named person's release decision. The baseline commit is the single parent of the
release commit; no document lists the items of a baseline, because the commit
already fixes every byte of the tree. The decision is a signed annotated git
tag. The `Release` document is the release record: it names the release, the
baseline commit hash, the person who is to decide (`decision_owner`), and the
anomalies that person accepted (`accepted_anomalies`). An optional
`sbom_artifact` member identifies the shipped SBOM bound to that decision.
The record can also name a standalone change report and its previous release
tag as specified by [FR-103](./FR-103-signed-change-report-in-the-release-commit.md).

When a client or assessor requests a report, `release-verify` SHALL write a
human-readable report of the exact machine verdict without changing the
verification result. This report option uses the existing request contract and
runtime prerequisites for local Git and signature helpers defined by FR-036 and
FR-041; it does not claim that the executable alone supplies those tools. The
report is a record of the check, not an additional trust decision.

The tag is the approval object of
[FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md). Its
message is a subject paragraph followed by `Approved-Record-Id` (the record
`id`), `Approved-Record-Digest` and a `Signed-off-meaning:` trailer that states
what the person decided (FR-037). `release-verify` adds no cryptography and
restates no signature rule: it runs the `approval-verify` verification of
FR-041 and adds only what a release needs.

This remains the release-specific local Git and signature-helper route. The
separate portable `offline-verify` route for release and approval evidence is
defined by [FR-114](./FR-114-portable-offline-verifier.md).

The release tag is written with the person's own signing configuration, from the
message the release-decision workflow ([FR-048](./FR-048-human-release-decision-workflow.md))
supplies, either by hand with `git tag -s` or by the `release` command
([FR-094](./FR-094-release-command.md)), which makes the release commit and signs
the tag with the same git invocation. `release-verify` itself is a reader. This reuses
git and adds no writer to `release-verify`: `approval-tag`
([FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md))
accepts only a change-assurance record, and amending it to accept a Release
would add a second record kind to a writer that exists to compose one message,
which the plain git command and the verifier already cover. FR-042 is unchanged.

The release record is committed after the baseline commit, in a release commit
whose single parent is the baseline commit and whose changes are limited to the
addition of the record file at `record_path` and of the release evidence
snapshot at `snapshot_path`
([FR-051](./FR-051-release-evidence-snapshot-placement.md), which gives the
reason the snapshot rides in the same commit). When named, the SBOM at
`sbom_artifact.artifact_ref` and the report at `change_report_path` (FR-103)
are also added. The tag points at that release commit, whose tree is the
baseline plus those named files.
The record digest that binds the tag to the record is the object id git reports
for `<release commit>:<record_path>`, written `git-blob:` followed by that id;
Engineering Assurance reads it from git and computes no hash. The commit hash
of the release commit fixes the record, snapshot and any named SBOM and report bytes, so the baseline is
identified by its commit hash alone. The record names the baseline commit, and `release-verify` requires that
name to equal the release commit's single parent, so a base that moved after the decision was presented is
reported `not_released`.

Out of scope of `release-verify`: creating the tag, the release commit or any ref, deciding who
may release or which meaning suffices, and any release without a person's
signature.

## Inputs

- One request document `engineering-assurance.release-verify-request/v1` with
  `protocol`, `repository` (absolute directory), `tag`, `record_path`
  (repository-relative path of the release record), `allowed_signers` (an absolute
  file or a `<rev>:<path>` trust source, as FR-041) and optionally `gitsign` with its `identity_registry`, with the bounds FR-041 sets for them (the refusals of a `principal` and of an unusable registry use the codes `release_verify_gitsign_principal_refused` and `release_verify_identity_registry_invalid`). The optional
  boolean `require_current_signer` asks whether the signer may authorize
  something now. A caller that issues on the result sets it to `true`; absent
  and `false` mean the same. The optional integer `current_signer_for_seconds`,
  from 1 to 86400 and only beside `require_current_signer` `true`, asks whether
  the signer is still valid that long after `generated_at`. A caller sets it
  when another step issues later on the result. The optional `approving_meanings` names the
  meanings that approve a release for this caller: either a non-empty list of
  non-blank strings, or the `<rev>:<path>` address of a committed file, as for
  `allowed_signers`, that holds the list. Without the member no meaning is
  judged. A `null` is refused. Unknown members are rejected.
- The file that `approving_meanings` addresses is one JSON object with exactly
  the members `protocol` (`engineering-assurance.release-meanings/v1`) and
  `release_tag`, a list as above. If the commit has no entry at the path, then
  the list is exactly `approved for release`, the meaning that `release`
  ([FR-094](./FR-094-release-command.md)) writes.
- One Release document with a closed frontmatter schema: `id`, `title`,
  `type: Release`, `name`, `baseline_commit` (a string, the full commit
  hash of the baseline commit), `snapshot_path` (the repository-relative path of the release evidence
  snapshot: not empty, no leading `/`, no empty, `.` or `..` segment, no glob or control character, no segment
  starting with a space, and different from the
  request's `record_path`), `decision_owner` (a non-empty name that must equal the principal the
  trust input maps the signing key to) and optional `accepted_anomalies` (a
  list of strings). Optional `sbom_artifact` is a closed object with
  `artifact_ref` (a repository-relative path under the same rules as
  `snapshot_path`, with no file or directory conflict with the record,
  snapshot or any declared change report),
  `media_type` (`application/vnd.cyclonedx+json`), and `digest` (`sha256:`
  followed by 64 lowercase hexadecimal digits over the exact SBOM bytes).
  Optional `previous_release_tag` (a tag name using the syntax of FR-052)
  and `change_report_path` (a repository-relative path under the same rules
  as `snapshot_path`) are strings when present. A record with
  `change_report_path` requires `previous_release_tag`. The report path is
  distinct from the record and snapshot paths and has no file or directory
  conflict with any declared SBOM path.
- Optionally, `--report <path>` names the local report destination. A new path
  is published without replacement; if the path already contains the exact
  report bytes, it is accepted as already present. A different existing file,
  symlink, or filesystem error refuses report publication. A refusal before
  the destination link is created leaves the destination untouched. If link
  publication succeeds but sidecar cleanup or parent-directory sync then fails,
  the command reports the error while the new destination remains published.

## Outputs

- One line of JSON, protocol `engineering-assurance.release-verify-result/v1`,
  exit status 0 for every status. `status` is `released` or `not_released`.
  For `not_released`, `reasons` lists each failed check, every one of: an
  FR-041 status other than `approved`, `record_unreadable`, `record_invalid`,
  `baseline_commit_unknown`,
  `release_commit_not_child_of_baseline`, `release_commit_changes_other_paths`, `release_commit_record_not_added`,
  `release_commit_snapshot_not_added`, `snapshot_path_present_at_baseline`,
  `decision_owner_mismatch`, `release_tag_object_changed`, `sbom_artifact_invalid`,
  `signer_not_current`, `signer_expires_soon`, `signer_check_incomplete` and
  `gitsign_signer_not_accepted` (these four only when the request asks for a
  current signer),
  `meaning_not_approving` (only when the request holds `approving_meanings`),
  and the FR-103 failure codes (`change_report_missing`,
  `change_report_previous_invalid`, `change_report_mismatch`).
- Every result with a verdict carries `ea_version`, `ea_source_revision`,
  `generated_at` and `generated_at_source`, with the meanings and formats
  defined by [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md).
  `generated_at` is sampled once for the release-verify
  invocation from the host clock, including when `approval` is absent; it is
  not a signing or trusted time. When `approval` is present, its producer
  fields carry the same values as the enclosing result. These fields are
  additive and do not change the `engineering-assurance.release-verify-result/v1`
  protocol value.
- The `trust` member, on every result with a verdict, the FR-041 `trust` object
  of the run (`allowed_signers`, `allowed_signers_sha256`, `allowed_signers_commit`
  for a `<rev>:<path>` source, `ea_version`, `git_version`, and the gitsign members when
  supplied), so the trust identity is kept even when `approval` is absent.
- When the tag of a report is `approved`, the report also states the approval as the
  report lines of [FR-114](./FR-114-portable-offline-verifier.md) order it.
- When `--report <path>` is supplied, the command writes one UTF-8 plain-text
  report built from the same typed verdict as the JSON line. It contains the
  tag, status, every failure reason, the exact `generated_at` value, and a
  statement that it records the verifier result rather than making a decision.
  The JSON line is written to stdout before report publication. If report
  publication fails, stdout still contains the verdict, stderr contains a
  diagnostic, and the command exits 2 without writing a second machine-error
  line. A failure before the destination link is created leaves the destination
  untouched; a cleanup or parent-directory sync failure after link publication
  leaves the new report at the destination and still exits 2. Successful report
  publication leaves the verifier's status exit code 0 unchanged. Publication
  uses FR-027's atomic no-replace behavior.
- The `approval` member, the unchanged FR-041 result for the tag, whenever the
  record was readable and valid; it is absent, and FR-041 is not run, when the
  reasons include `record_unreadable` or `record_invalid`.
- The additive `change_report` member, with availability, placement and pairing status defined by FR-103.
  The result keeps the existing verdict members and protocol value.
- On `released` only: `release` (record `id`, `name`, `snapshot_path`, `snapshot_contents` and the
  verified `sbom_artifact` when declared), `release_commit` (the full commit
  ID of the record, snapshot and any declared SBOM and report), `baseline_commit` (the
  full hash of the release commit's parent), `approver`, `meaning`, the claimed time `signed_at` with its source (or
  `signed_at_missing`), the trusted time of FR-041 (`trusted_at` with
  `trusted_at_source`, or `trusted_at_missing`) and `time_skew` when present,
  and `accepted_anomalies`. With `current_signer_for_seconds` also
  `signer_current_until`, the later instant of that check in UTC.
- The command checks that the release commit adds `snapshot_path`, and does not read its
  contents. `release.snapshot_contents` is `not_read`, and the `--report` text of a
  `released` verdict names the snapshot and states that its contents were not read.
- A request that yields no verdict writes the `engineering-assurance.error/v1`
  machine error and exits 2, with the codes
  `release_verify_request_unreadable`, `release_verify_request_invalid`,
  `release_verify_allowed_signers_invalid`, `release_verify_git_failed`,
  `release_verify_temporary_folder_unwritable`,
  `release_verify_gitsign_principal_refused`,
  `release_verify_identity_registry_invalid`,
  `release_verify_repository_shallow` and
  `release_verify_result_encoding_failed`.

## Behavior

- The command SHALL read the release record from the commit the tag peels to,
  with git object access.
- The command SHALL capture `generated_at` once when the `release-verify`
  invocation starts.
- The command SHALL use that value and producer identity for the nested
  `approval` result when it runs FR-041.
- The command SHALL NOT use that value as `signed_at` or `trusted_at`.
- The command SHALL NOT read the working tree.
- If git cannot answer while the identity registry is read (FR-037), then the
  command SHALL write `release_verify_git_failed` and exit 2.
- The command SHALL NOT write `release_verify_identity_registry_invalid` for a
  git failure.
- If git cannot answer a read the verdict needs (it cannot start, times out,
  exceeds its output bound, or exits with a status other than the one that
  means the object does not exist), then the command SHALL write the machine
  error `release_verify_git_failed` and exit 2, and SHALL NOT report a reason
  for the failure.
- The command SHALL read objects without replace refs and without a graft
  file.
- The command SHALL obtain `record_digest` from git as `git-blob:` followed by
  the object id of `<release commit>:<record_path>`.
- The command SHALL pass the record `id` and that digest as `record_id` and
  `record_digest` to the FR-041 verification.
- If the approving tag object in the FR-041 result differs from the object
  used to resolve the release commit, then the command SHALL report
  `release_tag_object_changed`.
- If the FR-041 result of the release tag has reason `tag_name_mismatch`, then
  the command SHALL report `not_released` with reason `unverifiable` and carry
  that reason in `approval.reason`.
- The command SHALL read no Baseline file and no list of items.
- If the repository is a shallow clone, then the command SHALL write `release_verify_repository_shallow` and exit 2, because
  a shallow clone shows a release commit with no parent.
- If the commit named by `baseline_commit` is not in the repository, then the command SHALL
  report `baseline_commit_unknown`.
- If the release commit does not have exactly one parent, or its one parent is not the commit
  named by `baseline_commit`, then the command SHALL report `release_commit_not_child_of_baseline`; a root commit has no
  parent and is reported the same way.
- If the release commit changes a path outside `record_path`,
  `snapshot_path`, and any declared `sbom_artifact.artifact_ref` and
  `change_report_path`, then the
  command SHALL report `release_commit_changes_other_paths`.
- If `change_report_path` is present without a syntactically valid `previous_release_tag` field or violates the path grammar or
  distinctness rules of the closed schema, then the command SHALL report `record_invalid`.
- The command SHALL check a named `change_report_path` according to FR-103.
- If the release commit does not add `record_path`, then the command SHALL
  report `release_commit_record_not_added`.
- If the release commit does not add `snapshot_path`, then the command SHALL
  report `release_commit_snapshot_not_added`.
- If `snapshot_path` exists at the baseline commit, then the command SHALL
  report `snapshot_path_present_at_baseline`.
- When the record declares an SBOM, the command SHALL check the declared path
  at the same release commit as the record and snapshot. It SHALL report
  `sbom_artifact_invalid` if the path exists at the baseline, was not added
  as a regular file in the release commit, exceeds 8 MiB, or has different
  bytes from those identified by the declared digest. It SHALL delegate
  SHA-256 to the shared digest implementation without parsing the SBOM.
- The command SHALL report `released` only when the FR-041 status is
  `approved` and every other check passes.
- The command SHALL report every failing check it can evaluate.
- If the FR-041 `approver` differs from `decision_owner` by any byte, then the
  command SHALL report `decision_owner_mismatch`.
- When `require_current_signer` is `true` and the FR-041 status is `approved`,
  the command SHALL also judge the signature of the same tag object, for the
  same signer and with the same captured allowed-signers bytes, at
  `generated_at`, with the function that the managed signer gate of
  [FR-109](./FR-109-manage-signer-policy-through-protected-review.md) uses. It
  SHALL judge the tag signature and, when the tag carries one, the second
  signature of FR-098.
- If the entry of either signature, or the certificate of a signer whose
  authority the file lists, is not valid then, the command SHALL report
  `signer_not_current`.
- When the request holds `current_signer_for_seconds` and both signatures are
  valid at `generated_at`, the command SHALL judge them once more, in the same
  way, at that many seconds after `generated_at`. If one is not valid then, it
  SHALL report `signer_expires_soon`. Otherwise a `released` result SHALL name
  that instant in `signer_current_until`.
- If either check cannot be prepared or completed, the command SHALL report
  `signer_check_incomplete` and not `signer_not_current`, because it says
  nothing about the key and another run can succeed.
- When `require_current_signer` is `true` and the tag is signed with gitsign,
  the command SHALL report `gitsign_signer_not_accepted`, because its signer has
  no entry in the allowed-signers file whose dates could be judged.
- When the status is `not_released`, the command SHALL write one line for each
  reason to standard error: the reason, and for a reason about the signer what
  it means and what the reader can do. For `untrusted_signer` the line SHALL
  name both causes: the file does not list the key, or the key was outside its
  validity dates at the date the tag claims. The JSON line and the exit status
  do not change.
- Without `require_current_signer`, the command SHALL judge the signer only at
  the date the tag claims, so that a release signed before a key expired stays
  verifiable. The result is then not a current authorization of the signer
  (FR-037).
- When the request holds `approving_meanings` and the FR-041 status is
  `approved`, the command SHALL compare each `Signed-off-meaning` of the tag
  with the list as exact text and SHALL report `meaning_not_approving` when one
  of them is not in the list.
- When the request holds `approving_meanings`, the result SHALL carry the list
  that was used as `approving_meanings`, whatever the status is, unless the
  release record could not be read.
- If the revision of the address does not resolve, git cannot read the commit
  or the file, a folder of the path is not a directory, or the entry is not a
  regular file of at most 1 MiB with the content above, then the command SHALL
  refuse with `release_verify_approving_meanings_invalid` and a message that
  names the file and its form. None of these counts as an absent file.
- The command SHALL derive the person only from the FR-041 `approver`.
- The command SHALL NOT derive a person from the record, the tagger, the
  author or an email.
- The command SHALL leave the `Signed-off-meaning` rule to FR-041.
- The command SHALL NOT decide by itself what a meaning permits. The caller's
  list decides, and without one the command only shows the meaning.
- The command SHALL NOT record, compute or accept a digest, hash or manifest of
  the baseline.
- The command SHALL report `trust` for every verdict from the single trust-input
  reading the FR-041 verification used, and SHALL NOT read the allowed-signers
  source a second time.
- The command SHALL NOT create, move, push or delete any ref.
- The command SHALL NOT report `released` from a record, a commit signature, a
  merge commit, a note or a lightweight tag.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-047-CON-1 | A result SHALL NOT be `released` unless the FR-041 status for the tag is `approved`. | Safety | Test |
| FR-047-CON-2 | The command SHALL contain no signature, certificate or trailer-parsing code of its own and no rule of FR-036, FR-037, FR-040 or FR-041 restated. | Architecture | Inspection |
| FR-047-CON-3 | The release module SHALL obtain the allowed-signers digest in `trust` from the shared trust-input reading of FR-037 (FR-037-CON-3). | Architecture | Inspection |
| FR-047-CON-4 | The release module SHALL delegate SBOM byte hashing to the established SHA-256 implementation. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-047-AC-1 | A tag signed by the key the allowed-signers file maps to the record's `decision_owner`, whose message carries the record id, the `git-blob:` id of the record at the release commit and a `Signed-off-meaning` trailer, on a release commit that is the single child of the baseline commit the record names and adds only the record and the snapshot, yields `released` with `approver`, `meaning`, `signed_at` and `baseline_commit`. | Test |
| FR-047-AC-2 | A tag whose message carries the `git-blob:` id of a different version of the record (a record edited and recommitted after the message was composed, with the tag moved to the new release commit) yields `not_released` with FR-041 status `wrong_record` and `binding.record_digest` `mismatch`. | Test |
| FR-047-AC-3 | A tag signed by a mapped principal that differs from `decision_owner` yields `not_released` with reason `decision_owner_mismatch` and no `release` member. | Test |
| FR-047-AC-4 | An unsigned annotated tag, a lightweight tag, a bad signature, an unmapped key and a tag with no `Signed-off-meaning` each yield `not_released` carrying the corresponding FR-041 status. | Test |
| FR-047-AC-5 | A `baseline_commit` that names a commit not in the repository yields `baseline_commit_unknown`, and a record whose frontmatter carries a `baseline` member or a Baseline file path is `record_invalid`. | Test |
| FR-047-AC-6 | A release commit with two parents, a root commit, a parent other than the record's `baseline_commit`, or a parent that is a descendant of it yields `release_commit_not_child_of_baseline`; a release commit that changes a path outside the record, snapshot and any declared SBOM or change report yields `release_commit_changes_other_paths`; a release commit that does not add `record_path` yields `release_commit_record_not_added`; a release commit that does not add `snapshot_path` yields `release_commit_snapshot_not_added`; a `snapshot_path` that already exists at the baseline commit, as a file of the tree or as an earlier snapshot, yields `snapshot_path_present_at_baseline`. | Test |
| FR-047-AC-7 | A record whose frontmatter is invalid, or that carries any member outside the closed schema, yields `record_invalid` with no `approval` member; a missing record path at the release commit yields `record_unreadable` with no `approval` member. | Test |
| FR-047-AC-8 | A record edited only in the working tree after tagging does not change the verdict, which is read from the release commit. | Test |
| FR-047-AC-9 | A signed commit, a merge commit or a note carrying the record trailers yields `not_released` and never `released`. | Test |
| FR-047-AC-10 | The `approval` member is the `approval-verify` result for the same tag, record id, digest and trust input, graded under the `release` kind (FR-097) instead of `change_approval`. Where the policy gives the two kinds the same rule, the two differ only in `generated_at`, `signature.grading.kind`, `signature.grading.rule` and what the evaluation instant decides (FR-041-AC-21). Where the rules differ, `signature.status` and every member that status decides follow the `release` rule (FR-097-AC-4). The command refuses a request with an unknown member, a relative path or a `-`-leading value with `release_verify_request_invalid` and exit 2 before starting git. | Test |
| FR-047-AC-11 | Static inspection shows no signature, certificate, trailer-parsing or hash implementation in the release module (CON-2, CON-3, CON-4). | Inspection |
| FR-047-AC-12 | The release decision for a record without a change report is exercised without any process over combinations of the FR-041 status, record and commit checks, tag-object match and SBOM check. With no declared SBOM or a valid declared SBOM, exactly one combination of the remaining checks is `released`. With an invalid declared SBOM, every combination is `not_released`. With a signer who is not current, where the request asks for that, every combination is `not_released`. FR-103 covers the change report checks. | Property |
| FR-047-AC-13 | A git that fails every call yields `release_verify_git_failed` at exit 2 and no verdict, and a replace ref or a graft in the repository changes neither the record read nor the parent compared. | Test |
| FR-047-AC-14 | A request whose `gitsign` member carries `principal`, and that otherwise validates, yields `release_verify_gitsign_principal_refused`; an `identity_registry` whose source is `invalid` or whose content is unusable yields `release_verify_identity_registry_invalid`; a git that fails while the registry is read yields `release_verify_git_failed`; each exits 2 with no verdict. | Test |
| FR-047-AC-15 | Every `release-verify` result with a verdict, `released` or `not_released` and including one with no `approval` member, carries a top-level `trust` equal to the `approval.trust` of the same run when `approval` is present, with `allowed_signers_sha256`, `ea_version`, `git_version` and, for a `<rev>:<path>` source, `allowed_signers_commit`; editing the allowed-signers file after signing changes `allowed_signers_sha256` of an absolute-path request but not that of a `<rev>:<path>` request naming the commit in force at signing. | Test |
| FR-047-AC-16 | A `released` result carries the `signed_at`, `signed_at_source` and `trusted_at` or `trusted_at_missing` members of the FR-041 result of the same run, and `time_skew` when both times are present and differ. | Test |
| FR-047-AC-17 | Every `released` or `not_released` verdict, including a verdict without `approval`, carries the executable's `ea_version`, build-embedded `ea_source_revision` (or `null` when unavailable), and one UTC `generated_at` value with source `host_clock`; when `trust` is present top-level `ea_version` equals `trust.ea_version`, and when `approval` is present its producer fields are identical; none of these fields is treated as signing or trusted time. | Test |
| FR-047-AC-18 | A shallow clone yields `release_verify_repository_shallow` at exit 2 and no verdict, and a full clone of the same repository yields the verdict. | Test |
| FR-047-AC-19 | The manual native verification workflow signs one release tag on macOS arm64. The native macOS, Windows and Linux CLIs verify that same Git bundle and committed policy with `release-verify` and `approval-verify`. The fixture records the producer platform, Git and OpenSSH versions, tag object and policy revision, and every verifier observes the expected signed approval and released verdict. | Test |
| FR-047-AC-20 | With `--report <path>`, `release-verify` writes a UTF-8 plain-text report from its typed verdict containing the tag, status, every failure reason, and the exact `generated_at` string from the JSON result. It preserves the JSON line on stdout; a successful report write exits 0. A pre-link collision or write error leaves the destination untouched, writes a diagnostic to stderr, and exits 2 without a second machine-error line. A sidecar cleanup or parent-directory sync error after link publication writes a diagnostic to stderr and exits 2 while leaving the published report in place. The report states that it records the verifier result and makes no additional decision. | Test |
| FR-047-AC-21 | A release with a valid optional report and previous tag passes the FR-103 checks and the existing FR-047 checks. The JSON verdict retains the existing protocol and members with the additive `change_report` member. A bad signature or mismatched record still yields `not_released` even when the report checks pass. | Test |
| FR-047-AC-22 | A signed record with an invalid or conflicting SBOM reference, media type, digest or member is `record_invalid`. A valid declaration with an absent, non-regular, oversized, pre-existing or digest-mismatched blob is `not_released` with `sbom_artifact_invalid` and exposes no verified binding. | Test |
| FR-047-AC-23 | A consumer retrieves both evidence files using the returned release commit even after the tag moves. A candidate SBOM must match the verified reference, media type and byte digest, so supplying another release's SBOM cannot produce a verified citation. | Test |
| FR-047-AC-24 | An approved tag object different from the object that resolved the release commit yields `not_released` with `release_tag_object_changed`, even if both signed tags carry the same release record digest. | Test |
| FR-047-AC-25 | A signed release with a declared SBOM and matching committed bytes yields `released` with the full release commit ID and the same SBOM reference, media type and digest. This holds for a valid zero-component SBOM and for correctly bound malformed bytes. A release with no declaration yields `released` without `sbom_artifact`. | Test |
| FR-047-AC-26 | A tag that is `released` when requested by the name inside the tag, as a bare name and as `refs/tags/<name>`, yields `not_released` with the one reason `unverifiable` and with `approval.reason` `tag_name_mismatch` when requested by another ref name in either form. | Test |
| FR-047-AC-27 | With `require_current_signer` `true`, a correctly signed release tag with an earlier date is `not_released` with the one reason `signer_not_current` when its signer's entry has expired since, or when the certificate of a signer whose authority is listed has. It is `released` when the entry is valid now or has no dates. With the member `false` or absent, the same tag by the expired signer is `released`. A value that is not a boolean is refused with `release_verify_request_invalid`. | Test |
| FR-047-AC-30 | A release tag with a second signature, both dated 2019, whose second key expired in 2020 is `released` without `require_current_signer`. With the member `true` it is `not_released` with the one reason `signer_not_current`, and `released` when the entry of the second key is valid now. | Test |
| FR-047-AC-31 | With `require_current_signer` `true`, a run whose `ssh-keygen` cannot complete the check at the time of the run yields the one reason `signer_check_incomplete`, and a gitsign tag yields `gitsign_signer_not_accepted`. The same `ssh-keygen` without the fault yields `released`. | Test |
| FR-047-AC-32 | A tag with the current date by a key that expired yesterday is `not_released` with `untrusted_signer`, and standard error names the reason, the list and the validity dates. A `released` result writes nothing to standard error. | Test |
| FR-047-AC-33 | With `current_signer_for_seconds`, a release tag is `not_released` with the one reason `signer_expires_soon` when the entry of its signer, the entry of its second key, or the certificate of its signer is valid now and ends before the later instant. When all are valid at that instant, it is `released`, and `signer_current_until` is `generated_at` plus the seconds. Without the member the same tag is `released` and the result has no `signer_current_until`. A value of 0, above 86400, or beside no `require_current_signer` `true` is refused with `release_verify_request_invalid`. | Test |
| FR-047-AC-34 | When the tag of a `release-verify` verdict is `approved`, the `--report` text also states that the approval is a signed tag, the approver, every meaning as written and in order, the claimed time with its source, and the trusted time with its source or that the claimed time is not attested. Every value of these lines is written on one line, with control characters and hidden or reordering characters as escapes. | Test |
| FR-047-AC-35 | For a release whose snapshot is an empty object the verdict is `released`, `release.snapshot_contents` is `not_read`, and the `--report` text names the snapshot path and states that its contents were not read. | Test |

## Consumer contract

For PLAT-2409, the consumer obtains a `released` result by verifying the
signed release tag with its own trust. The acquisition adapter retrieves the
snapshot and SBOM from the returned immutable `release_commit` by Git
object access. The consumer checks the SBOM's reference, media type and
exact-byte digest against `release.sbom_artifact`, then parses that same
buffer and cites the verified identity and release commit. No binding means
missing evidence. A successfully decoded CycloneDX inventory with zero
components is present and empty. Correctly bound bytes that cannot be
decoded yield an unknown inventory. An absent file or identity mismatch
yields invalid evidence that cannot be cited as a verified inventory.

EA-295 consumes the same binding and checks the exact SBOM bytes at
`release_commit` before creating the CycloneDX statement. The statements
retain their common release subject set.
| FR-047-AC-28 | With `approving_meanings` as a list, a correctly signed release tag whose meaning is not in it, also one that differs only in case or in a space, and a tag with one listed and one other meaning are `not_released` with the one reason `meaning_not_approving`; the result shows the meaning and the list. A tag with a listed meaning is `released`. Without the member the same tags are `released` and the result shows their meaning. An empty list, a blank entry, `null` and another type are refused with `release_verify_request_invalid`. | Test |
| FR-047-AC-29 | With `approving_meanings` as the address of a committed file, a tag with an own meaning is `released` when the file lists it. When the commit has no such file, only `approved for release` is accepted. An unknown revision, a symbolic link, a directory, a folder of the path that is a link, a file that is not JSON, an unknown or missing member, another protocol, an empty list and an unreadable blob are each refused with `release_verify_approving_meanings_invalid` and a message that names the file, also for a tag with the meaning `approved for release`. | Test |

## Dependencies

- **Upstream**: [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md),
  [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md),
  [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md).
- **Downstream**: [FR-048](./FR-048-human-release-decision-workflow.md),
  [FR-051](./FR-051-release-evidence-snapshot-placement.md),
  [FR-049](./FR-049-release-ownership-split-and-data-contract.md),
  [FR-103](./FR-103-signed-change-report-in-the-release-commit.md).
