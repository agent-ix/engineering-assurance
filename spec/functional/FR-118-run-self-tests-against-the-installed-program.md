---
id: FR-118
title: "Run self-tests against the installed program"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-019"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-028"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-041"
    type: references
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: references
  - target: "ix://agent-ix/quoin/FR-235"
    type: references
  - target: "ix://agent-ix/quoin/FR-236"
    type: references
  - target: "ix://agent-ix/quoin/NFR-044"
    type: references
  - target: "ix://agent-ix/quire-cli/FR-047"
    type: references
---

# FR-118: Run self-tests against the installed program

## Description

Tracked by Linear EA-307. When a user requests `engineering-assurance selftest --list`
or `engineering-assurance selftest --run`, the program SHALL list or run command-level
tests of its own normal suite against the installed program and retain one run record. A
customer can then show, on their own machine and without the source, that signature,
approval and release verification behave there as the tests state.

The command and the record follow quoin FR-235 and FR-236, so one reader serves each
tool. This requirement states what Engineering Assurance does, including where it differs:
its tests start external programs and use the caller's `PATH`, it releases one Linux
target, and with `--out` it writes the record to that path only.

A result states test outcomes only. It assigns no process-risk rating, score or class and
is not an acceptance by any person.

## Inputs

- The installed program and its exact `--version` output.
- The host operating system and target.
- Zero or more `--case <test id>` options, with `--run`.
- An optional `--out <path>`, with `--run`.
- An optional `--kit <path>`, with `--run`, which writes the tool evidence kit of
  [FR-122](./FR-122-tool-evidence-kit.md).
- The runner files of the same release and target, already installed locally.
- The programs a listed test needs, found on the caller's `PATH`.
- The caller's temporary folder (`TMPDIR`, else the default of the system).

## Outputs

- With `--list`: one test id per line on standard output, in list order.
- With `--run`: the run record, retained, and its same bytes on standard output when no
  `--out` is given.
- Exit status 0 when every selected test is `pass`; 1 when the record is retained and any
  result is another status, with one line on standard error that names those tests; 2 with
  the machine error of [FR-028](./FR-028-shared-cli-output.md) when the run is refused.

## Behavior

### The list of shipped tests

- One file, `selftest-tests.txt`, SHALL name the shipped tests. Each entry gives the test
  target, the test name and the external programs that the test needs.
- The list SHALL name tests that exist in the normal suite. It SHALL NOT define a separate
  set of cases.
- The build SHALL read each test's acceptance criteria from its `#[trace(...)]` attribute
  and embed the ids, criteria and needed programs in the program. A test id is the test's
  name.
- The build SHALL fail when an entry names a missing, ignored or untraced test, when a
  name occurs twice, and when the list is empty.
- The list SHALL hold at least one accepted and one refused case for each of
  `signature-verify`, `approval-verify` and `release-verify`.
- The list SHALL hold a test that compares the `--version` output of the program under
  test with the release that the runner was built for.
- A listed test SHALL start the installed program as a separate process, SHALL make its
  own inputs in a temporary folder, and SHALL NOT use library code of this repository, a
  source checkout, a network connection or a hardware key.
- A listed test SHALL need no external program that the tested command does not use,
  except a fault check of [FR-122](./FR-122-tool-evidence-kit.md), which also needs
  `/bin/sh` and, on `PATH`, `cat`, `chmod` and the programs its entry names.

### Runner files

- Each release SHALL provide the asset
  `engineering-assurance-selftest-runner-v<version>-<target>.tar.gz`, which holds one
  executable for each listed test target. The supported target is
  `x86_64-unknown-linux-gnu`, the one Linux target that the release provides.
- A runner SHALL need no shared library, and no newer version of a system library, that
  the program of the same release does not need. The packaging step SHALL compare them and
  SHALL fail with a message that names the difference.
- The packaging step SHALL replace the paths of the checkout, the Cargo folder and the home
  folder in the runners, and SHALL fail when a runner still holds the path of the checkout
  or the home folder, or library code of this repository.
- The program SHALL look for the executables in
  `<cache>/engineering-assurance/selftest/v<version>/<target>/`. `<cache>` is the first of
  `EA_SELFTEST_CACHE_DIR`, `XDG_CACHE_HOME` and `$HOME/.cache` whose variable is set and
  not empty. The version and target are those of the running program.
- Before a test starts, the program SHALL confirm that each needed runner is a regular
  executable file and contains each selected test.
- `selftest` SHALL make no network request. It SHALL NOT download a missing runner.

### Refusals

Each of these SHALL refuse the run with exit status 2 before any test starts and SHALL
retain no record:

