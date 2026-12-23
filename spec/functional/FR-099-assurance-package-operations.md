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
installed report renderer. Sealing SHALL sign the exact canonical
manifest bytes and SHALL NOT execute release checkout code. Verification SHALL
use caller-supplied expected identities and trust policy, and SHALL be usable
without a release checkout.

The package SHALL retain original producer evidence and statements by exact
bytes. A package signature SHALL bind the package manifest. If a producer
assertion is untrusted, then the package signature SHALL NOT make that assertion
trusted. The signature SHALL NOT convert a negative result to a positive result.
A valid package signature SHALL NOT imply human approval.

The existing package commands retain their FR-099 operation and result
contracts. The portable client route for a sealed package is defined by
[FR-114](./FR-114-portable-offline-verifier.md) and supplies receiver-selected
local roots and expected identities to the same typed package verification
contract.

## Inputs

- Closed operation request selecting `prepare`, `seal`, `verify`, or `verify-release`
- Explicit package inventory, evidence references, report request, and selected renderer for preparation
- Canonical package manifest and signing configuration for sealing
- Expected package, software subject, evidence-set, signer, and trust-root identities for verification

## Outputs

- Prepared package members and a frozen manifest input
- Detached package signature bundle over canonical manifest bytes
- Closed verification receipt with stable check codes and process result 0, 1, or 2

## Behavior

