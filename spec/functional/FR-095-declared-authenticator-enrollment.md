---
id: FR-095
title: "Report a declared authenticator class for the verified enrolled key"
type: FR
relationships:
  - target: "ix://agent-ix/signet/FR-003"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-084"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-086"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-087"
    type: "references"
---

# FR-095: Report a declared authenticator class for the verified enrolled key

## Description

Enrollment records a caller-trusted declaration about one SSH public key. It never
establishes an authenticator model, biometric action, gesture, score or policy verdict.
Signet owns the shared class enum, enrollment wire document, declaration output type,
canonical fingerprint predicate and successful-verification observer. EA's shared
signature result re-exports those definitions; approval, trail and release routes reuse
them without parallel formats. EA owns immutable trust capture and policy acceptance.

Enrollment version 2 also records each key's principal, role and OpenSSH key type.
These are trust data, not declarations: [FR-097](./FR-097-grade-signatures-by-algorithm-under-a-verifier-policy.md)
compares them with the key type and role a verified signature shows, and refuses a
mismatch. EA writes no enrollment. The repository's maintainers write it beside the
allowed-signers file, from each approver's public enrollment, after confirming every
fingerprint separately. `signature-verify`, `approval-verify`, `approval-trail`,
`release-verify`, `proof-checkpoint-verify` and `rating-acceptance` read it, each
through the one captured snapshot.

## Inputs

The optional adjacent source is `<allowed-signers-path>.enrollment.json`. No new request
member is added. Its closed JSON document is:

```json
{"protocol":"engineering-assurance.authenticator-enrollment/v2","allowed_signers_sha256":"sha256:<64 lowercase hex>","entries":[{"principal":"approver@example.test","role":"primary","key_type":"ed25519_sk","key_fingerprint":"SHA256:<43 canonical unpadded base64 characters>","authenticator_class":"yubikey_fido2"}]}
```

The four class values are `yubikey_fido2`, `macos_se_biometric`, `windows_hello_tpm`,
and `software`. A fingerprint is the canonical OpenSSH SHA256 textual representation:
43 unpadded base64 characters representing 32 bytes, with zero unused terminal bits.
`role` is `primary` or `companion`; `key_type` is a KeyType wire name of the shared
definition and never a rejected-tier type. EA refuses a document in which a
principal lacks a `primary` entry or has two, has two `companion` entries, has a
`companion` of any key type but `mldsa44_ed25519`, or has a `primary` declared
`macos_se_biometric` or `windows_hello_tpm` with no `companion`.
Documents are at most 1 MiB and contain one to 4096 unique fingerprint entries.
Unknown fields, wrong types/protocol (version 1 included), invalid values, duplicate
fingerprints and a broken per-principal rule refuse.

## Outputs

A `signed_valid` SSH signature with a uniquely observed actual key fingerprint and a
matching enrollment entry carries optional `authenticator`:

```json
{"declared":"software","role":"primary","key_type":"ed25519","key_fingerprint":"SHA256:...","enrollment_sha256":"sha256:...","allowed_signers_sha256":"sha256:...","enrollment_commit":"<full committed trust revision>"}
```

`enrollment_commit` is absent for absolute file sources. Existing approval/trail/release
trust objects expose optional `enrollment_sha256` alongside their existing resolved
`allowed_signers_commit`; no second revision is introduced. Embedded signature results
carry the same declaration and provenance. Missing metadata, missing entry, unavailable
or ambiguous fingerprint, gitsign and all unaccepted statuses omit `authenticator`.
Existing protocols, gesture strings and the commit-only meaning of `key_fingerprint`
are retained. No evidenced authenticator field exists.

## Behavior

- Capture the entire allowed-signers/enrollment pair, with the verifier policy of FR-097,
  before signature verification.
  Compute allowed-signers SHA256 once and require metadata to declare exactly that digest.
  Compute enrollment SHA256 over its exact captured bytes once. Reuse one immutable
  snapshot for direct, approval, trail, release, checkpoint and rating verification,
  including loaded tags.
- For committed sources resolve the caller-selected trust revision once and read both
  regular blobs at that full commit using literal paths. Never read worktree/index
  enrollment, resolve the revision twice or infer reviewed trust from the target.
  The caller supplies the reviewed revision; output records the revision actually used.
- Absolute files are a caller-trusted, non-atomic, digest-bound captured pair. Their
  digest binding cannot prove the declaration is true or current. Post-capture file
  replacement cannot affect the verification or reported declaration.
- Only genuinely absent adjacent paths/blobs mean no enrollment. Present directories,
  inaccessible files, unreadable or nonregular committed entries (including symlinks),
  malformed documents, bounds violations and digest mismatch refuse through the existing
  command-specific allowed-signers-invalid error before signature verification.