| Code | When |
| --- | --- |
| `selftest_unsupported_platform` | The host is not Linux, or the target has no runner. The message starts with `unsupported-platform`. |
| `selftest_case_unknown` | A `--case` names a test that is not in the list. The message names it. |
| `selftest_destination_missing` | No `--out` is given and no ancestor of the working directory has `spec/evidence/`, or `--out` names no file: it names a folder or ends in `/`. |
| `selftest_cache_unknown` | None of the three cache variables is set. |
| `selftest_temporary_folder_unwritable` | A folder and a file cannot be made in the caller's temporary folder. The message names that folder. |
| `selftest_process_cleanup_unavailable` | The system does not let the program find and end the descendants of a test. |
| `selftest_version_unreadable` | The program cannot be started for `--version`, or its output is not one line of text. |
| `selftest_runner_missing` | A needed runner is absent. The message names the release asset and the folder to install it in. |
| `selftest_runner_unusable` | A runner is not a regular executable file, cannot list its tests or does not contain a selected test. |

- When the record cannot be written, the program SHALL exit 2 with
  `selftest_record_unwritable` and SHALL NOT print a record.

### Running the tests

- Without `--case`, `--run` SHALL run every listed test. With `--case`, it SHALL run each
  named test once. Both SHALL use list order.
- The program SHALL give the runner its own resolved executable path, so that a test
  starts the program the customer started.
- Each test SHALL run in its own new folder in the caller's temporary folder, which is
  removed after the test. The environment of a test SHALL hold exactly these variables:
  `HOME`, an empty folder there; `TMPDIR`, a folder there; `PATH`, the absolute folders of
  the caller's `PATH`; and `EA_SELFTEST_BINARY`, the program under test.
- Before a test starts, the program SHALL look for each program that the test needs in
  the absolute folders of the caller's `PATH`. When one is absent, the result SHALL be
  `not-executed` and the run SHALL continue.
- A result SHALL be `pass` only when the runner exits 0 and reports exactly this one test
  and reports it as passed.
- A result SHALL be `fail` when the runner exits with a non-zero status and reports this
  test as failed.
- Every other end of a runner SHALL be `error`: it cannot start, a signal ends it, it does
  not report the test, its report and its exit status disagree, or it writes more than
  8 MiB to one output stream.
- Each test SHALL have 60 seconds. At the limit the program SHALL end the test and its
  descendants, including a descendant in another process group or session, record `error`,
  and continue. It SHALL wait at most 1 second for those processes to end and for their
  output, so that a process that holds the output cannot stop the run.
- `detail` SHALL be empty for `pass` and SHALL NOT be empty for another status. It names
  each missing program for `not-executed` and `timeout` for a test at the limit. For
  `fail` it holds the report of the test and the version that each needed program states.
- Standard error SHALL be recorded and SHALL NOT decide a status.

### The run record

- The record SHALL have exactly these members: `schemaVersion` (1), `tool`
  (`engineering-assurance`), `toolVersion`, `os`, `architecture`, `suite` (`SELFTEST`),
  `timestamp`, `results`, `expectedTests`, `retainedLocation`, `validationInputs` and
  `anomalySet`.
- `toolVersion` SHALL be the exact `--version` output observed during the run, without the
  final newline.
- Each result SHALL have `id`, `status`, `criteria`, `detail` and `stderr`. `stderr` SHALL
  be decoded as UTF-8 with U+FFFD in place of each invalid sequence.
- `expectedTests` SHALL be every listed test id in list order. It SHALL come from the
  embedded list and never from the selection or the results.
- `validationInputs` and `anomalySet` SHALL carry the path and raw text of the documents
  under `spec/validation/` and `spec/anomalies/` that the build embedded. The producer
  version of `anomalySet` SHALL equal `toolVersion`.
- `provided` SHALL be true when the build embedded the set, also when the set is empty,
  and false with no documents when the build embedded none.
- With `--out`, the record SHALL be written to that path and not to standard output.
  Without it, the record SHALL be written to `spec/evidence/runs/SELFTEST/<timestamp>.json`
  under the nearest ancestor that has `spec/evidence/`, found without starting Git.
- `retainedLocation` SHALL be the path relative to that ancestor, or the file name of
  `--out`. The record SHALL NOT hold a folder of the customer's machine there, a source
  commit id, or a digest of the record.

## Constraints

