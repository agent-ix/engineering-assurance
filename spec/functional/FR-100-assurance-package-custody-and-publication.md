---
id: FR-100
title: "Declare package custody, publication, and derivative lineage"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-096"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-099"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-054"
    type: "requires"
---

# FR-100: Declare package custody, publication, and derivative lineage

## Description

Engineering Assurance SHALL describe custody responsibilities, caller-owned
retention-policy references, configured archive destinations, and explicit
publication inventories for sealed assurance packages. The contract SHALL NOT
invent a universal retention period or imply that a selected record sink can
store or restore package-sized objects.

Each published artifact SHALL appear in an explicit inventory with a public or
controlled audience. An empty inventory SHALL publish no package members.
Redaction or transformation SHALL produce a separately identified derivative
that references the exact original and names the transformation, actor, time,
and any required evidence withheld from that derivative. Originals and their
signed bytes remain unchanged. Historical verification receipts and trust
material SHALL remain referable independently of current policy evaluation.

## Ownership boundary

FR-100 defines closed custody and publication metadata only. The existing
private record sink stores record forms and limits each file to 8 MiB; it does
not provide atomic package archive, retrieval, or restore operations. A
package-sized archive provider is therefore an explicit platform dependency.
Engineering Assurance SHALL integrate a provider only through its supported
archive interface and SHALL NOT add a repository-local storage or cleanup
wrapper to stand in for that capability.

## Behavior

- A custody plan SHALL identify the record owner, archive destination,
  retrieval responsibility, recovery responsibility, and optional
  caller-owned retention-policy reference.
- An absent retention-policy reference SHALL remain an explicit absence.
- An absent retention-policy reference SHALL NOT imply a retention duration or
  regulatory conclusion.
- A custody plan SHALL list every publication path and its audience.
- The validator SHALL reject duplicate, unsafe, or implicit publication paths.
- A custody plan SHALL retain exact references to historical verification and
  trust material used to interpret the package.
- A derivative record SHALL have a distinct identity, exact source reference,
  transformation, actor, RFC 3339 time, and a duplicate-free list of withheld
  required-evidence identities.
- A derivative SHALL NOT rewrite or replace its referenced original.
- The contract SHALL not claim that archive persistence, access control,
  retrieval, or recovery succeeded; those outcomes require provider evidence.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-100-AC-1 | A closed versioned custody plan round-trips record owner, optional retention reference, archive destination, retrieval and recovery responsibilities, exact historical references, and publication inventory; absent retention policy is accepted without a duration. | Test |
| FR-100-AC-2 | Validation rejects missing responsibilities, duplicate or unsafe publication paths, incomplete historical references, unknown fields, and unsupported versions; empty publication inventory means no paths are authorized. | Test |
| FR-100-AC-3 | A derivative requires an identity distinct from its source, a source digest reference, transformation, actor, valid time, and unique withheld-evidence identities; the contract preserves the source reference unchanged. | Test |
| FR-100-AC-4 | Documentation and dependency inspection identify that current private-record storage has no package archive/retrieval/restore capability and does not claim such capability through the custody contract. | Inspection |

## Dependencies

- **Upstream**: [FR-096](./FR-096-release-assurance-package-contracts.md),
  [FR-099](./FR-099-assurance-package-operations.md), and
  [FR-054](./FR-054-record-sink-interface-and-implementations.md).
- **Downstream**: a supported package-sized archive provider, archive restore
  integration, and the real package pilot.
