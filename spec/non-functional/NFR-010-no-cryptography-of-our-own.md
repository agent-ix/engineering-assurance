---
id: NFR-010
title: "Engineering Assurance implements no cryptography of its own"
type: NFR
quality_attribute: security
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-058"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-064"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-054"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-056"
    type: "constrains"
  - target: "ix://agent-ix/engineering-assurance/FR-057"
    type: "constrains"
---

# NFR-010: Engineering Assurance implements no cryptography of its own

## Statement

Engineering Assurance shall create and verify every statement and record signature through Sigstore signing and
verification libraries and in-toto statement types.

The Engineering Assurance crate shall depend directly on no signature, certificate, key or message-authentication
cryptography other than the delegates `sigstore-sign`, `sigstore-verify`, `sigstore-types`, `cms` and `der`.

Where the Engineering Assurance crate depends directly on `sha2`, it shall use that dependency only to compute SHA-256
content digests, and never to create, verify or derive a signature, key or message authentication code.

## Scope

- Applies to: the approval statement of FR-058, its verification (FR-064), the signature member of the public
  record form (FR-056), the private-store outcome statement and its verification (FR-054 and FR-064), and the release
  attestations, receipts and their verification (FR-066 to FR-078). Engineering Assurance owns this code; Quoin runs no
  git and no network call, and receives results as data.

## Rationale

Signature and certificate rules are security-critical and already specified by the delegated libraries. Own code would
add an unreviewed implementation. A content digest names bytes so that two parties can compare them; it authenticates
nobody, so computing one in process with `sha2` leaves every signature decision with the delegates. A keyless signature uploaded to a public log discloses the signing repository and
workflow, so the upload is part of publishing and is gated like it. The git-signature path keeps its own delegation under FR-036 and FR-040.

## Measurement and Evaluation

| Metric | Target | Threshold | Method |
| --- | --- | --- | --- |
| Count of signature, certificate or hash-based signing primitives implemented in the approval and sink modules | 0 | 0 | Source inspection |
| Count of public-log uploads made without a passing FR-057 check | 0 | 0 | Test with a stand-in public log client |
| Count of statements or record signatures accepted whose verification did not run through the delegated library | 0 | 0 | Test with a stand-in library |

## Verification

A source inspection checks the first count; a stand-in public log client checks the second (FR-057-AC-10); a test that substitutes the delegated library with a stand-in that rejects
every signature checks the third.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| NFR-010-AC-1 | On a public-log publish, the sink obtains the public-form signature through its injected `Signer` only after the [FR-057](../functional/FR-057-fail-closed-pre-publish-leak-check.md) check passes; a refused record does not invoke the public signing method. | Test |
| NFR-010-AC-2 | Source inspection finds no signature, certificate or hash-based signing primitive in the sink modules. | Test |
| NFR-010-AC-3 | The direct dependencies of the full feature graph hold no signature, certificate, key or message-authentication cryptography other than the named delegates; `sha2` and `sha1` are the other cryptographic crates admitted, and source inspection finds every reference to `sha2` in `src/` to be the `Digest` trait or a `Sha256::new` or `Sha256::digest` content-digest call, and every reference to `sha1` to be in the reader of revoked keys, to match the SHA-1 fingerprints of an OpenSSH key revocation list ([FR-114](../functional/FR-114-portable-offline-verifier.md)). | Test |

The required `ix-trace-rs` dependency is a compile-time procedural macro for
trace and implements markers; it expands annotated items unchanged and adds no
runtime signing or cryptographic behavior.

## Dependencies

- **Upstream**: none.
- **Downstream**: [FR-058](../functional/FR-058-approval-statement-and-predicate.md),
  [FR-064](../functional/FR-064-verify-approval-statement-with-workflow-identity-policy.md).
