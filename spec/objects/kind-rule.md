---
id: ea_kind_rule
title: KindRule
type: value_object
object: value_object
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_approval_kind"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_algorithm_rule"
    type: "composes"
---
# KindRule

One algorithm rule that replaces the default rule, whole, for one approval
kind. Nothing of the default rule is merged into it.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| kind | ApprovalKind | 1..1 | |
| rule | AlgorithmRule | 1..1 | |

## Field Rules

- `kind`: one of the ApprovalKind values; unique among the policy's kind rules
- `rule`: obeys the rule constraints of the VerifierPolicy
