---
id: FR-097
title: "Grade verified signatures by algorithm under the receiver's verifier policy"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grade_machine"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grade"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_verifier_policy"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_approval_kind"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grading"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-040"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-043"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-080"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-090"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-095"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-098"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ADR-003"
    type: "references"
---

# FR-097: Grade verified signatures by algorithm under the receiver's verifier policy

## Description

A signature that git, `ssh-keygen` or `gitsign` accepts can still be too weak
for what it approves. Engineering Assurance SHALL grade every signature that
FR-036 or FR-040 classifies `signed_valid` with a mapped signer, using the
policy file that sits beside the caller's allowed-signers file. When the
signatures fall short of the rule that applies, EA SHALL report a named status
in place of `signed_valid`. EA bases that status on the key type each
verifying run reports, checked against the enrollment and the policy file. Nothing in the
signed object chooses the policy, the rule or the instant it is judged at.

EA keeps no record of earlier grades. Each run grades the signatures it
verifies under the policy it captured for that run, so the same tag can pass
one run and fail a later one whose policy is stricter. The one time input is
the evaluation instant, which decides only whether a post-quantum requirement
with a cut-over applies yet.

An SSH signature gives EA no time it can trust, so EA grades it at the
verifying host's clock. A gitsign approval's evaluation instant is the
transparency-log time that FR-041 verifies for it. That time is P-256 evidence:
the log key that signs it, the certificate transparency key and the
per-signature key are all ECDSA P-256. Whoever can break P-256 can make a log
entry with an earlier time, so a gitsign approval that a cut-over lets through
because of its log time loses that protection in a P-256 break. Engineering
Assurance stores no log checkpoint and has no other evidence of when an entry
was made. A receiver that wants approvals to survive a P-256 break requires
post-quantum with no cut-over, which a gitsign approval meets only with the
second signature of FR-098 by an enrolled companion.

The policy and the enrollment are optional files beside the allowed-signers
source. Whoever can change that trust source can delete them, and later runs
then grade under the built-in policy with no enrolled companions. That person
can already add a signing key, so this is no new power.

Rule: a caller of any command that grades SHALL give, as its allowed-signers
source, a `<rev>:<path>` whose revision it has reviewed, or a file it holds
outside the repository being verified. It SHALL NOT give a revision of the
branch or change it is verifying, because the author of that change could then
remove the policy and the enrollment it is graded under.

The one exception is the `release` command, which verifies the tag it just made
against the allowed-signers file of its own worktree. Its clean-tree check does
not list ignored files, so an ignored policy or enrollment file beside that
file can be read although no commit holds it. This cannot make a refused
signature pass the built-in policy: that policy is the floor, and a valid policy
or enrollment file only adds refusals to it.

The per-signature key of a gitsign signature is P-256 whatever its certificate
chain uses, so every gitsign signature has tier `classical_256`. These
algorithms are fixed by the public Sigstore service and gitsign, and
Engineering Assurance cannot select others.

Out of scope: grading receipts, workflow attestations and other Sigstore
statements (FR-064, FR-068, FR-078, FR-081), presence or gesture evidence
(FR-084, FR-086), and producing the enrollment or the policy file.

## Inputs

- The verifier policy file `<allowed-signers-path>.verifier-policy.json`, as the
  [VerifierPolicy](../objects/verifier-policy.md) object defines, beside the
  caller's allowed-signers source. For a `<rev>:<path>` source it is the blob
  `<rev>:<path>.verifier-policy.json` read at the same resolved commit; for an
  absolute path it is the adjacent file.
- The enrollment of FR-095, version 2, from the same snapshot.
- The approval kind ([ApprovalKind](../objects/approval-kind.md)), fixed by the
  command: `change_approval` for `approval-verify` and `approval-trail`,
  `release` for the approval result `release-verify` runs, `proof_checkpoint`
  for `proof-checkpoint-verify` and `risk_rating` for `rating-acceptance`. A
  `signature-verify` request may carry the optional member `approval_kind`
  with one of those values; without it the signature is graded with no kind.
  `rating-acceptance` sends `approval_kind` `risk_rating`. `offline-verify`
  grades as [FR-114](./FR-114-portable-offline-verifier.md) states.
