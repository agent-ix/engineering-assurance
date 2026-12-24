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
templates. Install the `assurance-onboarding` skill for your agent as the
README describes. The release steps also need Quoin 0.46.0, which the README
installs beside the current release and names `$QUOIN_0_46`. See
[versions that work together](how-to-release.md#versions-that-work-together).

The install commands do not bring their own prerequisites. Have these first:
Node.js with npm, and an npm prefix that your user can write; a Rust toolchain
with `cargo`, and a C compiler and linker; Git, OpenSSH and `jq`.
Step 3 also uses `cargo-nextest` for a Rust repository. Install it with
`cargo install cargo-nextest --version 0.9.154 --locked`, the release this guide
was tried with.

### Versions this guide uses

The README names the CLI and module releases below. The plugin install command uses the version pinned by the `agent-ix` marketplace.

| Component | Release | Used for |
| --- | --- | --- |
| Engineering Assurance | 0.20.0 | the `engineering-assurance` commands |
| Engineering Assurance module | 0.20.0 | schemas and authoring files; the module of release 0.20.0 calls itself 0.9.0, later ones the release |
| Quoin | 0.53.0 | `quoin module` and `quoin evidence` |
| Quoin for the release steps | 0.46.0 | `$QUOIN_0_46`: `release snapshot`, and the anomaly report that `release` reads |
| Quire | 0.58.0 | `quire validate`, `quire matrix` and `quire clauses evaluate` |
| ix-flow | 0.3.5 | the release decision that `release` runs |
| Engineering Assurance agent plugin | 0.20.0 | the `assurance-onboarding` skill |

The 0.20.0 plugin names `no-applicable-work` as a possible result of [step 1](#1-inventory-before-writing). It means the inventory found no work that justifies an assurance artifact. `claude plugin list` shows the installed plugin version.

Standing of this table: the [2026-12-24 run record](first-signed-release-run.md) covers the CLI and module rows. The rehearsal used plugin 0.14.1. Use Quoin 0.46.0 for the release commands in this guide.

Use Git and OpenSSH with SSH signature support on the release and independent
verification hosts. Check `git --version` and `ssh -V`. The
[second computer](#5-verify-on-a-second-computer) needs fewer tools. Engineering Assurance
passes the signed tag's UTC timestamp to `ssh-keygen` as `verify-time` with a
trailing `Z`. An older OpenSSH may reject that form. OpenSSH 8.9p1 rejected it
in the software-key rehearsal, whereas OpenSSH 10.6p2 verified the same tag.
If the release command refuses with `release_not_verified` and an
`unverifiable` signature, check for this tool incompatibility and put a
compatible OpenSSH executable on `PATH` before retrying. A successful direct
Git signature check alone does not satisfy `release-verify`.

## 1. Inventory before writing

From the repository root, run the onboarding report once. `--module-root` is the
installed module directory, where the README's `quoin module install` put it:

```sh
engineering-assurance onboard-report \
  --module-root "$HOME/.ix/filament/modules/engineering-assurance" \
  --repo "$PWD"
```

The full report has these sections:

- `targetRepo`, `moduleRoot`, and `installedModuleVersion` identify the
  selected repository and module. These are the keys that `--json` prints. The
  full report of release 0.20.0 prints the first two as `Target repository:`
  and `Module root:` and shows no module version; `--summary` shows it.
- `relationship` explains that module schemas and templates are the source
  while the consuming repository's `spec/assurance/` holds project instances.
- `specAssurance` gives the instance path and lists existing artifacts.
- `workingExamples` links to real measurement collections and artifact
  instances and lists the module templates.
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
markers. The library is not on crates.io: take it from the Git repository
`agent-ix/ix-trace-rs` on GitHub, at the tag or revision that your repository's
dependency policy selects, such as `v0.1.3`. The
[Engineering Assurance manifest](../Cargo.toml) has an `ix-trace-rs` dependency
line to copy; leave out `optional` there. Import `implements` in the implementation module and `trace` in the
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

If Quire reports `semantic.duplicate-package`, check for multiple copies of a
module in its discovery paths. For an isolated run, pass the same explicit
`--module <directory>` options to both commands, listing each required module
and its dependencies once.

Confirm that `FR-001-AC-1` is `tagged`. The binder that the matrix lists is the
test's `#[trace]` line. `#[implements]` records which code the criterion covers;
it is not evidence and is not listed as a binder.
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
baseline. Release 0.20.0 does not create the directory of the key file, and on
an account that has no `~/.ssh` the command fails with
`release_setup_keygen_failed`. Create the directory first:

```sh
mkdir -p -m 700 "$HOME/.ssh"
```

Then the named release owner runs:

```sh
engineering-assurance release-setup
```

As written, this makes an `ed25519-sk` key and needs a FIDO2 security key;
without one it fails with `release_setup_keygen_failed`. On a machine without a
security key, add `--key-type ed25519 --key "$HOME/.ssh/release"` to make a
software key. To use a key that you already have, pass `--reuse --key <path>`.

In a terminal `ssh-keygen` asks for the passphrase of the new key, and an empty
answer makes a key without one. With no terminal and no askpass program, as in a
script or an agent run, it asks nothing and makes the key without a passphrase.
Anyone who can read such a software key file can sign a release with it.
`release-setup` then says so on standard error and reports `key_passphrase` as
`none`, also for a key that you pass with `--reuse`; releases up to 0.20.0 say
nothing. Check a software key before you trust
it. The first command prints `no passphrase` for a key without one, and the
second, run in a terminal, sets one:

```sh
ssh-keygen -y -P "" -f "$HOME/.ssh/release" >/dev/null 2>&1 && echo 'no passphrase'
ssh-keygen -p -f "$HOME/.ssh/release"
```

Review and merge the `.engineering-assurance/allowed_signers` change through
the repository's normal review process. Ensure the repository also has its
project-owned, committed `spec/soup/` inventory: one record for each third-party
component that the release relies on. If you need to add or change it, commit
that before the evidence run. A record is a file such as
`spec/soup/SOUP-001.md`:

```markdown
---
id: SOUP-001
title: "Trace marker library"
type: soup_record
object: soup_record
purl: "pkg:cargo/ix-trace-rs@0.1.3"
version: "0.1.3"
---
# Trace marker library

## Properties

| Field | Type | Multiplicity | Constraints |
| --- | --- | --- | --- |
| component_id | UUID | 1..1 | identity |
| purl | String | 1..1 | minLength: 1 |
```

To make records from a CycloneDX or SPDX inventory instead, run
`"$QUOIN_0_46" soup promote <inventory.json>`.
Then run CI on the candidate code,
record its result as described below, and commit the generated run record.
That final evidence commit is the baseline used for release history and the
snapshot. If any commit or merge changes the repository after you generate
the snapshot, set `BASELINE` to the new `HEAD`, regenerate the history, and
write the snapshot to a fresh `SNAPSHOT` path before releasing.

For each evidence run, keep the tested commit SHA, workflow run URL or ID, and
original test result alongside the Quoin record. The entries record captures
outcomes, suite, tool, and timestamp. Retain the source run and tested revision
in your project's evidence record. A successful workflow run is not itself a
human acceptance decision. The one-command release command captures the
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
anomaly report before invoking `release`, and also read an evidence-status or
SOUP report that the owner wants considered; invoking that command records the
owner's approval choice as part of the release.
When the owner needs a separate presentation followed by a decision, follow the
v0.20.0 manual release instructions linked under [Install](../README.md#1-install-the-toolchain).
Use the anomaly report from step 4 as the manual request's `anomalies`
input. Skip the manual's command that creates an example snapshot. Set
`snapshot_file` to `$SNAPSHOT` and use that same file as the source when
copying the snapshot into the release commit. The presentation from v0.20.0 has
`kind: "presentation"` and `snapshot.phase: "decision_ready"`. The
`presentation_sha256` field in the current manual belongs to v0.21.0 and later.

To retain test evidence from CI, declare a suite in `spec/evidence/suites.md`:

```markdown
---
id: SUR-001
type: SuiteRegistry
title: "Release evidence suites"
---
# SUR-001: Release evidence suites

## Suites

| ID | Name | Command | Tool | Evidence Kind |
| --- | --- | --- | --- | --- |
| SUITE-001 | Library tests | `cargo nextest run --profile ci` | cargo-nextest | Unit |
```

Make the CI job retain its test result file as a workflow artifact. For Rust,
cargo-nextest writes a JUnit file. Add this to
`.config/nextest.toml`; `cargo nextest run --profile ci` then writes
`target/nextest/ci/junit.xml`:

```toml
[profile.ci.junit]
path = "junit.xml"
```

If your repository has no CI job yet, create one in your CI system that checks
out the candidate commit, installs the Rust toolchain and nextest, and runs
`cargo nextest run --profile ci` from the repository root. In GitHub Actions,
add an `actions/upload-artifact@v4` step with `if: ${{ !cancelled() }}`,
artifact name `nextest-junit`, and path `target/nextest/ci/junit.xml` so the
result is available even when tests fail. Download it from that run before
transcribing the entries. For a local rehearsal, the same test command produces
the file. Record the tested SHA and identify the run as local.

Quoin binds a result to a criterion only through a trace id in the result. It
reads one from a JUnit test case that has
`<property name="trace" value="FR-001-AC-1"/>`. nextest writes no such property,
and `#[trace]` does not add one, so recording its file with `--adapter junit`
binds nothing. Write the outcomes as entries instead. Make one entry for each
tagged test: `symbol` is the test's name, `outcome` is what the JUnit file of the
CI run says (`pass`, `fail`, `error` or `skip`), and `traceIds` holds the ids of
the test's `#[trace]` line. `cargo test` writes no JUnit file; if that is what
CI runs, `outcome` is `pass` for a `test <name> ... ok` line of its output and
`fail` for a `FAILED` line.

```sh
mkdir -p "$HOME/release-state"
```

For the example above, save this as
`$HOME/release-state/test-results.json`:

```json
{"entries": [{"symbol": "tests::add_sums_two_integers", "outcome": "pass", "traceIds": ["FR-001-AC-1"]}]}
```

Then record the run in the repository evidence store:

```sh
RUN_TIME='<end of the CI run, such as 2026-01-31T12:00:00Z>'
quoin evidence record --repo . --suite SUITE-001 \
  --tool "cargo-nextest 0.9.154" --adapter entries \
  --results "$HOME/release-state/test-results.json" \
  --timestamp "$RUN_TIME" --json
quoin evidence audit --repo . --json > "$HOME/release-state/evidence-audit.json"
```

Replace the suite, tool version, entries, and `RUN_TIME` with those of the
actual CI result. The record's output names your criterion under `bound`; if it
is empty, the entries carry no trace id that a requirement states. Review the
audit. If it reports a missing current mock inspection,
run `quoin evidence inspect-mocks --repo . --suite SUITE-001` for that suite
and repeat the audit. Retain the inspection and audit results with the run.
Commit the generated records under `spec/evidence/` with the project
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

### Bind clauses and generate the release snapshot

Quoin 0.46.0 requires a binding report to build this snapshot. If the owner has
no applicable clause set, retain the run, audit, and history separately. If
the owner requires a Quoin snapshot, resolve the binding input before
proceeding. If the owner approves a release with the default snapshot, skip
the rest of this section and proceed to step 4. The default snapshot contains
the tag and baseline.

Generate the clause-binding report with Quire's clause-set evaluator. The owner
chooses the clause set: its authority, set id, exact version, and any context
dimensions. Quire needs `--module` for the module that holds the set and for
every module that one references. This example evaluates `nist/sp800-53@5.2.0`
at `baseline=low`, with the modules that `quoin module ensure-defaults`
installs. It shows the shape of the command and is no advice on what applies to
your product:

```sh
MODULES="$HOME/.ix/filament/modules"
quire clauses evaluate \
  --module "$MODULES/spec-objects-security" \
  --module "$MODULES/spec-artifacts-iso" \
  --module "$MODULES/spec-artifacts-process" \
  --module "$MODULES/spec-objects-architecture" \
  --module "$MODULES/spec-objects-safety" \
  --module "$MODULES/spec-objects-business" \
  --authority nist --set sp800-53 --version 5.2.0 \
  --context baseline=low \
  --format json > "$HOME/release-state/binding.json"
```

Replace the set and modules with the owner's choice. Add one
`--context key=value` option for each fact needed to evaluate applicability. Review the report's `binding`,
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
  --as-of "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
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
clean working tree and a full clone. Check `git status --short` after the
evidence commit. Keep generated files outside the checkout or ignore the build
output directory, such as `/target/` for Rust. Choose a new tag for the
repository, such as `v1.0.0`. The named decision owner must read the reports and
decide that they are acceptable before running this command. Pass the Quoin
snapshot created for the selected baseline. If the owner approved using the
default snapshot, omit the `--snapshot "$SNAPSHOT"` line and the preceding
line's continuation backslash.

First print the anomaly report that the command will read, and read it:

```sh
"$QUOIN_0_46" anomaly report --json > "$HOME/release-state/anomaly-report.json"
cat "$HOME/release-state/anomaly-report.json"
```

Then release:

```sh
engineering-assurance release v1.0.0 \
  --quoin "$QUOIN_0_46" \
  --snapshot "$SNAPSHOT"
```

No step of this guide makes an evidence-status or a SOUP report. If you have one
that the owner wants considered, add `--evidence-status <file>` or
`--soup-report <file>`; a file that does not exist is refused with
`release_input_unreadable`. The command
records the approval choice, creates a release commit and signs its tag. It
does not pause to display supplied report files for a separate review. It
runs `release-verify` before pushing the tag. Use `--no-push` to make and
verify the local tag without pushing it. See [Release](how-to-release.md)
for optional evidence inputs, second signatures, and refusal details.

Check the JSON result. A successful result has `"status":"released"` and
identifies the tag, release commit, baseline commit, record and snapshot paths,
and whether the tag was pushed. The baseline is the release commit's single
parent.

The release commit and the record are reachable only through the tag: the
command moves no branch and leaves your work tree at the baseline, so
`release/v1.0.0.md` is not on disk. Read them from the tag with
`git log -1 v1.0.0` and `git show v1.0.0:release/v1.0.0.md`; the snapshot is
`git show v1.0.0:release/v1.0.0.snapshot.json`.

The `release-verify` result also names the approver and signature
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

## 5. Verify on a second computer

The check above runs where the release was made and trusts the list in the
releasing clone. To verify independently, another person repeats it on their own
computer, with a list of signers that they got outside the repository.

That computer needs Git, OpenSSH, `jq` and the `engineering-assurance` command.
The `cargo install` command of the [README](../README.md#install) installs the
command; it needs Rust with `cargo`, a C compiler and linker, and the network.
Node.js, Quoin, Quire, ix-flow and a signing key are not needed.

First get the repository with its tags. Clone it from your Git server. If the
second computer cannot reach the server, check out the release branch on the
releasing computer and run `git bundle create release.bundle HEAD main v1.0.0`,
with your branch and tag. Carry the file over and clone that file. Do not bundle
with `--all`: it also takes your other local branches and your stash. The clone
must be complete, not shallow, and owned by the user who verifies.

```sh
REPOSITORY_URL='<URL of the repository, or the path of release.bundle>'
git clone "$REPOSITORY_URL" "$HOME/release-check"
```

Then make the trusted signer list. Do not take it from the clone, from
`release.bundle` or from a page of the repository: whoever can change those can
list their own key.

1. Decide which people may approve a release of this project. That decision is
   yours, not the repository's.
2. Get the public key file (`release.pub`, never the private key) from each of
   them directly, for example on a removable drive or by a message from an
   account that you already know is theirs. For a signer who passed
   `--reuse --key <path>` in step 3, the file is `<path>.pub`.
3. Confirm it over a second route, in person or in a call. The signer runs
   `ssh-keygen -lf "$HOME/.ssh/release.pub"` and reads out the fingerprint; you
   compare it with the fingerprint of the file that you got.

Save the file as `$HOME/release-trust/release.pub`. The signer is named by the
email address in the release record, which is their git `user.email` unless they
chose another with `--principal`:

```sh
mkdir -p "$HOME/release-trust" "$HOME/release-state"
ssh-keygen -lf "$HOME/release-trust/release.pub"
SIGNER='<email address of the signer>'
printf '%s %s\n' "$SIGNER" "$(cat "$HOME/release-trust/release.pub")" \
  > "$HOME/release-trust/allowed_signers"
```

Add one line for each further signer. The project can keep a verifier policy or
an enrollment file beside its list
([how strong a signature must be](how-to-verify-a-signature.md#set-how-strong-a-signature-must-be)).
If it does, get your own reviewed copy the same way and put it beside your list;
without it your check is not as strict as the project's.

Now verify. This step needs no network for a tag with an SSH signature. Use your
tag and its record path:

```sh
cd "$HOME/release-check"
cat > "$HOME/release-state/release-verify-request.json" <<EOF
{
  "protocol": "engineering-assurance.release-verify-request/v1",
  "repository": "$PWD",
  "tag": "v1.0.0",
  "record_path": "release/v1.0.0.md",
  "allowed_signers": "$HOME/release-trust/allowed_signers"
}
EOF
engineering-assurance release-verify --request - \
  < "$HOME/release-state/release-verify-request.json" \
  > "$HOME/release-state/release-verify.json"
jq '{status, reasons, approver, meaning, baseline_commit}' \
  "$HOME/release-state/release-verify.json"
```

Expect `"status": "released"` with an empty `reasons` list, a signer that you
listed as `approver` and `approved for release` in `meaning`. Compare
`baseline_commit` with the commit that you were told was released. A
`not_released` result means that the tag is not verified against your list. If
the key that signed it is not on your list, ask the signer; do not copy the key
from the repository to make the check pass.

## If you find a gap

Record the exact command, repository revision, workflow run (if applicable),
expected result, and observed result. Keep the report and evidence with the
repository's authorized records. File the gap with the team that owns the
affected behavior or specification, and link it to the release or onboarding
work that exposed it. Do not add operational evidence, private research, or
workstation paths to this public repository.

To test this guide with a person who did not build the product, use the
[session page](session-first-signed-release.md).

To run the commands of this guide by machine, from the root of an Engineering
Assurance checkout with Docker:
`docker build --pull --no-cache --progress=plain -f tests/guide_run/Dockerfile .`
It takes the command blocks from this text, releases a new example repository
with a throwaway software key and verifies the release in a second container
that does not hold the key. It does not install or run the agent skill, and its
result is not the acceptance of a person.
