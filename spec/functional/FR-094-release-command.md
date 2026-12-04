---
id: FR-094
title: "Cut a signed, verified release tag with one command"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-048"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-051"
    type: "references"
  - target: "ix://agent-ix/engineering-assurance/FR-093"
    type: "references"
---

# FR-094: Cut a signed, verified release tag with one command

## Description

Tracked by Linear EA-192. The `release` command takes a committed Baseline to a signed release tag on the remote in one run, with one touch of the signing key:

`engineering-assurance release <tag> --baseline <path> [--decision-owner <principal>] [--snapshot <file>] [--push | --no-push] [--ix-flow <program>] [--skill-root <dir>]`

`<tag>` is the new tag, of letters, digits, `.`, `_` and `-` that starts with a letter or digit. A name that starts with `-` can be given after `--` and is refused as `release_tag_invalid`. `--baseline` is the repository-relative path of the Baseline document ([FR-046](./FR-046-baseline-archetype.md)); the Baseline commit is the commit `HEAD` names, which is why the working tree must be clean. The command does not choose a Baseline for the person: a repository that has none commits one first. `--decision-owner` defaults to the git `user.email`. `--snapshot` is a file whose bytes become the release evidence snapshot ([FR-051](./FR-051-release-evidence-snapshot-placement.md)); without it the snapshot is a small JSON object that names the tag and the Baseline commit. Pushing is the default; `--no-push` stops after local verification. `--ix-flow` and `--skill-root` name the `ix-flow` executable and the installed `assurance-onboarding` skill that the decision workflow runs; they default to `ix-flow` on `PATH` and the skill under `IX_HOME` (or `~/.ix`).

The command runs these steps in the current repository, and a refusal before the signing step creates no tag, no commit reference and no change to the working tree, the index or any branch. The preflight refusals of step 1 write nothing at all; a later refusal leaves only the decision workflow run and the snapshot copy under `<git dir>/engineering-assurance/release`, which a repeated run for the same tag and Baseline commit resumes.

1. It refuses unless the working tree is clean, the tag exists neither locally nor on `origin` (the remote check is skipped with `--no-push`), the git configuration can sign a verifiable tag ([FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md)), and the configured signing key's public key is listed for the decision owner in `.engineering-assurance/allowed_signers`. It makes these checks before any signing so that a person is never asked to touch a key for a release that cannot verify.
2. It runs the `release-decision` workflow ([FR-048](./FR-048-human-release-decision-workflow.md)) in process: `present` for the Baseline at `HEAD`, then `decide` with the choice `release` and the meaning `approved for release`. Running the command is the decision owner's choice. The decision workflow state is kept under the repository's git directory so that it never dirties the working tree, and a repeated run for the same tag and Baseline commit resumes the same run.
3. It builds the release commit of [FR-047](./FR-047-release-record-and-signed-release-tag.md) with git plumbing and without touching the current branch, the index or the working tree: one parent, the Baseline commit, and exactly two added files, the record `release/<tag>.md` and the snapshot `release/<tag>.snapshot.json`. The paths carry the tag because the same files cannot be added to a Baseline commit that already holds them.
4. It writes the tag message of the decision workflow with its `Approved-Record-Digest` line completed with the `git-blob:` id git reports for the record in the release commit, and creates the signed annotated tag at the release commit with the same git invocation, read-back and clean-up as `approval-tag`, in the foreground so that the touch prompt reaches the terminal.
5. It runs `release-verify` in process against `.engineering-assurance/allowed_signers` and the record. Unless the status is `released` it deletes the local tag, leaves the release commit unreferenced, pushes nothing and reports the reasons.
6. It pushes only `refs/tags/<tag>` to `origin` (`git push --no-follow-tags origin refs/tags/<tag>:refs/tags/<tag>`, so the person's `push.followTags` cannot add other tags) when the status is `released`, which starts the caller's tag attestation workflow ([FR-070](./FR-070-release-and-receipt-workflow-files.md)). It never pushes a branch.

The result is one JSON line, protocol `engineering-assurance.release-result/v1`, with `tag`, `release_commit`, `baseline_commit`, `record_path`, `snapshot_path`, `status` (the `release-verify` status) and `pushed`.

The baseline tier is a repository whose record sink ([FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md)) is `none` and whose only continuous integration on release is the tag attestation. It cuts a release with this command alone: no per-pull-request approval statement is needed, because the signed tag and the release record are the approval ([FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md)).

## Behavior

- The command SHALL refuse with `release_working_tree_dirty` when the working tree has any change, tracked or untracked.
- The command SHALL refuse with `release_tag_exists` when the tag exists locally or, unless `--no-push` is given, on `origin`.
- The command SHALL refuse with `release_signer_not_listed` when the decision owner has no line in `.engineering-assurance/allowed_signers` that holds the public key of the configured signing key, and with `release_signing_key_unreadable` when that public key cannot be read.
- The command SHALL refuse with the stable code of the `approval-tag` signing check when git cannot sign a verifiable tag.
- The command SHALL refuse with `release_tag_invalid` for a tag name outside the form above.
- The command SHALL report a refusal of the `release-decision` workflow with that workflow's own code.
- The command SHALL create the release commit with exactly one parent, the Baseline commit, and add only `release/<tag>.md` and `release/<tag>.snapshot.json`.
- The command SHALL NOT move the current branch, change the index or the working tree, or push anything but `refs/tags/<tag>`.
- The command SHALL complete the `Approved-Record-Digest` line from the object id git reports and compute no digest of its own.
- The command SHALL push the tag only when `release-verify` reported `released`.
- The command SHALL remove the tag it wrote and report `release_not_verified` with the reasons when `release-verify` reported another status.
- The command SHALL create the tag through the code `approval-tag` uses.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-094-AC-1 | In a fixture repository with a software `ed25519` key set up by `release-setup`, `release v0.0.1 --no-push` yields `release-verify` status `released`; the tag peels to a commit whose single parent is the Baseline commit and that adds only `release/v0.0.1.md` and `release/v0.0.1.snapshot.json`; the branch, the index and the working tree are unchanged. | Test |
| FR-094-AC-2 | With a local bare repository as `origin`, the same run pushes the tag and no branch, and the remote holds exactly the tag. This holds with `push.followTags=true` and another unpushed annotated tag in the release commit's history. | Test |
| FR-094-AC-3 | A dirty working tree, an existing local tag, an existing tag on `origin` and a signing key whose public key is not listed for the decision owner each yield their stable code, and no tag, no release commit reference and no push result from the run. | Test |
| FR-094-AC-4 | A run whose verification is not `released` (the decision owner's trust entry restricts its namespaces to one other than git, so the tag signature does not verify) removes the tag it wrote, pushes nothing and yields `release_not_verified`. | Test |
| FR-094-AC-5 | A tag name with a `/`, whitespace or (given after `--`) a leading `-` yields `release_tag_invalid`, and a missing Baseline file yields the decision workflow's `baseline_file_absent`. | Test |

## Dependencies

- **Upstream**: [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md), [FR-047](./FR-047-release-record-and-signed-release-tag.md), [FR-048](./FR-048-human-release-decision-workflow.md), [FR-051](./FR-051-release-evidence-snapshot-placement.md), [FR-093](./FR-093-release-setup-command.md).
- **Downstream**: [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md).
