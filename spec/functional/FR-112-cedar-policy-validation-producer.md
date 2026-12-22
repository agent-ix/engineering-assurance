---
id: FR-112
title: "Validate referenced Cedar policies through the bounded producer executor"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-029"
    type: depends_on
  - target: "ix://agent-ix/spec-objects-security/FR-033"
    type: depends_on
---

# FR-112: Validate referenced Cedar policies through the bounded producer executor

## Description

Engineering Assurance SHALL define a producer-execution request for validating
a referenced Cedar policy and schema by invoking the official Cedar command-line
interface, with Cedar's machine-readable diagnostics retained as the domain
observation.

## Inputs

- An `authorization_policy` record with a repository-relative `.cedar` policy
  path and `.cedarschema` or `.cedarschema.json` schema path, as specified by
  [spec-objects-security FR-033](ix://agent-ix/spec-objects-security/FR-033).
- The selected official Cedar executable and its exact release version.
- The exact producer-execution request and response-adapter bindings required
  by [FR-019](./FR-019-bounded-producer-execution.md).

## Outputs

- One FR-019 producer result whose typed observation records the selected Cedar
  release, exact arguments, policy and schema input bindings, process exit
  status, and the exact JSON diagnostic document emitted by Cedar.
- A typed validation outcome distinguishing validation success, Cedar-reported
  policy or schema failure, missing input, and producer execution failure.

## Behavior

- The producer SHALL invoke Cedar Policy CLI release `4.16.0` using the exact
  argument sequence `validate --policies <policy path> --schema <schema path>
  --error-format json`, with the policy and schema paths resolved beneath the
  request capability root.
- The producer request SHALL bind the executable to exact version
  `cedar-policy-cli 4.16.0`, the executable digest, both input paths and their
  input digests, and the complete argument sequence.
- The response adapter SHALL preserve Cedar's complete JSON diagnostic
  document and exact normal exit code without parsing Cedar policy source or
  replacing Cedar's validation semantics.
- The adapter SHALL report `valid` only when Cedar exits normally with code 0
  and returns a JSON document with `severity` equal to `advice` and
  `message` equal to `policy set validation passed`.
- The adapter SHALL report `invalid` for Cedar exit code 1 or 3 and retain the
  JSON diagnostic document. Exit code 1 includes policy parse or input-file
  failures; exit code 3 includes Cedar policy or schema validation failures.
- The producer SHALL treat a missing Cedar executable, non-normal process
  termination, malformed Cedar JSON, or any normal exit code other than 0, 1,
  or 3 as a producer failure, not as a policy validation result.
- For a diagnostic label with a byte `offset` and `length`, the adapter SHALL
  retain those values and associate them with the policy or schema input path
  selected by the failed Cedar operation; it SHALL NOT claim a line or column
  that Cedar did not emit.
- The producer SHALL be available only through the bounded
  `producer-execute` interface. It SHALL NOT add a Cedar parser, evaluator,
  validator, or policy-language implementation to Engineering Assurance.
- The default test suite SHALL NOT require a Cedar binary or solver. The
  real-binary integration test SHALL run only when `EA_TEST_CEDAR` names an
  installed Cedar Policy CLI 4.16.0 executable and SHALL verify its version
  before executing the fixture.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-112-AC-1 | The producer request pins Cedar Policy CLI 4.16.0 and invokes the exact ordered arguments `validate --policies <policy path> --schema <schema path> --error-format json`; the executable and both input files are bound by digest under the capability root. | Test |
| FR-112-AC-2 | With a Cedar 4.16.0 binary and a valid fictional policy/schema pair, the real CLI exits 0 and emits the JSON success document; the adapter returns `valid` and preserves that document and exit code. | Test |
| FR-112-AC-3 | A syntactically invalid fictional policy makes the real CLI exit 1 and emit JSON diagnostics with a byte span; the adapter returns `invalid` and retains the original diagnostic, offset, length, and policy input path. | Test |
| FR-112-AC-4 | A policy referring to an attribute absent from the supplied fictional schema makes the real CLI exit 3 and emit a JSON validation diagnostic; the adapter returns `invalid` and preserves the diagnostic and schema-bound input context. | Test |
| FR-112-AC-5 | A missing schema file makes Cedar 4.16.0 exit 1 with a JSON input-file diagnostic; the adapter returns `invalid`, preserves the exit code and diagnostic, and records the missing schema input path. | Test |
| FR-112-AC-6 | A missing executable is reported as `unavailable`; a malformed diagnostic document, signal termination, or exit code outside 0, 1, and 3 does not produce a `valid` or `invalid` policy observation. | Test |
| FR-112-AC-7 | The default test suite passes without Cedar installed, and the guarded real-binary integration test refuses a binary whose `--version` output is not `cedar-policy-cli 4.16.0`. | Test |
| FR-112-AC-8 | Inspection finds no Cedar parser, validator, policy evaluator, or solver dependency in the producer implementation; the only policy validation result comes from the bounded invocation of the Cedar CLI. | Inspection |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md) defines the
  bounded request and result boundary; [FR-029](./FR-029-producer-execute-command.md)
  exposes that boundary as a CLI; [spec-objects-security FR-033](ix://agent-ix/spec-objects-security/FR-033-authorization-policy-artifact.md)
  defines the referenced policy artifact.
- **Downstream**: Cedar symbolic analysis is specified separately and is not
  part of this producer.
