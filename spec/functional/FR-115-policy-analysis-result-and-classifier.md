---
id: FR-115
title: "Classify policy-analysis output and write one result document per question set"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-117"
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
- The exact Cedar CLI release recorded in each FR-019 producer and the cvc5
  release selected by the orchestration caller for this operation.

## Outputs

- One closed result document with `schema`, `cedar_version`, `analysis_feature`,
  `cvc5_version`, and a non-empty `questions` array.
- A JSON Schema generated from the generic `AuthorizationPolicyAnalysisResult`
  TypeSpec model. This repository defines that model and the shared
  `AuthorizationPolicyQuestionSet` model in `typespec/`, built with
  `@agent-ix/semantic-core`; semantic-core itself does not hold them. The
  generated schemas are authoritative, no hand-written schema JSON is
  maintained, and Quoin consumes the models from this repository.

## Behavior

- Each question result SHALL contain `id`, `kind`,
  `request_env { principal_type, action, resource_type }`, `inputs`, `verdict`,
  `steps`, and `traces` (requirement or acceptance-criterion ids), with an
  optional `change_impact` classification. Only a `change_impact` question may
  contain `trace_binding`; other kinds reject that property. `steps` is a
  non-empty ordered array of
  child primitive results; every child contains `id`, `primitive`, `verdict`,
  `inputs`, `exit_code` when FR-019 has a completed observation, nullable verbatim
  `counterexample`, and bounded `stdout_excerpt` and `stderr_excerpt`. An
  excerpt is the first 4096 bytes of the stream, cut at a UTF-8 boundary. When
  an FR-117 version check or guard decides the verdict and the primitive does
  not run, the child has no `exit_code`, an empty `stdout_excerpt`, and the
  diagnostic of that run as `stderr_excerpt`: its stderr, or its stdout when
  stderr is empty.
  The child `id` is the stable caller step id held by the current-operation
  orchestrator beside the returned process observation. It is not an FR-019
  request or executor field and is unique within the document.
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
- Before serialization, the producer verifies this cross-field coherence: an
  ordinary aggregate verdict equals its single child verdict; a change-impact
  verdict and classification agree with the ordered equivalent and directional
  child verdicts; and every child `id` and primitive has the kind-specific
  shape from FR-117/FR-116. A contradiction is `analysis_failed`, with no
  change-impact classification, and cannot be serialized as a passing result.
- Before serialization and when it reads a document, the runner refuses a child
  whose own evidence does not show its verdict. A `holds` child has `exit_code`
  0, an empty `stderr_excerpt`, no counterexample, and a `stdout_excerpt` that is
  exactly the `VERIFIED` line of its primitive. A `does_not_hold` child has
  `exit_code` 0, an empty `stderr_excerpt`, a counterexample with the envelope
  given below, and a `stdout_excerpt` that is the excerpt of the failing line of
  its primitive, the marker line and that counterexample. No other child has a
  counterexample.
- The closed question-level `inputs` object is a kind-specific union:
  `never_permits` has `policy_path`, `schema_path`, `policies2_path`;
  `action_closed` has `policy_path`, `schema_path`; and `change_impact` has
  `source_policy_path`, `source_schema_path`, `from_policy_path`,
  `to_policy_path`, `schema_path`, `from`, and `to`. Each child step's closed
  `inputs` is also a union: `never_permits` and change-impact children have
  `policies1_path`, `policies2_path`, `schema_path`; `action_closed` has only
  `policies_path`, `schema_path`. Paths are normalized root-relative names
  from the validated protocol or the private comparison staging root; revision
  fields contain only caller-supplied expressions. No object contains a digest
  or copied policy source.
- `traces` on `never_permits` and `action_closed` questions are the authored
  trace ids from that exact question. A `change_impact` question receives trace
  ids only from the unique explicit top-level `change_impact_binding` whose
  complete request environment matches exactly. Without that binding, its
  `traces` are empty; trace ids from another question kind never transfer.
- A `change_impact` question has `trace_binding`, either `null` or the exact
  selected closed binding `{principal_type, action, resource_type, trace_ids}`.
  When non-null, its tuple equals the question's `request_env` and its sorted
  `trace_ids` equal the question's sorted `traces`; when null, `traces` is
  empty. Only a `change_impact_binding` can populate this field. Ordinary
  question kinds have no `trace_binding` field. This retains source provenance
  for Quoin to validate from result bytes without rereading policy or object
  state.
