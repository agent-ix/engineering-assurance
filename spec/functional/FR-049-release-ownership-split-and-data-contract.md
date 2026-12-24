---
id: FR-049
title: "Own the release record and its verification; hand Quoin the result as data"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-048"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-052"
    type: "requires"
---

# FR-049: Own the release record and its verification; hand Quoin the result as data

## Description

Engineering Assurance SHALL own the Release archetype, the release
record and its verification
([FR-047](./FR-047-release-record-and-signed-release-tag.md)). Quoin consumes the
release result as data and runs no git, as it already does for the change
approvals of
[FR-041](./FR-041-signed-tag-approval-of-a-change-assurance-record.md). The
split is:

| Concern | Engineering Assurance | Quoin | Dossier |
| --- | --- | --- | --- |
| Release archetype, schema, template | owns | none | none |
| Reading a commit, signature and tag verification, `release-verify` | owns, runs git | runs no git | consumes the result |
| The `release-verify` result | produces | retains it as data, never re-verifies | consumes it as data |
| Exact release SBOM evidence | verifies the binding to the release commit and reports its identity (FR-047) | none | consumes evidence supplied by the acquisition adapter |
| The `release-history` result ([FR-052](./FR-052-release-history-since-the-previous-release.md)) | produces, runs git | takes it as data, runs no git | consumes the snapshot's recorded history |
| The `release-changes` result ([FR-102](./FR-102-release-changes-since-the-previous-release.md)) | produces, runs git | none | takes it as data |
| Release comparison, evidence carry-forward classification and standalone change report | checks report placement and pairing under FR-103 | supplies evidence inputs | owns comparison, classification and report generation |
| SOUP report, evidence status, anomaly report | reads as supplied files | produces them and supplies them as files | consumes evidence inputs |
| The release decision | records the person's signed decision | none | none |

There are three interfaces to a consumer. The first is the `release-verify` result of FR-047, which Quoin retains. The
second is the `release-history` result of FR-052, a list of change-assurance records that Quoin copies into the
release evidence snapshot (`ix://agent-ix/quoin/FR-168`). The third is the `release-changes` result of FR-102,
which Dossier uses for comparison and carry-forward classification (`ix://agent-ix/dossier/FR-271` and
`ix://agent-ix/dossier/FR-272`). The data contract of the first is: the
`status`, the `reasons` list, the `approval` member, and on `released` the
`release`, `release_commit`, `baseline_commit`, `approver`, `meaning`,
`signed_at` and `accepted_anomalies` members. The `release.sbom_artifact`
member comes from FR-047 and the `change_report` member comes from FR-103.
The `release` command ([FR-094](./FR-094-release-command.md)) runs `quoin anomaly report --json` and
hands the output to the decision workflow as a file; no other release code starts Quoin. The files
Engineering Assurance reads from Quoin are the evidence-status, SOUP-report and
anomaly-report files named in
[FR-048](./FR-048-human-release-decision-workflow.md): the evidence
status of `ix://agent-ix/quoin/FR-115`, the SOUP report of
`ix://agent-ix/quoin/FR-144` and the anomaly report of
`ix://agent-ix/quoin/FR-162`, in the formats those requirements define.
Engineering Assurance copies no schema, reads only the members
FR-048 lists, and refuses an unreadable file with `release_input_unreadable`.

Out of scope: how consumers present, store or report the result, and implementation changes in other repositories.

## Outputs

- The `engineering-assurance.release-verify-result/v1` line fixed by FR-047, the
  `engineering-assurance.release-history/v1` line fixed by FR-052, and the
  `engineering-assurance.release-changes/v1` line fixed by FR-102, as the release data interfaces to consumers.

## Behavior

- Engineering Assurance SHALL offer the `release-verify` result and the
  `release-history` and `release-changes` results as its only release data interfaces to consumers.
- Engineering Assurance SHALL NOT classify carried-forward evidence, compare release snapshots or render the standalone change report.
- Engineering Assurance SHALL NOT compute SOUP, evidence or anomaly status.
- The release-decision workflow SHALL read SOUP, evidence and anomaly status
  from supplied files only.
- The `release-verify` result SHALL NOT require its consumer to run git, read
  the repository or re-verify a signature to use it.
- When a downstream report uses the snapshot or bound SBOM, its acquisition
  adapter SHALL read those bytes at the verified `release_commit` as FR-047
  specifies. The downstream report consumes the result and acquired bytes.
- Engineering Assurance SHALL NOT mutate a Quoin record.
- Engineering Assurance SHALL NOT embed a Quoin schema copy.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-049-AC-1 | Every member a consumer needs to retain a release (status, approver, meaning, signed time, baseline commit, accepted anomalies, the FR-041 approval) is present in one `released` result without a second command, and a `not_released` result carries its `reasons`. | Test |
| FR-049-AC-2 | `release-verify` and the release-decision workflow start git themselves and do not invoke Quoin; their results are the same when the Quoin executables are absent. | Test |
| FR-049-AC-3 | The evidence-status, SOUP-report and anomaly-list inputs are read from files and no code of the release module derives any of them from the repository; the `release` command obtains the anomaly report only by running `quoin anomaly report --json`. | Inspection |
| FR-049-AC-4 | The repository holds no copy of a Quoin schema or record for these inputs. | Inspection |
| FR-049-AC-5 | The `release-changes` command produces the FR-102 result with Quoin and Dossier executables absent. | Test |
| FR-049-AC-6 | Static inspection shows that Engineering Assurance produces Git comparison inputs without computing carry-forward classifications, comparing snapshot content or rendering the standalone change report. | Inspection |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-052](./FR-052-release-history-since-the-previous-release.md),
  [FR-048](./FR-048-human-release-decision-workflow.md),
  [FR-102](./FR-102-release-changes-since-the-previous-release.md),
  [FR-103](./FR-103-signed-change-report-in-the-release-commit.md).
- **Downstream**: Quoin's release consumer and Dossier's `ix://agent-ix/dossier/FR-271`,
  `ix://agent-ix/dossier/FR-272` and `ix://agent-ix/dossier/FR-273`.
