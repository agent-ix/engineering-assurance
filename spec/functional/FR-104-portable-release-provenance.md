---
id: FR-104
title: "Produce release provenance and SBOMs across build platforms and CI providers"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-066"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-070"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-091"
    type: "references"
---

# FR-104: Produce release provenance and SBOMs across build platforms and CI providers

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
registry by the actual runner operating-system and architecture. The initial
supported tuples SHALL be Linux x86-64 and Windows x86-64. The release-tool
registry SHALL remain separate from the single-entry test-tool registry in
FR-091. Each release-tool entry SHALL pin the version, release tag, exact asset
name and URL, SHA-256 digest, archive member, license, rights owner, and
consumer. Unsupported platform tuples SHALL fail before download or
attestation. Every downloaded asset SHALL be digest-checked before extraction
or execution.

Provider adapters SHALL only translate authenticated provider context into the
shared inputs. They SHALL bind the attestation to the exact source revision,
workflow or pipeline identity, run, and attempt, and SHALL NOT accept those
identity fields from untrusted caller text. The generated SBOM, test result,
provenance, and verification summary SHALL retain the exact subjects and
predicate contracts defined by FR-066 through FR-070. Human signing with
Signet SHALL NOT be used for machine provenance or CI attestations.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-104-AC-1 | The separate Syft release-tool registry has exactly reviewed Linux x86-64 and Windows x86-64 entries, rejects duplicate and unsupported tuples, and rejects any changed version, release tag, asset, URL, digest, archive member, license, rights owner, or consumer. | Test |
| FR-104-AC-2 | The installer detects the actual runner tuple, chooses only its matching entry, verifies the exact archive digest before extraction, and refuses a missing, mismatched, or unsupported tuple without executing an artifact. The release workflow generates and attests a Windows-runner SBOM while retaining its Linux release gates. | Test, Inspection |
| FR-104-AC-3 | A GitLab or Azure DevOps provider adapter derives source revision, pipeline identity, run and attempt from authenticated provider context; caller-supplied replacements are rejected. The adapter emits the shared release inputs without changing the FR-066 predicate set. | Test |
| FR-104-AC-4 | The private signer adapter accepts the shared attestation bytes and returns a verifiable bundle using only explicitly configured private trust material; an absent trust root, signer failure, or subject mismatch fails closed and emits no successful verification summary. | Test |
| FR-104-AC-5 | A fixture release set produced through each supported provider and signer adapter preserves identical predicate types and subject digests and verifies under an explicitly selected trust root, with no network dependency in the private-signer path. | Test |
| FR-104-AC-6 | No CI provenance or machine attestation path invokes Signet or accepts a human signature as the producer identity. | Inspection |

## Dependencies

- **Upstream**: [FR-066](./FR-066-release-attestation-set-and-subjects.md), [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md), [FR-068](./FR-068-verification-summary-signed-by-the-pinned-workflow.md), [FR-070](./FR-070-release-and-receipt-workflow-files.md), [FR-091](./FR-091-pinned-test-tool-download-registry.md).

## Change history

- 2026-12-21: Added for EA-295 to define provider-independent release inputs,
  private signing, and platform-specific pinned Syft downloads.
