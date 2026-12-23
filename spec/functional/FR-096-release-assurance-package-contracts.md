---
id: FR-096
title: "Define frozen release assurance package contracts"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-049"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-054"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-052"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-058"
    type: "references"
---

# FR-096: Define frozen release assurance package contracts

## Description

Engineering Assurance SHALL define one closed, versioned wire contract for
each software subject, frozen evidence set, human decision, sealed package,
verification attempt, and verification receipt. The contracts SHALL bind their identities through
explicit SHA-256 digests and SHALL distinguish machine-produced evidence from
human review, supplier release authorization, and customer acceptance for an
intended use. A verified assertion SHALL NOT imply any of those human
decisions.

The evidence-set manifest freezes the exact subject digests, intended-use and
risk references when supplied, verification scope, required evidence
population, evidence item digests, producer identities, and captured policy
references before a decision is recorded. A decision binds the evidence-set
digest and exact subject digests, decision kind, meaning, authority, signer,
and decision time. A later evidence set requires a new decision.

The final package manifest lists every included path, role, byte length, and
digest for the report, evidence, decisions, original signed bundles, policy
snapshots, and exact released software archives. The detached package
attestation signs the RFC 8785 canonical manifest bytes. The Engineering
Assurance module SHALL calculate the frozen evidence-set digest over RFC 8785 canonical
evidence-set bytes, so a decision binds the same bytes across implementations.
The manifest inventory omits
only `manifest.json` and its named detached signature; verification MUST
reject any other unlisted package member. The package predicate binds the
manifest digest and does not replace standard provenance, Test Result, or SBOM
statements.

Each verification attempt and each correction, invalidation, withdrawal, or
supersession SHALL have a distinct identity. A history record SHALL retain its
predecessor, event kind, reason, actor, time, and historical verification
result by an exact reference to the retained predecessor receipt; the current
verification result SHALL remain separately reportable.
The record preserves historical verification results and separately reports
current verification results. Verification outcomes distinguish satisfied,
completed negative or incomplete, and invalid, integrity-failed, unsupported,
or unavailable verification.

## Ownership boundary

This requirement defines Engineering Assurance's release-package contracts:
software subject, frozen evidence set, human decision, package manifest,
verification attempt, and package verification receipt. It does not redefine
the portable verification vocabulary owned by `filament-verification` or copy
the existing release, release-history, approval-statement, attestation, or
record-sink wire formats. The package retains those original records by exact
bytes and references them using their existing meanings. Engineering Assurance
owns package preparation and verification under [FR-049](./FR-049-release-ownership-split-and-data-contract.md)
and publishes through the common sink in [FR-054](./FR-054-record-sink-interface-and-implementations.md).

## Inputs

- Exact software subject identity and digest
- Evidence, producer, policy, and intended-use references selected by the caller
- Human-authenticated decision records where a decision is present
- Package member paths and exact retained bytes
- Caller-selected trust roots and expected signer identities for verification

## Outputs

- Versioned JSON contracts with one canonical owner in Engineering Assurance
- A detached signature boundary with no self-referential digest
- Typed verification checks, stable error codes, and a three-valued process result

## Behavior

- Each contract SHALL carry an exact protocol discriminator and schema version.
- Deserialization SHALL reject unknown fields in owned contract versions and
  reject unknown required versions without coercing them to a known version.
- The Engineering Assurance decoder SHALL return stable typed error codes for
  malformed wire contracts and invalid digests; callers SHALL NOT branch on
  serializer error prose.
- The evidence-set digest and package-manifest signature SHALL use the
  specified RFC 8785 canonical bytes; the detached signature SHALL remain
  outside the manifest inventory.
- A software subject SHALL identify its name, version, source revision when
  known, artifact name, digest algorithm, and digest value.
- An evidence-set manifest SHALL freeze subjects, scope, required population,
  evidence references, producer identities, and captured policies before a
  human decision can refer to it.
- A human decision SHALL state whether it is review, supplier release
  authorization, or customer intended-use acceptance.
- A human decision SHALL bind the exact evidence-set digest and subject digests,
  authority, meaning, signer, and time.
- Each name of the required population SHALL be the `evidenceId` of an evidence
  item of the same set that names at least one subject. A set that lacks one stays decodable, so that a verifier
  can report the missing names (FR-099).
