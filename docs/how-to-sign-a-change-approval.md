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
   CLAIMED_AT            STATUS    REASON  APPROVER            MEANING             TAG
   2026-11-29T08:39:41Z  approved  -       alice@example.test  approved for merge  approval/CA-001/1
   considered 1, unreadable 0, truncated no, complete no
   ```

   `complete` stays `no` for a request without `tag_receipts`. Leave out
   `--format table` for the JSON result.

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

## Result

You have a signed tag, a verdict in `build/approval.json` and the list of the
record's approvals. Push the tag with `git push origin approval/CA-001/1`.

`signed_at` is the signer's own clock. An approval does not say whether the
signer may approve this change; your process decides that.
