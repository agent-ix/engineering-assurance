---
id: FR-111
title: "Produce release provenance and SBOMs across build platforms and CI providers"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-066"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-039"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-070"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-091"
    type: "references"
---

# FR-111: Produce release provenance and SBOMs across build platforms and CI providers

## Description

Release provenance must remain independently verifiable when a project builds
outside GitHub Actions or on a platform other than Linux x86-64. The existing
release set and its semantic checks remain authoritative; provider-specific
workflow glue may not redefine its predicates or trust rules.

## Behavior

The release-attestation contract SHALL accept the exact release artifacts,
evidence, source revision, and producer identity as explicit inputs. A caller
SHALL NOT be required to use GitHub Actions to construct those inputs. The
attestation producer SHALL support a GitHub-hosted identity and a caller-owned
private signer interface that can operate without contacting a public signing
service. A private signer result SHALL carry the same in-toto statement bytes
and subject digests as the hosted signer result; a verifier SHALL select its
trust roots explicitly and SHALL fail closed when they are absent.

The Syft release asset SHALL be selected from a closed, reviewed release-tool
registry by the actual runner operating-system and architecture. The
supported tuples SHALL be Linux x86-64, Windows x86-64, macOS arm64 and macOS
x86-64 ([FR-119](./FR-119-release-provenance-for-macos-and-slsa-levels.md)). The release-tool
registry SHALL remain separate from the single-entry test-tool registry in
FR-091. Each release-tool entry SHALL pin the version, release tag, exact asset
name and URL, SHA-256 digest, archive member, license, rights owner, and
consumer. Unsupported platform tuples SHALL fail before download or
attestation. Every downloaded asset SHALL be digest-checked before extraction
or execution.

One release attempt SHALL contain exactly one SBOM: the one the release record
binds ([FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md))
and, when it binds none, one produced by a runner selected from the closed Syft
registry. That SBOM SHALL be a CycloneDX JSON document and SHALL be the
CycloneDX statement input included in the summary's three-input digest list.
Its subjects SHALL equal receiver-computed release artifact names and SHA-256
values. Each supported archive SHALL match both its reviewed digest and an
exact filename/digest row in the authenticated upstream checksum file before
extraction or execution.

GitLab admission SHALL verify an RS256 ID token using receiver-pinned JWKs,
exact issuer and audience, pinned project id/path, protected release tag, and
exact top-level configuration URI and commit. Pipeline id, job id, token id,
source commit and attempt identity SHALL come from signed claims. Admission SHALL
refuse a token whose `exp` is at or before the signer's clock, or whose `nbf` or
`iat` is after it. The signer
SHALL run the existing local signed-tag gate, verify each retained human role
approval as an OpenSSH-signed canonical evidence record against receiver-pinned
allowed-signers principals and role policy, and verify the retained test result
and artifact subjects inside its admission boundary. The complete Test Result
statement SHALL be OpenSSH-signed by a receiver-pinned protected-job principal.
Every role and test record SHALL bind project, commit, pipeline, job and token
id from the authenticated token.
The validity window of an allowed-signers entry SHALL be judged at the clock of
the run, with a window time without a zone read as UTC and in the environment
that [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md) sets for every
signature check.
The signed-tag gate SHALL ask `release-verify` for a signer who is valid at the
time of the run (`require_current_signer` of
[FR-047](./FR-047-release-record-and-signed-release-tag.md)), whatever date the
tag claims. This holds for every run, a retry included. If the signer is not,
the command SHALL sign nothing and refuse with
`gitlab_release_sign_signer_not_current` and a message that tells the reader to
sign the release tag again with a key that is valid now.
Three other keys sign during a run: the key of each role approval, the key of the
test evidence and the release signer's own key. If such a signature is correct for
its principal, and the only fault is that the validity dates of the key exclude the
time of the run, then the command SHALL return no envelope and refuse with
`gitlab_release_sign_key_not_current` and a message that names the signature and
its principal and says how to continue. The command SHALL ask `ssh-keygen` for
this: the signature verifies at one of the dates that the allowed-signers file
gives as a limit. Any other fault of a signature keeps the code
`gitlab_release_sign_refused`.
The receiver configuration SHALL name the meanings that approve, in
`approving_meanings`: the list `release_tag`, and `roles` with one list for each
role. A list is not empty, and a meaning is compared as exact text, with the
comparison that `release-verify` uses for its own `approving_meanings`. The
command judges no wording by itself:

- If the configuration has no `approving_meanings`, or `roles` has no list for a
  required role, then the command SHALL sign nothing and refuse with
  `gitlab_release_sign_approving_meanings_missing` and a message that names the
  missing entry.
- If the meaning of the release tag or of a role approval is not in its list,
  then the command SHALL sign nothing and refuse with
  `gitlab_release_sign_meaning_not_approving` and a message that names the
  approval, its meaning and the entry to change. This holds for every approval
  in the evidence, also for a role that is not required.

