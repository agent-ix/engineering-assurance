---
id: FR-116
title: "Compare an authorization policy at two git revisions using symbolic analysis"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-114"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-115"
    type: depends_on
  - target: "ix://agent-ix/spec-objects-security/FR-054"
    type: depends_on
---

# FR-116: Compare an authorization policy at two git revisions using symbolic analysis

## Description

Engineering Assurance SHALL compare one authorization policy at two
caller-supplied git revisions for each mapped request environment and report
whether access stayed unchanged, widened, narrowed, or changed in both
directions.

## Inputs

- One authorization-policy record with a policy path, schema path, and
  person-authored entity mappings.
- Caller-supplied `from` and `to` git revision expressions.
- The FR-114 Cedar CLI and cvc5 execution profile.

## Outputs

- One `change_impact` aggregate question for each unique mapped
  `(principal_type, action, resource_type)` environment. Each child primitive
  request has its own stable step id, result in FR-115 `steps`, and distinct
  FR-019 `request_id` for its process evidence.
- Per-environment classification `unchanged`, `widened`, `narrowed`, or
  `widened_and_narrowed`, with Cedar counterexamples for proven directional
  changes.
- One FR-115 result document containing the aggregate question verdict,
  `change_impact` classification, and ordered child results.

## Behavior

- The CLI accepts `--change-impact --policy-record <path> --from <revision>
  --to <revision>` and resolves revisions with `git rev-parse
  --end-of-options`.
- It reads policy bytes using `git show <revision>:<policy_file>`, stages
  `from` as `in/policies1.cedar`, `to` as `in/policies2.cedar`, and stages the
  `to` revision schema with its original `.cedarschema` or
  `.cedarschema.json` suffix.
- It checks schema blob equality between revisions before launching Cedar. A
  changed schema returns typed `schema_changed` refusal for the whole
  comparison, without storing a revision or digest.
- It forms environments as the sorted Cartesian product of the authored
  `cedar_entities.roles`, `actions`, and `resources` values. It infers no
  mapping from Cedar source, a spec title, or an untyped name.
- For each environment, the aggregate runs distinct FR-114 requests in this
  order: `equivalent` with id `<question-id>:equivalent`; if it holds, the
  aggregate is `unchanged` and no implication request runs. If it does not
  hold, it runs `implies(to,from)` with id `<question-id>:to-implies-from`;
  if that holds, the aggregate is `narrowed` and no reverse implication runs.
  Otherwise it runs `implies(from,to)` with id
  `<question-id>:from-implies-to`; a hold means `widened`, and a
  does-not-hold means `widened_and_narrowed`. Each request invokes exactly one
  Cedar primitive, with `--policies1` and `--policies2` ordered to match the
  named direction. The aggregate retains all child results and evidence.
- Any child result other than `holds` or `does_not_hold` stops that
  environment's aggregation and is propagated as its exact failure category;
  it is never treated as a false implication or collapsed to `unchanged`.
- An unresolved revision or absent/non-regular policy or schema input returns
  a typed refusal naming the revision and path before Cedar launches. The
  result includes revision strings only as question inputs; no repository file
  stores them or any policy/schema digest.
- Widening is a failing “no access widened” question and does not auto-accept a
  policy change. Unchanged and narrowed are passing results for that question.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-116-AC-1 | Two fixture commits with semantically equivalent policy sets classify every mapped environment as `unchanged`. | Test |
| FR-116-AC-2 | A `to` revision adding the billing grant produces `widened`; the FR-115 result has aggregate verdict `does_not_hold`, classification `widened`, and ordered `equivalent`, `to-implies-from`, and `from-implies-to` steps with distinct request ids and one primitive each. | Test |
| FR-116-AC-3 | A `to` revision removing the clinician grant produces aggregate verdict `holds` and classification `narrowed`; adding billing while removing clinician produces aggregate verdict `does_not_hold` and classification `widened_and_narrowed`, with examples in both directions. | Test |
| FR-116-AC-4 | A changed schema blob yields `schema_changed` and no producer invocation; an unresolved revision or absent policy/schema path yields a typed refusal naming revision and path. | Test |
| FR-116-AC-5 | Quoin records a widening as failure and an unchanged comparison as pass on the mapped trace ids; no change is auto-accepted. | Test |
| FR-116-AC-6 | Inspection finds no persisted revision id or digest in repository content; both revisions are only current-operation inputs. | Inspection |
| FR-116-AC-7 | If any child request returns a failure category, the FR-115 aggregate has that exact top-level verdict, no `change_impact` classification, and all previously completed child steps remain in order with their own request ids. | Test |

## Dependencies

- **Upstream**: [FR-114](./FR-114-cedar-symbolic-analysis-producer.md),
  [FR-115](./FR-115-policy-analysis-result-and-classifier.md), and
  spec-objects-security FR-054.
- **Downstream**: Quoin's `cedar-analysis` evidence adapter.
