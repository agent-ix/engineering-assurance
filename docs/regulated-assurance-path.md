---
type: how-to
title: Regulated assurance path
description: Record a human-owned assurance decision with the public baseline toolchain.
---

# Regulated assurance path

Use this path to present engineering records to a named release owner.

## Intended use and boundary

Engineering Assurance supplies artifact schemas and Git-based checks for a
Baseline and signed Release. Quoin and Quire provide safety records, reports,
dossier documents, and exports.

The public baseline uses Git, GitHub rulesets and attestations, public Sigstore,
and stock `ssh-keygen`.

People assign safety classes and decide risk acceptance, evidence sufficiency,
and release approval.
They do not determine product safety or compliance.

## Prepare the project

Install Engineering Assurance, Quoin, Quire, and required modules as described
in the [repository README](../README.md#install). Choose a repository boundary
and name its risk and release owners.

Author requirements, the hazard-to-harm chain, controls, estimates, and risk
policy. Record each safety class with its human assignee and rationale.

Validate the authored records with Quire and review the traceability matrix:

```sh
quire validate --scope . 'spec/**/*.md'
quire matrix --strict
```

Give Quoin a person-authored policy to report class-driven activities:

```sh
quoin class obligations --class-policy <policy-file> <scope>
```

## Assemble release evidence

Create SOUP records from the software inventory. Review the report with its
clause binding and evaluation date.

```sh
quoin soup promote <sbom-file>
quoin soup report --binding <binding-file> --as-of <RFC-3339-time>
```

Check anomalies against Git history and review the risk summary. Keep unresolved
items visible to the release owner.

```sh
quoin anomaly check <scope>
quoin risk-summary <scope>
```

Then complete the change-assurance review and its signed approval tag.

Prepare the evidence-status, SOUP report, anomaly list, risk summary, residual-risk evaluation, risk management review, and release snapshot. Engineering Assurance reads these files as supplied.

## Record and verify the release

Use `release-history` to list changes since the previous release. Present the
release inputs through the human-gated `release-decision` workflow. The owner
chooses release or reject and names each accepted anomaly.

The workflow emits a Release record and tag message. The owner commits the
record and snapshot, signs the annotated tag, then runs `release-verify`.

Follow these steps:

1. Author the risk chain and record each human-owned decision.
2. Validate the documents and review the strict matrix.
3. Prepare SOUP records and review the report.
4. Check anomalies, then complete the signed change-assurance approval.
5. Present the Release record to its owner and verify the signed release tag.
6. Generate the dossier and export it through Quoin and Quire.

For dossier generation and export, pass each required module root with a
separate `--module <path>` option to both commands.

## Result

`release-verify` reports whether the signed tag, Release record, Baseline, and
release commit meet its checks. The result records the person's decision.

## Worked release example

Run this from a Git repository root with Engineering Assurance 0.11.1,
`ix-flow` 0.3.5 and an SSH signing key.

1. Commit a Baseline and the items it lists, for example
   `spec/baselines/BL-001.md`:

   ```markdown
   ---
   id: BL-001
   title: Example baseline
   type: Baseline
   name: example-service
   items:
     - path: spec/functional/FR-001.md
       kind: spec_artifact
   ---

   # Example baseline
   ```

2. Save the present request as `build/present.json`. Use absolute paths for
   `state_dir`, `skill_root`, `repository` and the input files. `state_dir` is
   an empty directory outside the repository. `skill_root` is the
   `assurance-onboarding` skill in the installed module.

   ```json
   {
     "protocol": "engineering-assurance.release-decision-request/v1",
     "operation": "present",
     "state_dir": "/path/to/state",
     "skill_root": "/home/you/.ix/filament/modules/engineering-assurance/skills/assurance-onboarding",
     "ix_flow_executable": "ix-flow",
     "run_id": "rel-1",
     "decision_owner": "alice@example.test",
     "repository": "/path/to/project",
     "baseline_path": "spec/baselines/BL-001.md",
     "baseline_commit": "<full commit id of step 1>",
     "snapshot_path": "release/snapshot.json",
     "release_id": "REL-1",
     "record_path": "release/REL-1.md",
     "anomalies": "/path/to/project/build/anomalies.json",
     "snapshot_file": "/path/to/project/build/release-snapshot.json"
   }
   ```

   Here `anomalies.json` is `{"anomalies": []}`. `evidence_status`,
   `soup_report` and the risk inputs are optional.

   ```sh
   engineering-assurance release-decision --request - < build/present.json
   ```

   The result has `"kind": "presentation"` and the run waits in
   `decision_ready`.

3. The decision owner chooses. Save `build/decide.json` with the same first
   eleven members, `"operation": "decide"`, and:

   ```json
   "choice": "release",
   "meaning": "approved for release"
   ```

   Leave out `release_id`, `record_path` and the input files. Name each
   unresolved anomaly in `accepted_anomalies`.

   ```sh
   engineering-assurance release-decision --request - < build/decide.json > build/decide.out
   ```

4. Commit the emitted record and the snapshot as the only change on top of the
   Baseline commit:

   ```sh
   mkdir -p release
   jq -j .release.document build/decide.out > release/REL-1.md
   cp build/release-snapshot.json release/snapshot.json
   git add release
   git commit -m "Release REL-1"
   ```

5. Complete the digest line of the tag message and sign the tag:

   ```sh
   blob=$(git rev-parse HEAD:release/REL-1.md)
   jq -j .release.tag_message build/decide.out |
     sed "s/^Approved-Record-Digest: git-blob:.*/Approved-Record-Digest: git-blob:$blob/" \
     > build/tag.txt
   git -c gpg.format=ssh -c user.signingkey="$HOME/.ssh/release" \
     tag -s -F build/tag.txt v1.0.0
   ```

6. Save `build/verify.json`. The allowed-signers file maps the decision owner
   to the signing key, as `alice@example.test <public key>`.

   ```json
   {
     "protocol": "engineering-assurance.release-verify-request/v1",
     "repository": "/path/to/project",
     "tag": "v1.0.0",
     "record_path": "release/REL-1.md",
     "allowed_signers": "/path/to/allowed_signers"
   }
   ```

   ```sh
   engineering-assurance release-verify --request - < build/verify.json
   ```

   The result has `"status": "released"` and the `approver`.

## Request schemas

The native `engineering-assurance` CLI publishes request schemas for the
release and approval commands below. Each command prints its own closed request
contract to standard output; `--schema request` does not execute a request.
Use these commands to inspect the fields before preparing JSON:

```sh
engineering-assurance release-history --schema request
engineering-assurance release-decision --schema request
engineering-assurance release-verify --schema request
engineering-assurance approval-tag --schema request
engineering-assurance producer-execute --schema request
engineering-assurance producer-execute --schema result
```

For each of the four release and approval commands, submit JSON text with
`--request '<json>'` or pass `--request -` to read JSON from standard input.
The schema and request options cannot be combined. The `--request` value is
JSON text; a path is not opened as a file. Other commands that accept
`--request` do not publish a schema and use the request contract in their
owning requirement.

Quoin's `evidence export-test-result` requires a caller-supplied subject. Pass
the required JSON subject array with `--subject`.
