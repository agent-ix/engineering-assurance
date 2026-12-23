---
id: FR-119
title: "Cover macOS builds in release provenance and state the SLSA build level of each build route"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-111"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-066"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-068"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-114"
    type: "references"
---

# FR-119: Cover macOS builds in release provenance and state the SLSA build level of each build route

## Description

Tracked by Linear EA-308. A release that holds a macOS build gets the signed
attestation set of [FR-066](./FR-066-release-attestation-set-and-subjects.md) in
the same way as a Linux build. A producer who works on a Mac can get the pinned
Syft release from the release-tool registry of
[FR-111](./FR-111-portable-release-provenance.md). A reader of the
documentation learns which SLSA build level the project claims for each way of
building a release, and why.

The producer-execution boundary of
[FR-019](./FR-019-bounded-producer-execution.md) runs on Linux only. On a Mac
the pinned Syft is run directly, as the Windows job of
[FR-111](./FR-111-portable-release-provenance.md) does.

## Behavior

- The release-tool registry SHALL hold one reviewed entry for macOS arm64 and
  one for macOS x86-64, each with the archive of the published Syft release and
  its SHA-256 digest.
- The attestation set and its verification SHALL treat a macOS artifact as any
  other release artifact: it is a subject by name and SHA-256, and no statement,
  request or rule depends on the platform that built it.
- The documentation SHALL name the SLSA specification version it uses and, for
  each build route Engineering Assurance supports, the build level the project
  claims, the state of each requirement of the next level with its reason, and
  what is missing for that level.
- The documentation SHALL claim a level only when each requirement of the level
  is shown by evidence that the documentation names, and SHALL call a route
  that was not assessed "not assessed".
- The documentation SHALL say what a producer who builds with Azure DevOps can
  do and cannot do.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-119-AC-1 | A release attestation set whose subjects are a Linux build and a macOS arm64 build is `verified` by `offline-verify`, and is refused with `release_statement_subject_mismatch` when one byte of the macOS file has changed. | Test |
| FR-119-AC-2 | Each macOS registry entry installs from the archive and checksum file that the Syft release publishes: the installed `syft` is a Mach-O executable of the entry's architecture, and an archive with one changed byte is refused. The test needs the downloaded files and runs where they are. | Test |
| FR-119-AC-3 | On a Mac, the installed program resolves and installs the pinned Syft, and that Syft writes a CycloneDX document for the built artifacts. | Demonstration |
| FR-119-AC-4 | The documentation states for every supported build route the claimed SLSA build level, the reason per requirement and what is missing for the next level, and marks a route that was not assessed. | Inspection |
| FR-119-AC-5 | The documentation states what an Azure DevOps user can and cannot do with a release. | Inspection |

## Dependencies

- **Upstream**: [FR-066](./FR-066-release-attestation-set-and-subjects.md), [FR-111](./FR-111-portable-release-provenance.md), [FR-114](./FR-114-portable-offline-verifier.md).
