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
the README describes. The release steps also need Quoin 0.46.0, which the README
installs beside the current release and names `$QUOIN_0_46`. See
[versions that work together](how-to-release.md#versions-that-work-together).

### Versions this guide uses

The install commands in the README name exactly these releases:

| Component | Release | Used for |
| --- | --- | --- |
| Engineering Assurance | 0.20.0 | the `engineering-assurance` commands |
| Engineering Assurance module | 0.20.0 | schemas and skeletons; the module of release 0.20.0 calls itself 0.9.0, later ones the release |
| Quoin | 0.53.0 | `quoin module` and `quoin evidence` |
| Quoin for the release steps | 0.46.0 | `$QUOIN_0_46`: `release snapshot`, and the anomaly report that `release` reads |
| Quire | 0.58.0 | `quire validate`, `quire matrix` and `quire clauses evaluate` |
| ix-flow | 0.3.5 | the release decision that `release` runs |

Standing of this table: to be confirmed by the run.

These are the newest releases on 2026-12-22, and Quoin 0.46.0 for the commands
that later Quoin releases do not have. No run has gone through this guide with
this set yet. The last [recorded run](first-value-rehearsal-result.md) used
older releases.
A run on the current main of the components is not a run of these releases; its
versions are in [the current-main record](first-release-main-run.md).

Use Git and OpenSSH with SSH signature support on the release and independent
verification hosts. Check `git --version` and `ssh -V`. Engineering Assurance
passes the signed tag's UTC timestamp to `ssh-keygen` as `verify-time` with a
trailing `Z`. An older OpenSSH may reject that form. OpenSSH 8.9p1 rejected it
in the software-key rehearsal, whereas OpenSSH 10.6p2 verified the same tag.
If the release command refuses with `release_not_verified` and an
`unverifiable` signature, check for this tool incompatibility and put a
compatible OpenSSH executable on `PATH` before retrying. A successful direct
Git signature check alone does not satisfy `release-verify`.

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

If the repository has no specification yet, use this minimal functional
requirement as a starting point. Save it as `spec/functional/FR-001-add.md`;
change the behavior and criterion to match existing code before committing:

```markdown
---
id: FR-001
title: "Add two integers"
type: FR
---
# FR-001: Add two integers
## Description
The library SHALL return the sum of two supplied integers.
## Acceptance Criteria
| ID | Criteria | Verification |
| --- | --- | --- |
| FR-001-AC-1 | Calling the addition function with 2 and 3 returns 5. | Test |
## Dependencies
- None.
```

This is the Quire FR artifact shape. If the repository already has
requirements, use its ID sequence and conventions instead. Relationships in
requirement frontmatter connect requirements to the user or system need they
implement and to related requirements.

For Rust, add `ix-trace-rs` to `[dependencies]` when tracing production
implementation markers, or to `[dev-dependencies]` when only tests need trace
markers. Use the version or revision selected by your repository's dependency
policy. Import `implements` in the implementation module and `trace` in the
test module; for the example above, the complete shape is:

```rust
use ix_trace_rs::implements;

#[implements("FR-001-AC-1")]
pub fn add(left: i32, right: i32) -> i32 {
    left + right
}

#[cfg(test)]
mod tests {
    use super::add;
    use ix_trace_rs::trace;

    #[test]
    #[trace("FR-001-AC-1")]
    fn add_sums_two_integers() {
        assert_eq!(add(2, 3), 5);
    }
}
```

The names and criterion IDs above match the artifact. Use your repository's
equivalent if it uses another language or trace system. A test trace records
evidence; an implementation marker does not replace a test.

Validate the authored requirements and inspect the matrix row for the sample
criterion:

```sh
quire validate --scope . 'spec/**/*.md'
quire matrix
```

Confirm that `FR-001-AC-1` is tagged by the implementation and test markers.
The matrix also reports uncovered design relations. `quire matrix --strict`
is a repository-wide gate: it requires every live requirement's design
relation to be covered. Run it after the repository has authored a design
element for each requirement; the minimal requirement above does not yet have
one. Keep requirements tied to code that exists and add change-specific
requirements through the ordinary review for future changes.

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

### Prepare the release signer before the final baseline

The signer trust file must be in place before you select the final release
baseline. The named release owner runs:

```sh
engineering-assurance release-setup
```

Review and merge the `.engineering-assurance/allowed_signers` change through
the repository's normal review process. Ensure the repository also has its
project-owned, committed `spec/soup/` inventory. If you need to add or change
it, commit that before the evidence run. Then run CI on the candidate code,
record its result as described below, and commit the generated run record.
That final evidence commit is the baseline used for release history and the
snapshot. If any commit or merge changes the repository after you generate
the snapshot, set `BASELINE` to the new `HEAD`, regenerate the history, and
write the snapshot to a fresh `SNAPSHOT` path before releasing.

For each evidence run, keep the commit or release tag, workflow run, and
produced report together. A successful workflow run is not itself a human
acceptance decision. The one-command release command captures the
`anomaly report --json` output of Quoin 0.46.0. Read every listed anomaly,
including items that are open, unassessed, or closed as `wont-fix`, and inspect every
unreadable document path. The owner must explicitly account for each anomaly
or unreadable path; the command does not accept one automatically. Keep the
report even when Quoin exits 1 because it found an unreadable document.

If your process produces an evidence-status or SOUP report, review it against
the decision boundary and its claims with the relevant owner. Pass an existing
report to the release command with `--evidence-status <file>` or
`--soup-report <file>` only when the owner wants it considered. The command
does not present those files for review. The owner must generate and read the
anomaly, evidence-status, and SOUP reports before invoking `release`; invoking
that command records the owner's approval choice as part of the release.
When the owner needs a separate presentation followed by a decision, use the
[manual release-decision workflow](how-to-release.md#by-hand), which returns a
presentation before the owner submits a separate `decide` request.

To retain test evidence from CI, declare a suite in
`spec/evidence/suites.md` and make the CI job retain its JUnit result file as a
workflow artifact. After downloading the result from the selected successful
workflow run, record it in the repository evidence store:

```sh
mkdir -p "$HOME/release-state"
quoin evidence record --repo . --suite SUITE-001 \
  --tool "your-test-runner 1.0.0" --adapter junit \
  --results "$HOME/release-state/test-results.xml" \
  --timestamp 2026-11-25T00:00:00Z
quoin evidence audit --repo . --json > "$HOME/release-state/evidence-audit.json"
```

Replace the suite, tool version, file, and timestamp with the actual CI
result. Review the audit. If it reports a missing current mock inspection,
run `quoin evidence inspect-mocks --repo . --suite SUITE-001` for that suite
and repeat the audit. Retain the inspection and audit results with the run.
Commit the generated record under `spec/evidence/runs/` with the project
evidence and identify that commit as the release baseline. Create release
history for that exact baseline:

```sh
cat > "$HOME/release-state/release-history-request.json" <<EOF
{
  "protocol": "engineering-assurance.release-history-request/v1",
  "repository": "$PWD",
  "baseline_commit": "$(git rev-parse HEAD)",
  "previous_release_tag": null,
  "records_dir": "spec/evidence/change-assurance/records"
}
EOF
engineering-assurance release-history --request - \
  < "$HOME/release-state/release-history-request.json" \
  > "$HOME/release-state/release-history.json"
```

Generate the clause-binding report with Quire's clause-set evaluator. Select
the module that contains the clause set the owner chose, its authority, set
id, exact version, and any applicable context dimensions. The command writes
the JSON binding report Quoin reads:

```sh
QUIRE_MODULE=/absolute/path/to/selected-module
QUIRE_AUTHORITY=your-authority-id
QUIRE_SET=your-set-id
QUIRE_VERSION=1.0.0
quire clauses evaluate --module "$QUIRE_MODULE" \
  --authority "$QUIRE_AUTHORITY" \
  --set "$QUIRE_SET" \
  --version "$QUIRE_VERSION" \
  --format json > "$HOME/release-state/binding.json"
```

Replace the example values with the selected module directory and exact
clause-set identifiers. If the selected module references other modules,
repeat `--module` for the dependency roots as well so Quire loads the closed
module set. Add one `--context key=value` option for each fact
needed to evaluate applicability. Review the report's `binding`,
`not_binding`, and `unresolved` outcomes; an unresolved clause names missing
context and remains unresolved until you evaluate it with that fact declared.
For selecting applicable clause sets and facts, use the policy and context
owned by the project. The guide `docs/how-to-capture-release-evidence.md` at tag
`v0.46.0` of the Quoin repository describes the suite registry and snapshot
inputs.

Generate the snapshot for the same baseline commit. The timestamp makes this
new output path; Quoin requires that `--out` name a file that does not exist.
If the generated name already exists, change its timestamp suffix. Keep these
shell variables for the release command below:

```sh
BASELINE=$(git rev-parse HEAD)
SNAPSHOT="$HOME/release-state/release-snapshot-$BASELINE-$(date -u +%Y%m%dT%H%M%SZ).json"
"$QUOIN_0_46" release snapshot --repo . \
  --baseline-commit "$BASELINE" \
  --history "$HOME/release-state/release-history.json" \
  --binding "$HOME/release-state/binding.json" \
  --as-of 2026-11-25T00:00:00Z \
  --out "$SNAPSHOT"
```

Read its `coverage`,
`evidence_freshness`, `open_findings`, `soup`, and `anomalies` sections. These
are reported evidence states for owner review, not a sufficiency verdict.
Give the resulting file to the release command with `--snapshot`; the command
commits that exact file beside the release record, and the signed tag binds
the release commit containing it. Do not use the default snapshot when the
release needs the Quoin evidence report.

## 4. Decide, sign, and verify

Finish and commit the release content first. The release command requires a
clean working tree and a full clone. `v1.0.0` is an example tag; choose a new
tag for the repository. The named decision owner must read the reports and
decide that they are acceptable before running this command. Pass the snapshot
created for the selected baseline:

```sh
engineering-assurance release v1.0.0 \
  --quoin "$QUOIN_0_46" \
  --snapshot "$SNAPSHOT" \
  --evidence-status "$HOME/release-state/evidence-status.json" \
  --soup-report "$HOME/release-state/soup-report.json"
```

Omit either optional report flag when no such report applies. The command
records the approval choice, creates a release commit and signs its tag. It
does not pause to display supplied report files for a separate review. It
runs `release-verify` before pushing the tag. Use `--no-push` to make and
verify the local tag without pushing it. Follow [Release](how-to-release.md)
for the manual command sequence, separate presentation and decision, optional
evidence inputs, second signatures, and refusal details.

Check the JSON result. A successful result has `"status":"released"` and
identifies the tag, release commit, baseline commit, record and snapshot paths,
and whether the tag was pushed. The baseline is the release commit's single
parent. The `release-verify` result also names the approver and signature
meaning. A successful result has status `released`. If the one-command
wrapper refuses the release during its in-process verification, it removes
the local tag and returns a CLI error with a code and message; that error has
no `reasons` field. For a tag that exists, request the standalone verifier to
obtain its structured `status` and `reasons` result:

```sh
cat > "$HOME/release-state/release-verify-request.json" <<EOF
{
  "protocol": "engineering-assurance.release-verify-request/v1",
  "repository": "$PWD",
  "tag": "v1.0.0",
  "record_path": "release/v1.0.0.md",
  "allowed_signers": "$PWD/.engineering-assurance/allowed_signers"
}
EOF
engineering-assurance release-verify --request - \
  < "$HOME/release-state/release-verify-request.json" \
  > "$HOME/release-state/release-verify.json"
jq '{status, reasons, approver, meaning, baseline_commit}' \
  "$HOME/release-state/release-verify.json"
```

Use the actual record path emitted by the release step and the trust file
prepared in step 3. A `not_released` result names verification reasons; resolve
them before treating the tag as verified.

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

To test this guide with a person who did not build the product, use the
[session page](session-first-signed-release.md).