| ID | Constraint | Type | Validation |
| --- | --- | --- | --- |
| FR-118-CON-1 | A runner file holds no library code of this repository, no path of the checkout or of the home folder of the machine that built it, and no private data. | Security | Inspection |
| FR-118-CON-2 | A record or message of `selftest` states test outcomes only, and no rating, score, class or acceptance. | Compliance | Inspection |

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-118-AC-1 | `selftest --list` prints the test ids of `selftest-tests.txt` in list order, one per line, and exits 0 with no runner installed. | Test |
| FR-118-AC-2 | The list reader refuses an entry whose test is missing, ignored or has no trace, a name that occurs twice, and an empty list, and names the entry. | Test |
| FR-118-AC-3 | For each of `signature-verify`, `approval-verify` and `release-verify` the list holds a test that expects an accepted result and a test that expects a refused one. | Test |
| FR-118-AC-4 | With matching runners installed, `selftest --run` runs each selected test against the program that was started, also when another program of that name is first on `PATH`, records each as `pass` with its traced criteria, and exits 0. | Test |
| FR-118-AC-5 | A result is `pass` only for exit status 0 with exactly this test reported as passed. A failed assertion is `fail`, and its detail holds the report and the versions of the needed programs. A runner that ends by a signal, does not report the test, reports `ok` with another exit status or writes too much output is `error` with a detail that is not empty. The other tests still run, the record is retained, and the exit status is 1. | Test |
| FR-118-AC-6 | With repeated `--case` options in any order, each named test runs once in list order. An unknown id is refused as `selftest_case_unknown`, names the id, and starts no test. | Test |
| FR-118-AC-7 | A test that runs past the limit, and a child of it in its own process group and session that holds the output, are both ended. The result is `error` with `timeout` in its detail and the output captured until then, and the next test runs without a wait for that child. | Test |
| FR-118-AC-8 | With `git` or `ssh-keygen` absent from `PATH`, each test that needs it is `not-executed` with a detail that names it, tests that do not need it run, and the exit status is 1. | Test |
| FR-118-AC-9 | With a runner absent, `--run` exits 2 with `selftest_runner_missing`, names the asset and the folder, opens no connection, starts no test and retains no record. | Test |
| FR-118-AC-10 | A runner in the folder of another version or target is not used. A runner that is not a regular executable file, cannot list its tests or lacks a selected test is refused as `selftest_runner_unusable` before any test starts. | Test |
| FR-118-AC-11 | On a host that is not Linux, or a target without a runner, `--run` exits 2 with `selftest_unsupported_platform` before any test starts, and `--list` still works. | Test |
| FR-118-AC-12 | With `--out`, the file holds the record and standard output is empty. Without it, the record is under the nearest ancestor with `spec/evidence/`, standard output has the same bytes, and Git is not started. With neither, the run is refused as `selftest_destination_missing` and no test starts. | Test |
| FR-118-AC-13 | The record has exactly the members this requirement names, `toolVersion` equals the observed `--version` output, and `retainedLocation` holds no absolute path. | Test |
| FR-118-AC-14 | `expectedTests` equals the output of `--list` for a full run and for a run with `--case`. It holds no id twice, it holds each `results[].id`, and it still names a test whose result is absent. | Test |
| FR-118-AC-15 | `validationInputs` and `anomalySet` hold each embedded document with its raw text, and the producer version equals `toolVersion`. An embedded empty set is `provided` true and an absent set is `provided` false. | Test |
| FR-118-AC-16 | Two tests that differ only in the bytes on standard error have the same status, and each result holds its own text with invalid UTF-8 replaced by U+FFFD. | Test |
| FR-118-AC-17 | When the record cannot be written, the command exits 2 with `selftest_record_unwritable` and prints no record. | Test |
| FR-118-AC-18 | The packaged runner files pass every listed test with no network interface, no source checkout and an empty `HOME`. | Demonstration |
| FR-118-AC-19 | With `GIT_DIR`, `GIT_CONFIG_COUNT`, `EA_PORTABLE_RELEASE_PHASE` and other variables set by the caller, a test sees exactly `HOME`, `TMPDIR`, `PATH` and `EA_SELFTEST_BINARY`; `HOME` is empty, `TMPDIR` is in the caller's temporary folder, and `PATH` has no relative folder. | Test |
| FR-118-AC-20 | With no cache variable set, `--run` is refused as `selftest_cache_unknown`; with a temporary folder that does not exist or cannot be written, as `selftest_temporary_folder_unwritable`. Neither starts a test or retains a record. | Test |
| FR-118-AC-21 | The packaging check refuses a runner that needs a newer system library version, or a shared library, that the program does not need, and names both. It accepts one with equal or older needs. | Test |
| FR-118-AC-22 | A listed test fails when the program under test states another release than the one the runner was built for. | Test |
| FR-118-AC-23 | Given a build of this source, `make verify-selftest-container` runs `selftest --run` in a container with no network that holds the program, its runner files, `git` and `ssh-keygen`, and requires every listed test to pass; it then repeats the run with one fault seeded in the program and requires the run to fail with the test of the faulted behaviour recorded `fail`, its detail or standard error holding the seeded text; a test recorded any other way has not noticed the fault. It verifies a source build, not a release. | Demonstration |

## Dependencies

- **Upstream**: [FR-019](./FR-019-bounded-producer-execution.md) supplies the bounded process
  run; [FR-028](./FR-028-shared-cli-output.md) the output and machine errors;
  [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md),
  [FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md) and
  [FR-047](./FR-047-release-record-and-signed-release-tag.md) the verified behaviour.
- **Related**: quoin FR-235, FR-236 and NFR-044 and quire-cli FR-047 define the same command
  and record for their tools.
- **Downstream**: a validation report of the tool reads the record.
