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

Until this decision EA reported `signed_valid` for any signature that git,
`ssh-keygen` or gitsign accepted, and its approval, release, checkpoint and
rating commands passed on that verdict. EA had no way for a repository to say
that some key types are not good enough for an approval, or that approvals
must carry a post-quantum signature. EA's users sign with security keys whose
algorithms are 256-bit curves, and EA's gitsign path relies on P-256 for both
the signature and the log time. OpenSSH 10.4 and later can sign and verify with
`mldsa44_ed25519` software keys, which EA can run through `ssh-keygen` like any
other key type.

## Decision

1. **Policy beside the trust file.** The verifier policy is the file
   `<allowed-signers-path>.verifier-policy.json`, captured with the
   allowed-signers bytes and the enrollment as one snapshot. The caller already
   chooses and reviews that trust source, so no request gains a policy member,
   and the signed object can never select or change it. A genuinely absent file
   means the built-in policy. A broken file refuses with each command's
   allowed-signers-invalid error before any verifier runs; proof checkpoints
   and rating acceptance gain that code.
2. **Deleting the policy is a trust-source change.** Whoever can change the
   trust source can delete the policy or the enrollment, and runs then grade
   under the built-in policy. That person can already add a key, so EA adds no
   mechanism to require a policy. It says that callers name a reviewed
   revision, never the change under review.
3. **Approval kinds belong to the command.** `change_approval`, `release`,
   `proof_checkpoint` and `risk_rating` are fixed by the command that grades.
   Only `signature-verify` takes an optional `approval_kind`, so that
   `rating-acceptance`, which calls it, is graded under its own rule.
4. **Shared judgment, EA's own identity steps.** EA does not define tiers, rule
   checks, the cut-over step or the strength judgment. It takes them from the
   default-features-off baseline of its signature dependency, together with the
   policy size bound, and passes the cut-over and instant as Unix seconds. EA
   owns its file format, the kinds, the refusal of `mldsa87_p384`, and the steps
   before the judgment: key-type observation, the second signature and the
   enrollment comparison.
5. **What EA admits.** EA refuses `mldsa87_p384` in a policy file because no
   OpenSSH it can run verifies that type. It allows `ecdsa384_sk` in a list, but
   it observes no such signature from any OpenSSH release, so a repository that
   sets a `classical_384` minimum gets it from an `mldsa44_ed25519` signature.
   The built-in policy is the shared default rule, used unchanged.
6. **New statuses replace `signed_valid`.** A graded failure is a value of the
   existing signature `status`, not a side member. Every consumer that accepts
   only `signed_valid` therefore refuses a weak signature without change, and a
   consumer that meets an unknown status refuses. Only `signed_valid` with a
   mapped signer is graded; every other verdict is already refusing.
7. **Key type from the verifier's own record.** The verified key type is read
   from the one success record the verifying run prints: the tag run of FR-095,
   git's `%GG` text for a commit, and the second-signature run. Without exactly
   one record a primary is `unverifiable` with reason `key_type_unobserved`, and
   a second signature is `unverifiable` with reason `unrecognized_output`.
8. **Enrollment pins what it records.** A signature whose key has an entry must
   match the entry's key type, its role and its principal. When a principal has
   an enrolled companion, only that key can make its second signature. A key
   without an entry is graded on its verified type alone. Declared classes
   grade nothing.
9. **One time input, compared each run.** The grading function receives the
   evaluation instant as an argument and never consults a clock. SSH signatures
   are graded at the host clock of the run. A gitsign approval is graded at its
   verified transparency-log time, so an approval logged before a cut-over
   keeps not needing post-quantum. That time is P-256 evidence and does not
   survive a P-256 break; EA stores no log checkpoint to corroborate it. A
   repository that needs protection against such a break requires post-quantum
   with no cut-over.
10. **A cut-over only postpones post-quantum.** Accepted lists and minimum tiers
    apply at once, and a cut-over without a post-quantum rule refuses.
11. **gitsign is `classical_256`.** Its per-signature key is P-256 whatever its
    certificate chain uses. It enters the judgment as a fixed tier, so the
    accepted key-type list does not apply to it; a minimum tier or a
    post-quantum rule does, and a gitsign approval meets a post-quantum rule
    only with the second signature of an enrolled companion.
12. **The second signature lives in the tag message.** It is the final message
    line `Second-Signature: <base64>`, made in its own namespace over the tag
    payload without that line, before git signs the tag. The payload includes
    the tagger line: `approval-tag` and `release` fix the committer identity
    and date in git's environment before signing both, so the date reported as
    `signed_at` and the trail order are bound by the second signature too. The
    tag signature, by an SSH key or gitsign, covers the carrier. Commits carry
    no second signature.
13. **Who the second signer is.** The second signature is verified against the
    caller's allowed-signers bytes for the principal mapped from the tag
    signature. An enrolled companion makes the second signature mandatory on
    every annotated tag of that principal. Under a rule that requires
    post-quantum, only the enrolled companion's post-quantum signature counts,
    so a key listed through a principal pattern or a shared line gives no
    principal that credit. Otherwise an allowed-signers line is enough for a
    second key. Enrolling it, which also pins it, needs a primary entry for that
    principal, as enrollment version 2 requires, gitsign approvers included.
14. **Enrollment version 2 only.** EA reads version 2 and refuses version 1. EA
    writes no enrollment; the repository's maintainers write it beside the
    allowed-signers file, from the approvers' public enrollments, after
    confirming each fingerprint separately.

## Consequences

When a repository tightens its policy, the next run of every EA command
reports the new status for tags and commits that passed before, because EA
grades each run afresh. A repository with no policy file whose approvers sign
with RSA or DSA keys sees those approvals become `weak_algorithm`. Hosts whose
OpenSSH cannot verify `mldsa44_ed25519` report a dual-signed tag as
`unverifiable`, never as approved or bad. A dual-signed tag is several kilobytes
larger, and its signer enters the second key's passphrase. Under a cut-over,
gitsign approvals logged before it keep passing only for as long as P-256
holds.

## Revisit triggers

- OpenSSH releases `mldsa87_p384` or a P-384 security-key type.
- gitsign signs with a post-quantum key or a time source not signed with P-256.
