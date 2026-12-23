---
id: FR-117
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
    type: references
---

# FR-117: Run one Cedar symbolic-analysis primitive through the bounded producer executor

## Description

Engineering Assurance SHALL define one producer-execution request shape for
one Cedar symbolic-analysis primitive. It invokes the real Cedar CLI with its
`analyze` feature and cvc5 through the existing bounded producer-execution
boundary. The producer executor retains process evidence and interprets no
verdict. The runner reads its own version and guard runs, to decide whether a
primitive may run, and leaves the verdict of each primitive to
[FR-115](./FR-115-policy-analysis-result-and-classifier.md).

## Inputs

- One closed question-set document conforming to the shared protocol
  `authorization-policy-analysis-question-set/v1`.
- A Cedar executable with the `analyze` feature and a cvc5 executable.

## Outputs

- One FR-019 producer result retaining stdout, stderr, exit code and executable
  identity. The caller associates the returned observation with its current
  stable child-step id in caller-owned orchestration state; the id is not added
  to the FR-019 request or executor result.
- No verdict in the producer result. [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies each primitive result; [FR-116](./FR-116-policy-change-impact.md)
  aggregates the distinct change-impact primitive requests.

## CLI and input contract

- The installed entry point is
  `engineering-assurance cedar-analysis --questions <question-set.json>
  --result <result.json> <tool options>`. Change-impact mode is
  `engineering-assurance cedar-analysis --change-impact --questions
  <question-set.json> --repository <repo-dir> --from <revision> --to
  <revision> --result <result.json> <tool options>`. The modes are mutually
  exclusive. `<tool options>` is `--cedar <absolute path> --cedar-version
  <semver> --cvc5 <absolute path> --cvc5-version <semver>`; all four are
  required. The help text of the command states the limit of a `holds` verdict
  given under Behavior.
- The command exits 0 when it writes a result document, whatever the verdicts,
  and 2 with the typed machine error of FR-028 for a refusal. A `--result` path
  that already exists is refused before launch. The command names each tool whose
  version is not established on stderr.
- The question-set file is validated against the exact shared closed protocol;
  a conforming document is accepted regardless of whether Quoin's FR-275
  generator has shipped. The runner copies the declared policy and schema
  inputs into a newly created private capability root for that invocation.
  Symlinks, absent files, non-regular files, malformed question-set JSON,
  duplicate question ids and empty ordinary question sets are refused before
  launch with a typed diagnostic naming the field, path or id. A malformed
  Cedar schema is passed only to Cedar's real parser and its completed
  diagnostic is classified as `analysis_failed`; the runner does not parse
  Cedar text. An entity type or action UID that is not a plain Cedar name path, or a
  path followed by one quoted id, is refused by the generated schema, so a
  question set cannot add policy text to a guard. A prelaunch refusal writes no
  result file. Each input file is read
  once, and every run of the invocation is staged from those bytes.
- Ordinary mode accepts only `status: ready` with at least one question.
  `status: no_work` returns typed `cedar_analysis_no_questions`; it never
  launches Cedar or writes a passing result. FR-116 change-impact mode may use
  the `no_work` environment list.
- Each ordinary child id is `<question-id>:run`; FR-116 defines stable child
  ids for change-impact. The orchestration caller keeps the stable id beside
  the returned FR-019 observation in its in-memory current-operation state.
  FR-019 carries only its exact caller kind/version binding; the caller does
  not add an id, context field or executor storage to the request or result.

## Behavior

- Each producer request SHALL run exactly one `cedar symcc` primitive.
- Each producer request SHALL contain no second primitive invocation.
- Before the first question, the runner SHALL run `<cedar> --version` and
  `<cvc5> --version` through the producer executor and compare the version token
  of the first output line (`cedar-policy-cli <version>` and
  `This is cvc5 version <version> ...`) with the stated version for equality.
  - A completed run whose token is the stated version admits the tool.
  - A completed run with another token is refused with `tool_version_mismatch`.
  - Any other outcome leaves the version not established: the executor cannot
    start the tool, the run times out, it ends by a signal or a non-zero exit, or
    its first line has no version token. The runner then SHALL run no guard and
    no primitive in either mode, and the result records `unavailable` for every
    question. Cedar can start a solver that the executor cannot, so a later run
    does not show that the version was checked. The version fields of that result
    hold the stated versions.
- Before the first primitive, the runner SHALL run these guards through the
  producer executor. A refusal by a guard writes no result file. Guards are not
  entries in the result's `steps`.
  - For each distinct request environment that is to be analyzed: `cedar
    validate --deny-warnings` on the one policy `permit(principal is
    <principal-type>, action == <action-entity-uid>, resource is
    <resource-type>);` against the staged schema. Exit 0 admits the environment.
    Exit 3 is refused with `cedar_environment_invalid`. Cedar exits 3 for an
    environment that the schema does not admit and, with `--deny-warnings`, for
    any other validation warning, such as a name with mixed scripts. The refusal
    therefore states no cause: it names the environment, says that Cedar did not
    accept it, and gives the guard's diagnostic, bounded as an FR-115 excerpt.
  - For each `never_permits` question: `always-denies` on its `policies2` file in
    its `request_env`. `does_not_hold` admits the question. `holds` means that
    the question's policy matches no request, and is refused with
    `cedar_question_matches_nothing`, naming the question id.
  - Any other guard outcome becomes the verdict of the questions that depend on
    it, and their primitives are not run.
- In change-impact mode the runner SHALL ask Cedar for the schema in JSON format
  when the staged schema is in Cedar format, after the guards of the listed
  environments: `cedar translate-schema --direction
  cedar-to-json-with-resolved-types --schema <schema-path>`. Cedar resolves the
  names; the runner reads only the namespaces, the entity type names and the
  `appliesTo` of each action. FR-116 states what follows from them.
- A `holds` verdict covers only requests and entities that conform to the
  supplied schema. It says nothing about a service that does not validate its
  entities against that schema. [FR-112](./FR-112-cedar-policy-validation-producer.md)
  validation is the separate check that finds a policy which does not fit its
  schema, and it is not complete either.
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
  release; `producer.executable` is absolute. Caller binding is exactly
  `{"kind":"engineering-assurance.authorization-policy-analysis","version":"1"}`.
  It has no context field. Cvc5 is caller-owned solver provenance, not a second
  FR-019 producer; `cvc5_version: 1.3.1` is placed in the FR-115 result by the
  orchestration caller. Policy and schema bytes are retained FR-019 inputs
  with kind-specific ordered roles.
  `--cvc5-path` is an explicit argument, not inherited `CVC5` environment
  state. HOME,
  XDG_CONFIG_HOME, and TMPDIR are confined beneath `out/`; no undeclared
  environment entry is inherited.
- The complete FR-019 request profile is:

| Request field | Authorization-analysis value |
| --- | --- |
| `protocol` | `engineering-assurance.producer-execution-request/v1`. |
| `producer` | `name: cedar`; actual selected CLI release in `version`; absolute executable path. |
| `caller` | `{"kind":"engineering-assurance.authorization-policy-analysis","version":"1"}`; no other caller fields. |
| `procedure` | `direct`. |
| `capabilityRoot` | Absolute directory created exclusively for this producer request with private `0700` permissions; it contains only that request's staged inputs and declared environment directories. |
| `arguments` | Ordered FR-019 bindings: literal `symcc`, literal `--cvc5-path`, literal absolute cvc5 path, literal `--principal-type`, literal principal type, literal `--action`, literal action UID, literal `--resource-type`, literal resource type, literal `--schema`, `input_artifact(schema)`, literal `--schema-format`, literal `cedar` or `json`, literal `--counterexample`, literal primitive, then the matching policy flags and artifact bindings. `never_permits` uses `--policies1`/`input_artifact(policies1)` for the application policy and `--policies2`/`input_artifact(policies2)` for its generated question policy. `action_closed` uses `--policies`/`input_artifact(policies)` for the application policy. For `equivalent` and `from-implies-to`, policies1 is `from` and policies2 is `to`; for `to-implies-from`, policies1 is `to` and policies2 is `from`, as FR-116 specifies. Every artifact binding resolves to the same staged file as its ordered input role. |
| `environment` | `HOME=<root>/out/home`, `XDG_CONFIG_HOME=<root>/out/config`, `TMPDIR=<root>/out/tmp`; no other inherited entries. |
| `inputs` | For `never_permits`, ordered `{role,path}` entries `policies1: inputs/policies1.cedar`, `policies2: inputs/policies2.cedar`, `schema: inputs/schema.cedarschema[.json]`; for `action_closed`, `policies: inputs/policies.cedar`, `schema: inputs/schema.cedarschema[.json]`. Change-impact stages `inputs/policies-from.cedar` and `inputs/policies-to.cedar`; for `equivalent` and `from-implies-to`, policies1 names the `from` file and policies2 the `to` file, while `to-implies-from` binds policies1 to the `to` file and policies2 to the `from` file. Schema is `inputs/schema.cedarschema[.json]`. Each argument artifact binding names the matching role/path entry. |
| `stdin` | `{"kind":"null"}`. |
| `outputs` | Empty. |
| `containment` | `{"profile":"process-group-v1","contract":{"kind":"engineering-assurance.cedar-containment","version":"1"}}`. |
| `cancellation` | `{"kind":"disabled"}`. |
| `budget` | `timeoutMillis: 120000`, `maxStdoutBytes: 1048576`, `maxStderrBytes: 65536`, `maxInputBytes: 8388608`, `maxOutputArtifacts: 0`, `maxOutputBytes: 0`, `maxDescendants: 1`, `maxConcurrency: 1`. |
| `response` | `protocol: {"kind":"engineering-assurance.process-evidence","version":"1"}`, `adapter: {"kind":"engineering-assurance.cli-process-evidence-adapter","version":"1"}`, `exitCodes: {"kind":"exact","codes":[0,1,2]}`. |

Each `literal <value>` above is the exact closed object
`{"kind":"literal","value":"<value>"}`; each `input_artifact(<role>)` is
`{"kind":"input_artifact","role":"<role>"}`. `inputs` is an ordered array
of closed `{role,path}` objects as specified above. The schema path is
`inputs/schema.cedarschema` for Cedar schema and
`inputs/schema.cedarschema.json` for JSON schema. These table values use the
published FR-019 field casing and are checked against the schema named by
FR-029.

The guard and version requests use the same table, except for `arguments`,
`inputs` and the admitted exits. The environment guard has the ordered arguments
`validate`, `--deny-warnings`, `--policies`, `input_artifact(policies)`,
`--policy-format`, `cedar`, `--schema`, `input_artifact(schema)`,
`--schema-format`, `<cedar|json>`, the inputs of an `action_closed` request, and
the admitted exits 0, 1 and 3. The question guard is an `always-denies` request.
The schema translation has the ordered arguments `translate-schema`,
`--direction`, `cedar-to-json-with-resolved-types`, `--schema`,
`input_artifact(schema)`, the one input `schema`, the admitted exits 0 and 1, and
`maxStdoutBytes: 8388608`, the FR-019 maximum: the translation is indented JSON and
is several times longer than the Cedar text.
A version request has the one argument `--version`, no inputs, the admitted exit
0, and the name of its tool, `cedar` or `cvc5`, as `producer.name`.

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
| FR-117-AC-1 | Each Cedar request validates against the published FR-019 request schema with the exact producer, closed caller `{kind,version}`, ordered literal/input-artifact bindings, unique matching input roles, environment, stdin, outputs, containment, cancellation, all eight budget fields, response binding and exact admitted exits, and invokes one primitive. | Test |
| FR-117-AC-2 | With official Cedar CLI 4.14.1/analyze and cvc5 1.3.1, the fictional disjoint policy sets produce stdout `✓ Policy sets are disjoint: VERIFIED` and exit 0. | Test |
| FR-117-AC-3 | With the same tools, overlapping fictional policy sets produce stdout `✗ Policy sets are disjoint: DOES NOT HOLD`, a non-empty counterexample block, and exit 0; FR-019 process evidence retains exact stdout and exit code while FR-115 stores only bounded excerpts and the parsed counterexample. | Test |
| FR-117-AC-4 | `never_permits` uses `disjoint`, `action_closed` uses `always-denies`, and each change-impact step uses a distinct `equivalent` or `implies` request; every vector matches Cedar 4.14.1 help and measured invocation. A full `action_closed` result has only `policies` and `schema` paths and validates without an invented second policy. | Test |
| FR-117-AC-5 | A missing Cedar executable, standard binary rejecting `--cvc5-path`, or the measured missing-cvc5 diagnostic is unavailable; analysis errors are `analysis_failed`; timeout is `timed_out`; none is reported as `holds`. | Test |
| FR-117-AC-6 | The guarded integration target names and refuses invalid `EA_TEST_CEDAR` or `EA_TEST_CVC5`; default tests pass without either binary. | Test |
| FR-117-AC-7 | Inspection finds no Cedar parser, policy evaluator, or SMT encoder in Engineering Assurance; Cedar analysis invokes the configured executable only through the bounded producer executor. | Inspection |
| FR-117-AC-8 | A hand-authored fixture conforming to the shared closed question-set protocol runs successfully through the producer even when Quoin's FR-275 generator is unavailable; a malformed or unknown-field document is refused before Cedar launch. | Test |
| FR-117-AC-9 | With real tools and in replay, a tool whose version token differs from the stated version is refused with `tool_version_mismatch` and no result file, including `1.3.10` against `1.3.1`; a tool whose version is not established yields, in both modes, a result whose verdicts are all `unavailable` with no guard and no primitive launched, and stderr names the tool. This covers an absent tool, a non-zero exit, a timeout, a first line without a version token, and a cvc5 that Cedar can execute but the executor cannot open. | Test |
| FR-117-AC-10 | With real tools and in replay, a request environment for which Cedar's validation exits 3 is refused with `cedar_environment_invalid`, before any primitive of any question and with no result file. The refusal names the environment, claims no cause and carries Cedar's bounded diagnostic. This covers a mistyped type, an inapplicable type, and an action that the schema declares under a mixed-script name; any other failure of that guard becomes the verdict of the questions in that environment and their primitives do not run. | Test |
| FR-117-AC-11 | With real tools and in replay, a `never_permits` question whose policy names another action than `request_env`, and one whose policy uses a role the principal type cannot belong to, are each refused with `cedar_question_matches_nothing` naming the question id, before any primitive of any question and with no result file. | Test |
| FR-117-AC-12 | With real tools and in replay, an application policy that grants access only through a relation the schema does not allow yields `holds` for `action_closed` and `never_permits`; the command's help text states that limit. | Test |
| FR-117-AC-13 | An existing `--result` path, a missing tool option and a relative tool path are refused before launch; a written result exits 0 for every verdict. | Test |
| FR-117-AC-14 | One page explains every verdict of FR-115 and lists what the analysis does not cover, with what the customer should do for each item. The remedies it gives for a template and for an unchecked optional attribute are shown with the real tools: the policy as Cedar cannot analyse it is `analysis_failed`, and the rewritten policy is answered. The help text of the command names both cases. | Test |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md),
  [FR-029](./FR-029-producer-execute-command.md),
  [FR-112](./FR-112-cedar-policy-validation-producer.md).
- **Protocol reference**: Quoin FR-275 defines the shared closed question-set
  format. This runner accepts any document that conforms to that protocol,
  whether or not the generator feature is installed; it does not read the
  originating Markdown object.
- **Downstream**: [FR-115](./FR-115-policy-analysis-result-and-classifier.md)
  classifies primitive process evidence; [FR-116](./FR-116-policy-change-impact.md)
  defines the composite revision comparison.
