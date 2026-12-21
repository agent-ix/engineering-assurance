---
id: FR-102
title: "List the paths changed and the evidence runs added since the previous release"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-052"
    type: "extends"
  - target: "ix://agent-ix/engineering-assurance/FR-032"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-049"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-245"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-244"
    type: "references"
---

# FR-102: List the paths changed and the evidence runs added since the previous release

## Description

Quoin can say which bound evidence ran before a release and whether anything it covers has changed
(`ix://agent-ix/quoin/FR-245`), but only git knows what changed. Following the ownership split of
[FR-049](./FR-049-release-ownership-split-and-data-contract.md), Engineering Assurance SHALL provide a
`release-changes` command that runs the git part and writes the answer as data: the repository paths changed between
the previous release's baseline commit and the candidate baseline commit, and the evidence run records added in that
range.

The range is the one [FR-052](./FR-052-release-history-since-the-previous-release.md) uses: the previous release is
named by its tag, which peels to a one-parent release commit whose parent is the previous baseline commit. The same
first-parent rules, refusals and request checks apply. The command adds no judgment: it does not say whether a
change matters.

## Inputs

- One request document `engineering-assurance.release-changes-request/v1` with `protocol`, `repository` (absolute
  directory), `baseline_commit`, `previous_release_tag` (a tag name; `null` is refused, because a first release has
  nothing to compare with), `evidence_runs_dir` (a repository-relative directory, by default the FR-030 run directory
  `spec/evidence/runs`) and `max_paths` (an integer from 1 to 100000).
- `baseline_commit`, `previous_release_tag` and `evidence_runs_dir` follow the syntax rules FR-052 states for
  `baseline_commit`, `previous_release_tag` and `records_dir`.

## Outputs

- One line of JSON, protocol `engineering-assurance.release-changes/v1`, exit status 0, with `protocol`,
  `baseline_commit` (the request's value), `previous_release` (`{ tag, commit }`), `previous_baseline_commit` (the
  parent of the previous release commit), `changed_paths` (each `{ path, change }` with `change` one of `added`,
  `modified`, `deleted`, `renamed`, and `from` for `renamed`), `truncated`, and `added_evidence_runs` (each
  repository-relative path of a file under `evidence_runs_dir` added in the range and present at the baseline
  commit).
- A request that yields no result writes the `engineering-assurance.error/v1` machine error and exits 2, with the
  FR-052 codes renamed with the prefix `release_changes_`, plus `release_changes_first_release_has_no_previous`.

## Behavior

- The command SHALL compute `changed_paths` as the tree difference between the previous baseline commit and the
  baseline commit, with rename detection.
- The command SHALL NOT include in `changed_paths` the release record or snapshot files that only the previous
  release commit added, because the previous baseline commit is the parent of that commit.
- If more than `max_paths` paths changed, then the command SHALL write the first `max_paths` in path order and set
  `truncated` `true`; otherwise it SHALL set `truncated` `false`.
- The command SHALL list in `added_evidence_runs` a file under `evidence_runs_dir` when a commit on the first-parent
  history after the previous baseline commit added it and it is present at the baseline commit.
- The command SHALL follow FR-052's first-parent, shallow-repository, tag-resolution and ancestry rules, with the
  `release_changes_` codes.
- If `previous_release_tag` is `null`, then the command SHALL refuse with
  `release_changes_first_release_has_no_previous` before starting git.
- The command SHALL NOT read the working tree, open or parse a run record, or create, move, push or delete any ref.
- The command SHALL order `changed_paths` and `added_evidence_runs` by path, bytewise.
- Running the command twice over the same repository state SHALL yield byte-identical output.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-102-AC-1 | In a fictional repository with a signed previous release and three later first-parent commits that add, modify, rename and delete files and add two run records, the result lists exactly those paths with their change kinds, the rename's `from`, both run records, `truncated` `false`, and the previous baseline commit. | Test |
| FR-102-AC-2 | The release record and snapshot the previous release commit added are not in `changed_paths`. | Test |
| FR-102-AC-3 | A run record added before the previous baseline commit, or added in the range and deleted before the baseline commit, is not in `added_evidence_runs`. | Test |
| FR-102-AC-4 | With `max_paths` 2 and five changed paths, the result holds the first two in path order and `truncated` `true`. | Test |
| FR-102-AC-5 | `previous_release_tag` `null` is refused with `release_changes_first_release_has_no_previous` before git starts; an unknown tag, a shallow repository and a previous baseline that is not an ancestor give the matching `release_changes_` codes. | Test |
| FR-102-AC-6 | The command leaves refs, index and working tree unchanged, and two runs over the same state are byte-identical. | Test |

## Dependencies

- **Upstream**: [FR-052](./FR-052-release-history-since-the-previous-release.md),
  [FR-049](./FR-049-release-ownership-split-and-data-contract.md).
- **Downstream**: `ix://agent-ix/quoin/FR-245` reads the result; `ix://agent-ix/quoin/FR-244` checks the pairing
  through it.
