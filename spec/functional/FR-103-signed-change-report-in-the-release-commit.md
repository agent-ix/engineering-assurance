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
  - target: "ix://agent-ix/quoin/FR-246"
    type: "references"
---

# FR-103: Optionally place the standalone change report in the release commit and check it there

## Description

By default a team reviews the working change report (`ix://agent-ix/quoin/FR-244`) and nothing about it is signed.
When the release owner wants a record a reviewer outside the team can rely on, the standalone change report
(`ix://agent-ix/quoin/FR-246`, `DOS-CHG`) goes into the release commit beside the release record and the snapshot
([FR-051](./FR-051-release-evidence-snapshot-placement.md)). The named person's signed release tag
([FR-047](./FR-047-release-record-and-signed-release-tag.md)) then binds the report through git's commit hash, as it
binds the snapshot. No separate signature, digest or manifest is added.

The choice is per release and is recorded in the release record. `release-verify` checks that what the record says
matches what the release commit holds.

## Inputs

- The release record's optional member `change_report_path`: a repository-relative path, or absent.
- The release commit, its parent (the baseline commit) and the previous release tag the record names.

## Outputs

- In the `release-verify` result, a `change_report` member: `absent` when the record has no `change_report_path`,
  otherwise `{ path, status }` with `status` `present` or the failure code.

## Behavior

- If the release record has no `change_report_path`, then `release-verify` SHALL report `change_report` `absent` and
  SHALL NOT treat that as a failure.
- If the record names a `change_report_path`, then `release-verify` SHALL check that the release commit adds that
  file and that it was not present at the baseline commit, and SHALL fail with `change_report_missing` otherwise.
- If the record names a `change_report_path`, then `release-verify` SHALL check that the file's `## Releases`
  section names the baseline commit as the current baseline and the parent of the previous release tag's commit as
  the previous baseline, and SHALL fail with `change_report_mismatch` naming the expected and found values otherwise.
- `release-verify` SHALL NOT parse or judge the report's other sections.
- `release-verify` SHALL NOT state that a report it found is accepted or sufficient; the release decision stays the
  named person's.
- The release commit SHALL still add only the files FR-047 and FR-051 allow, plus the named change report.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-103-AC-1 | A fictional signed release without `change_report_path` verifies as before, with `change_report` `absent`. | Test |
| FR-103-AC-2 | A signed release whose commit adds the named change report, naming the right baselines, verifies `released` with `change_report` `{ path, present }`. | Test |
| FR-103-AC-3 | A record naming a change report the release commit does not add fails with `change_report_missing`; a report naming another previous baseline fails with `change_report_mismatch` naming both values. | Test |
| FR-103-AC-4 | A release commit that adds an unnamed extra file still fails as FR-047 states, with or without a change report. | Test |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-051](./FR-051-release-evidence-snapshot-placement.md); `ix://agent-ix/quoin/FR-246` for the document.
- **Downstream**: the auditor-facing dossier export.
