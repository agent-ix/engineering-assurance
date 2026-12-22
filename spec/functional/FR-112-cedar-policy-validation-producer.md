---
id: FR-112
title: "Run Cedar policy validation through the bounded producer executor"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-029"
    type: depends_on
  - target: "ix://agent-ix/spec-objects-security/FR-054"
    type: depends_on
---

# FR-112: Run Cedar policy validation through the bounded producer executor

## Description

Engineering Assurance SHALL define one request shape for invoking Cedar's real
`validate` CLI command through the FR-019 producer executor and FR-029
`producer-execute` command. The built-in process-evidence response SHALL retain
Cedar's stdout JSON and exit code without interpreting the policy result.

### Cedar CLI measurement

The exact CLI spelling and exit behavior below were measured with the official
Cedar Policy CLI release `4.16.0`, tag
[`cedar-policy-cli-v4.16.0`](https://github.com/cedar-policy/cedar/releases/tag/cedar-policy-cli-v4.16.0).
The Linux x86_64 release asset
`cedar-policy-cli-x86_64-unknown-linux-gnu.tar.xz` matched its published
SHA-256 `2b059030fabe8c1580121fe112d5cef5751a4e46f78814fa24cebfd8b5250c59`.
This is the measured release used for the fixtures, not a tool-version pin:
each request SHALL carry the actual selected CLI release in the FR-019
`producer.version` field.

## Inputs

The producer definition fixes these request fields:

| Request field | Cedar validation request value |
| --- | --- |
| `protocol` | `engineering-assurance.producer-execution-request/v1`. |
| `producer` | `name` `cedar`; `version` the actual selected Cedar Policy CLI release (measured fixture release `4.16.0`); `sourceRevision` and executable identity as required by FR-019; `executable` the absolute path of the selected binary. The definition does not pin `version`. |
| `caller` | `{"kind":"engineering-assurance.authorization-policy-validate","version":"1"}`. |
| `procedure` | `direct`. |
| `capabilityRoot` | An absolute directory holding `in/` for the staged policy and schema and `out/` for the caller-provided HOME, configuration, and temporary directories. |
| `arguments` | Ordered literals `validate`, `--policies`, `in/policies.cedar`, `--policy-format`, `cedar`, `--schema`, the staged schema path, `--schema-format`, the schema format matching that path, `--error-format`, `json`. The schema path is `in/schema.cedarschema` with format `cedar`, or `in/schema.cedarschema.json` with format `json`. No other arguments are admitted. |
| `environment` | `HOME=<capabilityRoot>/out/home`, `XDG_CONFIG_HOME=<capabilityRoot>/out/config`, `TMPDIR=<capabilityRoot>/out/tmp`; the caller creates those directories empty. No other environment variable is inherited (FR-019-CON-1). |
| `inputs` | Exactly two retained inputs: role `policies`, path `in/policies.cedar`; and role `schema`, path `in/schema.cedarschema` or `in/schema.cedarschema.json` according to the declared file suffix. |
| `stdin` | `{"kind":"null"}`. |
| `outputs` | Empty. Cedar diagnostics are retained process stdout evidence; this request declares no output artifact. |
| `containment` | `{"profile":"process-group-v1","contract":{"kind":"engineering-assurance.cedar-containment","version":"1"}}`. |
| `cancellation` | The caller selects `{"kind":"disabled"}` or an exact FR-019 event binding. |
| `budget` | All FR-019 bounds are present and within their maxima; the caller selects the values. |
| `response` | The built-in `engineering-assurance.process-evidence` version `1` protocol with `engineering-assurance.cli-process-evidence-adapter` version `1`; the exit policy admits exactly normal exit codes 0, 1, and 3. |

The caller SHALL stage one explicit policy file and its one explicit schema
file from an [`authorization_policy` record](ix://agent-ix/spec-objects-security/FR-054)
at the request input paths. The caller owns selecting those two paths; this
request never silently chooses one element from a collection. The values in
`producer.version`, `arguments`, `inputs`, `environment`, `stdin`, `outputs`,
`containment`, `cancellation`, `budget`, and `response` SHALL satisfy FR-019
and FR-029 exactly.

## Outputs

- One FR-019 result document from `producer-execute`, with its existing closed
  execution state and built-in process-evidence observation
  `{"exitCode": <integer>}`.
- The unmodified Cedar stdout JSON and process stderr, retained in bounded
  process evidence by FR-019. Cedar's JSON `filename` may be empty; it SHALL
  NOT be replaced with a producer-invented path, span, line, or column.
- The FR-019 input bindings identify the staged policy and schema source paths
  separately from Cedar's diagnostic bytes. A consuming adapter may interpret
  the retained diagnostic and associate its byte spans with those source
  inputs; Engineering Assurance SHALL NOT add a Cedar JSON reader or policy
  validation verdict.

## Behavior

- FR-019 SHALL return an admitted normal Cedar exit as the `completed` state
  with the exact exit code and retained process evidence.
- Engineering Assurance SHALL NOT map exit codes or Cedar messages to `valid`
  or `invalid` policy outcomes.
- Cedar Policy CLI 4.16.0 SHALL exit 0 for the supplied valid fictional Cedar
  policy and Cedar-format schema, and for the same policy with a valid
  JSON-format schema when the matching explicit `--schema-format` argument is
  used.
- Cedar Policy CLI 4.16.0 SHALL exit 1 for the supplied syntax-error policy.
- Cedar Policy CLI 4.16.0 SHALL exit 1 for the supplied malformed schema.
- Cedar Policy CLI 4.16.0 SHALL exit 3 for a syntactically valid policy whose
  attribute access is absent from its schema.
- FR-019 SHALL refuse a referenced input that is absent, unreadable,
  non-regular, or outside the capability root before Cedar launches.
- Engineering Assurance SHALL NOT represent a refused input as a Cedar
  validation result.
- A missing Cedar executable SHALL return FR-019 state `unavailable`.
- FR-019 SHALL return state `failed` for a signal termination or a normal exit
  code not admitted by the request.
- FR-019 SHALL return state `timed_out` when the invocation exceeds its time
  bound.
- Engineering Assurance SHALL NOT interpret these states as policy outcomes.
- The producer SHALL invoke Cedar only through `producer-execute`. Engineering
  Assurance SHALL NOT add a Cedar parser, validator, policy evaluator, or
  symbolic solver dependency.
- The default test suite SHALL run without Cedar installed.
- The default test suite SHALL NOT execute Cedar or a solver.
- `make cedar-integration` SHALL require `EA_TEST_CEDAR` to name an absolute
  path to an executable regular file. If the variable is unset, relative, not
  a regular file, or not executable, the target SHALL exit non-zero with a
  diagnostic naming `EA_TEST_CEDAR` before running the integration test.
  When set correctly, the target SHALL report the selected executable's
  version and run the real-CLI fixtures without imposing a Cedar release pin.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-112-AC-1 | A Rust test asserts the complete request against the published schema and checks every fixed field value: protocol, Cedar producer name, caller kind/version, direct procedure, ordered arguments, environment, two retained input roles/paths, null stdin, empty outputs, containment, built-in process-evidence response binding, and admitted exits 0/1/3. Caller-selected version, executable, cancellation binding, and in-bound budget remain variable as allowed by FR-019. Mutating a fixed field or omitting a required field is refused. | Test |
| FR-112-AC-2 | With a fictional Cedar-format schema, the exact argument sequence uses `--schema-format cedar`; the measured Cedar CLI 4.16.0 exits 0, emits JSON with message `policy set validation passed`, and the completed producer result retains that unmodified stdout and exit code. | Test |
| FR-112-AC-3 | With a fictional `.cedarschema.json` schema, the exact argument sequence uses `--schema-format json`; the measured Cedar CLI 4.16.0 exits 0, emits JSON with message `policy set validation passed`, and the completed producer result retains that unmodified stdout and exit code. | Test |
| FR-112-AC-4 | A fixture with a syntax error on line 3 makes Cedar 4.16.0 exit 1 and emit `failed to parse policy set` with a label span of byte offset 119 and length 1 in the staged `policies` input. The completed result retains the exact diagnostic and its input binding; no adapter adds a filename or a valid/invalid verdict. | Test |
| FR-112-AC-5 | A valid policy with `principal.foo` against a schema that omits `foo` makes Cedar 4.16.0 exit 3 and emit `policy set validation failed` with a label span at byte offset 70 and length 13 in the staged `policies` input. The schema input remains separately bound; the process-evidence adapter does not label the policy span as schema source. | Test |
| FR-112-AC-6 | A malformed Cedar-format schema makes Cedar 4.16.0 exit 1 and emits `failed to parse schema from file` with a label span at byte offset 102 and length 0 in the staged `schema` input. The completed result retains the exact diagnostic and both input bindings. | Test |
| FR-112-AC-7 | An absent, unreadable, non-regular, or path-escaping input produces an FR-019 pre-launch refusal and no Cedar process evidence; it does not become an exit-1 `invalid` policy result. | Test |
| FR-112-AC-8 | A missing executable yields `unavailable`; a signal or non-admitted exit yields `failed`; a slow fake that exceeds its configured timeout yields `timed_out`. None is classified as a Cedar policy outcome. | Test |
| FR-112-AC-9 | `make cedar-integration` exits non-zero before running tests when `EA_TEST_CEDAR` is unset, relative, not a regular executable file, or not executable; each refusal names `EA_TEST_CEDAR`. With a valid path, the target reports the selected executable version and runs the integration fixtures without requiring a pinned release. The default suite runs without Cedar or a solver. | Test |
| FR-112-AC-10 | Inspection finds no Cedar parser, Cedar output reader, Cedar validator, policy evaluator, or symbolic solver in the production implementation; the only production result is the existing FR-019/FR-029 result document with retained execution evidence. | Inspection |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md) defines the
  request, process evidence, and closed states; [FR-029](./FR-029-producer-execute-command.md)
  exposes that executor; [spec-objects-security FR-054](ix://agent-ix/spec-objects-security/FR-054)
  defines the one-policy/one-schema record consumed by this request.
- **Downstream**: a consumer owns any interpretation of Cedar's retained
  diagnostic and any policy-validity decision; Cedar symbolic analysis is
  specified separately.
