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
  - target: "ix://agent-ix/quoin/FR-275"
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

- One closed question-set document emitted by Quoin FR-275 with protocol
  `authorization-policy-analysis-question-set/v1`.
- A Cedar executable with the `analyze` feature and a cvc5 executable.

## Outputs

- One FR-019 producer result retaining stdout, stderr, exit code, executable
  identity, and the caller's existing stable child-step id as its association
  key. No executor identity or storage mechanism is added.
- No inferred verdict. [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies each primitive result; [FR-116](./FR-116-policy-change-impact.md)
  aggregates the distinct change-impact primitive requests.

## CLI and input contract

- The installed entry point is
  `engineering-assurance cedar-analysis --questions <question-set.json>
  --result <result.json>`. Change-impact mode is
  `engineering-assurance cedar-analysis --change-impact --questions
  <question-set.json> --repository <repo-dir> --from <revision> --to
  <revision> --result <result.json>`. The modes are mutually exclusive.
- The question-set file is the exact shared closed Quoin FR-275 protocol. Its
  containing directory is the capability root for `policy_path`, `schema_path`
  and every `policies2_path`. These are normalized relative paths beneath that
  root. Symlinks, absent files, non-regular files, malformed schema, duplicate
  ids and empty ordinary question sets are refused before launch with a typed
  diagnostic naming the field, path or id. No result file is written.
- Ordinary mode accepts only `status: ready` with at least one question.
  `status: no_work` returns typed `cedar_analysis_no_questions`; it never
  launches Cedar or writes a passing result. FR-116 change-impact mode may use
  the `no_work` environment list.
- Each ordinary child id is `<question-id>:run`; FR-116 defines stable child
  ids for change-impact. The caller carries that id in the existing FR-019
  domain-request context so completed observations associate with the caller's
  step without adding executor identity, storage or a digest.

## Behavior

- Each producer request SHALL run exactly one `cedar symcc` primitive.
- Each producer request SHALL contain no second primitive invocation.
- The measured tool profile is the official `cedar-policy-cli 4.14.1`
  experimental build with `--features analyze`, which enables
  `cedar-policy-symcc 0.8.1`, and cvc5 `1.3.1`. These are the versions checked
  for the text grammar. The producer executor SHALL retain the exact selected
  versions as producer evidence.
- The measured ordered arguments are `symcc`, `--cvc5-path`,
  `<absolute-cvc5-path>`, `--principal-type`, `<principal-type>`, `--action`,
  `<action-entity-uid>`, `--resource-type`, `<resource-type>`, `--schema`,
  `<schema-path>`, `--schema-format`, `<cedar|json>`, `--counterexample`,
  `<primitive>`, `--policies1`, `<policies1-path>`, `--policies2`,
  `<policies2-path>`. The common options precede the primitive;
  `--counterexample` is a boolean option immediately before the subcommand.
  The primitive is exactly `disjoint`, `always-denies`, `equivalent`, or
  `implies`. The
  policy-set format is Cedar's measured default; the request supplies no other
  flags, including no unmeasured format or error-format switches. A
  `.cedarschema` uses `cedar`; a `.cedarschema.json` uses `json`.
- `never_permits` uses `disjoint` with the common application policy as
  `policies1` and the generated question policy as `policies2`. Each
  change-impact child is one `equivalent` or `implies` request with direction
  fixed by FR-116. `action_closed` uses `always-denies --policies
  <application-policy-path>`. Each command receives exactly one operation and
  its kind-specific policy paths; `always-denies` uses the ordered retained
  roles `policies`, `schema`, with no `policies1`/`policies2` pair.
- `producer.name` is `cedar`; `producer.version` records the selected CLI
  release; `producer.executable` is absolute. Caller binding is
  `engineering-assurance.authorization-policy-analysis/v1`; its domain
  context carries the existing stable child-step id and cvc5 version `1.3.1`.
  Cvc5 is caller-owned solver provenance, not a second FR-019 producer. Policy
  and schema bytes are retained FR-019 inputs with ordered roles `policies1`,
  `policies2`, `schema` and paths from the shared question set.
  `--cvc5-path` is an explicit argument, not inherited `CVC5` environment
  state. HOME,
  XDG_CONFIG_HOME, and TMPDIR are confined beneath `out/`; no undeclared
  environment entry is inherited.
- The complete FR-019 request profile is:

| Request field | Authorization-analysis value |
| --- | --- |
| `protocol` | `engineering-assurance.producer-execution-request/v1`. |
| `producer` | `name: cedar`; actual selected CLI release in `version`; absolute executable path. |
| `caller` | `engineering-assurance.authorization-policy-analysis/v1`; context contains stable child id and cvc5 `1.3.1`. |
| `procedure` | `direct`. |
| `capabilityRoot` | Absolute directory containing the question set and staged inputs. |
| `arguments` | Exact ordered argv profile above; paths are normalized relative names under the capability root. |
| `environment` | `HOME=<root>/out/home`, `XDG_CONFIG_HOME=<root>/out/config`, `TMPDIR=<root>/out/tmp`; no other inherited entries. |
| `inputs` | For `never_permits`, ordered retained snapshots with unique roles `policies1`, `policies2`, `schema`; for `action_closed`, roles `policies`, `schema`; change-impact uses `policies1`, `policies2`, `schema`. |
| `stdin` | `{"kind":"null"}`. |
| `outputs` | Empty. |
| `containment` | `process-group-v1`, contract `engineering-assurance.cedar-containment/v1`. |
| `cancellation` | `{"kind":"disabled"}`. |
| `budget` | 120,000 ms; stdout 1,048,576 bytes; stderr 65,536 bytes; input 8,388,608 bytes; zero output artifacts; concurrency 1. |
| `response` | FR-029 `engineering-assurance.process-evidence/v1` and `engineering-assurance.cli-process-evidence-adapter/v1`; admits normal exit codes `{0,1,2}`. |

  Exit 0 can mean `holds` or `does_not_hold`; exit 1 is an analysis error;
  exit 2 is admitted for the measured unsupported-option case. Any other
  normal exit is FR-019 `failed`.
- A missing executable and the measured `CVC5 solver not found or failed to
  start` diagnostic are `unavailable`. The measured standard Cedar 4.14.1
  binary's exit 2 with `error: unexpected argument '--cvc5-path' found` is
  also `unavailable`. An admitted exit 1, solver operation failure, or ignored
  template warning is `analysis_failed`. A producer timeout is `timed_out`.
- The exact recorded CLI runs SHALL execute with network access disabled. The
  default EA test suite SHALL not require Cedar or cvc5. The guarded
  `make cedar-analysis-integration` target requires absolute executable paths
  in `EA_TEST_CEDAR` and `EA_TEST_CVC5` and names an unset or invalid variable
  before running integration tests.
- Engineering Assurance SHALL not parse Cedar source, implement an SMT
  encoder, invoke `cedar authorize`, or add a policy evaluator.

### Measured fixture bytes and complete vectors

The measurement fixtures are UTF-8 with LF line endings and one final newline.
`schema.cedarschema` is:

```cedar
namespace ClinicApp {
  entity User;
  entity Document;
  action "view" appliesTo {
    principal: [User],
    resource: [Document]
  };
}
```

`policies1.cedar` is:

```cedar
permit(principal, action == ClinicApp::Action::"view", resource)
when { principal == ClinicApp::User::"alice" };
```

`policies2-disjoint.cedar` has the same bytes with `"bob"` instead of
`"alice"`. `policies2-overlap.cedar` is byte-identical to `policies1.cedar`.
The complete ordered argv for the held case is:

```text
<cedar executable>
symcc
--cvc5-path <cvc5 absolute path>
--principal-type ClinicApp::User
--action ClinicApp::Action::"view"
--resource-type ClinicApp::Document
--schema <capability-root>/inputs/schema.cedarschema
--schema-format cedar
--counterexample
disjoint
--policies1 <capability-root>/inputs/policies1.cedar
--policies2 <capability-root>/inputs/policies2-disjoint.cedar
```

The failing case uses the same argv with final value
`<capability-root>/inputs/policies2-overlap.cedar`. The held run emitted
exactly `✓ Policy sets are disjoint: VERIFIED` and exited 0. The overlapping
run emitted `✗ Policy sets are disjoint: DOES NOT HOLD`, a non-empty
`Counterexample found:` block, and exited 0. Cedar was 4.14.1 with `analyze`;
cvc5 was 1.3.1. The official standard 4.14.1 binary, given the same required
common options, exited 2 with `error: unexpected argument '--cvc5-path'
found`. Every run had network access disabled. Temporary executable and
fixture paths used during measurement remain in review/runtime evidence only
and are not committed to the repository.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-114-AC-1 | Each producer request uses the exact FR-019/FR-029 protocol, caller, producer, ordered arguments, retained policy/schema inputs, normalized environment, stdin, outputs, containment, cancellation, budget, response, and admitted exits, and invokes one primitive. | Test |
| FR-114-AC-2 | With official Cedar CLI 4.14.1/analyze and cvc5 1.3.1, the fictional disjoint policy sets produce stdout `✓ Policy sets are disjoint: VERIFIED` and exit 0. | Test |
| FR-114-AC-3 | With the same tools, overlapping fictional policy sets produce stdout `✗ Policy sets are disjoint: DOES NOT HOLD`, a non-empty counterexample block, and exit 0; the result record contains exact stdout and exit code. | Test |
| FR-114-AC-4 | `never_permits` uses `disjoint`, `action_closed` uses `always-denies`, and each change-impact step uses a distinct `equivalent` or `implies` request; every vector matches Cedar 4.14.1 help and measured invocation. | Test |
| FR-114-AC-5 | A missing Cedar executable, standard binary rejecting `--cvc5-path`, or the measured missing-cvc5 diagnostic is unavailable; analysis errors are `analysis_failed`; timeout is `timed_out`; none is reported as `holds`. | Test |
| FR-114-AC-6 | The guarded integration target names and refuses invalid `EA_TEST_CEDAR` or `EA_TEST_CVC5`; default tests pass without either binary. | Test |
| FR-114-AC-7 | Inspection finds no Cedar parser, policy evaluator, or SMT encoder in Engineering Assurance; Cedar analysis invokes the configured executable only through the bounded producer executor. | Inspection |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md),
  [FR-029](./FR-029-producer-execute-command.md),
  [FR-112](./FR-112-cedar-policy-validation-producer.md), and
  spec-objects-security FR-054.
- **Upstream**: Quoin FR-275 owns the shared closed question-set format and
  emits its normalized staged input paths; no second Markdown object reader is
  used here.
- **Downstream**: [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies primitive process evidence; [FR-116](./FR-116-policy-change-impact.md)
  defines the composite revision comparison.
