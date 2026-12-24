# Agent run of the first-release guide, 2026-12-24

An AI agent followed [the first-release guide](first-signed-release.md) with
the releases of its version table. No person took part. The agent stood in for
the release owner and, on a second computer, for the person who verifies. The
repository, the keys and the owner's name are fictional.

This is not the run by somebody from another team.

## Where it ran

Two new containers of the image `node:22.24.0-trixie-slim` (Node.js 22.24.0,
npm 10.9.9, Git 2.47.3, OpenSSH 10.0p2), each with a new user account. Before
the install commands, the first one got `git`, `openssh-client`, `curl`, `jq`,
a C compiler and linker, Rust 1.100.0 through rustup, `cargo-nextest` 0.9.154,
and `NPM_CONFIG_PREFIX=$HOME/.local`.

## Components

| Component | Release | Used for |
| --- | --- | --- |
| Engineering Assurance | 0.20.0 | built by the README `cargo install` command, commit `e6edcc83` |
| Engineering Assurance module | 0.20.0 | installed from the tag; calls itself 0.9.0 |
| Quoin | 0.53.0 | installed with npm |
| Quoin for the release steps | 0.46.0 | installed with npm beside the current release |
| Quire | 0.58.0 | installed with npm; engine 0.72.0 |
| ix-flow | 0.3.5 | installed with npm |

The agent plugin that `claude plugin install engineering-assurance@agent-ix`
installs reported version 0.14.1. The plugin is not in the version table.

## What ran

- The install commands of the README, including both `quoin module` commands
  and the two Claude Code plugin commands.
- Each shell block of the guide, in order, on a new Rust library with the
  guide's requirement, trace, test, inventory record, suite registry and
  nextest setting. The clause set was `nist/sp800-53@5.2.0` at `baseline=low`.
- The test run that the guide calls the CI run ran in the container, not in a
  CI service: 1 test, 1 passed.
- `quoin evidence record` named `FR-001-AC-1` under `bound`. After
  `inspect-mocks` the audit listed it as healthy, with no finding.
- `engineering-assurance release v1.0.0` returned `released` and pushed the tag
  to a local bare repository.
- On the second computer, `release-verify` on a new clone returned `released`
  with no reasons. The program there was copied from the first computer, not
  built again. The signer list came from the clone.

## Changes to the commands

- `--module-root` named the installed module directory.
- `release-setup` got `--key-type ed25519 --key "$HOME/.ssh/release"`, a
  software key with an empty passphrase.
- `RUN_TIME` was the time at which the test run ended.

The `assurance-onboarding` inventory was done by the same agent from the
installed skill text: the library had no earlier decision, measurement
definition, assurance artifact or evidence configuration. No separate agent
session ran the skill.

## Faults found and fixed in the guide

The first pass showed these. The last pass, on a new repository and new keys in
the same container, ran the corrected text.

- No command printed the anomaly report that the owner has to read.
- The release block named an evidence-status file and a SOUP report file that
  no step makes. As written it failed with `release_input_unreadable`.
- The guide did not say what to install before the README commands.

One fault of the program was seen and is not fixed here: `onboard-report` piped
into `head` ends in a panic on the broken pipe.

## What no agent can do

Touch a FIDO2 security key. So the `ed25519-sk` key, the default of
`release-setup`, was not run.
