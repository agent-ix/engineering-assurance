---
id: ADR-003
title: "Algorithm grading, verifier policy and the second signature in the tag message"
type: ADR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-097"
    type: "relates_to"
  - target: "ix://agent-ix/engineering-assurance/FR-098"
    type: "relates_to"
  - target: "ix://agent-ix/engineering-assurance/FR-095"
    type: "relates_to"
---

# ADR 003: Algorithm grading, verifier policy and the second signature in the tag message

**Status**: Accepted
**Date**: 2026-12-06

## Context

Engineering Assurance accepted any signature that git, `ssh-keygen` or gitsign
accepted, whatever its algorithm. Approvals are long-lived evidence, and the
common signing keys use 256-bit curves. A practical break of such a curve would
allow forged and back-dated approvals. No security key makes a post-quantum SSH
signature today, while OpenSSH 10.4 and later make and verify software
`mldsa44_ed25519` signatures. gitsign signs with a P-256 key that EA cannot
change, and the transparency-log time EA verifies for it is signed with P-256
too.

## Decision

1. **Policy beside the trust file.** The verifier policy is the file
   `<allowed-signers-path>.verifier-policy.json`, captured with the
   allowed-signers bytes and the enrollment as one snapshot. The caller already
   chooses and reviews that trust source, so no request gains a policy member,
   and the signed object can never select or change it. A genuinely absent file
   means the built-in policy. A broken file refuses with the existing
   allowed-signers error before any verifier runs; no new error code is added.
2. **Approval kinds belong to the command.** `change_approval`, `release`,
   `proof_checkpoint` and `risk_rating` are fixed by the command that grades.
   Only `signature-verify` takes an optional `approval_kind`, so that
   `rating-acceptance`, which calls it, is graded under its own rule.
3. **One rule shape, shared.** A policy rule is the shared algorithm rule of the
   signature dependency: accepted key types, minimum tier, require
   post-quantum. Key-type names and tiers come from the same place. EA's policy
   document differs only in what it owns: its kinds and a cut-over written as a
   UTC instant, like EA's other time members.
4. **Admitted key types.** `mldsa87_p384` is refused in a policy, because no
   released OpenSSH verifies it. `ecdsa384_sk` may be listed, but no released
   OpenSSH makes one, so a `classical_384` minimum is met today only through an
   `mldsa44_ed25519` signature.
5. **New statuses replace `signed_valid`.** A graded failure is a value of the
   existing signature `status`, not a side member. Every consumer that accepts
   only `signed_valid` therefore refuses a weak signature without change, and a
   consumer that meets an unknown status refuses. Only `signed_valid` with a
   mapped signer is graded; every other verdict is already refusing.
6. **Key type from the verifier's own record.** The observed key type is read
   from the one success record the verifying run prints: the tag run of FR-095,
   and git's `%GG` text for a commit. Without exactly one record the result is
   `unverifiable` with reason `key_type_unobserved`, because a type that cannot
   be seen cannot be graded.
7. **Enrollment checks only what it records.** A signature whose key has an
   enrollment entry must match the entry's key type and role. A key without an
   entry is graded on its observed type alone. Declared classes stay
   declarations and grade nothing.
8. **No grandfathering; one time input.** The grading function takes the
   evaluation instant as an explicit input and reads no clock. SSH signatures
   are graded at the host clock of the run. A gitsign approval is graded at its
   verified transparency-log time, so an approval anchored before a cut-over
   keeps not needing post-quantum. That time is P-256 evidence and does not
   survive a P-256 break; EA stores no log checkpoint to corroborate it. A
   receiver that needs protection against such a break requires post-quantum
   with no cut-over.
9. **A cut-over only delays post-quantum.** Accepted lists and minimum tiers
   apply at once. A cut-over can only postpone `require_post_quantum`, and a
   cut-over without such a rule refuses.
10. **gitsign is `classical_256`.** Its per-signature key is P-256 whatever its
    certificate chain uses. The accepted key-type list names SSH types only and
    does not apply to a gitsign signature; a minimum tier or a post-quantum
    rule does, and a gitsign approval meets a post-quantum rule only with the
    second signature.
11. **The second signature lives in the tag message.** It is the final message
    line `Second-Signature: <base64>`, made over the tag payload without the
    tagger line and without that line, in its own namespace, before git signs
    the tag. The tag signature, hardware or gitsign, therefore covers it, and
    the tagged object, tag name and trailers are bound by both signatures. The
    tagger line is left out because the signer cannot fix git's tagger line
    before git writes it. Commits carry no second signature.
12. **Who the second signer is.** The second signature is verified against the
    caller's allowed-signers bytes for the principal mapped from the tag
    signature. An enrolled companion makes the second signature mandatory on
    every annotated tag of that principal. A gitsign approver needs only an
    allowed-signers line for the companion key; enrolling it also needs a
    primary entry for that principal, as the enrollment rules require.
13. **Enrollment version 2 only.** EA reads version 2 and refuses version 1. EA
    writes no enrollment; the repository's maintainers write it beside the
    allowed-signers file, from the approvers' public enrollments, after
    confirming each fingerprint separately.

## Consequences

Raising a receiver's policy downgrades its existing approvals at once. Hosts
whose OpenSSH cannot verify `mldsa44_ed25519` report a dual-signed tag as
`unverifiable`, never as approved or bad. A dual-signed approval is about
5.4 KB larger and costs the signer a passphrase entry. A rule that requires
post-quantum with a cut-over keeps gitsign approvals made before it only as
long as P-256 holds.

## Revisit triggers

- OpenSSH releases `mldsa87_p384` or a P-384 security-key type.
- gitsign signs with a post-quantum key or a time source not signed with P-256.
