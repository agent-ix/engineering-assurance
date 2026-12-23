---
id: FR-090
title: "Accept only human-accepted feature risk ratings"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-037"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-097"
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
The command SHALL judge the signer at the date that the signed commit claims, so
that an accepted rating stays accepted after the key of its signer has expired.
Because no independent source confirms this date, each accepted result SHALL
carry it as `signed_at` with `signed_at_source` `committer_date` and
`trusted_at_missing` `ssh_signature`, the terms of
[FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md).
The command SHALL verify the record commit with approval kind `risk_rating`.
When the signature verdict is a status FR-097 adds, the command SHALL return
`not_accepted` with that status as its reason.
The command looks at every file with the ending `.md` below `spec/validation`. If
such a file is a symbolic link, is larger than 1 MiB, is not UTF-8 text or has
frontmatter that cannot be read without ambiguity, then the command SHALL list it
by path with status `not_accepted` and reason `unreadable`, because it can be a
rating. A byte order mark or white space before the opening `---` line, and an
opening `---` line without a closing one, are such frontmatter. The same holds for a symbolic link with another name whose target is not a
regular file, because it can be a folder with ratings. A file that can be read and is no FeatureRiskRating is left
out.
If `spec/validation` is absent or the command finds no rating and no unreadable file
below it, then the command SHALL exit 1, keep `results` an empty list and write to
standard error that it found no rating and in which folder. No rating is not the
same as every rating accepted: the request can name the wrong folder.
When the allowed-signers file, its enrollment or its verifier policy is refused
under FR-095 or FR-097, the command SHALL write the machine error
`rating_acceptance_allowed_signers_invalid` and exit 2.
If the temporary folder cannot hold the private copy of that file, then the command
SHALL write `rating_acceptance_temporary_folder_unwritable` (FR-037) and exit 2.

When the decision owner accepts a rating, the command SHALL emit a
supplier-scope FeatureRiskRating that the archetype admits. When the draft is
rendered, the command SHALL run `quire validate` on it before presenting it.

When it presents a draft, the command SHALL read each allowed-signers principals
field as OpenSSH delimits it, including a quoted field holding a name with
spaces, and SHALL refuse a `rated_by` that is not one of the comma-separated
principals the file names.

The person accepts the draft that `present` showed last. The following rules
are those of [FR-048](./FR-048-human-release-decision-workflow.md) for its
presentation.

- While the gate is not acknowledged, the command SHALL build and check the
  draft on every `present`, also when the run holds one.
- While the gate is not acknowledged, when `present` finds another draft or
  another list of unrated features, the command SHALL retain and return the new
  proposal and name the members that differ in `replaced.inputs`.
- If `present` receives another draft after the gate was acknowledged, then the
  command SHALL refuse with `feature_risk_rating_decision_changed`, name the
  members that differ and change no state.
- The command SHALL return `presentation_sha256` with every proposal.
- If a choice carries another `presentation_sha256` than that of the retained
  proposal, or none after the proposal was replaced, then the command SHALL
  refuse it with `feature_risk_rating_presentation_outdated`.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-090-AC-1 | A signed, clean rating with status `proposed` and the acceptance meaning trailer yields `not_accepted` with reason `status_proposed`; the same signed record with status `accepted` is accepted. | Test |
| FR-090-AC-2 | The `feature-risk-rating` decide output is a FeatureRiskRating with `scope: supplier`, `status: accepted`, `rated_by`, a title, exactly one `uses_intended_use` relationship and one `rates_feature` relationship per selected FR, each targeting `ix://<org>/<repo>/<id>`; `present` refuses a draft that `quire validate` refuses. | Test |
| FR-090-AC-3 | A `rated_by` holding spaces that a quoted allowed-signers principals field names is accepted by `present`, rendered as one YAML string, and accepted by `rating-acceptance` for a commit signed with that line's key; part of such a name is refused. | Test |
| FR-090-AC-4 | A second `present` of an undecided run with another value of any one draft member other than `rated_by`, which the run binding fixes, returns and retains the new draft and names exactly that member in `replaced.inputs`; with equal values it returns the same proposal and digest. After the gate is acknowledged, another draft is refused with `feature_risk_rating_decision_changed`. | Test |
| FR-090-AC-5 | `decide` with the digest of a replaced proposal, or without a digest after a replacement, is refused with `feature_risk_rating_presentation_outdated`; with the current digest it returns the document of the draft that was shown last. | Test |
| FR-090-AC-6 | Beside one accepted rating, each of these below `spec/validation` makes `rating-acceptance` incomplete and is listed by path as `not_accepted` with reason `unreadable`: a symbolic link to a rating, a symbolic link to a folder, a rating that is too large, one that is not UTF-8, one whose frontmatter repeats a member, one with a byte order mark and one whose frontmatter has no closing line. A readable document of another type is not listed. | Test |
| FR-090-AC-7 | With no `spec/validation` folder, with an empty one and with one that holds only documents of other types, `rating-acceptance` exits 1, writes a result whose `results` is empty, and writes to standard error that it found no rating and the path of the folder. | Test |
| FR-090-AC-8 | A rating whose signed commit claims a date in 2019, by a key that expired in 2020, is accepted, and its result carries `signed_at` with that date, `signed_at_source` `committer_date` and `trusted_at_missing` `ssh_signature`. With a commit date after the expiry it is not accepted, and a result that is not accepted carries none of the three members. | Test |

## Dependencies

- FR-037 signer mapping and signed-meaning verification.
- The `FeatureRiskRating` archetype and the `fr-has-risk-rating` relation of
  the installed Quire modules.

