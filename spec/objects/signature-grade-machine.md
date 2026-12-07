---
id: ea_signature_grade_machine
title: SignatureGradeMachine
type: state_machine
object: state_machine
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_ssh_signature_verdict_machine"
    type: "transitions_to"
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grade"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_approval_kind"
    type: "references"
---
# SignatureGradeMachine

How a signature that FR-036 or FR-040 classified `signed_valid` with a mapped
signer reaches its graded status under FR-097. Every terminal state is one
verdict status; only `signed_valid` lets a consumer accept anything. The steps
run in the order of the transitions, so the first check that fails decides the
status and the later checks are not reported as the cause.

The set is the commit or tag signature, called the primary, together with the
second signature an annotated tag may carry in its message (FR-098). A commit
has no carrier, so its set is the primary alone.

A failed check of the second signature is not yet a verdict. It enters the
[signature verdict machine](./signature-verdict-machine.md) with the same
captured allowed-signers bytes: that machine's `signed_bad` gives
`second_signature_bad`, and each of its `unverifiable` states gives
`unverifiable` with that state's reason. One reading of the trusted entries
answers every failed check of one command, the primary's included.

Enrollment checks apply to a signature whose fingerprint has an entry in the
captured enrollment. A signature by a key with no entry is graded by its
observed key type alone. A gitsign primary has no SSH key, so neither the
enrollment checks nor the accepted key-type list apply to it; its tier is
always `classical_256`.

## Limits

- The evaluation instant only decides whether `require_post_quantum` applies.
  Accepted lists and minimum tiers apply whatever the instant.
- A log time used as the evaluation instant of a gitsign approval is signed by
  a P-256 key. Anyone able to break P-256 can make a log entry with an earlier
  time, so the deferral that time gives does not hold after such a break.
- With a deferred requirement, the status the same set would get with the
  requirement applied is reached by running `apply_rule` again with
  `PostQuantumRequiredNow` taken from the rule alone, and is reported beside
  the verdict; it never replaces it.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| primary_type_observed | Boolean | 1..1 | |
| carrier_present | Boolean | 1..1 | |
| carrier_well_formed | Boolean | 1..1 | |
| second_unchecked | Boolean | 1..1 | |
| second_valid | Boolean | 1..1 | |
| second_same_key | Boolean | 1..1 | |
| type_mismatch | Boolean | 1..1 | |
| role_mismatch | Boolean | 1..1 | |
| companion_enrolled | Boolean | 1..1 | |
| target_is_tag | Boolean | 1..1 | |
| weak_type_present | Boolean | 1..1 | |
| below_minimum | Boolean | 1..1 | |
| post_quantum_required_now | Boolean | 1..1 | |
| post_quantum_present | Boolean | 1..1 | |

## Field Rules

- `primary_type_observed`: an SSH primary yielded exactly one success record
  naming a recognized key type; always true for a gitsign primary
- `carrier_present`: the target is an annotated tag whose message holds a line
  whose trailer key is `Second-Signature`, compared ASCII case-insensitively;
  always false for a commit
- `carrier_well_formed`: the FR-098 format rules hold for the carrier
- `second_unchecked`: the second check, or the reading of trusted entries after
  it failed, could not complete or found an unread entry
- `second_valid`: the selected `ssh-keygen` accepted the second signature for
  the signer's principal and yielded one success record naming a recognized key
  type
- `second_same_key`: the second signature's fingerprint equals the primary's
- `type_mismatch`: some valid signature has an enrollment entry whose key type
  differs from the observed key type
- `role_mismatch`: the primary's enrollment entry has role `companion`, or the
  second signature's entry has role `primary`
- `companion_enrolled`: the enrollment has a `companion` entry for the signer's
  principal
- `weak_type_present`: some valid SSH signature's observed key type is not in
  the accepted list of the rule in force
- `below_minimum`: the highest tier among the valid signatures is below the
  rule's minimum tier
- `post_quantum_required_now`: the rule sets `require_post_quantum` and the
  policy has no cut-over or the evaluation instant is at or after it
- `post_quantum_present`: some valid signature has tier `post_quantum_dual`

## Invariants

### PrimaryTypeObserved

```quire
self.primary_type_observed
```

### PrimaryTypeUnobserved

```quire
not self.primary_type_observed
```

### NoCarrier

```quire
not self.carrier_present
```

