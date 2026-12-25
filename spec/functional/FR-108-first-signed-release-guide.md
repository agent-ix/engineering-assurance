---
id: FR-108
title: "Guide an existing repository through its first signed release"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-001"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-036"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-070"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-093"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-094"
    type: "references"
---

# FR-108: Guide an existing repository through its first signed release

## Description

The repository SHALL contain one adoption guide for a team starting
with an existing repository and seeking its first signed, verified release.
The guide joins existing installation, onboarding, requirement authoring,
traceability, CI evidence, and release documentation into a sequenced path. It
does not define a second assurance workflow or replace the owning command
contracts.

## Behavior

- The guide SHALL explain how to install Quoin, Quire, Engineering Assurance,
  and the Engineering Assurance module and skill for an existing repository.
- The guide SHALL hold one version table that names the exact release of
  Engineering Assurance, its Quire module, Quoin, the Quoin release that the
  release steps use, Quire and ix-flow. The README install commands the guide
  links SHALL name exactly those releases, and no other release and no floating
  one. The commands stay in the README because the content-rights rule admits
  the repository URL there and not in a guide. The page on how to release SHALL
  name the same two Quoin releases.
- The table SHALL state its standing. Until a run has gone through the guide
  with exactly the listed releases, that standing SHALL be
  `to be confirmed by the run`. After such a run it SHALL link the recorded
  result, and that record SHALL name every listed release.
- A rehearsal of the listed releases SHALL compare what each installed program
  says of its version, and the tag from which the module was installed, with the
  table. It SHALL retain them and fail when one differs.
- The README command that installs the native CLI from the repository SHALL
  name the package `engineering-assurance`, because the repository holds more
  than one package with a binary and Cargo refuses a command that names none.
- A run on the current main of the components is not a run of the listed
  releases. It SHALL name its versions in its own record, kept outside this
  public repository, with a table of the same form, and the rehearsal given that record SHALL compare the installed
  programs and the module with it instead.
- One session page SHALL let a person who did not build the product perform the
  first signed release. It SHALL give the commands in order or link the guide
  step that owns them, the expected output with the source it was copied from,
  the questions to answer, a table to fill in, the conditions for stopping and
  where the notes go. An expected output with no test or recorded result behind
  it SHALL be marked as open, not supplied.
- The guide SHALL direct the reader to run the onboarding report before
  authoring and explain where its module, artifact validation, toolchain, and
  required-field information comes from.
- The guide SHALL show how to add an initial requirement for behavior already
  present in the repository and how to relate it to verification evidence,
  including code or test trace markers where the language supports them.
- The guide SHALL identify the repository's current CI evidence workflow
  entry points and state which setup or dispatch steps the repository owner
  must perform manually.
- The guide SHALL show a supported path from a CI test result to a retained
  Quoin run record, a release snapshot generated for the final post-signer
  baseline, and the signed release that contains that snapshot. It SHALL
  show how to obtain the clause-binding report from a selected module, exact
  clause-set version, and declared context. It SHALL explain how the owner
  reads the evidence state reported by the snapshot and how to regenerate it
  if the repository changes before release.
- The guide SHALL lead the reader to a human-owned release decision, a signed
  release tag, and `release-verify`, and explain the successful verification
  result without implying that a tool decides safety, compliance, or
  acceptability. It SHALL distinguish the one-command release refusal from
  the structured reasons returned by standalone `release-verify` and explain
  when the owner separately presents inputs before deciding.
- When the repository has no requirement or trace convention, the guide SHALL
  provide one complete minimal requirement artifact and a matching supported
  code/test trace setup, including where the artifact goes and required
  dependency/imports.
- The guide SHALL use executable commands and workflow facts that match the
  repository's current interfaces, and link to the more detailed contracts
  instead of restating their independently owned rules.

- The guide SHALL state what the reader has or writes before the commands that
  need it: the signer key choices and what each needs, the source of the trace
  library, a template of the suite registry and of an inventory record, and an
  example clause set with its closed module list. A time the reader has to
  supply SHALL NOT be a literal that runs unchanged.
- The guide SHALL state that a software key can be made without a passphrase,
  also without any prompt when there is no terminal, how `release-setup` says
  so and how to set one.
- The guide SHALL give the steps to verify the release on a second computer
  that holds no signing key: what that computer installs, how it gets the tag,
  and how it gets the trusted signer list by a route other than the repository
  being verified.
- For Rust the guide SHALL state the steps from a test run to a record that
  binds the criterion: how to get the run's outcomes and how to name each
  tagged test with its criterion.

- The repository SHALL hold one command that follows the guide's own command
  blocks, read from the text, on a new repository in a clean container, and
  verifies the release in a second clean container that holds no signing key.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-108-AC-1 | The README links one guide that takes the reader from installing the tools and module through the onboarding report, adding a requirement and trace evidence, CI evidence, a human release decision, signing, and `release-verify`. | Inspection |