- The command SHALL reject requests with unknown fields, mismatched operation discriminators, oversized inputs, or missing required declarations.
- The `assurance_package` library module SHALL declare the prepare request as `engineering-assurance.assurance-package-prepare-request/v1`, version 1, and the verify request as `engineering-assurance.assurance-package-verify-request/v2`, version 2.
- Each signed statement of a verify request SHALL name a `predicateType` and one `subject` that is either `fixed`, a subject kind and value, or `softwareSubjects`, a list of `subjectId` values of the request's expected software subjects.
- Verification SHALL require each verify-request statement to carry its declared predicate type and, for `fixed`, the given digest, or, for `softwareSubjects`, the SHA-256 digest of every listed expected software subject. Subjects are compared by digest only, and a statement may carry other subjects.
- `release-preflight`, `release-seal` before it signs, and `verify` SHALL refuse an empty predicate type, an empty fixed value, an empty or repeating `softwareSubjects` list, and a listed `subjectId` that matches no expected software subject, matches more than one, or whose `artifactName` another expected software subject also names. The release commands report `assurance_package_trust_policy_invalid` and `verify` reports `assurance_package_request_invalid`.
- `verify` SHALL refuse a `softwareSubjects` statement that does not set both the expected source revision and the expected run invocation URI.
- If a producer statement's signer policy is `timestamp_only` and its certificate claims a `public` source repository visibility at signing, then preparation and verification SHALL report that statement as untrusted. A certificate without the claim is not constrained by this rule, and neither are the package-manifest and release-context signatures.
- `release-seal` SHALL take each bound digest from the expected software subject it has filled from the release artifact subjects computed by the workflow, never from the producer handoff alone.
- Engineering Assurance SHALL publish one JSON schema for each of those two requests in `engineering_assurance/schemas`.
- The command SHALL deserialize prepare requests, verify requests, and the release verify policy as those library types.
- The command SHALL refuse a prepare or verify request whose protocol or version is not the declared one, or whose version is absent.
- The seal request SHALL keep the `engineering-assurance.assurance-package-request/v1` protocol. It is written by the sealing caller, not by a release producer, and is not a published contract.
- `release-seal` SHALL write the release context as `engineering-assurance.release-package-binding/v2`, carrying the repository, tag, commit, run id, run attempt, tooling tag, package id, policy digest, and the SHA-256 of the exact verification-receipt, manifest, manifest-signature, and package-archive bytes.
- `release-seal` SHALL sign a statement naming the SHA-256 of the exact release-context bytes with the signer that signs the package manifest, and SHALL return that bundle as `release-context.sigstore.json`.
- `assurance-package verify-release` SHALL read a closed `engineering-assurance.assurance-package-release-verify-request/v1` request, version 1, naming the asset directory, a trusted root, a signer policy, and the expected repository, tag, commit, and server URL.
- `verify-release` SHALL require the context and manifest signatures to satisfy the signer policy at `refs/tags/<tooling tag>` of the Engineering Assurance release workflow.
- `verify-release` SHALL require both certificates to claim the expected repository, `refs/tags/<tag>` as source ref, the expected commit, a `push` trigger, a build configuration of that repository at that ref, and the run and attempt the context names.
- Engineering Assurance SHALL publish one JSON schema for the release-verify request in `engineering_assurance/schemas`.
- `release-seal` SHALL put into the package archive only the manifest the verification receipt names, its detached signature, and every manifest member with the length and digest the manifest records.
- `verify-release` SHALL refuse a required file that is missing, a symlink, or not a regular file, and SHALL ignore other files in the directory.
- `verify-release` SHALL accept `run_id` with `run_attempt`, `repository_id`, and `policy_sha256` as optional pins, and SHALL refuse one of `run_id` and `run_attempt` without the other.
- `release-seal` SHALL run the `verify-release` check over its own output before it succeeds.
- If any step fails after `release-seal` creates the output directory, then `release-seal` SHALL remove that directory.
- If statement signing fails, then the command SHALL report `assurance_package_signing_unavailable`.
- Preparation SHALL verify the evidence-set digest, required signed statement population, producer identities, and explicit member inventory before rendering.
- A name in `requiredPopulation` SHALL be matched against the `evidenceId` of the evidence items of the same set, as exact text. An item whose `subjects` list is empty is evidence about no software of the set and SHALL NOT meet a required name.
- If a required name has no evidence item, then preparation SHALL refuse with `assurance_package_required_evidence_missing` and name each one, before it reads the statements or runs the renderer.
- If a required name has no evidence item, then verification SHALL report `report_consistency` as incomplete with `evidence_incomplete` and name each one, whatever the report says.
- If the report has no test activity, or a test activity has no entry, then verification SHALL report `factual_outcomes` as incomplete with `facts_failed`. A failed or errored outcome in another activity still gives the state failed.
- Preparation SHALL invoke only the explicitly selected installed renderer whose executable digest matches the request, with fixed arguments, bounded execution, and release credentials removed.
- The renderer SHALL be a program with one of two commands, and preparation SHALL work with either: `dossier assurance-report`, which Quoin has up to release 0.46.0, or `assurance-report`, which Dossier has since the command moved there in Quoin 0.47.0.
- Preparation SHALL first run `dossier assurance-report`. Only if the renderer exits 2 and reports that command as not found, preparation SHALL run `assurance-report` with the same request, limits and environment. The answer of the program SHALL decide, and not its file name, path or version.
- If the renderer exits 2 for both commands and reports each as not found, then preparation SHALL refuse with `assurance_package_renderer_command_missing`.
- The `assurance_package_renderer_command_missing` message SHALL name the renderer, the missing command, Quoin 0.46.0, the install line `npm install --prefix $HOME/.local/share/quoin-0.46.0 @agent-ix/quoin@0.46.0`, and the native executable under that directory as the value for `rendererExecutable`, with its SHA-256 as `rendererSha256`.
- Every other renderer failure SHALL keep `assurance_package_renderer_failed`.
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
| FR-099-AC-9 | The `assurance_package` library module exports typed prepare and verify requests with the declared protocol names (prepare version 1, verify version 2), each has a published JSON schema that accepts what the type serializes, and the command reads those same types for both operations and for the release verify policy. | Test |
| FR-099-AC-10 | A prepare or verify request with another protocol, another version, no version, or an unknown field at any level is refused by the library decoder, by the published schema, and by the command with a stable error. The shared `assurance-package-request/v1` protocol is not accepted for prepare or verify. | Test |
| FR-099-AC-11 | A request built only through the public library types is accepted by the command: the command gets past request decoding to its package or trust checks, and release preflight accepts such a verify request as its policy file. | Test |
| FR-099-AC-12 | Usage documentation gives the preparation payload, the release handoff directory layout, and the content of the file named by `assurance_package_policy_path`. | Inspection |
| FR-099-AC-13 | `release-seal` writes the version 2 release context with the digests of the exact receipt, manifest, manifest-signature and archive bytes and the tooling tag, signs a statement over the exact context bytes with the manifest's signer, and returns the bundle as the sixth asset. | Test |
| FR-099-AC-14 | `verify-release` accepts an unchanged asset set and refuses an altered, missing, symlinked, non-regular or swapped asset, a version 1 or unsigned context, a signer outside the policy or not at the context's tooling tag, and a certificate claim that differs from the expected repository, tag, commit, push trigger, build configuration or run; other files in the directory are ignored. | Test |
| FR-099-AC-15 | The `verify-release` request is a published closed versioned type and schema; expected values and the optional run pair, repository id and policy digest pins are enforced, and the result returns the certificate's run invocation URI, build configuration URI and repository identifiers. | Test |
| FR-099-AC-16 | `release-seal` checks its own output with the `verify-release` check, removes the output directory on any failure after creating it, and reports a signing failure as `assurance_package_signing_unavailable`. | Test |
| FR-099-AC-17 | Documentation says which release files are authenticated, how a consumer checks them, and that archive members are checked by `verify` with the context's manifest digest. | Inspection |
| FR-099-AC-18 | `release-seal` refuses, and leaves no output, when a member, the manifest or the set of files in the package differs from the manifest the verification receipt names. | Test |
| FR-099-AC-19 | A verify-request statement requires `predicateType` and exactly one `subject` form; neither form, both forms, an unknown form or field, and a version 1 verify request are refused by the library decoder and the published schema. | Test |
| FR-099-AC-20 | A `softwareSubjects` statement written before the artifacts exist is satisfied by a statement that carries every listed release digest, and refused when one is missing, when the predicate type differs, or when the certificate claims another revision or run. | Test |
| FR-099-AC-21 | `release-preflight`, `release-seal` before signing, and `verify` refuse an empty predicate type or fixed value, an empty or repeating binding list, and a missing or ambiguous bound subject, with the stated codes. | Test |
| FR-099-AC-22 | `verify` refuses a `softwareSubjects` statement without both the expected source revision and the expected run invocation URI. | Test |
| FR-099-AC-23 | The preparation and release-check guides describe both subject forms, what a binding does and does not prove, same-attempt signing, the version 2 move for callers, the trust root for public-log producer statements, and that `verify-release` does not repeat the statement checks. | Inspection |
| FR-099-AC-24 | A `timestamp_only` producer statement whose certificate claims `public` visibility is untrusted; the same certificate under `public_log`, a `private`, `internal` or absent claim, and the manifest and context signatures are not refused by this rule. | Test |
| FR-099-AC-25 | `prepare` with the native executable of the published Quoin 0.46.0 renders the report and returns a prepare result. With that of a later published Quoin that has no `dossier assurance-report`, `prepare` yields `assurance_package_renderer_command_missing` with a message that names the command, Quoin 0.46.0, the install line and where that install puts the native executable. A renderer that fails for another reason yields `assurance_package_renderer_failed`. | Test |
| FR-099-AC-26 | The preparation guide names the Quoin release that `prepare` needs, how to install it and where its native executable is. | Inspection |
| FR-099-AC-27 | `prepare` refuses an evidence set whose `requiredPopulation` names no evidence item with a subject and names each missing one; the same set with the items gets past that check. | Test |
| FR-099-AC-28 | A package with valid signatures exits 0 when each required name has an evidence item and the report holds passed tests. It exits 1 with `evidence_incomplete` and the missing names when a required name has none although the report says complete, and when the report says incomplete. It exits 1 with `facts_failed` when the report has no test activity or an activity without an entry. | Test |
| FR-099-AC-32 | `prepare` returns a prepare result with a renderer that has only `dossier assurance-report` and with one that has only `assurance-report`, whatever the file is called. The first gets one call. The second gets a second call only after it reported the first command as not found. A renderer that fails in another way at the first call gets no second call and yields `assurance_package_renderer_failed`, as does one that has the second command and fails there. A renderer with neither command yields `assurance_package_renderer_command_missing`. | Test |

## Dependencies

- **Upstream**: [FR-096](./FR-096-release-assurance-package-contracts.md), [FR-049](./FR-049-release-ownership-split-and-data-contract.md), [FR-054](./FR-054-record-sink-interface-and-implementations.md).
- **Downstream**: EA-230 package preparation, sealing, and verification; Quoin report consumption and release integration.