- The external `schema` value is exactly
  `authorization-policy-analysis-result/v1`; the TypeSpec model and all field
  names remain generic. Cedar versions and execution identity remain evidence
  values, not part of the type name.
- `cedar_version` is the exact semver release string; `analysis_feature` is
  exactly `analyze`; `cvc5_version` is caller-owned solver provenance. For the
  measured profile these values are `4.14.1`, `analyze`, and `1.3.1`.
- The closed verdict vocabulary is exactly `holds`, `does_not_hold`,
  `analysis_failed`, `unrecognized_output`, `unavailable`, and `timed_out`.
- The property labels are exact and primitive-specific: `disjoint` accepts
  only `Policy sets are disjoint`; `equivalent` accepts only
  `Policy sets are equivalent`; `implies` accepts only
  `Policy set 1 implies policy set 2`; and `always-denies` accepts only
  `Policy set always denies`. A `holds` child requires exit 0, empty
  stderr, and exactly one `✓ <label>: VERIFIED` line with no other stdout
  content except its final LF. A `does_not_hold` child requires exit 0, empty
  stderr, exactly one `✗ <label>: DOES NOT HOLD` line, then the literal
  `  Counterexample found:\n` marker, followed by the measured Cedar 4.14.1
  envelope: one `principal: <EntityUID>, action: <EntityUID>, resource:
  <EntityUID>` line, one single-line Cedar context display beginning `context: `,
  then the exact line `entities: [` and an opaque, non-empty solver-witness
  body terminated by a standalone `]` line. The standalone closer plus its LF
  is the final stdout content; any byte after it or before the marker outside
  the exact verdict/marker framing is `unrecognized_output`. The body is
  retained verbatim and may contain Cedar's multiline attributed-entity display
  (including nested braces, attribute lines and trailing commas). The classifier
  does not parse or normalize body bytes and makes no claim to detect arbitrary
  corruption confined to that opaque body; it validates only the surrounding
  envelope and final structural boundary. FR-019 retains exact stdout; this
  result retains the exact bounded block.

  The required attributed-entity fixture is the exact measured stdout below.
  Its Cedar schema declares `ClinicApp::User.approved: Bool`; both policy sets
  permit the view action only when `principal.approved == true`. It verifies
  the framing and preserves the multiline body as one witness:

  ```text
  ✗ Policy sets are disjoint: DOES NOT HOLD
    Counterexample found:
  principal: ClinicApp::User::"", action: ClinicApp::Action::"view", resource: ClinicApp::Document::""
  context: {}
  entities: [
    ClinicApp::User::"" {
      approved: true,
    },
    ClinicApp::Action::"view",
    ClinicApp::Document::"",
  ]
  ```
- Stdout is compared exactly, without normalization. In stderr only, the
  classifier removes ANSI control sequences, strips a leading Cedar
  terminal-wrap glyph `│` from continuation lines, and folds all ASCII
  whitespace to one space. It recognizes both
  measured diagnostics `first policy set contains <n> policy template(s),
  which will be ignored by analysis` and `second policy set contains <n>
  policy template(s), which will be ignored by analysis`; for the single-set
  `always-denies` request, Cedar prints `policy set contains <n> policy
  template(s), which will be ignored by analysis`. Any recognized template warning is `analysis_failed`, even if
  stdout says `VERIFIED` and exit is 0. The exact
  missing-cvc5 diagnostic and unsupported-`--cvc5-path` exit-2 diagnostic are
  `unavailable`. Any other non-empty stderr is `analysis_failed`, never pass.
  Exit 1 is `analysis_failed`; any other non-completed FR-019
  state maps to `timed_out`, `unavailable`, or `analysis_failed` by its exact
  state, and a completed unexpected exit is `analysis_failed`.
- Exit 0 with no verdict line, multiple verdict lines, a malformed line, any
  extra stdout, or a line for a different primitive is `unrecognized_output`,
  never pass. Template warnings take precedence as `analysis_failed`.
- A `holds` verdict covers only requests and entities that conform to the
  supplied schema. It says nothing about a service that does not validate its
  entities against that schema. [FR-112](./FR-112-cedar-policy-validation-producer.md)
  validation is the separate check that finds a policy which does not fit its
  schema, and it is not complete either.
