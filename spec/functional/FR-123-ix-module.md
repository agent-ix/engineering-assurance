---
id: FR-123
title: "Ship the program as the ix assurance module"
type: FR
relationships:
  - target: "ix://agent-ix/quire-cli/FR-054"
    type: depends_on
  - target: "ix://agent-ix/ix-module/FR-001"
    type: depends_on
---
# FR-123: Ship the program as the ix assurance module

## Description

When the native release workflow builds the release programs, it SHALL package
`engineering-assurance` as the `ix` module `agent-ix/assurance`, one package for each
platform, so that `ix assurance <arguments>` runs that binary.

## Behavior

- `module/ix-module.toml` SHALL claim the `assurance` root with one passthrough route,
  so that `ix` passes every argument, stream and the exit status through.
  `ix assurance --help` shows the module's help, which is the rule of the host.
- `ix` starts the module with a fixed list of environment variables
  ([ix-cli FR-201](ix://agent-ix/ix-cli/FR-201)). It withholds the CI job identity
  variables, such as `ACTIONS_ID_TOKEN_REQUEST_TOKEN`,
  `ACTIONS_ID_TOKEN_REQUEST_URL` and the identity variables of GitLab, CircleCI and
  Buildkite, and the token variables, such as `GH_TOKEN`, `GITHUB_TOKEN` and
  `SIGSTORE_ID_TOKEN`, and API keys, such as `ANTHROPIC_API_KEY`: an agent that
  `agent-evals` starts uses its stored login. Under `ix assurance`, signing that needs
  a CI job identity refuses, and `gh` uses its stored login. A CI workflow that needs
  one of these variables starts `engineering-assurance` by name.
- `ix` is a process between the caller and `engineering-assurance`. A caller that kills
  only the `ix` process with `SIGKILL` does not stop `engineering-assurance`: no process
  can forward that signal.
- The platforms are the Unix systems that the release builds: `linux/x86_64`,
  `linux/aarch64`, `macos/x86_64` and `macos/aarch64`. The Windows program is not in the module.
- `make module-package VERSION=<X.Y.Z>` SHALL write each package and
  `ix-index.json` with the `ix-module-release` tool of quire-cli at a full commit,
  so that one package format and one digest exist. It SHALL stop when no version is
  given.
- The workflow SHALL package the same built programs as the release assets, and add
  the packages and `ix-index.json` to those assets and to `SHA256SUMS`, so that the
  release attestation covers them.
- The content-rights check SHALL admit the exact `ix-module` repository URL where it
  admits the other first-party Cargo dependencies, and the exact `quire-cli`
  repository URL in the root `Makefile` and the source policy only.
- The module holds `engineering-assurance` alone. The production controls service
  stays a separate release program.
- `engineering-assurance` has no command that replaces its own program. `ix` updates the module
  copy, and the standalone copy is updated as before.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-123-AC-1 | The checked-in manifest parses as a module manifest, claims `assurance` with one passthrough route to `bin/engineering-assurance` at the root, and names the four platforms. | Test |
| FR-123-AC-2 | `make module-package` installs `ix-module-release` at a full commit and runs `package` with one binary for each platform of the manifest, and no other. It stops when no version is given. | Test |
| FR-123-AC-3 | The native release workflow packages the module from the built programs after the release assets are named, and adds every package and the index to the assets and to `SHA256SUMS` before they are uploaded. | Test |
| FR-123-AC-4 | `ix assurance <arguments>` and `engineering-assurance <arguments>` give the same streams and exit status, except for a help flag before any subcommand, a variable that `ix` does not pass on, and a `SIGKILL` sent only to `ix`. | Demonstration |
| FR-123-AC-5 | The `ix-module` repository URL, alone or with a revision suffix, passes the content-rights check in the Cargo metadata files that FR-028 names, and the `quire-cli` repository URL passes in the root `Makefile`. Each URL is refused in the other's files, in prose and in a nested file, and so is a look-alike URL. | Test |

## Dependencies

- quire-cli FR-054 is the release tool, its package and its index.
- ix-module FR-001 is the manifest contract.
- [FR-028](./FR-028-shared-cli-output.md) names the Cargo metadata files of the
  content-rights check.
- [FR-106](./FR-106-production-controls-evidence.md) names the release assets.
