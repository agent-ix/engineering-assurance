---
type: how-to
title: Run the self-tests on your machine
description: Install the self-test runner files, run the shipped tests against your installed program and read the record.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Run the self-tests on your machine

Show that signature, approval and release verification work with your installed
`engineering-assurance` and your own Git and OpenSSH. The tests are part of the
project's normal test suite. You need no source checkout, and the run opens no
network connection.

The record states what the tests did. It is not an acceptance or a rating: you
decide what it means for your use.

## Before you start

You need:

- Linux on x86-64 with glibc 2.39 or later, for example Ubuntu 24.04. `ldd --version`
  prints your version. The released program does not start on an older one.
- Git 2.34 or later, the first version with SSH signatures, and OpenSSH
  (`ssh-keygen`). Put the versions that you use in your work first on `PATH`,
  because the tests use those. OpenSSH 8.9 is the oldest version whose options
  the project tests.
- A user with an entry in the user database. `ssh-keygen` refuses to run in a
  container under a user id without one.

## Install the program

The releases are on the Releases page of the `agent-ix/engineering-assurance`
repository on GitHub. From one release, download the Linux program, the file named `engineering-assurance`, and
`SHA256SUMS`. In the download folder, check the program, make it executable and
put it on `PATH`:

```sh
sha256sum --check --ignore-missing SHA256SUMS
mkdir -p "$HOME/.local/bin"
install -m 755 engineering-assurance "$HOME/.local/bin/engineering-assurance"
export PATH="$HOME/.local/bin:$PATH"
engineering-assurance --version
```

`sha256sum` must print `engineering-assurance: OK`. Do not install a file that
fails the check. Add the `export` line to your shell profile to keep it.

## Install the runner files

Each release has a runner archive beside the program. Download these two files
from the release of **your** version, which `engineering-assurance --version`
prints:

- `engineering-assurance-selftest-runner-v<version>-x86_64-unknown-linux-gnu.tar.gz`
- `SHA256SUMS`

In the download folder, check the archive and extract it:

```sh
version="$(engineering-assurance --version | cut -d ' ' -f 2)"
target=x86_64-unknown-linux-gnu
archive="engineering-assurance-selftest-runner-v$version-$target.tar.gz"
runners="${XDG_CACHE_HOME:-$HOME/.cache}/engineering-assurance/selftest/v$version/$target"

sha256sum --check --ignore-missing SHA256SUMS
mkdir -p "$runners"
tar -xzf "$archive" -C "$runners"
```

`sha256sum` must print the archive name followed by `OK`. Do not extract an
archive that fails the check.

To keep the files in another folder, set `EA_SELFTEST_CACHE_DIR` to it, use it
in place of `${XDG_CACHE_HOME:-$HOME/.cache}` above, and keep it set for the run.

## Run the tests

List the tests, then run them all:

```sh
engineering-assurance selftest --list
engineering-assurance selftest --run --out selftest-record.json
```

Without `--out`, the record goes to `spec/evidence/runs/SELFTEST/` of the
repository you are in, and to standard output. The repository must have a
`spec/evidence/` folder.

To run some of the tests, name each with `--case`:

```sh
engineering-assurance selftest --run --out selftest-record.json \
  --case tc_316_a_bound_signed_tag_with_a_meaning_is_approved
```

The record then still lists every shipped test in `expectedTests`, so a reader
sees that the run was partial. Use a full run as your evidence.

The record does not hold the versions of your Git and OpenSSH. Keep them with it:

```sh
{ git --version; ssh -V; } > selftest-tool-versions.txt 2>&1
```

## Write the tool evidence kit

Add `--kit` to write one Markdown document about the installed release, for your
safety assessor:

```sh
engineering-assurance selftest --run --out selftest-record.json --kit evidence-kit.md
```

The kit states the intended use, each claimed function with the result of its
tests, the anomaly records the release embeds and the limits. Each function has a
fault check: a script that alters one thing the installed program reports, which
a named test must notice. The fault checks need `/bin/sh`, and `cat`, `chmod`,
`head` and `sed` on `PATH`. The tool classification places in the kit are blank
for your assessor. The kit is not a certificate.

Name a new file: an existing file is never overwritten.

A release with a runner archive also has the kit and run record written when it
was built, `engineering-assurance-evidence-kit-v<version>-<target>.md` and
`engineering-assurance-selftest-record-v<version>-<target>.json`, listed in
`SHA256SUMS`. They describe the run on the build machine; run the command above
for evidence about yours.

## Read the result

| Exit status | Meaning |
| --- | --- |
| 0 | Each selected test is `pass`. |
| 1 | The record is written and at least one test is not `pass`. Standard error names those tests. |
| 2 | The run was refused, or the record or the kit could not be written. The message says why. With `selftest_kit_unwritable`, the record is written. |

Each entry in `results` has the test's name, its status and the acceptance
criteria it covers:

| Status | Meaning | What to do |
| --- | --- | --- |
| `pass` | The program did what the test states. | Nothing. |
| `fail` | The program did something else. `detail` has the test's report and the versions of the programs it used. | Try a current Git and OpenSSH. If the test still fails, report it with the record. |
| `error` | The test gave no result, for example at its limit of 60 seconds. | Read `detail`, correct the cause and run again. |
| `not-executed` | A program that the test needs is not on `PATH`. | Install the program that `detail` names and run again. |

`detail` and `stderr` can contain folder names of your machine. Read the record
before you give it to someone else.

## When the run is refused

| Code | What to do |
| --- | --- |
| `selftest_runner_missing` | Install the archive that the message names into the folder that it names. The version must be that of your program. |
| `selftest_runner_unusable` | Extract the archive again. The runner files must be executable. |
| `selftest_unsupported_platform` | Run on Linux x86-64. Other platforms have no runner files. |
| `selftest_destination_missing` | Add `--out <file>`. |
| `selftest_case_unknown` | Take the name from `selftest --list`. |
| `selftest_temporary_folder_unwritable` | Set `TMPDIR` to a folder you can write in. |
| `selftest_cache_unknown` | Set `HOME` or `EA_SELFTEST_CACHE_DIR`. |
| `selftest_version_unreadable` | Check that the program starts with `--version`. |
| `selftest_process_cleanup_unavailable` | Run on a system that lets a process read its own entries under `/proc`. |
| `selftest_record_unwritable` | Name a file in a folder you can write in. |
| `selftest_kit_exists` | Give `--kit` a new file name that differs from the `--out` path. |
| `selftest_kit_unwritable` | The record is written. Run again with `--kit` naming a new file in a folder you can write in. |
