---
type: how-to
title: Rate a tool feature for your own use
description: Re-rate a supplier's feature risk rating for your intended use and accept it with a signed commit.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Rate a tool feature for your own use

Replace a supplier's feature risk rating with your own judgment for how you use
the tool, and have the person who decided it accept the rating with a signed
commit.

## Before you start

You need Engineering Assurance, Quire, `jq`, Git, an SSH signing key at
`$HOME/.ssh/rating` and the default modules (`quoin module ensure-defaults`).
Run the commands from the root of your Git repository.

Choose the supplier rating you are replacing. The Quoin how-to "Review supplier
feature ratings" lists their ids.

The person in this example is `alice@example.test`. Only that person should make
the choice and sign the commit.

## Steps

1. Write your rating. Save this as `spec/validation/FRR-001.md`:

   ```markdown
   ---
   id: FRR-001
   title: Quoin matrix risk rating for our release review
   type: FeatureRiskRating
   scope: adopter
   rating: high_process_risk
   status: accepted
   rated_by: alice@example.test
   intended_use: Release reviewers read the matrix to decide whether to ship.
   relationships:
     - target: ix://agent-ix/quoin/FRR-002
       type: re_rates
   ---
   # Quoin matrix risk rating

   ## Rationale

   A wrong row could let an untested requirement ship.

   ## Assurance activities

   | Activity | Acceptance criterion |
   |---|---|
   | Compare the matrix with the test report at each release | FR-001-AC-1 |
   ```

   `rating` is `high_process_risk` or `not_high_process_risk`. `re_rates` names
   the supplier rating.

2. Check the document:

   ```sh
   quire validate --scope . 'spec/validation/*.md'
   ```

3. Accept the rating. The person named in `rated_by` commits the file with a
   signature and the acceptance trailer:

   ```sh
   git config gpg.format ssh
   git config user.signingkey "$HOME/.ssh/rating"
   git add spec/validation
   git commit -S -m "Accept feature risk rating" \
     -m "Signed-off-meaning: feature-risk-rating-accepted"
   ```

4. Check the acceptance against the keys you trust. This example builds the list
   from a local key file; a verifier should take the keys from its own trusted
   `allowed_signers` list, never one the signer supplies. Put double quotes
   around a name that holds spaces, as in `"Jane Doe" ssh-ed25519 AAAA...`,
   and give `rated_by` the name without them.

   ```sh
   mkdir -p build
   printf 'alice@example.test %s\n' "$(cat "$HOME/.ssh/rating.pub")" \
     > build/allowed_signers
   jq -n --arg repo "$PWD" '{
     protocol: "engineering-assurance.rating-acceptance-request/v1",
     repository: $repo,
     allowed_signers: ($repo + "/build/allowed_signers")
   }' | engineering-assurance rating-acceptance --request -
   ```

## Result

Each rating under `spec/validation/` has one entry in `results`:

```json
{"protocol":"engineering-assurance.rating-acceptance-result/v1","results":[{"id":"FRR-001","path":"spec/validation/FRR-001.md","commit":"<commit id>","status":"accepted","reason":null,"signed_at":"2026-06-01T12:00:00Z","signed_at_source":"committer_date","trusted_at_missing":"ssh_signature"}]}
```

The command exits 0 when there is at least one rating and every rating is
`accepted`, and 1 otherwise. When it finds no rating, `results` is empty, and a
message on standard error names the folder it looked in: check that `repository`
in the request is the right one. A rating
is accepted only when its status is `accepted` and the commit that last changed
it is signed by `rated_by` with the trailer. Editing the file later needs a new
signed commit; until then the reason is `not_committed`.

The key must be valid at `signed_at`, so an accepted rating stays accepted after
the key has expired. That date is the claim of the signer: an SSH signature holds
no trusted time, so the result does not prove when the rating was signed.

The reason `unreadable` names a file that can hold a rating but was not read: a
symbolic link, a file larger than 1 MiB, text that is not UTF-8, or frontmatter
that repeats a member, has no closing `---` line or stands after a byte order
mark. Replace it with a regular, readable file.

The commit is also graded under the verifier policy's rule for `risk_rating`. A
key that falls short gives the grade, such as `weak_algorithm`, as the reason; see
[how strong a signature must be](how-to-verify-a-signature.md#set-how-strong-a-signature-must-be).