If the gate does not report `released` for another reason, the command SHALL
sign nothing and refuse with `gitlab_release_sign_not_released` and a message
that holds each reason with the explanation of FR-047, or the code and text of
the error with which `release-verify` ended.
The records SHALL be evaluated by the pure approval-role evaluator; caller
booleans and unsigned caller-created statements cannot satisfy the gates. The
bearer token SHALL stay inside that boundary. GitHub-specific review and
retained-evidence commands SHALL not run on the GitLab path.
The `gitlab-release-sign` request SHALL contain only the token, checkout and
retained evidence paths; receiver policy and private signer configuration
SHALL load from the receiver-configured file named by
`EA_GITLAB_RELEASE_RECEIVER_CONFIG`.
GitHub continues to use its existing hosted identity and protected workflow
gates; GitLab-specific issuer and pipeline claims do not apply to it.

The GitLab SLSA Provenance v1 build type is
`https:` followed by
`//schemas.agent-ix.org/agent-ix/engineering-assurance-release-build/v1`.
Its `externalParameters` are exactly `project_id`, `project_path`,
`source_commit`, `protected_ref`, `config_uri`, and `config_sha`, copied from
the authenticated token and receiver policy. Its sole `resolvedDependencies`
entry identifies the GitLab source repository and the authenticated commit
with a `gitCommit` digest. `runDetails.builder.id` is the authenticated top
level configuration URI, `runDetails.metadata.invocationId` is the
`pipeline_id:job_id` pair.

`byproducts` states what the release was admitted on, so that a reader of the
signed set can see it. It holds, in this order:

- `release-tag-approval`: the `approver`, the `meaning` values and the
  `claimed_time` of the release tag.
- One `role-approval` for each approval of the evidence: `approver`, `role`,
  `meaning`, `claimed_time` and `change_reference`.
- `test-evidence`: the `signer`, the `result` and `named_passed_tests`, the
  number of passed tests that the test evidence names. When the number is 0, the
  entry has a `note` that says so. A result of `PASSED` without a named test is
  still accepted, because the predicate allows it, but the set no longer hides
  it.

Each entry has a `name` and carries its values in `annotations`. A claimed time
is what the signer stated, not a proven time. This build type describes
admission and release attestation; it does not claim that the attestation job
compiled the artifacts or that all build environment inputs were captured.

The replay key SHALL durably reserve a complete release attempt digest before
signing. An identical retry SHALL return the full four-envelope signed set,
including after interruption before result commit. A changed request under
the same token id SHALL fail, including under concurrent reservation. No
successful result SHALL be returned until all four signatures verify and the
complete result is atomically persisted. The generated statements retain the
predicate contracts defined by FR-066 through FR-070. Signet SHALL NOT be used
for machine provenance or CI attestations.

The release attestation workflow SHALL name the Syft checksum file and its
signature bundle after the version that `release-tool-resolve` of the chosen
tooling release returns, so that a workflow and a tooling release that pin
different Syft versions still install the version the tooling release pins.

## Checking a signed set

