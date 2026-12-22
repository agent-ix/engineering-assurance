---
id: FR-051
title: "Place the release evidence snapshot in the release commit and check it is there"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-049"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-166"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-167"
    type: "references"
---

# FR-051: Place the release evidence snapshot in the release commit and check it is there

## Description

Tracked by Linear EA-101. A release carries a release evidence snapshot: one file that Quoin writes
(`ix://agent-ix/quoin/FR-166`, format `ix://agent-ix/quoin/FR-167`) stating the evidence state of the baseline.
The person commits that file into the release commit beside the release record, and the signed release tag binds
it through git's own commit hash. No digest, hash, manifest or pin of the evidence snapshot is recorded, because the
commit hash of the release commit already fixes every byte of the snapshot.
When the Release record declares an SBOM, FR-047 admits an additional file
at its distinct artifact reference. FR-047 checks the digest of this SBOM.

The ownership split, which extends that of [FR-049](./FR-049-release-ownership-split-and-data-contract.md):

| Concern | Engineering Assurance | Quoin |
| --- | --- | --- |
| Snapshot contents, format, determinism | none | owns |
| Writing the snapshot file | none | owns, runs no git |
| Resolving the release tag to its commit | owns, runs git | none |
| Checking the snapshot is present at that commit | owns | none |
| Reading the snapshot's members | none | none; the consumers are the dossier export that reads Quoin's reports (`ix://agent-ix/quoin/FR-162`) and the people who review the release, outside this repository |
| Committing the snapshot and signing the tag | the person, with their own git | none |

### Why the release commit carries the snapshot

[FR-047](./FR-047-release-record-and-signed-release-tag.md) fixed the release commit as the single child of the
baseline commit that adds only the record. That rule is amended here to the record and the snapshot, for this
reason: the tag can bind only what its commit contains. A snapshot placed in the baseline commit would change the
baseline it describes and would be a file of the baseline it reports on. A snapshot
placed in a second commit after the release commit would break the single-parent rule and leave the tag pointing
before it. A snapshot bound by a digest in the record would add the digest this repository refuses to keep. A single
release commit that adds the record and the snapshot keeps one parent and leaves the baseline untouched. Its tree
is the baseline plus those two files, the SBOM when named under FR-047, and
the standalone change report when named under
[FR-103](./FR-103-signed-change-report-in-the-release-commit.md).

The snapshot path must not exist at the baseline commit, so that the release commit adds it and the snapshot is never
a file of the baseline it reports on. This excludes reusing a fixed path across releases when an
earlier release commit was merged back, and any path that already holds a file at the baseline commit. The reasons
`release_commit_snapshot_not_added` and `release_commit_changes_other_paths` are stated in
[FR-047](./FR-047-release-record-and-signed-release-tag.md) Behavior and are not repeated here.

The snapshot is written from the baseline state. Quoin needs the baseline commit hash, not the release commit
hash, so no step needs a hash that does not yet exist. The order is: the snapshot is written, the person commits it
and the record, then signs the tag.

`release-verify` checks the snapshot's presence. It does not parse the snapshot, so it embeds no Quoin schema
([FR-049](./FR-049-release-ownership-split-and-data-contract.md)).

Out of scope: the content and format of the snapshot, parsing it, deciding whether its evidence suffices, and any
git write.

## Behavior

- `release-verify` SHALL require `snapshot_path` in the Release document, as FR-047 defines it.
- `release-verify` SHALL resolve the release tag to its commit with git.
- `release-verify` SHALL test `snapshot_path` at that commit with git object access.
- `release-verify` SHALL test `snapshot_path` at the baseline commit with git object access.
- If `snapshot_path` exists at the baseline commit, then `release-verify` SHALL report `snapshot_path_present_at_baseline`.
- If `snapshot_path` equals `record_path`, then `release-verify` SHALL report `record_invalid`.
- If the record names `change_report_path` equal to `snapshot_path`, then `release-verify` SHALL report `record_invalid`.
- The release commit SHALL contain only the additions allowed by FR-047,
  including any declared SBOM and any report named under FR-103.
- `release-verify` SHALL NOT parse the snapshot.
- `release-verify` SHALL NOT read the snapshot from the working tree.
- `release-verify` SHALL NOT record, compute or accept a digest, hash or manifest of the snapshot.
- The `released` result SHALL carry `snapshot_path` under `release`.
- The release-decision workflow SHALL NOT write, commit or stage the snapshot.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-051-AC-1 | A release commit that is the single child of the baseline commit and adds exactly the record and the snapshot yields `released` with `release.snapshot_path`, and the tag's tree differs from the baseline tree by those two paths only. | Test |
| FR-051-AC-2 | A release commit that adds the record but not `snapshot_path` yields `release_commit_snapshot_not_added`, with the other checks still evaluated. | Test |
| FR-051-AC-3 | A release commit that adds an unnamed path yields `release_commit_changes_other_paths`, including when a named SBOM or change report is also added. A snapshot present only in the working tree, or added in a later commit, yields `release_commit_snapshot_not_added`. A commit adding only the record, snapshot and any distinct SBOM or change report named by a valid Release document passes the path allowance when each added path is absent from the baseline. | Test |
| FR-051-AC-4 | A Release document whose `snapshot_path` equals the request's `record_path`, breaks the repository path rules (absolute, `..`, glob, control character, space-leading segment), or is missing is refused as `record_invalid`. | Test |
| FR-051-AC-5 | A snapshot whose bytes are not valid JSON, committed at `snapshot_path`, does not change the verdict. | Test |
| FR-051-AC-6 | The result carries no member that Engineering Assurance computed from the snapshot's content. | Test |
| FR-051-AC-7 | The release-decision workflow run to a `release` choice leaves the repository unchanged and writes no snapshot. | Test |
| FR-051-AC-8 | A `snapshot_path` that holds a file, or an earlier release's snapshot, at the baseline commit yields `snapshot_path_present_at_baseline` and not `released`, and a release commit that modifies such a file is not reported as having added it. | Test |
| FR-051-AC-9 | Static inspection shows no code in the release module that opens or parses the snapshot's members. | Inspection |

## Dependencies

- **Upstream**: [FR-047](./FR-047-release-record-and-signed-release-tag.md),
  [FR-049](./FR-049-release-ownership-split-and-data-contract.md); `ix://agent-ix/quoin/FR-166` and
  `ix://agent-ix/quoin/FR-167` for the file.
- **Downstream**: [FR-053](./FR-053-snapshot-and-attestations-never-replace-the-decision.md),
  [FR-103](./FR-103-signed-change-report-in-the-release-commit.md).
