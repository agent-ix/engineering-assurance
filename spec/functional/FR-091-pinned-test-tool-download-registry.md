---
id: FR-091
title: "Install pinned external test tools from a reviewed registry"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-017"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-079"
    type: "references"
---

# FR-091: Install pinned external test tools from a reviewed registry

## Description

Conformance tests may need a fixed external command-line tool. Engineering
Assurance keeps the approved source and integrity metadata in a repository-owned
registry so the content-rights checker can distinguish a reviewed exact pin
from an unregistered external download.

## Behavior

The registry SHALL be a closed JSON document with protocol
`engineering-assurance.test-tool-download-registry/v1`. Every entry SHALL
identify a tool, source repository, version, exact HTTPS release-asset URL,
lowercase SHA-256 digest, SPDX license identifier, rights owner, purpose, and
the repository-relative consumer paths. A source URL SHALL name the declared
GitHub repository and version. An entry with missing, duplicate, malformed, or
unknown fields SHALL be rejected.

The content-rights check SHALL admit a registered source URL only in the
registry or one of the entry's listed consumer paths. A direct release URL at
another path, an unregistered version, or a consumer line that does not carry
the registry digest SHALL be rejected. The content-rights check SHALL also
admit only the reviewed OpenSSH release archive URL, its detached-signature
URL, and its release-key URL, and only when they occur in
`.github/workflows/release-attestation.yml` and `.github/workflows/real-tool-checks.yml`; it
SHALL reject other OpenSSH release URLs and those URLs at every other path. The validator SHALL compare
the registry with independently pinned reviewed metadata and reject any
changed field. The installer SHALL read the version, URL, and digest from the
registry entry and verify the downloaded bytes before installing the
executable.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-091-AC-1 | The registry accepts only the reviewed Syft 1.58.0 Linux x86-64 entry with its exact source repository, asset URL, SHA-256 digest, `Apache-2.0` license, `Anchore` rights owner, stated purpose, and consumer path; a syntactically valid change to any reviewed value, an additional entry, missing or unknown field, malformed source URL, invalid version, or non-lowercase SHA-256 digest is rejected. | Test |
| FR-091-AC-2 | A registered source URL with its registered digest is admitted only at a listed consumer path; a changed URL version, digest, or unlisted path is rejected. | Test |
| FR-091-AC-3 | The Syft installer reads its version, source URL, and SHA-256 from the registry, checks the archive before extraction, installs only the pinned `syft` executable, and the customer guide documents the install command and destination. | Test |
| FR-091-AC-4 | The content-rights check admits only the reviewed OpenSSH release archive, detached-signature, and release-key URLs in `.github/workflows/release-attestation.yml` and `.github/workflows/real-tool-checks.yml`; it rejects other OpenSSH release URLs and paths. | Test |

## Dependencies

- **Upstream**: [FR-017](./FR-017-rust-evaluation-and-qualification.md), [FR-079](./FR-079-content-rights-admits-the-attestation-schema-prefix.md).

