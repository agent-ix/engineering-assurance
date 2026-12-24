---
type: how-to
title: Sign and check a change approval
description: Sign an approval tag for a change record, verify it and list every approval of the record.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Sign and check a change approval

Sign your approval of one exact change record as a Git tag, verify it, and list
every approval the record has.

## Before you start

You need Engineering Assurance, Quoin, `jq`, Git, an SSH signing key at
`$HOME/.ssh/approval` and a committed change record, here `CA-001` revision 1.
The Quoin how-to "Write a change record for approval" creates one. Run the
commands from the repository root.

The approver is `alice@example.test` in this example. Only that person should
sign.

## Steps

1. Tell Git to sign with your key:

   ```sh
   git config gpg.format ssh
   git config user.signingkey "$HOME/.ssh/approval"
   ```

2. Sign the approval. The meaning is your own wording; there is no default.

   ```sh
   mkdir -p build
   digest=$(quoin change-assurance record-digest --record CA-001 --revision 1)
   jq -n --arg repo "$PWD" --arg digest "$digest" '{
     protocol: "engineering-assurance.approval-tag-request/v1",
     repository: $repo,
     tag: "approval/CA-001/1",
     record: ($repo + "/spec/evidence/change-assurance/records/CA-001/1.json"),
     record_id: "CA-001",
     record_digest: $digest,
     meaning: "approved for merge"
   }' > build/tag.json
   engineering-assurance approval-tag --request - < build/tag.json
   ```

   The result has `"status":"created"`. The tag targets `HEAD` unless the request
   names a `revision`. The command does not push it.

3. List the keys you trust, one `<person> <public key>` line each:

   ```sh
   printf 'alice@example.test %s\n' "$(cat "$HOME/.ssh/approval.pub")" \
     > build/allowed_signers
   ```

   This example builds the list from your own key. A verifier should take the
   keys from its own trusted `allowed_signers` list, never one the signer supplies.

4. Verify the tag against the record:

   ```sh
   jq --arg signers "$PWD/build/allowed_signers" '{
     protocol: "engineering-assurance.approval-verify-request/v1",
     repository, tag, record_id, record_digest,
     allowed_signers: $signers
   }' build/tag.json > build/verify.json
   engineering-assurance approval-verify --request - \
     < build/verify.json > build/approval.json
   jq '{status, approver, meaning}' build/approval.json
   ```

   ```json
   {
     "status": "approved",
     "approver": "alice@example.test",
     "meaning": [
       "approved for merge"
     ]
   }
   ```

   The command exits 0 for every verdict, so check `status` in a script.
   A signature by a key that falls short of the verifier policy gives the grade
   as `status`, such as `weak_algorithm`; see
   [how strong a signature must be](how-to-verify-a-signature.md#set-how-strong-a-signature-must-be).

5. List every approval tag that names the record, oldest first:

   ```sh
   jq 'del(.tag) | .protocol = "engineering-assurance.approval-trail-request/v1"' \
     build/verify.json > build/trail.json
   engineering-assurance approval-trail --format table --request - < build/trail.json
   ```

   ```text
   CLAIMED_AT            STATUS    REASON  APPROVER            MEANING             TAG                TRUSTED_AT  TRUSTED_AT_SOURCE  TRUSTED_AT_MISSING
   2026-11-29T08:39:41Z  approved  -       alice@example.test  approved for merge  approval/CA-001/1  -           -                  ssh_signature
   tag receipts checked no
   considered 1, unreadable 0, truncated no, complete no
   ```

   `complete` stays `no` for a request without `tag_receipts`. Leave out
   `--format table` for the JSON result.

   Read `complete yes` together with the line above it. With `tag receipts
   checked no`, the receipt policy has no `tag_receipts`, and a deleted tag is
   not noticed. A policy with a typing error is refused, not read as one without
   the member.

   `tag_ref_broken` in the `REASON` column is a tag whose ref git cannot read, or
   whose ref is a symbolic ref to a ref that does not exist,
   for example after a power loss. Fetch the tag again from the remote and
   repeat the command before you rely on the list: the tag can hold a
   revocation.

## Verify a detached timestamp

Resolve the signed tag's full object ID. Request an RFC 3161 timestamp from
your timestamp authority over the exact bytes printed by `git cat-file tag`
for that object. Keep the DER timestamp response as `<tag_object_id>.tsr` in
your evidence directory. This also works for an SSH tag signed through Signet
with a command built with `guided-approval`.

Add `timestamp_evidence` to either verification request. Its `directory`
names the evidence directory and its `trusted_root` names the receiver's
Sigstore trusted-root JSON file. Use absolute paths for both. Supply the
trust file independently of the tag and timestamp response.

The result reports `trusted_at` and `trusted_at_source` when the evidence
verifies. This time establishes that the signed tag already existed by that
instant. `signed_at` remains the time claimed by the signer. For replay,
keep the exact tag object, response, trust file and JSON verdict. Compare
the archived proof and trust digests against the verdict before replaying.

## Make the signer ask you

Any process that can use an unlocked key can sign with it, including a coding
agent in the same session. An agent key added with `ssh-add -c` asks before each
use. Load the key that way, then declare the gesture in the request:

```sh
ssh-add -c "$HOME/.ssh/approval"
git config user.signingkey "$HOME/.ssh/approval.pub"
jq '.tag = "approval/CA-001/2" | .gesture = "agent_confirm"' build/tag.json \
  | engineering-assurance approval-tag --request -
```

Run this in a terminal, with an `ssh-agent` that can show its confirmation
prompt. The verification then reports `"gesture": {"declared": "agent_confirm"}`.
That is the signer's own statement: the signature cannot show that anyone was
asked.

## Add a second signature

A second signature by a post-quantum key sits in the tag message, and your usual
key still signs the tag. This needs OpenSSH 10.4 or later, here and wherever the
tag is verified. Make the key with a passphrase, hold it in `ssh-agent`, list it
for yourself, and name it in the request together with the signers it is checked
against:

```sh
ssh-keygen -t mldsa44-ed25519 -f "$HOME/.ssh/approval-companion"
ssh-add "$HOME/.ssh/approval-companion"
printf 'alice@example.test %s\n' "$(cat "$HOME/.ssh/approval-companion.pub")" \
  >> build/allowed_signers
jq --arg key "$HOME/.ssh/approval-companion" \
  --arg signers "$PWD/build/allowed_signers" \
  '.tag = "approval/CA-001/3"
   | .second_signature_key = $key
   | .allowed_signers = $signers' build/tag.json \
  | engineering-assurance approval-tag --request -
```

`second_signature_key` is an absolute path, and `allowed_signers` is a file or a
`<revision>:<path>`. The command verifies the second signature of the tag it
wrote. When the signature cannot be made or does not verify, the command removes
that tag and fails with `approval_tag_second_signature_failed`.

A key with a passphrase works in one of two ways:

- Held in `ssh-agent`, as above. The command passes `SSH_AUTH_SOCK` and nothing
  prompts.
- With a `gesture` in the request and the command run in a terminal.
  `ssh-keygen` then asks there or through your askpass program.

Without either, the command fails at once with no prompt.

The second signature raises the tag's tier only when the verifier's enrollment
file names this key as your `companion`; see
[tags with a second signature](how-to-verify-a-signature.md#tags-with-a-second-signature).

## Result

You have a signed tag, a verdict in `build/approval.json` and the list of the
record's approvals. Push the tag with `git push origin approval/CA-001/1`.

`signed_at` is the signer's own clock. An approval does not say whether the
signer may approve this change; your process decides that.