- The evaluation instant: the command's one host-clock sample, the instant its
  `generated_at` reports, except that `approval-verify` (also when the trail or
  `release-verify` runs it) uses `integratedTime` of a gitsign tag whose log
  entry FR-041 verifies. A command that grades in a child process uses the
  child's sample: `rating-acceptance` runs one `signature-verify` child for each
  rating, each child samples its own clock, and the ratings of one run can
  therefore fall on both sides of a cut-over.

## Outputs

- The verdict `status` of FR-036 gains the values of
  [SignatureGrade](../objects/signature-grade.md): `second_signature_bad`,
  `key_type_mismatch`, `role_mismatch`, `second_signature_missing`,
  `weak_algorithm`, `below_policy` and `post_quantum_missing`, and the
  `unverifiable` reason `key_type_unobserved`. A second-signature check that
  cannot complete gives `unverifiable` with the FR-036 reason it reached.
- A verdict with a SignatureGrade status keeps `signer`, `certificate`,
  `key_fingerprint`, `verified_commit_id` and `signed_off_meaning` as the
  `signed_valid` verdict would have carried them, and carries no `gesture` and no
  `authenticator`.
- An `unverifiable` verdict that grading reached carries no `signer` and no
  `authenticator`. It keeps `gesture` when its reason is `key_type_unobserved`
  (FR-084, FR-095).
- Every verdict that grading reached carries the member `grading`, the
  [SignatureGrading](../objects/signature-grading.md) object. Other verdicts
  carry none.
- These additions do not change the `engineering-assurance.signature-verify-result/v1`
  protocol value. Approval, trail, release, checkpoint and rating results carry
  the new statuses as the Consumers table states.

## Behavior

- The command SHALL capture the policy file with the allowed-signers bytes and
  the enrollment as one snapshot, under the capture rules of FR-095, before any
  signature verification.
- The command SHALL apply the built-in policy only when the policy file or
  blob is genuinely absent.
- The command SHALL refuse a policy that is present but unreadable, not a
  regular file or blob, over the shared policy size bound, malformed or in
  breach of a VerifierPolicy rule, before starting any verifier, with the
  machine error `signature_verify_allowed_signers_invalid`,
  `approval_verify_allowed_signers_invalid`,
  `approval_trail_allowed_signers_invalid`,
  `release_verify_allowed_signers_invalid`,
  `proof_checkpoint_verify_allowed_signers_invalid` or
  `rating_acceptance_allowed_signers_invalid` for its command.
- A symlink or a directory at the policy path of a committed source SHALL be
  refused as above and SHALL NOT count as an absent policy.
- `attestation-verify` and the release attestation workflow SHALL give
  `release-verify` the committed source `<base_commit>:<allowed_signers_path>`
  (FR-067), so that the policy and the enrollment are captured with the
  allowed-signers bytes.
- Every command that grades an annotated tag SHALL run the second-signature
  check of FR-098.
- Under every rule, the command SHALL give a second signature whose tier is
  above the tag signature's to the strength judgment only when its key is the
  companion the enrollment records for the mapped principal. Without that
  entry the set is judged without the second signature. The tag or commit
  signature is not affected. A key that the allowed-signers file lists through
  a principal pattern or a shared line therefore gives no principal more
  strength.
- The command SHALL give the strength judgment every second signature whose
  key type the rule does not accept, so that it yields `weak_algorithm`.
- The command SHALL choose the rule in force as the kind rule for the approval
  kind when the policy has one, and the default rule otherwise.
- The command SHALL grade by the [grade machine](../objects/signature-grade-machine.md)
  every signature FR-036 or FR-040 classifies `signed_valid` with a mapped
  signer, and SHALL report the status of the state it reaches.
