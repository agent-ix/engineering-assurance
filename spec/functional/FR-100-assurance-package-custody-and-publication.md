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
retention and access policy references, configured archive destinations, and
explicit publication inventories for sealed assurance packages. The contract SHALL NOT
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
not provide package archive, retrieval, or restore operations. The protected
reusable workflow returns the sealed package archive, manifest, detached
signature, verification receipt, release-context binding, and release-context
signature as an artifact for the adopter's publication job. That adopter job attaches the returned files to
the matching GitHub Release; its package archive asset is the archive
destination. The private record sink remains limited to record forms.
Engineering Assurance SHALL NOT add a separate archive service or
repository-local storage or cleanup wrapper for this publication path.

## Behavior

- A custody plan SHALL identify the record owner, archive destination, access,
  retrieval, and recovery responsibilities, and optional caller-owned
  retention-policy and access-policy references.
- An absent retention-policy reference SHALL remain an explicit absence.
- An absent retention-policy reference SHALL NOT imply a retention duration or
  regulatory conclusion.
- An absent access-policy reference SHALL remain an explicit absence and SHALL
  mean only that no caller-supplied access-policy reference was provided.
- A custody plan SHALL list every publication path and its audience.
- The validator SHALL reject duplicate, unsafe, or implicit publication paths.
- A custody plan SHALL retain exact references to historical verification and
  trust material used to interpret the package.
- A derivative record SHALL have a distinct identity, exact source reference,
  transformation, actor, RFC 3339 time, and a duplicate-free list of withheld
  required-evidence identities.
- A derivative SHALL NOT rewrite or replace its referenced original.
- The contract SHALL not claim that archive persistence, access control,
  retrieval, or recovery succeeded; those outcomes require release-asset or
  provider evidence.
- The protected reusable workflow SHALL return the sealed package assets as an
  artifact for the adopter's publication job.
- The adopter's publication job SHALL attach those same returned bytes to the
  matching GitHub Release without rebuilding them.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-100-AC-1 | A closed versioned custody plan round-trips record owner, required access/retrieval/recovery responsibilities, optional retention and access policy references, archive destination, exact historical references, and publication inventory; absent policy references are accepted and recorded as absent. | Test |
| FR-100-AC-2 | Validation rejects missing responsibilities, empty supplied policy references, duplicate or unsafe publication paths, incomplete historical references, unknown fields, and unsupported versions; empty publication inventory means no paths are authorized. | Test |
| FR-100-AC-3 | A derivative requires an identity distinct from its source, a source digest reference, transformation, actor, valid time, and unique withheld-evidence identities; the contract preserves the source reference unchanged. | Test |
| FR-100-AC-4 | Documentation identifies the adopter's matching GitHub Release asset as the package archive destination, states that the protected reusable workflow returns the sealed files as an artifact for the adopter's publication job, distinguishes that path from the private record sink's 8 MiB record limit, and makes no unsupported persistence, retrieval, or recovery claim. | Inspection |

## Dependencies

- **Upstream**: [FR-096](./FR-096-release-assurance-package-contracts.md),
  [FR-099](./FR-099-assurance-package-operations.md), and
  [FR-054](./FR-054-record-sink-interface-and-implementations.md).
- **Downstream**: the protected release-asset publication workflow and the
  real package pilot.
