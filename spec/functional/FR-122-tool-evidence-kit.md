---
id: FR-122
title: "Write a tool evidence kit from a self-test run"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-118"
    type: depends_on
  - target: "ix://agent-ix/ix-cli-kit/FR-020"
    type: references
  - target: "ix://agent-ix/ix-cli-kit/FR-021"
    type: references
  - target: "ix://agent-ix/quoin/FR-297"
    type: references
---

# FR-122: Write a tool evidence kit from a self-test run

## Description

Tracked by Linear PLAT-2666. When a user gives `engineering-assurance selftest --run`
the option `--kit <path>`, the program SHALL write one Markdown document about the
installed release from the run record, so that a customer can hand a safety assessor the
tool's intended use, its claimed functions, the result of each shipped test and the known
limits.

The kit is rendered by the `evidence_kit` module of `ix-cli-kit`, which all the Agent IX
tools share. It states test outcomes only. It says of no tool that it is certified or
qualified, and it leaves the tool classification to the customer's assessor.

## Behavior

### Claimed functions

- One file, `selftest-kit.json`, embedded in the program, SHALL name the claimed
  functions: signature verification, approval verification, release verification and the
  self-test itself. Each states its use, what a wrong result could cause, how it would be
  noticed, and its tests.
- Each test of `selftest-tests.txt` SHALL be under exactly one function. Each criterion a
  test traces SHALL state the part the test checks and the part it does not.
- The build SHALL take the statement of each traced criterion from the requirement files.

### Fault checks

- Each function SHALL have a shipped fault check. A fault check is a test of the same
  target as a named test of that function. It runs that test against the installed program
  and against a script that runs the installed program and alters one thing, the fault
  that the function names as a wrong result.
- A fault check SHALL pass only when the named test passes on the installed program and
  fails on the fault with the failure that the fault causes.
- When the script cannot make its alteration, it SHALL NOT produce that failure.

### The kit

- The kit SHALL state the version number of the installed release, and the run's operating
  system, architecture, time and record location.
- The kit SHALL carry the embedded intended-use document and the embedded anomaly
  records, and SHALL say that the release publishes no maintained list of known defects.
- With `--kit` naming a path that exists, or the same path as `--out`, the program SHALL
  refuse the run with `selftest_kit_exists` before any test starts and SHALL leave the
  file unchanged.
- The program SHALL write the kit after the run record, also when a test did not pass, and
  SHALL keep the exit status of [FR-118](./FR-118-run-self-tests-against-the-installed-program.md).
- When the kit cannot be written, the program SHALL exit 2 with `selftest_kit_unwritable`.
  The record stays retained.

### Release

- The manual native release workflow SHALL build the runner archive for the Linux
  program that it releases, run `selftest --run --kit` with that program and those
  runners with no network interface, and hand the archive, the run record and the
  kit to the packaging step. A run that does not pass SHALL stop the packaging.
- The packaging step SHALL place
  `engineering-assurance-selftest-runner-v<version>-x86_64-unknown-linux-gnu.tar.gz`,
  `engineering-assurance-selftest-record-v<version>-x86_64-unknown-linux-gnu.json`
  and `engineering-assurance-evidence-kit-v<version>-x86_64-unknown-linux-gnu.md`
  beside the programs with one `SHA256SUMS` line each, and SHALL fail, naming the
  file, when one is missing. It SHALL NOT create or change a release.

## Dependencies

- **Upstream**: [FR-118](./FR-118-run-self-tests-against-the-installed-program.md) supplies
  the run, its record and the shipped tests; ix-cli-kit FR-020 and FR-021 the kit renderer.
- **Related**: quoin FR-297.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-122-AC-1 | With every shipped test passing, `selftest --run --kit` writes a kit that states the release, the run and each of the four functions as `pass`, with each test under its function, and the kit uses neither the word `certified` nor `qualified`. | Test |
| FR-122-AC-2 | With one shipped test failing, the command exits 1, writes the kit, and the kit states that test's function as `fail` and the others as `pass`. | Test |
| FR-122-AC-3 | With `--kit` naming an existing file, or the path of `--out`, the command exits 2 with `selftest_kit_exists`, starts no test and leaves the file unchanged. | Test |
| FR-122-AC-4 | With `--kit` naming a path that cannot be written, the command exits 2 with `selftest_kit_unwritable` and the record file is retained. | Test |
| FR-122-AC-5 | For each function, its fault check passes on the installed program only when the named test passes on it and fails on the fault. | Test |
| FR-122-AC-6 | The native release workflow runs the self-test of the released Linux program with its built runners, with no network interface, and writes the kit, a run that does not pass stops the packaging, and the packaging step names the runner archive, record and kit among the release files with a `SHA256SUMS` line for each, and refuses a set without one of them, naming it. | Test |