- The command SHALL NOT grade a verdict other than `signed_valid` with a mapped
  signer.
- The command SHALL read the verified key type and the fingerprint of an SSH tag
  signature from the one success record of FR-095, and of an SSH commit
  signature from the one complete success record in git's `%GG` output whose
  principal is the mapped principal and whose fingerprint equals `%GF`.
- The verified key type of an SSH signature SHALL be the one that
  principal-bound success record names. It comes from the verification against
  the trusted allowed-signers entries; no separate signature check supplies it.
- The command SHALL report `unverifiable` with reason `key_type_unobserved`
  when an SSH primary yields no such record or more than one.
- The command SHALL take a gitsign signature's tier as `classical_256`.
- The command SHALL NOT raise a gitsign signature's tier for its certificate
  authority, its log or any other input.
- The command SHALL compare a signature's verified key type, role and mapped
  principal with the enrollment entry for its fingerprint.
- The command SHALL NOT compare a declared class.
- The command SHALL validate each rule with the shared rule checks of its
  signature dependency and then refuse `mldsa87_p384` itself.
- The command SHALL convert the policy's cut-over and the evaluation instant to
  Unix seconds and pass them to the shared cut-over step of the validated rule
  in force.
- The command SHALL decide `weak_algorithm`, `below_policy`,
  `post_quantum_missing` and the set tier only through the shared strength
  judgment, giving each valid SSH signature as its verified key type and a
  gitsign signature as the fixed tier `classical_256`.
- The command SHALL use one grading function for every command.
- The grading function SHALL take the observations, the rule, the cut-over and
  the evaluation instant as explicit inputs.
- The grading function SHALL NOT read a clock.
- When a requirement was deferred, the command SHALL report
  `post_quantum_deferred` true and `status_after_cut_over`.
- The command SHALL NOT read a tagger date, commit date, `generated_at` of an
  earlier run, or any value in the signed object as the evaluation instant.
- When a gitsign tag's signature is `signed_valid` with a mapped signer,
  `approval-verify` SHALL verify its log entry as FR-041 defines and then grade it.
- `approval-verify` SHALL report the trusted-time members only on an `approved`
  result.
- The command SHALL embed a signature verdict in an approval, trail, release,
  checkpoint or rating result graded under that command's approval kind.
- Each consumer SHALL handle each new status as the Consumers table states.
- Each consumer SHALL treat a signature status it does not recognize as refusing.

## Consumers

One row per consumer for each new status. No new status approves, releases,
verifies or accepts anything, and none counts as `unsigned` or `signed_bad`.

