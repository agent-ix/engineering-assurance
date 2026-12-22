---
id: FR-114
title: "Run one Cedar symbolic-analysis primitive through the bounded producer executor"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-029"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-112"
    type: depends_on
  - target: "ix://agent-ix/spec-objects-security/FR-054"
    type: depends_on
---

# FR-114: Run one Cedar symbolic-analysis primitive through the bounded producer executor

## Description

Engineering Assurance SHALL define one producer-execution request shape for
one Cedar symbolic-analysis primitive. It invokes the real Cedar CLI with its
`analyze` feature and cvc5 through the existing bounded producer-execution
boundary. The producer retains process evidence and does not interpret a
policy verdict.

## Inputs

- One primitive question id, one of the kinds `never_permits`,
  `action_closed`, or `change_impact`, a request environment, policy inputs,
  and authored trace ids.
- An authorization-policy record and its repository-relative policy and schema
  files, resolved beneath the request capability root. `cedar_entities`, when
  present, is authored on the existing authorization-policy record.
- A Cedar executable with the `analyze` feature and a cvc5 executable.

## Outputs

- One FR-019 producer result retaining stdout, stderr, exit code, executable
  identity, and request identity.
- No inferred verdict. [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies each primitive result; [FR-116](./FR-116-policy-change-impact.md)
  aggregates the distinct change-impact primitive requests.

## Behavior

- Each producer request SHALL run exactly one `cedar symcc` primitive.
- Each producer request SHALL contain no second primitive invocation.
- The measured tool profile is the official `cedar-policy-cli 4.14.1`
  experimental build with `--features analyze`, which enables
  `cedar-policy-symcc 0.8.1`, and cvc5 `1.3.1`. These are the versions checked
  for the text grammar. The producer executor SHALL retain the exact selected
  versions as producer evidence.
- The measured fixed ordered argument profile is `symcc --cvc5-path
  <absolute cvc5> --principal-type <type> --action <Cedar Action UID>
  --resource-type <type> --schema <input> --schema-format <cedar|json>
  --counterexample <primitive> <primitive policy arguments>`. The `symcc`
  options precede the primitive. A `.cedarschema` uses
  `--schema-format cedar`; a `.cedarschema.json` uses `--schema-format json`.
- A `never_permits` primitive uses `disjoint --policies1 <application policy>
  --policies2 <generated permit question>`. An `action_closed` primitive uses
  `always-denies --policies <application policy>`. A change-impact aggregate
  consists of distinct `equivalent` and, when needed, directional `implies`
  requests; FR-116 defines step ids and aggregation.
- `producer.name` is `cedar`; `producer.version` records the selected CLI
  release; `producer.executable` is absolute. Caller is
  `{"kind":"engineering-assurance.authorization-policy-analysis","version":"1"}`.
  Policy and schema files are retained FR-019 inputs. `--cvc5-path` is an
  explicit argument, not inherited `CVC5` environment state. HOME,
  XDG_CONFIG_HOME, and TMPDIR are confined beneath `out/`; no undeclared
  environment entry is inherited.
- The response uses FR-029's process-evidence adapter, no output paths, and
  admits normal exit codes 0 and 1. Exit 0 means analysis ran and can mean
  either `holds` or `does_not_hold`. Exit 1 means an analysis error. Any other
  normal exit is a producer failure.
- A missing executable, a binary that rejects the required `--cvc5-path`
  option, and the measured `CVC5 solver not found or failed to start`
  diagnostic are unavailable. A
  parse/type-check error or solver operation failure after startup is
  `analysis_failed`. A producer timeout is
  `timed_out`.
- The exact recorded CLI runs SHALL execute with network access disabled. The
  default EA test suite SHALL not require Cedar or cvc5. The guarded
  `make cedar-analysis-integration` target requires absolute executable paths
  in `EA_TEST_CEDAR` and `EA_TEST_CVC5` and names an unset or invalid variable
  before running integration tests.
- Engineering Assurance SHALL not parse Cedar source, implement an SMT
  encoder, invoke `cedar authorize`, or add a policy evaluator.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-114-AC-1 | Each producer request uses the exact FR-019/FR-029 protocol, caller, producer, ordered arguments, retained policy/schema inputs, normalized environment, stdin, outputs, containment, cancellation, budget, response, and admitted exits, and invokes one primitive. | Test |
| FR-114-AC-2 | With official Cedar CLI 4.14.1/analyze and cvc5 1.3.1, the fictional disjoint policy sets produce stdout `✓ Policy sets are disjoint: VERIFIED` and exit 0. | Test |
| FR-114-AC-3 | With the same tools, overlapping fictional policy sets produce stdout `✗ Policy sets are disjoint: DOES NOT HOLD`, a non-empty counterexample block, and exit 0; the result record contains exact stdout and exit code. | Test |
| FR-114-AC-4 | `never_permits` uses `disjoint`, `action_closed` uses `always-denies`, and each change-impact step uses a distinct `equivalent` or `implies` producer request. | Test |
| FR-114-AC-5 | A missing Cedar executable, binary that rejects `--cvc5-path`, or the measured missing-cvc5 diagnostic is unavailable; analysis errors are `analysis_failed`; timeout is `timed_out`; none is reported as `holds`. | Test |
| FR-114-AC-6 | The guarded integration target names and refuses invalid `EA_TEST_CEDAR` or `EA_TEST_CVC5`; default tests pass without either binary. | Test |
| FR-114-AC-7 | Inspection finds no Cedar parser, policy evaluator, or SMT encoder in Engineering Assurance; Cedar analysis invokes the configured executable only through the bounded producer executor. | Inspection |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md),
  [FR-029](./FR-029-producer-execute-command.md),
  [FR-112](./FR-112-cedar-policy-validation-producer.md), and
  spec-objects-security FR-054.
- **Downstream**: [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies primitive process evidence; [FR-116](./FR-116-policy-change-impact.md)
  defines the composite revision comparison.
