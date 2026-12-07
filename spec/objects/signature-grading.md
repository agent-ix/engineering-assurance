---
id: ea_signature_grading
title: SignatureGrading
type: value_object
object: value_object
relationships:
  - target: "ix://agent-ix/engineering-assurance/ea_graded_signature"
    type: "composes"
  - target: "ix://agent-ix/engineering-assurance/ea_approval_kind"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/ea_signature_grade"
    type: "references"
---
# SignatureGrading

The `grading` member EA adds to a signature verdict, so a reader can see the
policy file, the rule and the instant behind the status, and each signature
that was weighed. It is
present on every verdict that grading reached, which is `signed_valid`, every
SignatureGrade value and an `unverifiable` verdict whose reason grading set. It
is absent from every other verdict. Embedded signature verdicts carry it
unchanged.

## Properties

| Field | Type | Multiplicity | Constraints |
|---|---|---|---|
| kind | ApprovalKind | 0..1 | |
| rule | String | 1..1 | |
| policy_source | String | 1..1 | |
| policy_sha256 | String | 0..1 | |
| evaluated_at | String | 1..1 | |
| evaluated_at_source | String | 1..1 | |
| post_quantum_deferred | Boolean | 1..1 | |
| status_after_cut_over | String | 0..1 | |
| tier | String | 0..1 | |
| second_signature | String | 1..1 | |
| signatures | GradedSignature | 1..2 | |

## Field Rules

- `kind`: the approval kind the grading command named; absent when none was named
- `rule`: `built_in_default`, `configured_default`, or the kind of the kind rule that applied
- `policy_source`: `built_in` when no policy file was present, `file` otherwise
- `policy_sha256`: `sha256:` and 64 lowercase hexadecimal digits of the exact
  captured policy bytes; present exactly when `policy_source` is `file`. A
  committed policy was read at the revision reported as the trust source's
  commit, so it has no commit member of its own
- `evaluated_at`: the UTC instant `YYYY-MM-DDTHH:MM:SSZ` compared with the
  cut-over. It is not a signing time
- `evaluated_at_source`: `host_clock`, or `transparency_log` when an approval
  result used the verified log time of a gitsign tag
- `post_quantum_deferred`: true exactly when the shared cut-over step postponed
  the rule's post-quantum requirement because `evaluated_at` came first,
  whichever step of the grade machine decided the status
- `status_after_cut_over`: present exactly when `post_quantum_deferred` is true;
  the status the same signatures would get with the requirement applied. When a
  step before the strength judgment decided the status, it is that same status
- `tier`: the highest tier among the signatures the strength judgment was given
  (FR-097 withholds an unenrolled post-quantum second signature under a
  post-quantum rule); absent only on an `unverifiable` verdict whose primary key
  type was not observed
- `second_signature`: `absent` (no carrier, or a commit), `verified`, `bad` or
  `unverifiable`, which includes a carrier that no check read
- `signatures`: the tag or commit signature first, with role `primary`, then
  the second signature when a check read one
