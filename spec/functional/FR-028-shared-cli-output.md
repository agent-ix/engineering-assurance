---
id: FR-028
title: Consume shared CLI output utilities
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-014"
    type: constrains
---

# FR-028: Consume shared CLI output utilities

## Description

The native CLI SHALL consume the authoritative ix-cli-kit output writer and
JSON encoder instead of maintaining duplicate implementations.

## Inputs

- Complete domain response bytes prepared by the selected capability.
- The typed machine error document prepared by the CLI boundary.

## Outputs

- The existing complete primary response on stdout.
- The existing human diagnostic on stderr.

## Behavior

The CLI SHALL delegate stdout write and flush to the shared writer. The CLI
SHALL encode its machine error document through the shared compact JSON encoder
and append its existing newline. Domain documents, error codes, exit statuses
and stream selection SHALL remain unchanged. Minimal library consumers SHALL
NOT enable the shared CLI dependency unless the full CLI feature is requested.

The content-rights policy SHALL admit the exact shared dependency URL, with
Cargo revision fragments, only in root Cargo.toml, Cargo.lock and deny.toml,
and in `client-evidence-service/Cargo.toml`, `client-evidence-service/Cargo.lock`,
`production-controls-service/Cargo.toml`, `production-controls-service/Cargo.lock`,
`fuzz/Cargo.toml` and `fuzz/Cargo.lock`. The six named nested paths SHALL admit the
existing approved crate registry and first-party Cargo dependency URLs. Other nested
paths and look-alike repository URLs SHALL remain refused.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-028-AC-1 | Successful and rejected fictional workflow requests retain their exact primary document bytes, stderr role and exit status through the real CLI process. | Test |
| FR-028-AC-2 | A malformed fictional stdin request emits the existing typed machine error document with exactly one final newline. | Test |
| FR-028-AC-3 | The empty default and each individual library feature continue to compile without enabling the shared CLI dependency. | Test |
| FR-028-AC-4 | The shared dependency URL is accepted only in root Cargo metadata, the six exact client evidence service, production controls service and fuzz crate Cargo metadata paths, and source policy; prose, other nested manifests and look-alike URLs are refused. | Test |
| FR-028-AC-5 | The existing approved crate registry and first-party Cargo dependency URLs are accepted in `client-evidence-service/Cargo.toml`, `client-evidence-service/Cargo.lock`, `production-controls-service/Cargo.toml`, `production-controls-service/Cargo.lock`, `fuzz/Cargo.toml` and `fuzz/Cargo.lock`. Any other nested manifest or lockfile, any other file of the fuzz crate, and any unapproved or look-alike URL in these six files, is refused. | Test |

## Dependencies

- The authoritative ix-cli-kit stream writer and JSON encoder.
- The existing domain response encoders and CLI process acceptance suite.
