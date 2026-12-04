---
type: how-to
title: Release a baseline
description: Present a release to its decision owner, sign the release tag and verify it.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Release a baseline

Take a committed Baseline from presentation to a verified, signed release tag.

## Before you start

You need Engineering Assurance, `ix-flow`, `jq`, Git, an SSH signing key at
`$HOME/.ssh/release` and the `assurance-onboarding` skill from the installed
`engineering-assurance` module (`quoin module ensure-defaults` installs it under
`$HOME/.ix`; change `skill_root` below if you set `IX_HOME`). Run each command
from the root of your Git repository.

The snapshot file in this example is a stand-in. Use the output of
`quoin release snapshot` instead if you also want Quoin's `release-record`
dossier document, which reads no other format.

The decision owner is `alice@example.test` in this example. The person who holds
that identity makes the choice and signs the tag.

## Release with two commands

Once per repository and maintainer, make a hardware-backed signing key (touch it
when it blinks), list it in `.engineering-assurance/allowed_signers` and set
git to sign with it:

```sh
engineering-assurance release-setup
```

Commit the changed `allowed_signers` through a pull request. For each release,
with the Baseline committed at `HEAD` and a clean working tree:

```sh
engineering-assurance release v1.0.0 --baseline spec/baselines/BL-001.md
```

The command presents and decides the release for you as the decision owner
(`user.email`, or `--decision-owner`), builds the release commit on top of the
Baseline commit without moving your branch, signs the tag (one key touch),
checks it with `release-verify` and pushes only the tag. `--no-push` stops after
the local check. A repository whose record sink is `none` and whose only CI is
the tag attestation needs nothing else: the signed tag is the approval.

`--key-type` goes to `ssh-keygen` unchanged, so `release-setup --key-type
ed25519 --key <path>` makes a software key for a machine without a security key.

## By hand

The steps below do the same work with the individual commands.

## Steps

1. Commit a Baseline and the items it lists. Save this as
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

   ## Purpose

   The configuration items of the example release.

   ## Items

   `spec/functional/FR-001.md` is the requirement this release implements.
   ```

2. Prepare the inputs and the present request:

   ```sh
   mkdir -p build "$HOME/release-state"
   echo '{"anomalies": []}' > build/anomalies.json
   echo '{"note": "release snapshot"}' > build/release-snapshot.json
   cat > build/present.json <<EOF
   {
     "protocol": "engineering-assurance.release-decision-request/v1",
     "operation": "present",
     "state_dir": "$HOME/release-state",
     "skill_root": "$HOME/.ix/filament/modules/engineering-assurance/skills/assurance-onboarding",
     "ix_flow_executable": "ix-flow",
     "run_id": "rel-1",
     "decision_owner": "alice@example.test",
     "repository": "$PWD",
     "baseline_path": "spec/baselines/BL-001.md",
     "baseline_commit": "$(git rev-parse HEAD)",
     "snapshot_path": "release/snapshot.json",
     "release_id": "REL-1",
     "record_path": "release/REL-1.md",
     "anomalies": "$PWD/build/anomalies.json",
     "snapshot_file": "$PWD/build/release-snapshot.json"
   }
   EOF
   engineering-assurance release-decision --request - < build/present.json
   ```

   The result has `"kind": "presentation"` and the run waits in
   `decision_ready`. `evidence_status`, `soup_report` and the risk inputs are
   optional.

3. Record the decision owner's choice. Name each unresolved anomaly in
   `accepted_anomalies`.

   ```sh
   jq 'del(.release_id, .record_path, .anomalies, .snapshot_file)
       + {operation: "decide", choice: "release", meaning: "approved for release"}' \
     build/present.json > build/decide.json
   engineering-assurance release-decision --request - \
     < build/decide.json > build/decide.out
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

6. Map the decision owner to the signing key and verify the tag:

   ```sh
   printf '%s %s\n' 'alice@example.test' "$(cat "$HOME/.ssh/release.pub")" \
     > build/allowed_signers
   cat > build/verify.json <<EOF
   {
     "protocol": "engineering-assurance.release-verify-request/v1",
     "repository": "$PWD",
     "tag": "v1.0.0",
     "record_path": "release/REL-1.md",
     "allowed_signers": "$PWD/build/allowed_signers"
   }
   EOF
   engineering-assurance release-verify --request - < build/verify.json
   ```

## Result

The verification result has `"status": "released"`, the `approver` and an empty
`reasons` list.