- The result preserves question-set order and deterministic JSON field order.
  It does not copy complete Cedar stdout or counterexample bytes into Quoin
  evidence entries; the result file is the retained source and consumers use
  the initiating request for source paths.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-115-AC-1 | The generated TypeSpec schema accepts every declared question and child-step field and refuses missing required fields, unknown properties, unknown kinds/verdicts, and an empty question or step array. It does not claim to enforce uniqueness by an `id` property. | Test |
| FR-115-AC-2 | The measured disjoint fixture's exact stdout and exit 0 in the FR-019 observation classify as `holds`; the overlapping fixture's exact stdout, counterexample block, and exit 0 classify as `does_not_hold` in the result document. | Test |
| FR-115-AC-3 | Exit 0 with absent, duplicate, malformed, extra, or primitive-mismatched verdict lines classifies as `unrecognized_output`, never `holds`; a correct `VERIFIED` line for a different primitive does not pass. The measured overlapping fixture with a multiline attributed entity is accepted as `does_not_hold` with its body preserved byte-for-byte; missing/extra outer framing and any byte after the final closing `]` plus LF are rejected. The classifier makes no corruption claim about content within the opaque witness body. | Test |
| FR-115-AC-4 | Analysis failure, unavailable tools, and timeout each map to the exact closed verdict; no non-holds verdict becomes a passing result. | Test |
| FR-115-AC-5 | Serializing identical question-set inputs and exact FR-019 evidence twice yields byte-identical result documents with stable question order. | Test |
| FR-115-AC-6 | An ordinary question contains one `:run` child step whose verdict equals the question verdict; its `id` matches the stable id held by the current-operation orchestrator beside that FR-019 observation, and the id is absent from the FR-019 request/result fields. | Test |
| FR-115-AC-7 | A change-impact question contains the exact ordered child steps run by FR-116, retains each step's distinct caller-owned stable step id and FR-019 evidence, and has only the aggregate `change_impact` classification and verdict; it contains no FR-019 request id. | Test |
| FR-115-AC-8 | Inspection finds no policy text, digest, or invented source path in the result; source attribution uses the initiating request, and the generated schema comes from TypeSpec. | Inspection |
| FR-115-AC-9 | A real Cedar 4.14.1 template-only policy set emits the measured ignored-template warning on stderr plus a `VERIFIED` line and exit 0; the classifier returns `analysis_failed`, never `holds`. | Test |
| FR-115-AC-10 | A normal exit 2 with exact unsupported-option diagnostic is retained by the FR-019 completed observation and classifies as `unavailable`; an FR-019 `failed` state that happens to retain exit 0 and a `VERIFIED` line cannot classify as `holds`. | Test |
| FR-115-AC-11 | The question-set reader and Quoin result reader each check question/step id uniqueness by value before launch or evidence write, respectively; two objects with the same id and different verdicts are refused even though each object independently passes JSON Schema shape validation. | Test |
| FR-115-AC-12 | When an internally contradictory change-impact child sequence cannot establish a classification, the producer emits `analysis_failed` with no `change_impact` classification; it never serializes a passing aggregate that disagrees with its child results. | Test |
| FR-115-AC-13 | A full `action_closed` result validates with one child whose closed inputs contain only `policies_path` and `schema_path`; the `always-denies` invocation has one policy input and no invented `policies2_path`. | Test |
| FR-115-AC-14 | Real first-set and second-set template warnings, including wrapped stderr after whitespace normalization, yield `analysis_failed` even alongside `VERIFIED`; every other non-empty stderr also yields `analysis_failed`, never a passing result. | Test |
| FR-115-AC-15 | A change-impact result copies trace ids only from the unique exact-environment `change_impact_binding`; another environment's binding or a never-permits/action-closed question with the same environment cannot supply them. No matching binding yields empty traces. | Test |
| FR-115-AC-16 | A change-impact result carries its selected closed `trace_binding`; its tuple equals `request_env`, its sorted ids equal `traces`, and `null` requires empty `traces`. The result reader refuses a mismatched tuple or trace set without source-object access. | Test |
| FR-115-AC-17 | The result reader refuses a `holds` step whose exit code, stderr excerpt, counterexample or stdout excerpt is not that of the `VERIFIED` line of its own primitive, and a `does_not_hold` step whose evidence is not the failing line of its own primitive followed by its counterexample. It accepts a counterexample longer than the excerpt. | Test |

## Dependencies

- **Upstream**: [FR-117](./FR-117-cedar-symbolic-analysis-producer.md).
- **Downstream**: Quoin's `cedar-analysis` adapter consumes this result.