The `gitlab-release-verify` request SHALL name the signed set, the receiver's
run policy, the allowed-signers file, the signer principal, the source commit
and the directory of release files. The command SHALL compute the subjects from
that directory and apply the same envelope, signature, run and content checks
that the signing transaction applies before it returns a set.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-111-AC-1 | The separate Syft release-tool registry has exactly reviewed Linux x86-64, Windows x86-64, macOS arm64 and macOS x86-64 entries, rejects duplicate and unsupported tuples, and rejects any changed version, release tag, asset, URL, digest, archive member, license, rights owner, or consumer. | Test |
| FR-111-AC-2 | The installer detects the actual runner tuple, verifies the archive bytes and authenticated exact filename/digest checksum row from the same immutable input, and publishes extraction atomically without reopening a replaceable path. | Test, Inspection |
| FR-111-AC-3 | The reusable workflow's `windows-sbom` job source-builds the pinned Engineering Assurance CLI, authenticates and installs the pinned Windows Syft asset, invokes it directly through the bounded FR-019 runner-native `Start-Process` adapter, validates and retains its CycloneDX output, and uploads the sole generated SBOM, which `attest` signs when the release record binds none. The Linux `verify` job retains release, role, signed-tag and test gates and does not produce a second SBOM. | Test, Inspection |
| FR-111-AC-4 | The `gitlab-release-sign` CI entrypoint verifies RS256 tokens against receiver-pinned JWKs and exact issuer, audience, project, protected tag and configuration identity; source commit, pipeline, job and token identity are derived from signed claims. It runs the local signed-tag gate, validates canonical OpenSSH-signed role evidence against receiver-pinned principals and role policy, and verifies a complete OpenSSH-signed Test Result statement bound to the same job and receiver-computed subjects before constructing any signed statement. Missing or mismatched evidence fails closed, as does a bound SBOM that is not a CycloneDX JSON document. | Test |
| FR-111-AC-5 | The private transaction runs release, role and retained test-evidence gates inside the signer boundary, recursively inventories every regular file under the receiver-fixed release root, rejects symlinked roots, parents or entries, and requires the caller path set to equal that complete inventory before hashing subjects. It checks all four statements against receiver-held subjects and source commit. Caller booleans or statements cannot create a passing summary; absent trust, gate, signer or subject mismatch fails without a success result. | Test |
| FR-111-AC-6 | An identical retry for a token id returns the full durable four-envelope result; changed concurrent or later requests are refused; an uncommitted reservation resumes only with identical inputs; no partial result is returned. | Test |
| FR-111-AC-7 | GitHub and GitLab fixture release sets preserve identical predicate types and artifact subject digests and verify under explicitly selected trust roots; private signing, when its certificate request is refused, has contacted the GitHub Sigstore instance's certificate authority and no other host, and that instance's signing configuration names a GitHub timestamp authority and no transparency log. | Test |
| FR-111-AC-8 | No CI provenance or machine attestation path invokes Signet or accepts a human signature as producer identity. | Inspection |
| FR-111-AC-9 | A signed evidence record by a principal whose `valid-before` passed an hour ago is refused, and one whose `valid-before` is an hour ahead is accepted, with the zone of the process set to UTC, west and east of it, with and without the suffix `Z`. `gitlab-release-sign` signs no statement when the key of the approver or of the test job expired three hours ago, and signs all four when it expires in three hours, in each of these zones. | Test |
| FR-111-AC-10 | `gitlab-release-sign` refuses, with `gitlab_release_sign_signer_not_current` and no envelope, a correctly signed release tag with an earlier date whose signer's entry has expired since. It signs all four statements when that entry is valid now. `release-verify` without `require_current_signer` still answers `released` for the refused tag. | Test |
| FR-111-AC-11 | `gitlab-release-sign` refuses, with no envelope, a role approval with the meaning `rejected` and a release tag with the meaning `rejected`, each with `gitlab_release_sign_meaning_not_approving` and a message that names the meaning and the configuration entry. It refuses a configuration without `approving_meanings` and one without a list for a required role with `gitlab_release_sign_approving_meanings_missing`, and an empty list with `gitlab_release_sign_config_invalid`. The published schema of the configuration refuses an empty list too. With the receiver's own wording in both lists the same approvals are signed. | Test |
| FR-111-AC-12 | The signed provenance statement holds approver, role, meaning and claimed time of each role approval, the approver, meaning and claimed time of the release tag, and the number of passed tests that the evidence names. With test evidence that names no test the note says so. Test evidence with the result `FAILED` is refused. | Test |
| FR-111-AC-13 | The PowerShell steps of the workflows assign no variable that PowerShell keeps read-only or constant. The step that installs Syft and generates the SBOM, run as written in PowerShell with stand-ins for the network and the signed programs, ends with exit status 0 and leaves the CycloneDX document that Syft wrote. A run on a Windows runner is a separate demonstration. | Test; Demonstration |
| FR-111-AC-14 | When the key of the approver, of the test job or of the release signer expired three hours ago or becomes valid in three hours, `gitlab-release-sign` refuses with `gitlab_release_sign_key_not_current`, no envelope and a message that names that principal and what to do. In the same setup with a limit in three hours it returns all four envelopes. A signature by another key than the listed one is refused with `gitlab_release_sign_refused`, also when the listed entry has expired. | Test |
| FR-111-AC-15 | For a tag with the current date by a key that expired yesterday, `gitlab-release-sign` refuses with `gitlab_release_sign_not_released` and names `untrusted_signer`, the list and the validity dates. For a signer list that cannot be read it names `release_verify_allowed_signers_invalid`. | Test |
| FR-111-AC-16 | `gitlab-release-verify` reads a signed set from `gitlab-release-sign` without a token, private key or replay ledger. It reports `verified` for a set signed by the named principal under the receiver's run policy, for the named source commit and the files under the named directory, and refuses the set with `gitlab_release_set_refused` when a file was changed, added or removed, an envelope was changed, or the policy, principal, allowed signers or commit differ. A genuine set whose SBOM is as large as signing admits (64 MiB) is read. | Test |
| FR-111-AC-17 | A correctly signed token whose `exp` is at or before the signer's clock, or whose `nbf` or `iat` is one second after it, is not admitted; the same token one second inside each limit is. | Test |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md), [FR-066](./FR-066-release-attestation-set-and-subjects.md), [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md), [FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md), [FR-070](./FR-070-release-and-receipt-workflow-files.md), [FR-091](./FR-091-pinned-test-tool-download-registry.md).

## Change history

- 2026-12-22: EA-308 adds `gitlab-release-verify` (AC-16). AC-9 to AC-15 are
  held for the approval-block change of PLAT-2617.
- 2026-12-21: Added for EA-295 to define provider-independent release inputs,
  private signing, and platform-specific pinned Syft downloads.