- Machine assertions SHALL remain distinct from human decisions.
- Machine assertions SHALL NOT populate a missing decision.
- A package manifest SHALL inventory all package members except its named
  manifest path and one named detached signature path.
- A package manifest SHALL bind exact member bytes by digest.
- Verification SHALL separately report evidence completeness, factual
  outcomes, policy evaluation, decision validity, subject identity, package
  integrity, and trust result without collapsing them into one approval flag.
- A verification receipt SHALL preserve stable check codes and distinguish
  exit 0 for satisfied required conditions, exit 1 for completed negative or
  incomplete assurance, and exit 2 for invalid, integrity-failed, unsupported,
  or unavailable required verification.
- A verification check whose state is satisfied SHALL carry a success code:
  `package_integrity_verified`, `evidence_complete`, `facts_passed`,
  `subject_verified`, `trust_policy_loaded` or `trust_established`.
- A verification check whose state is not satisfied SHALL NOT carry a success
  code.
- The package verifier SHALL report `trust_established` only for a check in
  which a signature satisfied the caller-selected trust policy.
- The package verifier SHALL report a loaded trust policy, which authenticates
  nothing by itself, as `trust_policy_loaded`.
- Receipt validation SHALL reject a check whose code and state disagree with
  `verification_check_code_state_mismatch`.
- A correction, withdrawal, or superseding package SHALL append a linked
  verification-attempt record.
- Each verification-attempt record SHALL preserve its predecessor and the
  predecessor's exact retained receipt reference.
- A verification receipt SHALL cover every check declared required by its
  verification request.
- A verification receipt SHALL aggregate only required checks.
- A verification receipt SHALL retain optional check results in its output.
- A verification receipt SHALL NOT let optional checks change the process result.
- When a required check is invalid, integrity-failed, unsupported, or unavailable, the receipt SHALL return exit class 2 even when other required checks are negative.
- When no required check is invalid or unavailable but one is negative or incomplete, the receipt SHALL return exit class 1.
- When every required check is satisfied, the receipt SHALL return exit class 0.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-096-AC-1 | Each of the subject, evidence-set, decision, package-manifest, verification-attempt, and verification-receipt contracts has a distinct closed versioned type and JSON protocol discriminator; a round trip preserves every declared field. | Test |
| FR-096-AC-2 | Unknown owned fields, unknown required versions, malformed digests, duplicate identities, conflicting subjects, and mixed evidence-set revisions are rejected with stable typed error codes. | Test |
| FR-096-AC-3 | A decision for an earlier evidence-set digest cannot satisfy a later evidence set; machine assertions cannot deserialize or project as review, supplier authorization, or customer acceptance. | Test |
| FR-096-AC-4 | The package manifest names its own path and one detached-signature path outside its member inventory; either path appearing as a member is rejected, so canonical manifest bytes have no digest cycle. | Test |
| FR-096-AC-5 | Each attempt, correction, invalidation, withdrawal, or supersession has a distinct linked history identity retaining predecessor receipt reference, event kind, reason, actor, and time while exposing current verification separately. | Test |
| FR-096-AC-6 | Verification receipts cover and aggregate all declared required checks, preserve optional checks without changing the result, expose distinct stable checks for completeness, factual outcomes, policy, human decisions, subject identity, integrity, and trust, and apply exit classes 0/1/2 with invalid or unavailable required checks taking precedence over negative required results. | Test |
| FR-096-AC-7 | Package-contract ownership and feature dependencies show no Rust dependency on Quoin, preserve portable verification vocabulary ownership, and retain existing release, attestation, and record-sink wire meanings. | Inspection |
| FR-096-AC-8 | A satisfied check carries one of `package_integrity_verified`, `evidence_complete`, `facts_passed`, `subject_verified`, `trust_policy_loaded` or `trust_established`, and no other state carries one; receipt validation and decoding reject either contradiction with `verification_check_code_state_mismatch`, and every check the package verifier emits agrees. The verifier's `trust_policy` check carries `trust_policy_loaded`, and only a signature that satisfied the caller's policy is reported as `trust_established`. | Test |

## Dependencies

- **Upstream**: [FR-049](./FR-049-release-ownership-split-and-data-contract.md),
  [FR-054](./FR-054-record-sink-interface-and-implementations.md).
- **Downstream**: EA-230 package preparation, sealing, and verification;
  Quoin's profile-aware report and release-package integration.
