---
id: FR-114
title: "Verify release and assurance evidence offline in one client binary"
type: FR
relationships:
  - {target: 'ix://agent-ix/engineering-assurance/FR-027', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-036', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-037', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-040', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-041', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-047', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-067', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-068', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-078', type: references}
  - {target: 'ix://agent-ix/engineering-assurance/FR-099', type: references}
  - {target: 'ix://agent-ix/signet/FR-020', type: references}
---

# FR-114: Verify release and assurance evidence offline in one client binary

## Description

The `offline-verify` command SHALL let a person who received release or assurance
evidence check it on their own machine and file a plain report of the result. It
checks approval tags, Signet responses, receipts, release attestations and sealed
assurance packages. It is one executable on macOS arm64, Windows x86-64 and Linux
x86-64, starts no other program and makes no network request.

The command reuses the domain decisions of the online commands. It replaces only the
parts that need Git, OpenSSH, gitsign, the GitHub CLI or a network with in-process
readers and with trust inputs the receiver supplies. The online commands keep their
own contracts.

## Inputs

- `--request`: one JSON document, protocol `portable-evidence-check/v1`, or `-` to read
  it from standard input, with 1 to 32 `checks`. Each check has a unique `id`, a `route`, the
  absolute local path of the `artifact`, and the `trust` inputs of that route. The
  request schema is generated from `typespec/offline-evidence.tsp`.
- `--report`: optional path of a plain-text report.

| Route | `artifact` | `trust` |
| --- | --- | --- |
| `approval-tag` | Git repository | tag name, record id and digest, allowed-signers file, and for gitsign the expected identity and issuer, an identity registry file and a Sigstore trusted root |
| `signed-response` | Signet response file | Signet verifier policy directory, optional policy file, expected purpose, audience, subject, principal, and evaluation time |
| `receipt` | Git repository | repository name, commit, merged pull request, Sigstore trusted root, receipt and approval signer identities, role policy file, and the approval statements with their bundles |
| `release-attestation` | Git repository | tag and record path with the `approval-tag` signer inputs, repository name and base branch, Sigstore trusted root, signer identity, sink configuration file, artifact files, the four signed statements, and a `receipt` input when approvals are retained |
| `signed-package` | package directory | the FR-099 verify payload |

## Outputs

- One JSON line, protocol `portable-evidence-result/v1`, with one slot per check in
  request order. A slot holds the domain result of the route, or a refusal code when the
  route could not reach one. There is no overall verdict field.
- The report lists the same slots in the same order with each status, reason or refusal
  code. It states that it records verification results and makes no decision.
- Exit status 0 when every check completed with the positive status of its route; 1 when
  any check is negative, incomplete or refused; 2 when the request is rejected or the
  report cannot be written.

| Route | Positive status |
| --- | --- |
| `approval-tag` | `approved` |
| `signed-response` | grade `approved` with the request window open |
| `receipt` | `verified` |
| `release-attestation` | `verified` |
| `signed-package` | `current` is `satisfied` |

## Behavior

- The command SHALL reject a request that does not satisfy its schema, repeats an id or
  pairs a route with the trust inputs of another route, before it reads any artifact or
  trust input.
- Trust SHALL come only from the request's `trust` inputs. A trust root, signer list,
  registry or policy inside an artifact is never used in their place. For an approval tag,
  the enrollment and verifier policy files beside the allowed-signers file are read as in
  FR-095 and FR-097.
- A check that is refused SHALL keep its slot, and the later checks SHALL still run.
- Git objects SHALL be read by id from the local object database. A shallow repository or
  one with replace refs is refused.
- An SSH signature SHALL be checked in process for Ed25519, ECDSA P-256, P-384 and P-521,
  and their FIDO Ed25519 and ECDSA P-256 forms. A tag signed with any other key type or a
  certificate is `unverifiable`. A check whose signing key has an allowed-signers entry
  with a pattern principal or an unknown option is refused. The namespace and validity
  window of the entry are applied at the tagger time of a tag, and at the host clock when
  the tag has none. A window time without a zone is read as UTC.
- A gitsign tag SHALL be accepted only when its CMS signature covers the exact tag payload
  and its embedded log entry verifies against the supplied trusted root. An entry that is
  missing is not looked up.
- The `approval-tag` route SHALL reach its result with the FR-041 decision and the FR-097
  and FR-098 grading.
- The `receipt` route SHALL derive the commit digest and tree from the commit object and
  reach its result with the FR-078 rules.
- The `release-attestation` route SHALL derive the FR-047 release verdict from the tag, the
  record and the commit. It SHALL take the approval source from the supplied sink
  configuration: the signed tag when the repository retains no approval statements, and
  otherwise a `verified` receipt for the same repository and commit.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-114-AC-1 | An unknown member, a duplicate id, an empty or oversized check list, and trust inputs of another route each reject the request with exit status 2 and no result line. | Test |
| FR-114-AC-2 | An approval tag signed by an allowed key and bound to the record is `approved`. A changed tag, a key outside the allowed-signers file, another record and an expired key are not. | Test |
| FR-114-AC-3 | Every supported SSH key type verifies, and an altered payload, another namespace, an unsupported key type and an ambiguous allowed-signers entry are not accepted. | Test |
| FR-114-AC-4 | A gitsign tag is `approved` with the expected identity and trusted root. A changed payload, another identity, another trusted root and a missing log entry are not. | Test |
| FR-114-AC-5 | A Signet response is graded `approved` for the enrolled key and expected context. A changed response, another subject, another enrolled key and a closed window are not positive. | Test |
| FR-114-AC-6 | A receipt is `verified` for its commit. Altered statements, another signer identity, another trusted root, another commit and an absent note are not. | Test |
| FR-114-AC-7 | A release attestation set is `verified` for its tag, commit and artifacts. An altered artifact, another signer identity, another trusted root, a tag that is not a release and a receipt for another commit are not. | Test |
| FR-114-AC-8 | A sealed package is `satisfied` with the expected identity, digests and trusted root. An altered member, another signer identity and another trusted root are not. | Test |
| FR-114-AC-9 | A mixed request keeps every slot in request order in the result and in the report, with exact statuses and refusal codes. An existing report file is not replaced. | Test |
| FR-114-AC-10 | The exit status is 0, 1 or 2 as the outputs define. | Test |
| FR-114-AC-11 | On macOS arm64, Windows x86-64 and Linux x86-64 the release binary gives these results with an empty `PATH`. | Test |

## Dependencies

- **Upstream**: FR-027, FR-036, FR-037, FR-040, FR-041, FR-047, FR-067, FR-068, FR-078,
  FR-095, FR-097, FR-098, FR-099 and Signet FR-020.
