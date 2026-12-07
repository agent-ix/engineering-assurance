---
id: ea_algorithm_rule
title: AlgorithmRule
type: value_object
object: value_object
---
# AlgorithmRule

The JSON shape in which EA's verifier policy file writes a rule. EA decodes it
into the validated rule type of its signature dependency, which owns the key
type names, the tiers and the checks that make a rule usable. EA adds one
refusal of its own: `mldsa87_p384`.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| accepted_key_types | String | 1..6 | |
| minimum_tier | String | 1..1 | |
| require_post_quantum | Boolean | 1..1 | |

## Field Rules

- `accepted_key_types`: distinct KeyType wire names from `ecdsa`, `ed25519`,
  `ecdsa_sk`, `ed25519_sk`, `ecdsa384_sk` and `mldsa44_ed25519`. The shared
  rule checks refuse `rsa` and `dsa`; EA refuses `mldsa87_p384` as well,
  because no OpenSSH that EA can run verifies it
- `minimum_tier`: `classical_256` or `classical_384`, with at least one listed
  type at or above it. EA can observe no `ecdsa384_sk` signature from any
  OpenSSH release, so in EA a `classical_384` minimum is satisfied by an
  `mldsa44_ed25519` signature in the set
- `require_post_quantum`: when true, `mldsa44_ed25519` is listed
