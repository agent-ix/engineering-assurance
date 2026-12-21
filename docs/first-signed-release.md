---
type: how-to
title: First signed release from an existing repository
description: Take an existing repository through onboarding, traceable evidence, and a signed, verified release.
---

# First signed release from an existing repository

Take your existing repository from onboarding to its first signed, verified
release. Use this path to add requirements and verification evidence for code
that already runs, then record a named person's release decision.

People who own the repository's decisions choose the controls and decide
whether the evidence is sufficient.

## Before you begin

Work from a full clone of the repository you intend to release. Name the
decision boundary (the code or change this release covers) and the person who
owns the release decision. Keep your existing code and review process in place.

Install Quire, Quoin, ix-flow, Engineering Assurance, and the Engineering
Assurance module by following the current [installation steps in the
README](../README.md#install). The native CLI installation needs the
`full` Cargo feature. The module installation command installs the schemas and
skeletons; install the `assurance-onboarding` skill for the agent you use as
the README describes.

## 1. Inventory before writing

From the repository root, run the onboarding report once. Use the installed
module directory for `--module-root`; the checkout path below works when
Engineering Assurance is cloned locally:

```sh
engineering-assurance onboard-report \
  --module-root /path/to/engineering-assurance/engineering_assurance \
  --repo "$PWD"
```

The full report has these sections:

- `targetRepo`, `moduleRoot`, and `installedModuleVersion` identify the
  selected repository and module.
- `relationship` explains that module schemas and skeletons are the source
  while the consuming repository's `spec/assurance/` holds project instances.
- `specAssurance` gives the instance path and lists existing artifacts.
- `workingExamples` links to real measurement collections and artifact
  instances and lists the module skeletons.
- `artifactChecklists` gives schema-derived required and conditional fields,
  exactly-one-of groups, conditional constraints, allowed values, collection
  shapes, and warnings for each artifact type.
- `measurementRecordChecklist` gives collection and observation fields and
  identifies its source of truth; `nextSteps` gives the onboarding sequence.

The report describes requirements; it does not create project decisions.

Use `--json` for machine-readable output or `--summary` for a compact check
of the installed module version, existing `spec/assurance/` artifacts and
their Quire status, installed Quire and Quoin versions, and whether
`quoin measurement verify` is available. The full report is usually the
useful first-run view. Re-run it for another repository or after installing a
different module version.

Then use the installed `assurance-onboarding` skill with the repository root,
the exact decision boundary, and the named decision owner. It inventories
existing decisions, measurement definitions, assurance artifacts, evidence
references and producer configuration, and unresolved inputs before proposing
work. Reuse a valid applicable artifact. Preserve malformed or conflicting
ones for the owner to resolve; do not create generic artifacts without a
justified boundary.

## 2. Add requirements for existing behavior

Start with behavior the repository already implements. Write a requirement
with a stable ID, a short statement of behavior, concrete acceptance criteria,
and verification methods. Keep the criterion narrow enough that a test or
inspection can show whether it passes. Do not turn an implementation detail
into a requirement unless it matters to the decision boundary.

Use the repository's existing requirement format and trace conventions. In
this repository, functional requirements are Markdown files in
`spec/functional/`; see the [onboarding requirement](../spec/functional/FR-001-inventory-before-proposal.md)
for an example. Relationships in requirement frontmatter connect requirements
to the user or system need they implement and to related requirements.

Trace implementation and tests to the acceptance criterion they actually
support. For Rust code using `ix-trace-rs`, put the exact criterion ID on the
implementation and its test:

```rust
#[implements("<requirement-id>-AC-<n>")]
fn existing_behavior() {
    // Existing implementation.
}

#[test]
#[trace("<requirement-id>-AC-<n>")]
fn existing_behavior_meets_criterion() {
    // Exercise and assert the behavior.
}
```

Replace the placeholder with the criterion's real ID before compiling or
checking traceability; this is a shape example, not compilable Rust. Use your
repository's equivalent if it uses another language or trace system. A test
trace records evidence; an implementation marker does not replace a test.

Validate the authored requirements and check that every criterion has an
evidence path:

```sh
quire validate --scope . 'spec/**/*.md'
quire matrix --strict
```

Fix validation errors and unbacked criteria before proceeding. Keep the
baseline requirements tied to the code that exists; add change-specific
requirements as part of the ordinary review for future changes.

## 3. Establish CI evidence

Check the workflow files in your repository before treating a workflow as
automatic. In this repository, `.github/workflows/ci.yml` has a
`workflow_dispatch` trigger: a maintainer must open **Actions → CI → Run
workflow** to start it. It is not a pull-request or push trigger.

Several other files are reusable workflows with `workflow_call`, not
standalone jobs. A caller repository must add a workflow that invokes the
reusable workflow and supplies the inputs and permissions it declares.
`review-gate.yml` also requires a caller, an approval policy, and the
repository variable `EA_REVIEW_GATE_ENABLED=true`; applying its optional
ruleset is a separate GitHub administration step. The `tag-receipt-push.yml`
wrapper runs on tag pushes and calls `tag-receipt.yml`. The
`release-attestation.yml` and `change-receipt.yml` workflows require
callers; they are not installed into another repository by installing the
module. Read the workflow and its linked specification before setting tokens,
permissions, branch rules, or secrets. The
[workflow contract](../spec/functional/FR-070-release-and-receipt-workflow-files.md)
lists each reusable workflow's inputs and permissions, and
[the review-gate setup guide](approval-gate.md) documents the policy and
manual GitHub steps.

For each evidence run, keep the commit or release tag, workflow run, and
produced report together. A successful workflow run is not itself a human
acceptance decision. The release command captures Quoin's
`quoin anomaly report --json` output. Read every listed anomaly, including
items that are open, unassessed, or closed as `wont-fix`, and inspect every
unreadable document path. The owner must explicitly account for each anomaly
or unreadable path; the command does not accept one automatically. Keep the
report even when Quoin exits 1 because it found an unreadable document.

If your process produces an evidence-status or SOUP report, review it against
the decision boundary and its claims with the relevant owner. Pass an existing
report to the release command with `--evidence-status <file>` or
`--soup-report <file>` only when the owner wants it considered. The release
command displays these files as supplied; it does not derive a conclusion from
them.

## 4. Prepare the release signer once

From the repository root, the named release owner runs:

```sh
engineering-assurance release-setup
```

The command prepares the signing key, adds its public key to
`.engineering-assurance/allowed_signers`, and configures Git to sign release
tags. Review and merge the trust-file change through the repository's normal
review process before using that signer for a release. See
[release setup and signing details](how-to-release.md#release-with-two-commands)
and [signature verification](how-to-verify-a-signature.md).

## 5. Decide, sign, and verify

Finish and commit the release content first. The release command requires a
clean working tree and a full clone. The named decision owner runs:

```sh
engineering-assurance release v1.0.0
```

`v1.0.0` is an example tag; choose a new tag for the repository. The command
shows the Quoin anomaly report to the owner, requires the owner to account for
each anomaly and unreadable document, records the release decision, creates a
release commit and signs its tag. It runs `release-verify` before pushing the
tag. Use `--no-push` to make and verify the local tag without pushing it.
Follow [Release](how-to-release.md) for the manual command sequence, optional
evidence inputs, second signatures, and refusal details.

Check the JSON result. A successful result has `"status":"released"` and
identifies the tag, release commit, baseline commit, record and snapshot paths,
and whether the tag was pushed. The baseline is the release commit's single
parent. The `release-verify` result also names the approver and signature
meaning. A status other than `released` is not a verified release; read
`reasons`, resolve the named issue, and repeat only after the owner confirms
the inputs.

After pushing the tag, inspect the associated tag receipt or release
attestation workflow run if the caller repository has configured those
workflows. The signed tag and `release-verify` establish the facts the tool
reports. They do not establish product safety, legal compliance, or that the
evidence is sufficient; those conclusions remain with the responsible people.

## If you find a gap

Record the exact command, repository revision, workflow run (if applicable),
expected result, and observed result. Keep the report and evidence with the
repository's authorized records. File the gap with the team that owns the
affected behavior or specification, and link it to the release or onboarding
work that exposed it. Do not add operational evidence, private research, or
workstation paths to this public repository.
