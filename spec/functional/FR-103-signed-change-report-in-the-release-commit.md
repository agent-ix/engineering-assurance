---
id: FR-103
title: "Optionally place the standalone change report in the release commit and check it there"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-051"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-102"
    type: "references"
  - target: "ix://agent-ix/dossier/FR-273"
    type: "references"
  - target: "ix://agent-ix/dossier/FR-271"
    type: "references"
---

# FR-103: Optionally place the standalone change report in the release commit and check it there

## Description

By default a team reviews the working change report (`ix://agent-ix/dossier/FR-271`) separately from the signed release.
When the release owner wants a record a reviewer outside the team can rely on, the standalone change report
(`ix://agent-ix/dossier/FR-273`, `DOS-CHG`) goes into the release commit beside the release record and the snapshot
([FR-051](./FR-051-release-evidence-snapshot-placement.md)). The named person's signed release tag
([FR-047](./FR-047-release-record-and-signed-release-tag.md)) then binds the report through git's commit hash, as it
binds the snapshot. No separate signature, digest or manifest is added.

The choice is per release and is recorded in the release record. `release-verify` checks report placement and the
two baseline identifiers in the committed report. The existing signature and record binding checks of FR-047
apply to the same signed release commit.

## Inputs

- The release record's optional `change_report_path` and `previous_release_tag` members as defined by FR-047.
  Both are required when a report is named. The report path follows the FR-047
  path grammar and distinctness rules, including when a release also declares an SBOM.
- The release commit, its parent (the current baseline commit), and the tag named by `previous_release_tag`.
  The previous baseline is the single parent of the commit that tag peels to.

### Baseline identifiers in the report

The report is UTF-8 Markdown. Its body contains one top-level level-two heading with text `Releases`, written
`## Releases`. The section ends at the next top-level heading of level one or two or at the end of the document.
Within this section, each baseline identifier is a direct unordered-list item with one of the following exact
line forms. Each placeholder is a full lowercase hexadecimal Git commit ID of 40 or 64 digits.

~~~markdown
- Previous baseline: `<previous_baseline_commit>`
- Current baseline: `<baseline_commit>`
~~~

The section has exactly one item for each baseline label. Duplicate labels, including a repeated label in an
otherwise malformed list item, invalidate the pairing. The heading and items are Markdown structure in the body,
so matching strings in frontmatter, fenced code, quoted content or other sections cannot supply the identifiers.
Other fields of the section carry no verification meaning for this command.

## Outputs

- In the `release-verify` verdict for a readable and valid Release document, a `change_report` member. Its value
  is the string `absent` when the record has no `change_report_path`. Otherwise it is an object with `path` (the
  report path named in the record) and `status`, one of `present`, `change_report_missing`, `change_report_previous_invalid` or
  `change_report_mismatch`. When the record is unreadable or invalid, the member is omitted. For a named report,
  the member is also omitted if the release commit cannot be resolved or has no unique parent, so the report
  check cannot run. The other FR-047 failure reasons identify that failed prerequisite.
- When `status` is `change_report_mismatch`, the object also carries `expected` and `found`, each an object with
  `previous_baseline_commit` and `baseline_commit`. The expected values come from Git. A found value is the
  corresponding valid, unique commit ID read from the section, or `null` when the section or field is missing,
  malformed or ambiguous.
- A report failure is also a reason for `not_released` in the FR-047 verdict. For a named report, `status`
  describes the first failing report check in the order below, or `present` when all report checks pass.
  Other FR-047 verdict members and checks apply independently.

## Behavior

- When a valid Release document omits `change_report_path`, `release-verify` SHALL report `change_report: absent`.
- When `change_report_path` is absent, `release-verify` SHALL NOT emit a `change_report_*` failure for that absence.
- When a valid Release document names a report, `release-verify` SHALL check, in order:
  1. The named path is absent from the current baseline and is added as a regular file by the release commit.
     A failed check has status `change_report_missing`.
  2. The previous tag resolves only as `refs/tags/<name>` to a one-parent commit distinct from the current
     release commit. Its parent is on the first-parent history of the current baseline, or equals that baseline,
     as in FR-052. An unknown tag, non-commit object, invalid parent count, current release commit or invalid
     ancestry has status `change_report_previous_invalid`. This check resolves a comparison pair. The current
     release's verification makes no assertion about the previous tag's signature.
  3. The report blob at the signed release commit conforms to the baseline-identifier contract above and the
     two identifiers equal the corresponding Git parent commits byte for byte. Invalid UTF-8, a missing or
     duplicate heading or field, malformed field or differing identifier has status `change_report_mismatch`.
- `release-verify` SHALL read the named report by Git object access at the commit the release tag peels to.
- `release-verify` SHALL ignore the working tree when checking the report.
- `release-verify` SHALL apply the FR-047 machine error rules to Git read failures.
- `release-verify` SHALL interpret the baseline identifiers only.
- `release-verify` SHALL leave the report's other sections uninterpreted.
- The `change_report` member SHALL contain the placement and baseline check result only. The named person makes the release decision.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-103-AC-1 | A fictional signed release without `change_report_path` verifies as before, with `change_report` `absent`. | Test |
| FR-103-AC-2 | A signed release whose commit adds the named change report, naming the right baselines, verifies `released` with `change_report` `{ path, present }`. | Test |
| FR-103-AC-3 | A record naming a change report that is missing from the release commit, was already present at the baseline, is a directory or is a symbolic link yields `not_released` with `change_report_missing`. A report naming a different previous baseline or a different current baseline yields `not_released` with `change_report_mismatch`, identifying both expected and found baseline values. | Test |
| FR-103-AC-4 | A release commit that adds an unnamed extra file still fails as FR-047 states, with or without a change report. | Test |
| FR-103-AC-5 | A Release document naming a report without a previous tag, with a syntactically invalid tag, or with a report path that violates FR-047's path or distinctness rules is refused as `record_invalid`. | Test |
| FR-103-AC-6 | A previous tag that is unknown, matches only a branch, peels to a non-commit object, names the current release commit, has a parent count other than one or has a parent outside the current baseline's first-parent history yields `not_released` with `change_report_previous_invalid`. | Test |
| FR-103-AC-7 | A committed report with invalid UTF-8, a missing or repeated Releases heading, missing or repeated baseline fields, a baseline field enclosed in a code block instead of the required list item, or a malformed commit ID yields `not_released` with `change_report_mismatch`. Each missing, ambiguous or invalid found value is `null`. | Test |
| FR-103-AC-8 | Editing the report only in the working tree or committing a later edit while leaving the signed tag in place does not change verification of the tagged release. Replacing the report in the release commit and retargeting the original signed tag payload to that replacement commit without a valid new signature yields `not_released` under FR-047 and FR-041. | Test |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-051](./FR-051-release-evidence-snapshot-placement.md); `ix://agent-ix/dossier/FR-273` for the document.
- **Downstream**: the auditor-facing dossier export.
