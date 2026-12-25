---
type: how-to
title: Release
description: Present a release to its decision owner, sign the release tag and verify it.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Release

Take the committed `HEAD` from presentation to a verified, signed release tag.

## Before you start

You need Engineering Assurance, Quoin 0.46.0, `ix-flow`, `jq`, Git, an SSH
signing key at `$HOME/.ssh/release` and the `assurance-onboarding` skill from the installed
`engineering-assurance` module (`quoin module ensure-defaults` installs it under
`$HOME/.ix`; change `skill_root` below if you set `IX_HOME`). Run each command
from the root of your Git repository.

### Versions that work together

Install Quoin 0.46.0 outside your repository, beside the Quoin you already use:

```sh
npm install --prefix "$HOME/.local/share/quoin-0.46.0" @agent-ix/quoin@0.46.0
export QUOIN_0_46="$HOME/.local/share/quoin-0.46.0/node_modules/.bin/quoin"
```

Quoin 0.46.0 is the last Quoin release with the commands that a release runs.
They moved to Dossier in Quoin 0.47.0. Use this Quoin release for each step:

| Step | Quoin release |
| --- | --- |
| `engineering-assurance release` | 0.46.0, named with `--quoin` |
| `anomaly report` and `release snapshot` | 0.46.0 |
| [`assurance-package prepare`](how-to-prepare-a-release-assurance-package.md) | 0.46.0, its native executable |
| [`record-events.yml`](how-to-connect-a-workflow-engine.md) | 0.45.x or 0.46.x, as `quoin-version` |
| `module` and `evidence` commands | 0.53.0 |

With a later Quoin, `release` stops with `release_quoin_command_missing` before
it signs anything. The message gives the install command above and the `--quoin`
option to add.

### What the release contains

The release is the commit you tag: its single parent is the baseline commit, and
the release commit adds only the release record and the evidence snapshot. No
document lists the items of a release; the commit fixes every byte.

The snapshot file in this example is a stand-in. Use the output of
`"$QUOIN_0_46" release snapshot` instead if you also want Quoin's `release-record`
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
with the release content committed at `HEAD`, a full clone and a clean working
tree:

```sh
engineering-assurance release v1.0.0 --quoin "$QUOIN_0_46"
```

The command runs `anomaly report --json` of that Quoin at `HEAD`, presents the
report to you as the decision owner (`user.email`, or `--decision-owner`), builds the
release commit on top of `HEAD` without moving your branch, signs the tag (one
key touch), checks it with `release-verify` and pushes only the tag. `--no-push`
stops after the local check. A repository whose record sink is `none` and whose
only CI is the tag attestation needs nothing else: the signed tag is the
approval.

The report lists every anomaly Quoin carries: not closed, closed as `wont-fix`,
or unassessed in any status. The command refuses until you name each one with
`--accept-anomaly <id>`, and each document Quoin could not read with
`--accept-anomaly <path>`. Accepting is your act; the command never infers it:

```sh
engineering-assurance release v1.0.0 --quoin "$QUOIN_0_46" \
  --accept-anomaly AN-001 --accept-anomaly spec/anomalies/AN-003.md
```

The release name is the last segment of the `origin` URL (`git remote get-url
origin`, without a trailing `/` or `.git`). Where that segment is only
`origin`, as with a local mirror `origin.git`, the name is the folder name of
the working tree. Pass `--name` when there is no origin or you want another
name. `--quoin` names the Quoin executable; without
it the command runs the `quoin` on `PATH`.
`--evidence-status` and `--soup-report` take the matching Quoin files; without
them the decision shows "not provided".

If the command refuses, you can run it again for the same tag and commit. It
reads every report again and names on stderr what changed since the last try.
Once you have accepted the release, for example when only the signing failed,
other reports are refused with `release_decision_changed`: give the same ones,
or release from a new commit or with another tag.

`--key-type` goes to `ssh-keygen` unchanged, so `release-setup --key-type
ed25519 --key <path>` makes a software key for a machine without a security key.
`ssh-keygen` asks for a passphrase in a terminal; with no terminal and no askpass
program it makes the key without one. `release-setup` then warns on standard
error and reports `key_passphrase` as `none`; set one with
`ssh-keygen -p -f <path>` before you commit the signer list.

### Which SBOM the workflow signs

