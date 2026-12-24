---
id: NFR-006
title: "One software SBOM tool, started only as FR-019 allows"
type: NFR
relationships:
  - target: "ix://agent-ix/engineering-assurance/NFR-004"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-038"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-039"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-044"
    type: "constrains"
---

# NFR-006: One software SBOM tool, started only as FR-019 allows

## Statement

In this requirement an SBOM is a software bill of materials: a list of the software components of an
artifact or a source tree. The CycloneDX document of one agent session
([FR-073](../functional/FR-073-agent-bom-in-cyclonedx-1-7.md), `src/change_record/bom.rs`)
lists the harness, model, plugins and MCP servers that the producer reports. It is another kind of
document, an agent BOM, and is not an SBOM under this requirement.

Engineering Assurance SHALL use Syft as its only SBOM generator.

In production code and workflow files, Syft SHALL be started only by the
[FR-019](../functional/FR-019-bounded-producer-execution.md) executor or by the runner-native adapter
that FR-019 defines.

FR-019 limits that adapter to "the release-attestation workflow's Windows x86-64 Syft job", which it
calls "a narrowly scoped runner-native adapter because the process-group-v1 kernel is Linux-only". The
adapter "SHALL launch the pinned Syft executable directly with `Start-Process`, capture stdout and
stderr, apply a 120-second deadline, kill the process tree on timeout, and publish no SBOM unless Syft
exits normally and the resulting CycloneDX document validates. No other producer may use this
exception."
[FR-066](../functional/FR-066-release-attestation-set-and-subjects.md) AC-3 takes a generated SBOM
statement document from the file Syft wrote in the `windows-sbom` job "through the bounded
runner-native adapter in FR-019", and states "No other SBOM tool is invoked."

Engineering Assurance SHALL NOT parse SBOM components in production code. The release SBOM
check ([FR-067](../functional/FR-067-release-attestations-bind-to-the-signed-release-tag.md),
[FR-094](../functional/FR-094-release-command.md)) MAY read a whole document with the CycloneDX
reader to decide whether it is one, and SHALL NOT use any component of it.

The advisory scanner of [FR-044](../functional/FR-044-osv-scanner-advisory-scan-producer-request.md), OSV-Scanner, SHALL
read the Syft SBOM retained by the FR-019 executor and no other SBOM.

The advisory scanner SHALL NOT generate an SBOM.

The advisory scanner SHALL run only through the [FR-019](../functional/FR-019-bounded-producer-execution.md) executor.

## Scope

Applies to the [FR-038](../functional/FR-038-syft-sbom-producer-request.md),
[FR-039](../functional/FR-039-syft-sbom-evidence-ingestion.md) and
[FR-044](../functional/FR-044-osv-scanner-advisory-scan-producer-request.md) code, tests and
fixtures, and to the production source and workflow files of the repository. It extends
[NFR-004](./NFR-004-no-parallel-assurance-framework.md).

## Measurement and Evaluation

A metric's id is `NFR-006-M-` followed by its row number in this table: `NFR-006-M-1` is the first row,
"SBOM generators other than Syft", and `NFR-006-M-2` is the second, the Syft starts. A new metric goes
after the last row, so the ids above it keep their meaning.

| Metric | Target | Threshold | Method |
| --- | --- | --- | --- |
| SBOM generators other than Syft | 0 | 0 | architecture-conformance |
| Syft starts in production code and workflow files by anything but the FR-019 executor or its FR-019 adapter | 0 | 0 | architecture-conformance |
| OSV-Scanner launch sites outside the FR-019 executor | 0 | 0 | architecture-conformance |
| OSV-Scanner requests carrying a directory, image or lockfile target or an SBOM output format | 0 | 0 | architecture-conformance |
| Production SBOM component readers | 0 | 0 | architecture-conformance |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| NFR-006-AC-1 | Design review confirms Syft is the only SBOM generator, and that in production code and workflow files it is started only by the FR-019 executor or the FR-019 adapter. | Inspection |
| NFR-006-AC-2 | The Syft request used by the tests passes the published request schema of `producer-execute --schema request`. | Test |
| NFR-006-AC-3 | Design review confirms OSV-Scanner is launched only by the FR-019 executor and that its request carries no directory, image or lockfile target and no SBOM output format. | Inspection |
| NFR-006-AC-4 | The OSV-Scanner request used by the tests passes the published request schema of `producer-execute --schema request`. | Test |

## Verification

`tests/sbom_start_points.rs` reads the production Rust source and the workflow files and compares each
SBOM or agent BOM writer and each Syft start it finds with a short decided list, for `NFR-006-M-1` and
`NFR-006-M-2`, and finds no OSV-Scanner start or component reader, for `NFR-006-M-3` and
`NFR-006-M-5`. It states what it counts. It reads source text, so review the design as well for SBOM
tools, process-launch sites and component readers, and check the Syft request against the published
request schema.
