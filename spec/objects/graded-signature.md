---
id: ea_graded_signature
title: GradedSignature
type: value_object
object: value_object
---
# GradedSignature

One signature of a graded set as EA reports it. EA fills the key type and
fingerprint from the success record the verifying run printed, and the
enrolled role and key type from the captured enrollment. Nothing in it is read
from the tag or commit itself.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| role | String | 1..1 | |
| signature_kind | String | 1..1 | |
| valid | Boolean | 1..1 | |
| key_type | String | 0..1 | |
| key_fingerprint | String | 0..1 | |
| tier | String | 0..1 | |
| type_accepted | Boolean | 0..1 | |
| enrolled_role | String | 0..1 | |
| enrolled_key_type | String | 0..1 | |
| enrolled_principal | String | 0..1 | |
| enrolled_companion_fingerprint | String | 0..1 | |

## Field Rules

- `role`: `primary` for the commit or tag signature, `second` for the second signature
- `signature_kind`: `ssh` or `gitsign`; a second signature is always `ssh`
- `valid`: the verifying program accepted the signature for the signer's principal
- `key_type`: the KeyType wire name read from the one success record of the
  verifying run; absent for gitsign and when no single record was found
- `key_fingerprint`: the canonical SHA256 fingerprint from that same record;
  absent for gitsign
- `tier`: of `key_type` by the shared tier table; `classical_256` for every
  gitsign signature; absent when the signature is not valid or its type was not
  observed
- `type_accepted`: whether `key_type` is in the accepted list of the rule in
  force; absent for gitsign, to which the accepted list does not apply
- `enrolled_role` and `enrolled_key_type`: the role and key type of the
  enrollment entry for `key_fingerprint`; absent when there is no enrollment or
  no entry for that fingerprint
- `enrolled_principal`: the principal of the enrollment entry for
  `key_fingerprint`; present with `enrolled_role`. A value other than the
  mapped principal gives `role_mismatch`
- `enrolled_companion_fingerprint`: on the `second` signature only, the
  fingerprint of the companion the enrollment records for the mapped
  principal; absent when it records none. A second signature whose
  `key_fingerprint` differs from it gives `role_mismatch`
