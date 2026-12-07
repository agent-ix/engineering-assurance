---
id: ea_verifier_policy
title: VerifierPolicy
type: value_object
object: value_object
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_kind_rule"
    type: "composes"
  - target: "ix://agent-ix/engineering-assurance/ea_algorithm_rule"
    type: "composes"
---
# VerifierPolicy

The receiver's algorithm policy for SSH and gitsign signatures, read from the
file `<allowed-signers-path>.verifier-policy.json` beside the caller's
allowed-signers source and captured in the same trust snapshot. It is a closed
JSON document of at most 64 KiB; an unknown or duplicate member, a wrong
protocol or a broken rule refuses before any signature verification. When the
file is genuinely absent, the built-in policy applies.

A rule has the three members of the shared algorithm rule: `accepted_key_types`
(OpenSSH key types by their wire names), `minimum_tier` and
`require_post_quantum`. The tier of each key type is the shared tier table; this
document never restates or changes it.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| protocol | String | 1..1 | |
| default_rule | AlgorithmRule | 1..1 | |
| kind_rules | KindRule | 0..4 | |
| cut_over | String | 0..1 | |

## Field Rules

- `protocol`: exactly `engineering-assurance.verifier-policy/v1`
- `default_rule`: the rule for a signature graded with no kind, or with a kind
  that has no kind rule
- `kind_rules`: at most one per approval kind
- `cut_over`: a UTC instant `YYYY-MM-DDTHH:MM:SSZ`, year 1970 to 9999. Before it,
  no rule's `require_post_quantum` is applied; every other part of every rule
  applies at once. Present only when some rule sets `require_post_quantum`
- Every rule: `accepted_key_types` is non-empty, holds no type twice and holds
  neither a rejected-tier type (`rsa`, `dsa`) nor `mldsa87_p384`, which no
  released OpenSSH verifies and which is therefore never admitted;
  `minimum_tier` is `classical_256` or `classical_384`; at least one accepted
  type has a tier at or above the minimum; `require_post_quantum` true needs
  `mldsa44_ed25519` in the accepted list
- Built-in policy: protocol as above; default rule accepting `ecdsa`,
  `ed25519`, `ecdsa_sk`, `ed25519_sk`, `ecdsa384_sk` and `mldsa44_ed25519`,
  minimum tier `classical_256`, `require_post_quantum` false; no kind rules; no
  cut-over

## Invariants

### CutOverNeedsAPostQuantumRule

```quire
present(self.cut_over) implies (self.default_rule.require_post_quantum or exists(self.kind_rules, r | r.rule.require_post_quantum))
```
