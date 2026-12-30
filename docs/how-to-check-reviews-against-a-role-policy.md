---
type: how-to
title: Check pull request reviews against a role policy
description: Write a role policy and evaluate a set of reviews to see which roles are still missing.
---

<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Copyright (C) 2026 Agent-IX -->

# Check pull request reviews against a role policy

Write down which roles must approve a change, then evaluate a set of reviews to
see whether distinct people cover them. Use it to try a policy before it blocks
a merge.

## Before you start

You need Engineering Assurance and `jq`. Run the commands from your repository
root.

Follow these steps:

1. Write the policy.
2. Describe the reviews.
3. Evaluate them.
4. Read the result.

## Write the policy

Save this as `.engineering-assurance/approval-policy.json`. People are matched by
the numeric id of their GitHub account, never by login name.

```json
{
  "protocol": "engineering-assurance.approval-policy/v1",
  "required_roles": ["security", "technical"],
  "individuals": {
    "alex": [{"source": "github", "id": "1001"}],
    "sam": [{"source": "github", "id": "1002"}]
  },
  "roles": {
    "security": ["alex"],
    "technical": ["sam"]
  },
  "agents": [{"source": "github", "id": "1003"}]
}
```

Accounts under `agents` never count towards a role.

## Describe the reviews

Save one security approval of the current head as `build/reviews.json`. The
review body carries the meaning and the role it approves under.

```json
[
  {
    "review_id": 1,
    "account": {"source": "github", "id": "1001"},
    "account_type": "human",
    "state": "APPROVED",
    "submitted_body": "Signed-off-meaning: reviewed the change for security impact\nRole: security",
    "body_edited": false,
    "submitted_at": "2026-11-25T10:00:00Z",
    "commit": "abc123",
    "pull_request": "7"
  }
]
```

## Evaluate them

```sh
jq -n --slurpfile policy .engineering-assurance/approval-policy.json \
  --slurpfile reviews build/reviews.json '{
  protocol: "engineering-assurance.review-gate-request/v1",
  current_head: "abc123",
  policy: $policy[0],
  reviews: $reviews[0],
  authors: [{source: "github", id: "1002"}],
  account_types: [$policy[0].individuals[][] | {account: ., account_type: "human"}]
}' > build/review-gate.json
engineering-assurance review-gate --request - < build/review-gate.json
```

`account_types` states what each account in the policy is: `human`,
`bot_or_app`, `unknown` or `unavailable`. An account left out makes the whole
result `unavailable`.

`authors` names the accounts that wrote the change, here Sam's. Nobody approves
their own change, also not through a second account of the policy. Leave it out
only when you don't know the author; the command then says that it didn't check.

## Read the result

The technical role has no approval, so the status is `unsatisfied`:

```json
{"protocol":"engineering-assurance.approval-gate/v1","status":"unsatisfied","required_roles":["security","technical"],"assignments":[{"role":"security","individual":"alex","account":{"source":"github","id":"1001"}}],"missing":[{"role":"technical","reason":"no_approval"}]}
```

A role is `satisfied` only by an approval on `current_head` whose body was not
edited. One person covers one role in an evaluation, even when the policy lists
them under two. If only Sam approves the technical role, the reason is
`author_only`.

## Result

You know which roles are covered and why each other one is missing. To enforce
the policy on pull requests, follow [the review gate](approval-gate.md).