`--sbom <file> --sbom-path <path>` puts your SBOM in the release commit and
binds its digest in the release record. The file must be a CycloneDX JSON
document of version 1.3 to 1.7; anything else is refused with
`release_sbom_invalid` before you are asked to sign.

The release attestation workflow makes its CycloneDX statement over one SBOM:

- with `--sbom`, over those exact bytes from the release commit;
- without it, over the SBOM the workflow generates from the release files.

The workflow log of the job `attest` names which one it used. That job also
compares the release files it downloads with the list the job `verify` made, and
signs nothing when they differ.

### Add a second signature to a release

```sh
engineering-assurance release v1.0.0 --quoin "$QUOIN_0_46" \
  --second-signature-key "$HOME/.ssh/release-companion"
```

The option takes the absolute path of a second key that
`.engineering-assurance/allowed_signers` lists for the decision owner. See
[add a second signature](how-to-sign-a-change-approval.md#add-a-second-signature).
When the signature cannot be made or does not verify, the command removes the
tag it wrote, pushes nothing and fails with `release_second_signature_failed`.
Run the command in a terminal for `ssh-keygen` to ask for the key's passphrase,
or hold the key in `ssh-agent`. Without either, the command fails at once.
The key raises the tag's tier only when the enrollment file names it as the
decision owner's `companion`.

Every machine that verifies the tag needs an `ssh-keygen` that reads the second
key's type; `mldsa44-ed25519` needs OpenSSH 10.4 or later. This includes CI. A
tag attestation job on `ubuntu-24.04` with its system OpenSSH does not accept a
tag with such a second signature, nor any tag from a person with an enrolled
companion key.

## By hand

The steps below do the same work with the individual commands.

1. Commit the content to release. The commit you present is the baseline commit.

2. Capture the anomaly report. Quoin exits 1 when it could not read an anomaly
   document and still writes the report, so keep the file whatever the exit
   status:

   ```sh
   mkdir -p build "$HOME/release-state"
   "$QUOIN_0_46" anomaly report --json > build/anomalies.json || true
   test -s build/anomalies.json
   ```

3. Prepare the snapshot and the present request:

   ```sh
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
     "name": "example-service",
     "baseline_commit": "$(git rev-parse HEAD)",
     "snapshot_path": "release/snapshot.json",
     "release_id": "REL-1",
     "record_path": "release/REL-1.md",
     "anomalies": "$PWD/build/anomalies.json",
     "snapshot_file": "$PWD/build/release-snapshot.json"
   }
   EOF
   engineering-assurance release-decision --request - \
     < build/present.json > build/present.out
   jq . build/present.out
   ```

   The result has `"kind": "presentation"` and the run waits in
   `decision_ready`. `anomalies` is required. `evidence_status`, `soup_report`
   and the risk inputs are optional.

   If a file changes before the decision, run the command again with the same
   run id. It shows the files as they are now and lists under `replaced` which
   inputs changed. After a decision, other content is refused: decide in a new
   run with another `run_id`.

   A run that a version before 0.21.0 left open must be presented again before
   the choice. `release-decision` refuses the choice until then with
   `release_presentation_outdated`; `feature-risk-rating` does not refuse it, so
   run its `present` again yourself.

4. Record the decision owner's choice. Name every anomaly the report lists and
   every unreadable path in `accepted_anomalies`. `presentation_sha256` says
   which presentation the choice was made on, and an earlier one is refused:

   ```sh
   jq --arg shown "$(jq -r .presentation_sha256 build/present.out)" \
     'del(.release_id, .record_path, .anomalies, .snapshot_file)
       + {operation: "decide", choice: "release", meaning: "approved for release",
          accepted_anomalies: [], presentation_sha256: $shown}' \
     build/present.json > build/decide.json
   engineering-assurance release-decision --request - \
     < build/decide.json > build/decide.out
   ```

5. Commit the emitted record and the snapshot as the only change on top of the
   baseline commit:

   ```sh
   mkdir -p release
   jq -j .release.document build/decide.out > release/REL-1.md
   cp build/release-snapshot.json release/snapshot.json
   git add release
   git commit -m "Release REL-1"
   ```

6. Complete the digest line of the tag message and sign the tag:

   ```sh
   blob=$(git rev-parse HEAD:release/REL-1.md)
   jq -j .release.tag_message build/decide.out |
     sed "s/^Approved-Record-Digest: git-blob:.*/Approved-Record-Digest: git-blob:$blob/" \
     > build/tag.txt
   git -c gpg.format=ssh -c user.signingkey="$HOME/.ssh/release" \
     tag -s -F build/tag.txt v1.0.0
   ```

7. Map the decision owner to the signing key and verify the tag:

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

## Add a change report to a release

A release can carry its standalone change report in the release commit, so the
signed tag binds the report the same way it binds the snapshot. Without one,
`release-verify` reports `"change_report": "absent"` and the release is checked
as above. The choice is made per release, by hand: the `release` command does not
place a report.

1. List what changed since the previous release. `previous_release_tag` names the
   tag of the previous release, and `baseline_commit` is the commit you present
   for this one:

   ```sh
   cat > build/changes.json <<EOF
   {
     "protocol": "engineering-assurance.release-changes-request/v1",
     "repository": "$PWD",
     "baseline_commit": "$(git rev-parse HEAD)",
     "previous_release_tag": "v1.0.0",
     "max_paths": 1000
   }
   EOF
   engineering-assurance release-changes --request - < build/changes.json
   ```

   The result lists the changed paths (`added`, `modified`, `deleted` or
   `renamed`), the evidence run records added since the previous release and the
   `previous_baseline_commit`. It does not say whether a change matters; the
   report that reads it does. A first release has no previous release, and the
   command refuses it.

2. Write the report with the tool that renders it. Its body must hold one
   `## Releases` heading with these two list items, each a full commit id:

   ```markdown
   ## Releases

   - Previous baseline: `<previous_baseline_commit>`
   - Current baseline: `<baseline_commit>`
   ```

3. Name the report and the previous tag in the release record, next to
   `snapshot_path`, and commit the report with the record and the snapshot:

   ```yaml
   previous_release_tag: v1.0.0
   change_report_path: release/REL-2.changes.md
   ```

   `change_report_path` needs `previous_release_tag`, and it must differ from the
   record, the snapshot and any SBOM path.

`release-verify` then reports `change_report` with the report's `path` and a
`status`: `present`, or the first failed check of `change_report_missing` (the
release commit does not add the file as a regular file), `change_report_previous_invalid`
(the previous tag is not a release commit that the current baseline follows) or
`change_report_mismatch` (the two baselines in the report differ from git's; the
result gives `expected` and `found`). A failed check is also a reason for
`not_released`. The command reads only these two identifiers; the rest of the
report is for its readers. `offline-verify` applies the same checks to the Git objects and gives the same reasons.

## Issue a release while its key is valid

An attestation or a signed release statement is a new action, so the key that
signed the release tag must be valid when it is issued. The release attestation
workflow and `gitlab-release-sign` check this at the time of their run, whatever
date the tag claims. For a `cert-authority` entry, the signer's certificate must
be valid then too: run them while the certificate is valid, also when you run
them again. The workflow needs one more hour of validity, because it signs after
the check. A tag with a second signature needs both keys valid at that time.

Call the workflow at a version after v0.20.0: in v0.17.5 to v0.20.0 its job
`windows-sbom` fails, so these versions attest nothing.

If a check fails, nothing is issued. The workflow log and the message of
`gitlab-release-sign` give the reason and what it means:

| Reason | Meaning |
| --- | --- |
| `signer_not_current` | A key signed the tag while it was valid and is outside its dates now. `gitlab-release-sign` refuses with `gitlab_release_sign_signer_not_current`. |
| `signer_expires_soon` | Only in the workflow and in the check below: a key or certificate is valid now, but ends within one hour. |
| `untrusted_signer` | The list does not name the key, or the key was outside its dates at the date the tag claims. A tag signed after the key expired gives this reason. |
| `second_signature_bad` | The same for the second signature, or it is malformed. |
| `signer_check_incomplete` | The check of the dates did not finish. This says nothing about the key: run it again. |
| `gitsign_signer_not_accepted` | A gitsign signer has no entry with dates in the list. Sign the tag with a listed SSH key. |

For the last four, `gitlab-release-sign` refuses with
`gitlab_release_sign_not_released`.

### Sign the release tag again

If the key is the reason, the same person signs the tag again with a key that is
valid now. `engineering-assurance release` does not do this: it refuses a tag
that exists. If another person decides now, make a new release, because the
release record names the person who decides.

1. If the person has no other listed key that is valid now, add one through
   [a signer change](approval-gate.md#add-rotate-or-remove-a-release-signer),
   and update your checkout of the default branch.
2. In the repository, read the message of the present tag, without its
   signatures:

   ```sh
   tag=v1.0.0
   key="$HOME/.ssh/release-next"
   work="$(mktemp -d)"
   git fetch --quiet --force origin "refs/tags/$tag:refs/tags/$tag"
   commit="$(git rev-parse "$tag^{commit}")"
   git cat-file tag "$tag" |
     sed -e '1,/^$/d' -e '/^-----BEGIN /,$d' -e '/^Second-Signature: /d' \
     > "$work/message"
   ```

3. Only if the tag had a second signature, or your policy needs one, make a new
   one. It covers the date of the tag, so both signatures get the same date:

   ```sh
   second="$HOME/.ssh/release-companion"
   export GIT_COMMITTER_DATE="@$(date +%s) +0000"
   {
     printf 'object %s\ntype commit\ntag %s\n' "$commit" "$tag"
     printf 'tagger %s\n\n' "$(git var GIT_COMMITTER_IDENT)"
     cat "$work/message"
   } > "$work/payload"
   ssh-keygen -q -Y sign -n engineering-assurance-second-signature \
     -f "$second" "$work/payload"
   printf 'Second-Signature: %s\n' \
     "$(sed -e '/^-----/d' "$work/payload.sig" | tr -d '\n')" >> "$work/message"
   ```

4. Sign the tag again on the same release commit, and check it. For a release
   made by hand, use its own record path:

   ```sh
   git -c gpg.format=ssh -c user.signingkey="$key" tag --force --sign \
     --cleanup=verbatim --file "$work/message" "$tag" "$commit"
   unset GIT_COMMITTER_DATE
   jq -n --arg repository "$PWD" --arg tag "$tag" '{
     protocol: "engineering-assurance.release-verify-request/v1",
     repository: $repository,
     tag: $tag,
     record_path: ("release/" + $tag + ".md"),
     allowed_signers: ($repository + "/.engineering-assurance/allowed_signers"),
     require_current_signer: true,
     current_signer_for_seconds: 3600
   }' | engineering-assurance release-verify --request -
   ```

5. If the status is `released`, replace the tag on the server. If your tag rules
   forbid that, make a new release instead:

   ```sh
   git push --quiet --force origin "refs/tags/$tag"
   ```

6. If the push does not start your release workflow, select **Re-run all jobs**
   on its last run, or start the GitLab job again. After **Re-run failed jobs**,
   the signing jobs refuse with `release_verification_from_another_attempt`,
   because the check of the signer belongs to the earlier attempt.

The signing jobs of the workflow start some time after the check of the signer.
The key or certificate must therefore be valid for one more hour when the check
runs. A signing job that starts after that hour refuses with
`release_verification_too_old`: select **Re-run all jobs**. A key that you remove
from the list or revoke while the workflow runs is not noticed in that attempt:
cancel the run.

### The other keys of a GitLab release

`gitlab-release-sign` checks three more keys at the time of its run: those of the
role approvals, of the test evidence and of the release signer. If one of them is
outside its validity dates, the command refuses with
`gitlab_release_sign_key_not_current`, and the message names the signature and its
principal. For an approval, list a key of the same person that is valid now, and
have that person approve again. For the test job or the release signer, list a key
for it that is valid now, and run the job again.

### Check a release that already exists

`release-verify` does not ask for a current signer unless the request holds
`"require_current_signer": true`. Leave the member out to check a release that
already exists: it stays `released` after its keys have expired. Set it when your
own pipeline issues something on the result. If a later step issues, also set
`current_signer_for_seconds`, at most 86400: the result then names the time until
which it checked the signer in `signer_current_until`, and that step must refuse
after it. A gitsign tag cannot be used with these members. For a tag that is not
`released`, the command writes each reason and its meaning to standard error.

## Say which words approve a release

`release` signs the tag with the meaning `approved for release`. A person who
signs a tag by hand can write another meaning, also `rejected`. Such a tag is
correctly signed, so plain `release-verify` still reports `released` and shows
the meaning without judging it. Read the meaning there.

The two routes that issue something do judge it. They compare the whole text,
with capital letters and spaces, with a list that you keep:

- **Release attestation workflow.** It reads
  `.engineering-assurance/release-meanings.json` from the default branch, never
  from the tagged commit. Without this file only `approved for release` is
  accepted. If your tags use your own wording, add the file before your next
  release:

  ```json
  {
    "protocol": "engineering-assurance.release-meanings/v1",
    "release_tag": ["approved for release", "Freigabe erteilt"]
  }
  ```

  The file replaces the default, so name every meaning that approves. If the
  file is there but empty, malformed or without a meaning, the workflow stops
  with `release_verify_approving_meanings_invalid`.
- **`gitlab-release-sign`.** The receiver configuration must hold
  `approving_meanings`, with one list for the tag and one for each role. There
  is no default:

  ```json
  "approving_meanings": {
    "release_tag": ["approved for release"],
    "roles": { "reviewer": ["approved"] }
  }
  ```

  Without the entry the command refuses with
  `gitlab_release_sign_approving_meanings_missing`. An older version refuses the
  entry, so update the program and the configuration together.

The workflow's `release-meanings.json` can also name, for each role, the meanings of
an approval that approve:

```json
{
  "protocol": "engineering-assurance.release-meanings/v1",
  "release_tag": ["approved for release"],
  "roles": { "reviewer": ["approved"] }
}
```

With `roles`, `release-roles` judges each retained approval of a required role.
It refuses with `release_roles_meaning_not_approving` and names the role, the
approver and the meaning, also when another person approved the same role. Every
required role needs a list. Without `roles` the meaning of a role approval is not
judged: a review in state approved that states `Signed-off-meaning: rejected`
satisfies its role. `release-roles` shows the role, approver and meaning of each
approval in `approvals`; read them.

`attestation-verify` judges no meaning. It answers `verified` for a release whose
tag or approvals say otherwise, and states them in `approval` and
`role_approvals`. For releases attested before this version, run
`attestation-verify` again and read both.

With another meaning the workflow fails with `meaning_not_approving`, and
`gitlab-release-sign` refuses with `gitlab_release_sign_meaning_not_approving`.
Both name the meaning and the entry. If the words do approve a release for you,
add them to the list. If they do not, the release is not approved.

A provenance statement of `gitlab-release-sign` holds in `byproducts` who
approved, in which role, with which meaning and at which claimed time, and how
many passed tests the test evidence names. If the evidence names none, the entry
says so: look at the test job before you rely on that set.

To judge meanings in your own pipeline, set `approving_meanings` in the
`release-verify` request, to a list or to the address of a committed file, such
as `"main:.engineering-assurance/release-meanings.json"`.

## Verify from another platform

Use a full checkout and the native Engineering Assurance CLI with Git and
`ssh-keygen` on PATH. In the request, give `repository` as an absolute path on
that machine. For `allowed_signers`, use the trusted policy commit and file,
such as `<policy-commit>:.engineering-assurance/allowed_signers`, to replay
against the same signer list. Keep the commit id with the release evidence.

Whoever can write to the repository can make such a commit. A person who
verifies independently gets the signer list outside the repository instead:
[Verify on a second computer](first-signed-release.md#5-verify-on-a-second-computer).

For a Windows request, JSON can spell the repository path as
`"C:/work/example-service"`. From PowerShell 7, send the request through
standard input:

```powershell
Get-Content -Raw build/verify.json | engineering-assurance release-verify --request -
```

The repository's manual **Native release verification** workflow signs one
software fixture on macOS arm64 and checks the same tag and policy on macOS,
Windows, and Linux. For the protected process that adds, rotates, or removes
signers, see [managed signer changes](approval-gate.md#add-rotate-or-remove-a-release-signer).

## Result

The verification result has `"status": "released"`, the `approver`, the
`baseline_commit` and an empty `reasons` list. It is `not_released` when the
record names a commit other than the release commit's single parent, so a base
that moved after you presented the release does not verify. `release-verify`
refuses a shallow clone.

It is also `not_released`, with the grade in `reasons`, when the signing key
falls short of the verifier policy's rule for `release`. `release-verify` grades
under that rule; see
[how strong a signature must be](how-to-verify-a-signature.md#set-how-strong-a-signature-must-be).
