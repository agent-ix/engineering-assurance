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

The file in which a repository states how strong the signatures EA accepts
must be: `<allowed-signers-path>.verifier-policy.json`, next to the
allowed-signers source the caller names, and captured with it in one trust
snapshot. EA reads it as closed JSON. The size bound is the shared policy bound
of the signature dependency (65536 bytes). An unknown or duplicate member, a
wrong protocol or a rule the checks refuse stops the command before any
signature verification. A file that is genuinely absent means the built-in
policy.

Absence is not an error, so whoever can change the trust source can remove
the policy, or the enrollment, and every later run grades under the built-in
policy. That is the same person who can already add a signing key to the
allowed-signers file, so it grants no new power. A receiver therefore points
the trust source at a revision it has reviewed, never at the branch whose
approval it is checking.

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
- `kind_rules`: at most one per approval kind; the member may be left out
- `cut_over`: a UTC instant `YYYY-MM-DDTHH:MM:SSZ`, year 1970 to 9999, which EA
  converts to Unix seconds for the shared cut-over step. It may only postpone
  `require_post_quantum`; every other part of every rule applies at once.
  Present only when some rule sets `require_post_quantum`. The member is left
  out or is a string, never `null`
- Every rule obeys the AlgorithmRule field rules
- Built-in policy: the shared built-in default rule of the signature
  dependency, used unchanged (all key types except `rsa` and `dsa`, minimum tier
  `classical_256`, post-quantum not required); no kind rules;
  no cut-over. Its `mldsa87_p384` entry never matters, because EA observes no
  signature of that type

## Invariants

### CutOverNeedsAPostQuantumRule

```filament
present(self.cut_over) implies (self.default_rule.require_post_quantum or exists(self.kind_rules, r | r.rule.require_post_quantum))
```