| FR-108-AC-2 | The guide identifies the onboarding report fields and status information it emits by reference to the current implementation or owning requirement, and explains how to obtain the report for the selected repository. | Inspection |
| FR-108-AC-3 | The guide describes the current CI workflow triggers and manual caller-repository setup accurately, including the distinction between manually dispatched verification and reusable workflows. | Inspection |
| FR-108-AC-4 | Every command, workflow reference, and expected release-verification result in the guide matches a current repository interface or is explicitly marked as an example value. | Inspection |
| FR-108-AC-5 | The guide leaves decisions about risk, evidence sufficiency, and release approval with named people and does not claim that Engineering Assurance establishes legal or product compliance. | Inspection |
| FR-108-AC-6 | The guide shows how to retain a test result from a selected CI run, include its Quoin run record in the final post-signer release baseline, obtain a clause-binding report from an exact selected module/set/version and declared context, generate and read a snapshot for that exact baseline, and pass those bytes into the signed release; it states how to regenerate after a baseline change and explains the snapshot without treating it as an acceptance verdict. | Inspection |
| FR-108-AC-7 | The guide states that invoking the one-command release records approval and does not present supplied reports for separate review, links the manual presentation/decision sequence, and shows a standalone verifier request with the record path and trust source plus its `reasons` result. | Inspection |
| FR-108-AC-8 | The guide includes a valid minimal FR artifact and matching Rust implementation/test trace example with the dependency placement and imports needed for the markers to compile. | Inspection |
| FR-108-AC-9 | The guide has one version table for the six components, and the README install commands name exactly those releases. A release that differs in either place, a component that only one place names, and an Agent IX package without an exact version are each reported. A listed release that is not three numbers with dots is reported even when the README says the same. The page on how to release names the Quoin releases of the table. | Test |
| FR-108-AC-10 | The table is marked `to be confirmed by the run`, or it links a recorded result that exists in the repository and names every listed release. A guide with a confirmed table no longer says that no run has gone through it. | Test |
| FR-108-AC-11 | The session page has the expected output with its source, the questions, the table to fill in, the stopping conditions and the place for the notes. It names no participant and states no result that no test or recorded run holds. | Inspection |
| FR-108-AC-12 | A run of the rehearsal with the installed command fails when a program gives another release than the version table, gives none, or when the module was not installed from the tag of the listed release. It retains what each program gives and the ref and version of the module. | Test |
| FR-108-AC-13 | The README command that installs the CLI from the repository names the package `engineering-assurance`; a command without it is reported. | Test |
| FR-108-AC-14 | A rehearsal given a record of a run on current main fails when a program or the module differs from the table of that record, and does not compare with the table of the guide. A record given without the installed command, or whose table does not name each of the six components exactly once, is reported. | Test |
| FR-108-AC-15 | The `engineering-assurance` commands of the guide, run as the text writes them in an empty home against the built program, set up the signer, list the release history and end in a tag that `release-verify` reports as `released`. A block with a command the test does not know, or a command that fails, fails the test. git, `ssh-keygen`, `ix-flow` and `jq` are real. The signing key is a software key, and only Quoin and the snapshot are stand-ins, so this says nothing about a security key, Quoin, the snapshot or the install commands. | Test |
| FR-108-AC-16 | A reader of the guide finds the signer key choices with what each needs, the trace library's source and tag, the suite registry and inventory record templates, an example clause set with every `--module` it needs, placeholders or commands in place of literal times, which marker the matrix lists as binder, what to install before the README commands, the command that prints the anomaly report, and a release command that needs no file the guide does not make. | Inspection |
| FR-108-AC-17 | Following the guide on a Rust library with its example, `quoin evidence record` names the criterion under `bound` and the snapshot states its `evidence_status` as `bound`. | Demonstration |
| FR-108-AC-18 | The second-computer commands of the guide, run as the text writes them in a second empty home with a clone of the pushed repository and a signer list built from a separately delivered public key, report `released`; with the public key of another signer they report `not_released`. | Test |
| FR-108-AC-19 | `docker build` of `tests/guide_run/Dockerfile` runs the README install commands and the guide's blocks to a signed release and verifies it in a separate container stage without the key; a shell block of the guide that no step runs fails the build. | Demonstration |

## Dependencies

- **Upstream**: [FR-001](./FR-001-inventory-before-proposal.md),
  [FR-036](./FR-036-ssh-signed-commit-and-tag-verification.md),
  [FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md),
  [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-070](./FR-070-release-and-receipt-workflow-files.md),
  [FR-093](./FR-093-release-setup-command.md), and
  [FR-094](./FR-094-release-command.md).
- **Downstream**: the existing-repository first-release guide.