| Status | Consumer | Result |
| --- | --- | --- |
| second_signature_bad | signature verify | `status` `second_signature_bad`, `grading.second_signature` `bad`, exit 0 |
| second_signature_bad | approval verify | `status` `second_signature_bad`; `signature` carries it; no `approver`, `meaning`, `signature_kind` or time members |
| second_signature_bad | approval trail | entry listed with `status` `second_signature_bad`; nothing approved; `complete` unchanged |
| second_signature_bad | release verify | `not_released`; `reasons` holds the FR-041 status `second_signature_bad`; no `release` member |
| second_signature_bad | proof checkpoint | `status` `second_signature_bad`; no accepted signer; never `verified` |
| second_signature_bad | feature risk rating | not reached: a commit has no second signature; a verdict carrying it gives `not_accepted` with reason `second_signature_bad` |
| key_type_mismatch | signature verify | `status` `key_type_mismatch`, the verified and enrolled key types in `grading.signatures`, exit 0 |
| key_type_mismatch | approval verify | `status` `key_type_mismatch`; `signature` carries it; no approval members |
| key_type_mismatch | approval trail | entry listed with `status` `key_type_mismatch`; nothing approved; `complete` unchanged |
| key_type_mismatch | release verify | `not_released`; `reasons` holds `key_type_mismatch`; no `release` member |
| key_type_mismatch | proof checkpoint | `status` `key_type_mismatch`; no accepted signer; never `verified` |
| key_type_mismatch | feature risk rating | `not_accepted` with reason `key_type_mismatch` |
| role_mismatch | signature verify | `status` `role_mismatch`, the observed role and the enrolled role in `grading.signatures`, exit 0 |
| role_mismatch | approval verify | `status` `role_mismatch`; `signature` carries it; no approval members |
| role_mismatch | approval trail | entry listed with `status` `role_mismatch`; nothing approved; `complete` unchanged |
| role_mismatch | release verify | `not_released`; `reasons` holds `role_mismatch`; no `release` member |
| role_mismatch | proof checkpoint | `status` `role_mismatch`; no accepted signer; never `verified` |
| role_mismatch | feature risk rating | `not_accepted` with reason `role_mismatch` |
| second_signature_missing | signature verify | `status` `second_signature_missing`, `grading.second_signature` `absent`, exit 0 |
| second_signature_missing | approval verify | `status` `second_signature_missing`; `signature` carries it; no approval members |
| second_signature_missing | approval trail | entry listed with `status` `second_signature_missing`; nothing approved; `complete` unchanged |
| second_signature_missing | release verify | `not_released`; `reasons` holds `second_signature_missing`; no `release` member |
| second_signature_missing | proof checkpoint | `status` `second_signature_missing`; no accepted signer; never `verified` |
| second_signature_missing | feature risk rating | not reached: a commit is never graded for a missing second signature; a verdict carrying it gives `not_accepted` with reason `second_signature_missing` |
| weak_algorithm | signature verify | `status` `weak_algorithm`, the key type with `type_accepted` false in `grading.signatures`, exit 0 |
| weak_algorithm | approval verify | `status` `weak_algorithm`; `signature` carries it; no approval members |
| weak_algorithm | approval trail | entry listed with `status` `weak_algorithm`; nothing approved; `complete` unchanged |
| weak_algorithm | release verify | `not_released`; `reasons` holds `weak_algorithm`; no `release` member |
| weak_algorithm | proof checkpoint | `status` `weak_algorithm`; no accepted signer; never `verified` |
| weak_algorithm | feature risk rating | `not_accepted` with reason `weak_algorithm` |
| below_policy | signature verify | `status` `below_policy`, the set's `tier` and the rule in `grading`, exit 0 |
| below_policy | approval verify | `status` `below_policy`; `signature` carries it; no approval members |
| below_policy | approval trail | entry listed with `status` `below_policy`; nothing approved; `complete` unchanged |
| below_policy | release verify | `not_released`; `reasons` holds `below_policy`; no `release` member |
| below_policy | proof checkpoint | `status` `below_policy`; no accepted signer; never `verified` |
| below_policy | feature risk rating | `not_accepted` with reason `below_policy` |
| post_quantum_missing | signature verify | `status` `post_quantum_missing`, `post_quantum_deferred` false, exit 0 |
| post_quantum_missing | approval verify | `status` `post_quantum_missing`; `signature` carries it; no approval members |
| post_quantum_missing | approval trail | entry listed with `status` `post_quantum_missing`; nothing approved; `complete` unchanged |
| post_quantum_missing | release verify | `not_released`; `reasons` holds `post_quantum_missing`; no `release` member |
| post_quantum_missing | proof checkpoint | `status` `post_quantum_missing`; no accepted signer; never `verified` |
| post_quantum_missing | feature risk rating | `not_accepted` with reason `post_quantum_missing` |

