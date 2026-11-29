---
id: FR-090
title: "Accept only human-accepted feature risk ratings"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
---

# FR-090: Accept only human-accepted feature risk ratings

## Description

The rating-acceptance command verifies signed FeatureRiskRating records. A valid
signature proves who committed the record; it does not replace the human
acceptance decision recorded by the rating's `status`.

## Behavior

The command SHALL accept a rating only when its status is `accepted` and the
existing signer, principal, commit, and exact signed-meaning checks pass. A
`proposed` rating SHALL return `not_accepted` with reason `status_proposed`,
even when all signature checks pass. Any other missing or non-accepted status
SHALL return `not_accepted` with reason `status_not_accepted`.

When the decision owner accepts a rating, the command SHALL emit a
supplier-scope FeatureRiskRating that the archetype admits. When the draft is
rendered, the command SHALL run `quire validate` on it before presenting it.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-090-AC-1 | A signed, clean rating with status `proposed` and the acceptance meaning trailer yields `not_accepted` with reason `status_proposed`; the same signed record with status `accepted` is accepted. | Test |
| FR-090-AC-2 | The `feature-risk-rating` decide output is a FeatureRiskRating with `scope: supplier`, `status: accepted`, `rated_by`, a title, exactly one `uses_intended_use` relationship and one `rates_feature` relationship per selected FR, each targeting `ix://<org>/<repo>/<id>`; `present` refuses a draft that `quire validate` refuses. | Test |

## Dependencies

- FR-037 signer mapping and signed-meaning verification.
- The `FeatureRiskRating` archetype and the `fr-has-risk-rating` relation of
  the installed Quire modules.

