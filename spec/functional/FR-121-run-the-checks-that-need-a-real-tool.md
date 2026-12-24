---
id: FR-121
title: "Run the checks that need a real tool"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-098"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-101"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-112"
    type: references
---

# FR-121: Run the checks that need a real tool

## Description

Some tests need a tool or a service that an ordinary test run does not have, and are
ignored or compiled only there. Each group has a `make` target whose name ends in
`-integration`. A group that nothing starts shows nothing about the released program.

## Behavior

- `make real-tool-test` SHALL start every `-integration` target of the `Makefile`,
  except `fido-integration` and `fido-approval-integration`, which need a person with a
  security key at a terminal.
- `composite-key-integration` SHALL run the tests of the post-quantum key type, and
  `github-root-integration` SHALL run the test that fetches the live GitHub trusted root.
- A workflow that a person starts by hand SHALL run both of these groups with an OpenSSH
  release that has the `mldsa44-ed25519` key type ahead of the system's `ssh-keygen`,
  and SHALL keep the output with the tool versions as a run artifact. The maintainer
  starts it before each release.

## Dependencies

- **Upstream**: [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md),
  FR-098 and FR-101 define behaviour that these checks run against a real tool.
- **Related**: FR-112.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-121-AC-1 | Each `-integration` target of the `Makefile` other than the two that need a security key is started by `real-tool-test`, and a target that is not is named by the failing check. | Test |
| FR-121-AC-2 | Each test that `composite-key-integration` and `github-root-integration` name exists in the source. | Test |
| FR-121-AC-3 | The workflow `real-tool-checks.yml` has `workflow_dispatch` as its only trigger, verifies the OpenSSH download with the pinned release key, runs both targets and uploads their output. | Test |