The `unverifiable` reason `key_type_unobserved`, and every reason a
second-signature check reaches, reach every consumer as the existing
`unverifiable` status does. A `signed_valid` verdict whose grading
deferred the post-quantum requirement is accepted as `signed_valid` by every
consumer, and its `status_after_cut_over` is reported but decides nothing.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-097-CON-1 | A verdict SHALL NOT be `signed_valid` unless the grade machine reached `signed_valid` under the rule in force. | Safety | Test |
| FR-097-CON-2 | Setting a cut-over SHALL NOT give a status that accepts a set the same policy without `require_post_quantum` refuses. | Safety | Test |
| FR-097-CON-3 | Engineering Assurance code SHALL take from the default-features-off baseline of its signature dependency, without restating them: the KeyType names, the tier table, the validated rule type with its checks, the cut-over step on a validated rule, the strength judgment (weak type, below minimum, post-quantum missing and set tier, with a fixed-tier input for gitsign) and the policy size bound. Only the `mldsa87_p384` refusal, the kinds, the file format and the grade machine's identity steps are EA's own. | Architecture | Inspection |
| FR-097-CON-4 | Grading SHALL add no signature, key or certificate parser and no cryptography; key types come only from the verifying program's success record. | Architecture | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-097-AC-1 | With no policy file, an SSH tag signed by an `ed25519` key and a commit signed by an `ed25519` or `ed25519_sk` key each yield `signed_valid` with `grading.rule` `built_in_default`, `policy_source` `built_in` and `tier` `classical_256`; a valid policy file gives `policy_source` `file` and `policy_sha256` equal to an independent SHA-256 of its bytes. | Test |
| FR-097-AC-2 | A policy file that has an unknown or duplicate member, a wrong protocol, an empty or repeated accepted list, `rsa`, `dsa` or `mldsa87_p384` in a list, minimum tier `post_quantum_dual`, no accepted type at or above the minimum, `require_post_quantum` without `mldsa44_ed25519`, two kind rules for one kind, an unknown kind, a malformed cut-over, a cut-over with no post-quantum rule, more than 65536 bytes, or that is a directory or committed symlink, yields the command's `allowed_signers_invalid` error named in the Behavior, for each of the six commands, and starts no verifier. | Test |
| FR-097-AC-3 | A `<rev>:<path>` source reads the policy blob at the commit it resolved once; editing the worktree file or moving the branch afterwards changes neither the grade nor `policy_sha256`. | Test |
| FR-097-AC-4 | With a policy whose `release` kind rule requires post-quantum and whose default rule does not, one tag signed by an `ed25519` or `ed25519_sk` key yields `approved` from `approval-verify` with `grading.rule` `configured_default` and `post_quantum_missing` from `release-verify`'s approval with `grading.rule` `release`; the `release` result takes nothing from the default rule. | Test |
| FR-097-AC-5 | A tag signed by a key whose enrollment entry records the verified key type yields `signed_valid`; the same key enrolled with another key type yields `key_type_mismatch`, never `signed_untrusted` or `signed_bad`. | Test |
| FR-097-AC-6 | A tag signed by a key enrolled as `companion` yields `role_mismatch`; so does a second signature made by the principal's `primary` key on a tag that another listed key signed (the tag signer's own key is `second_signature_bad`, FR-098-AC-5). A key whose entry names another principal than the mapped one yields `role_mismatch`, and so does a second signature by a key the allowed-signers file lists for the principal when the principal's enrolled companion is a different key. | Test |
| FR-097-AC-7 | An `ecdsa` signature under a rule whose accepted list omits `ecdsa` yields `weak_algorithm`, not `signed_untrusted` or `signed_bad`, and `type_accepted` false. | Test |
| FR-097-AC-8 | Under minimum tier `classical_384`, a tag signed by an `ed25519` or `ed25519_sk` key alone yields `below_policy`, and the same tag with a valid `mldsa44_ed25519` second signature by the principal's enrolled companion yields `signed_valid` with `tier` `post_quantum_dual`. | Test |
| FR-097-AC-9 | With `require_post_quantum` true in the rule that applies and a cut-over in the policy, a set with no post-quantum signature graded at an instant before the cut-over yields `signed_valid` with `post_quantum_deferred` true and `status_after_cut_over` `post_quantum_missing`; at the cut-over and after it yields `post_quantum_missing`; with no cut-over it yields `post_quantum_missing`. | Test |
| FR-097-AC-10 | Before the cut-over, a key type outside the accepted list still yields `weak_algorithm` and a set below the minimum tier still yields `below_policy`: a cut-over defers only the post-quantum requirement. | Test |
| FR-097-AC-11 | The grading function, given the same observations, rule, cut-over and instant, returns the same status on every call and never consults a clock; an SSH tag whose tagger date is before the cut-over and a tag whose date is after it get the same status at one evaluation instant. | Test |
| FR-097-AC-12 | A gitsign tag yields `tier` `classical_256` and no `key_type`; under minimum tier `classical_384` it yields `below_policy`; an accepted list that holds only `mldsa44_ed25519` does not make it `weak_algorithm`. | Test |
| FR-097-AC-13 | Against a genuine gitsign tag with a verified log entry and a policy whose cut-over is after its `integratedTime`, `approval-verify` yields `approved` with `evaluated_at` equal to `trusted_at`, `evaluated_at_source` `transparency_log` and `post_quantum_deferred` true; with the cut-over before that time it yields `post_quantum_missing`; a tag whose entry does not verify is graded at the host clock. A missing live tag or service is recorded as not executed. | Test (live, ignored by default) |
| FR-097-AC-14 | An SSH primary whose verification yields no success record, or two, yields `unverifiable` with reason `key_type_unobserved` and never `signed_valid`. | Test |
| FR-097-AC-15 | `signed_untrusted`, `signed_bad`, `unsigned`, `unverifiable` and a `signed_valid` gitsign verdict with signer `unmapped` carry no `grading` member and keep their status under every policy. | Test |
| FR-097-AC-16 | For each SignatureGrade value, `signature-verify`, `approval-verify`, `approval-trail`, `release-verify`, `proof-checkpoint-verify` and `rating-acceptance` give the result its Consumers row states, and none approves, releases, verifies or accepts. | Test |
| FR-097-AC-17 | A `signature-verify` request with `approval_kind` `risk_rating` is graded under that kind rule; an unknown `approval_kind` yields `signature_verify_request_invalid`; `rating-acceptance` sends `risk_rating`. | Test |
| FR-097-AC-18 | The signature verification how-to states that Rekor time is P-256 evidence that does not survive a P-256 break, that gitsign approvals grade `classical_256`, how a cut-over defers only the post-quantum requirement, and that whoever can change the trust source can delete the policy and enrollment, so the trust source must be a reviewed revision and never the change under review. | Inspection |
| FR-097-AC-19 | With no policy file, a tag and a commit signed by a fictional `rsa` key that the allowed-signers file names yield `weak_algorithm`, so an approval that passed before grading existed no longer passes. | Test |
| FR-097-AC-21 | A valid second signature above the tag signature's tier, by a key the enrollment does not record as the principal's companion, raises nothing: under a `classical_384` minimum without `require_post_quantum` an `ecdsa384_sk` or `mldsa44_ed25519` one yields `below_policy` with `tier` `classical_256`; under `require_post_quantum`, with or without a cut-over, the `mldsa44_ed25519` one yields `post_quantum_missing` (or `below_policy` under a `classical_384` minimum), or `signed_valid` with `post_quantum_deferred` true and that status after the cut-over; the enrolled companion's yields `signed_valid`; one of a key type the rule does not accept yields `weak_algorithm`. | Test |

## Dependencies

- **Upstream**: [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md) and
  [FR-040](./FR-040-gitsign-sigstore-keyless-commit-and-tag-verification.md)
  classify signatures; [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md)
  maps signers; [FR-095](./FR-095-declared-authenticator-enrollment.md) captures the
  snapshot and the enrollment; [FR-098](./FR-098-second-signature-in-the-tag-message.md)
  supplies the second signature; [ADR-003](../assets/adr/0003-algorithm-grading-and-second-signature.md)
  records the decisions.
- **Downstream**: [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md),
  [FR-043](./FR-043-approval-trail-of-a-change-assurance-record.md),
  [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-080](./FR-080-signed-proof-integrity-statement-verification.md) and
  [FR-090](./FR-090-human-acceptance-status-gates-risk-rating-verification.md).
