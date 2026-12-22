---
id: FR-115
title: "Classify policy-analysis output and write one result document per question set"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-114"
    type: depends_on
---

# FR-115: Classify policy-analysis output and write one result document per question set

## Description

Engineering Assurance SHALL classify one retained process result per question
and write one deterministic `authorization-policy-analysis-result/v1`
document for a non-empty question set.

## Inputs

- A versioned question set with ordered question ids, kinds, request
  environments, file inputs, and authored trace ids.
- The initiating FR-019 request and retained process evidence for each
  question, including stdout, stderr, exit code, timeout, and unavailable
  state.
- The exact Cedar CLI and cvc5 versions recorded in each request.

## Outputs

- One closed result document with `schema`, `cedar_version`, `cvc5_version`,
  and a non-empty `questions` array.
- A JSON Schema generated from the generic `AuthorizationPolicyAnalysisResult`
  TypeSpec model on `@agent-ix/semantic-core`. The generated schema is
  authoritative; the repository does not maintain hand-written schema JSON.

## Behavior

- Each question result SHALL contain `id`, `kind`,
  `request_env { principal_type, action, resource_type }`, `inputs`, `verdict`,
  `steps`, `traces` (requirement or acceptance-criterion ids), and optional
  `change_impact` classification. `steps` is a non-empty ordered array of
  child primitive results; every child contains `id`, `primitive`, `verdict`,
  `inputs`, `request_id`, nullable verbatim `counterexample`, and bounded
  `stdout_excerpt` and `stderr_excerpt`. `request_id` identifies its distinct
  retained FR-019 producer request and process evidence.
- An ordinary question has exactly one child step, with id
  `<question-id>:run`; its question-level `verdict` equals the child verdict.
  A `change_impact` question has the ordered child steps specified in FR-116.
  Its `change_impact` value is one of `unchanged`, `narrowed`, `widened`, or
  `widened_and_narrowed` only when all required primitive results establish
  that classification. Its question-level `verdict` is `holds` for
  `unchanged` and `narrowed`, `does_not_hold` for `widened` and
  `widened_and_narrowed`, or the exact non-holds failure category of the first
  child that prevents classification. A failed aggregate has no
  `change_impact` value.
- `inputs` contains repository-relative paths and, for change impact, the
  caller-supplied `from` and `to` revision strings. It contains no digest and
  no copied policy source.
- The external `schema` value is exactly
  `authorization-policy-analysis-result/v1`; the TypeSpec model and all field
  names remain generic. Cedar versions and execution identity remain evidence
  values, not part of the type name.
- The closed verdict vocabulary is exactly `holds`, `does_not_hold`,
  `analysis_failed`, `unrecognized_output`, `unavailable`, and `timed_out`.
- For each child step, `holds` requires exit 0 and exactly one matching
  `✓ <property>: VERIFIED` line. `does_not_hold` requires exit 0 and exactly
  one matching `✗ <property>: DOES NOT HOLD` line; Cedar counterexample text
  is retained verbatim when emitted.
- A non-zero analysis exit, parser/type-check error, or solver operation
  failure is `analysis_failed`. A missing Cedar executable,
  missing cvc5 diagnostic, or a Cedar executable that rejects the required
  `--cvc5-path` option is
  `unavailable`. An FR-019 timeout is `timed_out`.
- Exit 0 with no verdict line, multiple verdict lines, a malformed line, or a
  line for a different primitive is `unrecognized_output`, never pass.
- The result preserves question-set order and deterministic JSON field order.
  It does not copy complete Cedar stdout or counterexample bytes into Quoin
  evidence entries; the result file is the retained source and consumers use
  the initiating request for source paths.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-115-AC-1 | The generated TypeSpec schema accepts every declared question and child-step field and refuses missing required fields, unknown properties, unknown kinds/verdicts, missing or duplicate step ids, and an empty question or step array. | Test |
| FR-115-AC-2 | The measured disjoint fixture classifies `VERIFIED`/exit 0 as `holds`; the overlapping fixture classifies `DOES NOT HOLD`/exit 0 as `does_not_hold` and retains the counterexample. | Test |
| FR-115-AC-3 | Exit 0 with absent, duplicate, malformed, or primitive-mismatched verdict lines classifies as `unrecognized_output`, never `holds`. | Test |
| FR-115-AC-4 | Analysis failure, unavailable tools, and timeout each map to the exact closed verdict; no non-holds verdict becomes a passing result. | Test |
| FR-115-AC-5 | Serializing identical question-set inputs and exact process evidence twice yields byte-identical result documents with stable question order. | Test |
| FR-115-AC-6 | An ordinary question contains one `:run` child step whose verdict equals the question verdict; its `request_id` identifies the retained FR-019 producer request record. | Test |
| FR-115-AC-7 | A change-impact question contains the exact ordered child steps run by FR-116, retains each step's distinct FR-019 request id and evidence, and has only the aggregate `change_impact` classification and verdict. | Test |
| FR-115-AC-8 | Inspection finds no policy text, digest, or invented source path in the result; source attribution uses the initiating request, and the generated schema comes from TypeSpec. | Inspection |

## Dependencies

- **Upstream**: [FR-114](./FR-114-cedar-symbolic-analysis-producer.md).
- **Downstream**: Quoin's `cedar-analysis` adapter consumes this result.
