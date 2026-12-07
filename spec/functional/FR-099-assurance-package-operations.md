---
id: FR-099
title: "Prepare, seal, and independently verify release assurance packages"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-096"
    type: "implements"
  - target: "ix://agent-ix/engineering-assurance/FR-049"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-054"
    type: "requires"
---

# FR-099: Prepare, seal, and independently verify release assurance packages

## Description

Engineering Assurance SHALL prepare, seal, and verify a bounded release
assurance package using the package contracts in [FR-096](./FR-096-release-assurance-package-contracts.md).
Preparation SHALL validate an explicit package inventory and authenticated
release evidence before invoking only the caller-selected, digest-pinned,
installed Quoin report renderer. Sealing SHALL sign the exact canonical
manifest bytes and SHALL NOT execute release checkout code. Verification SHALL
use caller-supplied expected identities and trust policy, and SHALL be usable
without a release checkout.

The package SHALL retain original producer evidence and statements by exact
bytes. A package signature SHALL bind the package manifest. If a producer
assertion is untrusted, then the package signature SHALL NOT make that assertion
trusted. The signature SHALL NOT convert a negative result to a positive result.
A valid package signature SHALL NOT imply human approval.

## Inputs

- Closed operation request selecting `prepare`, `seal`, or `verify`
- Explicit package inventory, evidence references, report request, and selected renderer for preparation
- Canonical package manifest and signing configuration for sealing
- Expected package, software subject, evidence-set, signer, and trust-root identities for verification

## Outputs

- Prepared package members and a frozen manifest input
- Detached package signature bundle over canonical manifest bytes
- Closed verification receipt with stable check codes and process result 0, 1, or 2

## Behavior

- The command SHALL reject requests with unknown fields, mismatched operation discriminators, oversized inputs, or missing required declarations.
- The `assurance_package` library module SHALL declare the prepare request as `engineering-assurance.assurance-package-prepare-request/v1`, version 1, and the verify request as `engineering-assurance.assurance-package-verify-request/v1`, version 1.
- Engineering Assurance SHALL publish one JSON schema for each of those two requests in `engineering_assurance/schemas`.
- The command SHALL deserialize prepare requests, verify requests, and the release verify policy as those library types.
- The command SHALL refuse a prepare or verify request whose protocol or version is not the declared one, or whose version is absent.
- The seal request SHALL keep the `engineering-assurance.assurance-package-request/v1` protocol. It is written by the sealing caller, not by a release producer, and is not a published contract.
- Preparation SHALL verify the evidence-set digest, required signed statement population, producer identities, and explicit member inventory before rendering.
- Preparation SHALL invoke only the explicitly selected installed renderer whose executable digest matches the request, with fixed arguments, bounded execution, and release credentials removed.
- Preparation SHALL verify that report outputs bind the declared input evidence.
- Preparation SHALL reject package members absent from or different from the explicit inventory.
- Sealing SHALL validate every handoff member's exact bytes and create canonical manifest bytes.
- Sealing SHALL sign the canonical manifest bytes into a detached bundle and reject replacement of an existing manifest or signature.
- Sealing and verification SHALL NOT execute code from the package or release checkout.
- Verification SHALL compare package identity, manifest digest, evidence-set digest, software identities and revisions, statement population, report consistency, and signatures against the caller's independently supplied policy.
- Verification SHALL preserve producer-reported negative or incomplete outcomes even when their statement signatures are valid.
- Offline verification SHALL identify checks that were historical or not repeated live.
- Offline verification SHALL NOT imply current revocation, external availability, or human-decision checks were performed.
- The command SHALL emit stable machine-readable results and exit 0 when required checks are satisfied, exit 1 for completed negative or incomplete assurance, and exit 2 for invalid, integrity-failed, unsupported, or unavailable required verification.
- Package path handling SHALL reject traversal, symlinks, special files, duplicate or unlisted archive members, omitted required members, digest or length mismatches, and bounded-input violations.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-099-CON-1 | The package command SHALL use existing Engineering Assurance signing, attestation verification, process, and record contracts. | Security | Inspection |
| FR-099-CON-2 | The package command SHALL NOT introduce an independent cryptographic implementation. | Security | Inspection |
| FR-099-CON-3 | The Engineering Assurance crate SHALL NOT depend on Quoin. | Architecture | Inspection |
| FR-099-CON-4 | Report rendering SHALL cross the installed executable boundary. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-099-AC-1 | A bounded, closed request selects exactly one prepare, seal, or verify operation; unknown fields, operation mismatch, oversized input, and malformed required declarations are rejected with stable errors. | Test |
| FR-099-AC-2 | Preparation validates frozen evidence and the required authenticated statement population before invoking the explicitly digest-pinned installed renderer with bounded execution and removed release credentials. | Test |
| FR-099-AC-3 | Preparation confines renderer and report paths, verifies report outputs against declared input evidence, and accepts only the exact declared package inventory. | Test |
| FR-099-AC-4 | Sealing verifies exact handoff bytes, signs canonical manifest bytes as a detached bundle, refuses overwrites, and performs no checkout code execution. | Test |
| FR-099-AC-5 | The verify command accepts a package root and caller-supplied expected identities and trust roots without a release-checkout input, then checks the exact package and software subjects and required signed statement population. | Test |
| FR-099-AC-6 | Valid signatures do not alter producer-reported negative outcomes or imply human approval; offline receipts distinguish historical and not-repeated live checks and apply exit classes 0/1/2. | Test |
| FR-099-AC-7 | Package inspection rejects traversal, symlinks, special files, omitted or unlisted members, duplicate declared paths, byte mismatches, and declared size or total bounds violations. | Test |
| FR-099-AC-8 | The operational adapter has no Quoin crate dependency and invokes report rendering only through the installed executable boundary. | Inspection |
| FR-099-AC-9 | The `assurance_package` library module exports typed prepare and verify requests with the declared protocol names and version 1, each has a published JSON schema that accepts what the type serializes, and the command reads those same types for both operations and for the release verify policy. | Test |
| FR-099-AC-10 | A prepare or verify request with another protocol, another version, no version, or an unknown field at any level is refused by the library decoder, by the published schema, and by the command with a stable error. The shared `assurance-package-request/v1` protocol is not accepted for prepare or verify. | Test |
| FR-099-AC-11 | A request built only through the public library types is accepted by the command: the command gets past request decoding to its package or trust checks, and release preflight accepts such a verify request as its policy file. | Test |
| FR-099-AC-12 | Usage documentation gives the preparation payload, the release handoff directory layout, and the content of the file named by `assurance_package_policy_path`. | Inspection |

## Dependencies

- **Upstream**: [FR-096](./FR-096-release-assurance-package-contracts.md), [FR-049](./FR-049-release-ownership-split-and-data-contract.md), [FR-054](./FR-054-record-sink-interface-and-implementations.md).
- **Downstream**: EA-230 package preparation, sealing, and verification; Quoin report consumption and release integration.