- Commits consume canonical git `%GF` only after accepted SSH classification. Tags reuse
  the existing successful `ssh-keygen -Y verify -vv` call on the exact signature block.
  A typed observation retains gesture and fingerprint independently. Select exactly one
  complete stdout record `Good "git" signature for <principal> with <algorithm> key <fingerprint>`
  matching the verified principal and a recognized OpenSSH algorithm, including its
  certificate variant. Extract only its
  terminal canonical SHA256 fingerprint. Reject missing, malformed or multiple success
  records for lookup. Never scan arbitrary tokens, debug stderr, key or signature formats.
- Fingerprint lookup failure preserves the independently valid gesture and omits the
  declaration; the status then follows FR-097, which reports `unverifiable` with reason
  `key_type_unobserved` for an SSH signature it would otherwise grade. Auxiliary
  failure retains the existing `none` gesture fallback and omits the declaration.
- Lookup uses the actual verified key, never a principal, key type, trailer or gesture.
  Classes remain declared for every value. Apart from the key-type and role comparison
  of FR-097, valid metadata cannot change status, signer, approver, meaning, binding or
  evidenced gesture; absent metadata leaves signatures graded on verified key types alone.
- The content-rights policy SHALL admit the exact Signet dependency URL and Cargo
  revision suffixes in root Cargo metadata, its source policy, and the six exact
  `client-evidence-service/Cargo.toml`, `client-evidence-service/Cargo.lock`,
  `production-controls-service/Cargo.toml`, `production-controls-service/Cargo.lock`,
  `fuzz/Cargo.toml` and `fuzz/Cargo.lock` paths,
  while refusing look-alike repositories, other nested manifests and unrelated prose links.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-095-CON-1 | No signature, key-blob or certificate parser is added; the only delegated observations are the complete successful-verification records: the tag run's stdout record here, and the commit record in git's `%GG` output and the second-signature record that FR-097 and FR-098 read. | Architecture | Inspection |
| FR-095-CON-2 | No declared class is raised to evidence or used to score or decide an approval. The enrolled key type and role are not declarations: a verified signature whose verified key type or role differs from its entry is refused as FR-097 defines. | Safety | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-095-AC-1 | Real software SSH commits enrolled under each of the four classes, and tags enrolled as `software` or `yubikey_fido2`, report exactly that declared class, role, key type and fingerprint, signed_valid status under the built-in policy and none gesture. A tag whose primary is enrolled as `macos_se_biometric` or `windows_hello_tpm`, which version 2 pairs with a companion, reports the same with a verified `mldsa44_ed25519` second signature (OpenSSH 10.4 or later, otherwise recorded as not run) and `second_signature_missing` without one. Two keys for one principal select the actual signing key; enrollment of only the other key omits the member. | Test |
| FR-095-AC-2 | Absent metadata or entry, gitsign and every unaccepted signature state omit authenticator; their status and other members are those FR-036, FR-040 and FR-097 give without an enrollment. | Test |
| FR-095-AC-3 | Strict schema, duplicate/invalid fingerprints/classes/roles/key types/protocol (version 1 included), a principal with no or two primaries, two companions, a companion of another key type, a Secure Enclave or Windows Hello primary without a companion, bounds, present inaccessible/nonregular content and digest mismatch refuse before verification; genuine absence alone retains previous behavior. | Test |
| FR-095-AC-4 | Committed pairs use one resolved full revision despite moving refs or edited worktree files, reject committed symlinks and expose exact digests and shared commit provenance. Captured absolute pairs survive later replacements and omit commit provenance. | Test |
| FR-095-AC-5 | Exactly one complete successful stdout record supplies a tag fingerprint. Missing, malformed, duplicated, principal-injected or stderr-only records omit class without erasing observed flags; an SSH signature that would be graded is then `unverifiable` with reason `key_type_unobserved` (FR-097). Auxiliary failure yields none and no class, and its status follows the same rule. | Test |
| FR-095-AC-6 | Signature, approval, trail and release results for the same tag carry equal declaration/provenance from the shared snapshot and optional enrollment trust digest. | Test |
| FR-095-AC-7 | README explains user verification as PIN or biometric, preserves existing gesture strings, describes declared enrollment classes and the caller-trusted, non-atomic digest-bound snapshot. | Inspection |
| FR-095-AC-8 | The exact Signet dependency URL and revision suffixes pass root Cargo metadata, the six exact client evidence service, production controls service and fuzz crate Cargo metadata paths and source policy checks; look-alike repositories, other nested manifests and unrelated prose links refuse. | Test |

## Dependencies

FR-037 supplies trust capture; FR-084 supplies independent gesture evidence; FR-086
embeds signature results; FR-087 supplies README guidance.
