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
  - target: "ix://agent-ix/dossier/FR-272"
    type: "references"
  - target: "ix://agent-ix/dossier/FR-271"
    type: "references"
---

# FR-102: List the paths changed and the evidence runs added since the previous release

## Description

The comparison and evidence classification belong to Dossier (`ix://agent-ix/dossier/FR-271` and
`ix://agent-ix/dossier/FR-272`). Following the ownership split of
[FR-049](./FR-049-release-ownership-split-and-data-contract.md), the `release-changes` command SHALL write the paths
changed between the previous release baseline commit and the candidate baseline commit, plus the evidence run
records added in that range.

The range is the one [FR-052](./FR-052-release-history-since-the-previous-release.md) uses: the previous release is
named by its tag, which peels to a one-parent release commit whose parent is the previous baseline commit. The same
first-parent rules, refusals and request checks apply. The command adds no judgment: it does not say whether a
change matters.

The comparison uses the two baseline trees exactly. When the previous release commit has been merged back,
its retained files can be changes in that comparison. FR-052 permits an unverified previous tag that peels to
any one-parent commit. The command therefore cannot presume that a file added by that commit is an artifact
safe to exclude from a carry-forward analysis. A complete net tree difference preserves changes even when a
path introduced by the previous release commit was later modified or reused.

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
- A request that yields no result writes the `engineering-assurance.error/v1` machine error and exits 2. Codes are
  `release_changes_request_invalid`, `release_changes_request_unreadable`, `release_changes_baseline_commit_unknown`,
  `release_changes_previous_tag_unknown`, `release_changes_previous_not_a_release_commit`,
  `release_changes_previous_not_ancestor`, `release_changes_previous_not_on_first_parent`,
  `release_changes_repository_shallow`, `release_changes_git_failed`, `release_changes_result_encoding_failed`,
  `release_changes_path_unrepresentable` and `release_changes_first_release_has_no_previous`. The shared request,
  tag, ancestry, repository and Git errors have the meanings FR-052 gives their equivalents.

## Behavior

- The command SHALL compute `changed_paths` as the complete net tree difference between the previous baseline
  commit and the candidate baseline commit, with Git rename detection enabled and no gitattributes applied, whatever the working tree, the index, the repository configuration or the Git version supplies. Changes to the object type or file
  mode of an existing path count as modifications when the path is neither added, deleted nor renamed.
- The command SHALL apply the same tree difference rules to every path, including the previous release record,
  snapshot and optional change report.
- If a path introduced by the previous release commit remains at the same path in the candidate baseline,
  the command SHALL report it as added unless Git identifies it as a rename from a path in the previous baseline.
- If a path introduced by the previous release commit is absent from both baseline trees, the command SHALL omit that path.
- If a path or rename source to be reported cannot be represented as a UTF-8 path, the command SHALL report
  `release_changes_path_unrepresentable` and return no partial result.
- If more than `max_paths` paths changed, then the command SHALL write the first `max_paths` in path order and set
  `truncated` `true`; otherwise it SHALL set `truncated` `false`.
- The command SHALL list in `added_evidence_runs` a file under `evidence_runs_dir` when a commit on the first-parent
  history after the previous baseline commit added it and it is present at the baseline commit.
- The command SHALL follow FR-052's first-parent, shallow-repository, tag-resolution and ancestry rules, with the
  `release_changes_` codes.
- The command SHALL ignore Git replace refs and graft files in all object reads, including the baseline tree
  comparison and the first-parent history walk, as in FR-052.
- If `previous_release_tag` is `null`, then the command SHALL refuse with
  `release_changes_first_release_has_no_previous` before starting git.
- The command SHALL NOT read the working tree, open or parse a run record, or create, move, push or delete any ref.
- The command SHALL order `changed_paths` and `added_evidence_runs` by path, bytewise.
- Running the command twice over the same repository state SHALL yield byte-identical output.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-102-AC-1 | In a fictional repository with a signed previous release and three later first-parent commits that add, modify, rename and delete files and add two run records, the result lists exactly those paths with their change kinds, the rename's `from`, both run records, `truncated` `false`, and the previous baseline commit. | Test |
| FR-102-AC-2 | A previous release commit left off the candidate branch contributes no record, snapshot or change report path that is absent from both baselines. With that release commit merged back and those files retained, the result lists the retained paths as added. Later modifications or reuse at the same path still list an addition relative to the previous baseline, deletion before the candidate baseline omits the path, and renaming an artifact introduced after the previous baseline lists the new path as added when no previous-baseline path matches the rename. A changed pre-existing source path remains in the result. | Test |
| FR-102-AC-3 | A run record added before the previous baseline commit, or added in the range and deleted before the baseline commit, is not in `added_evidence_runs`. | Test |
| FR-102-AC-4 | With `max_paths` 2 and five changed paths, the result holds the first two in path order and `truncated` `true`. | Test |
| FR-102-AC-5 | `previous_release_tag` `null` is refused with `release_changes_first_release_has_no_previous` before git starts; an unknown tag, a shallow repository and a previous baseline that is not an ancestor give the matching `release_changes_` codes. | Test |
| FR-102-AC-6 | The command leaves refs, index and working tree unchanged, and two runs over the same state are byte-identical. | Test |
| FR-102-AC-7 | A changed path, rename source or added evidence run path that cannot be represented as UTF-8 yields `release_changes_path_unrepresentable` with exit 2 and no partial result. | Test |
| FR-102-AC-8 | In a fixture with a previous release and candidate baseline, installing a replace ref that supplies a different baseline tree and a graft file that supplies different parents leaves both `changed_paths` and `added_evidence_runs` identical to their values in the original repository state. | Test |

## Dependencies

- **Upstream**: [FR-052](./FR-052-release-history-since-the-previous-release.md),
  [FR-049](./FR-049-release-ownership-split-and-data-contract.md).
- **Downstream**: `ix://agent-ix/dossier/FR-272` reads the result; `ix://agent-ix/dossier/FR-271` checks the pairing
  through it.
