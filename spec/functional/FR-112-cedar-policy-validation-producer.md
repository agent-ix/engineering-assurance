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
This is the measured release used for the fixtures, not a tool-version pin:
each request SHALL carry the actual selected CLI release in the FR-019
`producer.version` field.

## Inputs

The producer definition fixes these request fields:

| Request field | Cedar validation request value |
| --- | --- |
| `protocol` | `engineering-assurance.producer-execution-request/v1`. |
| `producer` | `name` `cedar`; `version` the actual selected Cedar Policy CLI release (measured fixture release `4.16.0`); `executable` the absolute path of the selected binary. The definition does not pin `version` or add fields beyond the published FR-019 producer object. |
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
request never silently chooses one element from a collection. A profile
conformance test SHALL check the fixed request values against the published
request schema. The generic request decoder SHALL reject malformed request
structure according to FR-029. A well-formed request with an unsupported
response binding SHALL produce an FR-019 `refused` result with reason
`adapter_binding` and CLI exit status 0. The generic decoder does not implement
Cedar-specific profile mutation checks; a Rust profile-conformance test checks
the fixed values below.

### Measured fixture bytes

The following fixture files use UTF-8 and LF line endings, including the final
newline shown. The expected Cedar spans are zero-based byte offsets in the
named source file; no generated or normalized copy is used by the test.

`in/schema.cedarschema`:

```cedar
namespace Example {
 entity User {};
 action "view" appliesTo { principal: [User], resource: [User] };
}
```

`in/schema.cedarschema.json`:

```json
{
  "Example": {
    "entityTypes": {"User": {"shape": {"type": "Record", "attributes": {}}}},
    "actions": {"view": {"appliesTo": {"principalTypes": ["User"], "resourceTypes": ["User"], "context": {"type": "Record", "attributes": {}}}}}
  }
}
```

`in/policies.cedar` for the successful cases:

```cedar
permit(principal, action == Example::Action::"view", resource);
```

`in/policies.cedar` for the syntax-error case (the error is the semicolon at
the end of line 3):

```cedar
// valid policy before line 3
// fixture padding
permit(principal, action == Example::Action::"view", resource) when { ;
```

`in/policies.cedar` for the schema-aware undeclared-entity case:

```cedar
permit(principal, action == Example::Action::"view", resource) when { principal is Example::Ghost };
```

`in/schema.cedarschema` for the malformed-schema case (the final namespace
brace is absent):

```cedar
namespace Example {
 entity User {};
 action "view" appliesTo { principal: [User], resource: [User] };
```

## Outputs

- One FR-019 result document from `producer-execute`, with its existing closed
  execution state and built-in process-evidence observation
  `{"exitCode": <integer>}`.
- The unmodified Cedar stdout JSON and process stderr, retained in bounded
  process evidence by FR-019. Cedar's JSON `filename` may be empty; it SHALL
  NOT be replaced with a producer-invented path, span, line, or column.
- The completed FR-019 result does not contain the original request or input
  bindings. A consumer that needs source attribution SHALL use the initiating
  request to associate Cedar's retained diagnostic bytes with the staged policy
  or schema path. Engineering Assurance SHALL NOT add a Cedar JSON reader or
  policy validation verdict.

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
- Cedar Policy CLI 4.16.0 SHALL exit 3 for a syntactically valid policy that
  references an entity type absent from its schema.
- FR-029 SHALL reject a non-relative or non-normalized request input path,
  such as `/policies.cedar` or `in/../outside.cedar`, with its existing typed
  `producer_execute_request_structure_invalid` error and process exit status 2.
- FR-029 SHALL return no producer result and launch no producer for a
  request-structure rejection.
- FR-019 SHALL refuse a structurally valid input path whose file is absent,
  unreadable, or non-regular under the capability root before Cedar launches.
- Engineering Assurance SHALL NOT represent a request-structure rejection or
  refused input as a Cedar validation result.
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
| FR-112-AC-1 | A Rust profile-conformance test asserts the complete request fixture against the published schema and checks every fixed Cedar profile value: protocol, producer name, caller kind/version, direct procedure, ordered arguments, environment, two retained input roles/paths, null stdin, empty outputs, containment, built-in process-evidence response binding, and admitted exits 0/1/3. Caller-selected version, executable, cancellation binding, and in-bound budget remain variable as allowed by FR-019. The profile test fails if its fixed fixture drifts. Malformed request structure is rejected by the generic decoder with exit status 2 and no result; a well-formed request with an unsupported response binding returns FR-019 state `refused`, reason `adapter_binding`, and CLI exit status 0. | Test |
| FR-112-AC-2 | With a fictional Cedar-format schema, the exact argument sequence uses `--schema-format cedar`; the measured Cedar CLI 4.16.0 exits 0, emits JSON with message `policy set validation passed`, and the completed producer result retains that unmodified stdout and exit code. | Test |
| FR-112-AC-3 | With a fictional `.cedarschema.json` schema, the exact argument sequence uses `--schema-format json`; the measured Cedar CLI 4.16.0 exits 0, emits JSON with message `policy set validation passed`, and the completed producer result retains that unmodified stdout and exit code. | Test |
| FR-112-AC-4 | With the exact three-line syntax fixture defined below, Cedar 4.16.0 exits 1 and emits `failed to parse policy set` with a label span at byte offset 119 and length 1. Its JSON `filename` is empty; the integration test uses the originating request's `policies` path `in/policies.cedar` to identify the source file and checks the span against those exact bytes. The completed result retains the unmodified diagnostic and exitCode without input bindings or a policy verdict. | Test |
| FR-112-AC-5 | With the exact undeclared-entity fixture below and the valid Cedar-format schema below, Cedar 4.16.0 exits 3 and emits `unrecognized entity type \`Example::Ghost\`` with a label span at byte offset 83 and length 14. Its JSON `filename` is empty; the integration test uses the originating request's `policies` path `in/policies.cedar` to identify the source and checks the span against those exact bytes. | Test |
| FR-112-AC-6 | With the exact malformed schema fixture below, Cedar 4.16.0 exits 1 and emits `failed to parse schema from file` with a label span at byte offset 102 and length 0. Its JSON `filename` is empty; the integration test uses the originating request's `schema` input path to identify the source file. The completed result retains the unmodified diagnostic and exitCode without input bindings. | Test |
| FR-112-AC-7 | A non-relative or non-normalized input path such as `/policies.cedar` or `in/../outside.cedar` is rejected by the generic FR-029 decoder with `producer_execute_request_structure_invalid`, exit status 2, no launch, and no FR-019 result. A structurally valid path to an absent, unreadable, or non-regular file under the capability root returns FR-019 state `refused` before Cedar launches. | Test |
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