### CarrierMalformed

```quire
self.carrier_present and not self.carrier_well_formed
```

### SecondSignatureUnchecked

```quire
self.carrier_present and self.carrier_well_formed and self.second_unchecked
```

### SecondSignatureFailed

```quire
self.carrier_present and self.carrier_well_formed and not self.second_unchecked and not self.second_valid
```

### SecondKeyIsPrimaryKey

```quire
self.carrier_present and self.carrier_well_formed and not self.second_unchecked and self.second_valid and self.second_same_key
```

### SecondSignatureVerified

```quire
self.carrier_present and self.carrier_well_formed and not self.second_unchecked and self.second_valid and not self.second_same_key
```

### TypeMismatch

```quire
self.type_mismatch
```

### RoleMismatch

```quire
not self.type_mismatch and self.role_mismatch
```

### EnrollmentConsistent

```quire
not self.type_mismatch and not self.role_mismatch
```

### CompanionUnsigned

```quire
self.companion_enrolled and self.target_is_tag and not self.carrier_present
```

### SetComplete

```quire
not (self.companion_enrolled and self.target_is_tag and not self.carrier_present)
```

### WeakType

```quire
self.weak_type_present
```

### BelowMinimum

```quire
not self.weak_type_present and self.below_minimum
```

### PostQuantumMissing

```quire
not self.weak_type_present and not self.below_minimum and self.post_quantum_required_now and not self.post_quantum_present
```

### RuleMet

```quire
not self.weak_type_present and not self.below_minimum and (not self.post_quantum_required_now or self.post_quantum_present)
```

## Operations

### observe_primary

### check_second_signature

### compare_enrollment

### check_completeness

### apply_rule

## States

| State | Description |
|---|---|
| graded_candidate | FR-036 or FR-040 classified the primary `signed_valid` with a mapped signer |
| primary_observed | The primary's key type and tier are known |
| second_settled | The tag carries no second signature, or its second signature verified by a different key |
| enrollment_matched | Every enrolled signature matches its entry's key type and role |
| set_complete | No enrolled companion is missing from a tag |
| unverifiable_key_type_unobserved | No single success record named the SSH primary's key type |
| unverifiable_second_signature | The second check or the reading after it could not complete, or found an unread entry; the reason is the verdict machine's |
| second_signature_bad | The second signature is malformed, rejected with every trusted entry read, or made by the primary's key |
| key_type_mismatch | An enrolled key signed with another key type than its entry records |
| role_mismatch | A key signed in a role other than the one its entry records |
| second_signature_missing | The principal has an enrolled companion and the tag carries no second signature |
| weak_algorithm | A valid SSH signature's key type is outside the accepted list |
| below_policy | The set's tier is below the minimum tier |
| post_quantum_missing | Post-quantum is required now and no valid signature has that tier |
| signed_valid | Every check passed |

## Transitions

| From | To | Trigger | Guard | Emits |
|---|---|---|---|---|
| graded_candidate | unverifiable_key_type_unobserved | observe_primary | PrimaryTypeUnobserved | |
| graded_candidate | primary_observed | observe_primary | PrimaryTypeObserved | |
| primary_observed | second_settled | check_second_signature | NoCarrier | |
| primary_observed | second_signature_bad | check_second_signature | CarrierMalformed | |
| primary_observed | unverifiable_second_signature | check_second_signature | SecondSignatureUnchecked | |
| primary_observed | second_signature_bad | check_second_signature | SecondSignatureFailed | |
| primary_observed | second_signature_bad | check_second_signature | SecondKeyIsPrimaryKey | |
| primary_observed | second_settled | check_second_signature | SecondSignatureVerified | |
| second_settled | key_type_mismatch | compare_enrollment | TypeMismatch | |
| second_settled | role_mismatch | compare_enrollment | RoleMismatch | |
| second_settled | enrollment_matched | compare_enrollment | EnrollmentConsistent | |
| enrollment_matched | second_signature_missing | check_completeness | CompanionUnsigned | |
| enrollment_matched | set_complete | check_completeness | SetComplete | |
| set_complete | weak_algorithm | apply_rule | WeakType | |
| set_complete | below_policy | apply_rule | BelowMinimum | |
| set_complete | post_quantum_missing | apply_rule | PostQuantumMissing | |
| set_complete | signed_valid | apply_rule | RuleMet | |
