---
id: ea_algorithm_rule
title: AlgorithmRule
type: value_object
object: value_object
---
# AlgorithmRule

What one signature set must meet, as the verifier policy file spells it. The
members, the key-type names and the tiers are those of the shared algorithm
rule that Engineering Assurance takes from its signature dependency; this file
states only the wire members EA reads and the extra refusal EA applies.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| accepted_key_types | String | 1..8 | |
| minimum_tier | String | 1..1 | |
| require_post_quantum | Boolean | 1..1 | |

## Field Rules

- `accepted_key_types`: KeyType wire names, each once: `ecdsa`, `ed25519`,
  `ecdsa_sk`, `ed25519_sk`, `ecdsa384_sk`, `mldsa44_ed25519`. `rsa` and `dsa`
  (tier rejected) and `mldsa87_p384` (admitted by no released OpenSSH) refuse.
  At least one listed type has a tier at or above `minimum_tier`
- `minimum_tier`: `classical_256` or `classical_384`. No released OpenSSH makes
  an `ecdsa384_sk` key, so a `classical_384` minimum is met today only by a
  valid `mldsa44_ed25519` signature in the set
- `require_post_quantum`: true needs `mldsa44_ed25519` in `accepted_key_types`
