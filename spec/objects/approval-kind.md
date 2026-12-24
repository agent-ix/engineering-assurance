---
id: ea_approval_kind
title: ApprovalKind
type: enumeration
object: enumeration
---
# ApprovalKind

What a verified signature is being used to accept. The command that grades a
signature names the kind; the signed object, its message and its trailers never
choose it. A verifier policy may give each kind its own algorithm rule, and a
kind without one is graded under the policy's default rule. A plain
`signature-verify` request that names no kind is graded under the default rule.

## Values

| Value | Description |
|---|---|
| change_approval | A named person's approval of one change-assurance record: `approval-verify`, every entry of `approval-trail` and an `offline-verify` `approval-tag` check of a change |
| release | The signed release tag that `release-verify` checks, graded through the approval result it runs for that tag, and that `offline-verify` checks |
| proof_checkpoint | A signed proof-integrity checkpoint tag that `proof-checkpoint-verify` checks |
| risk_rating | The signed commit of a feature risk rating that `rating-acceptance` checks |
