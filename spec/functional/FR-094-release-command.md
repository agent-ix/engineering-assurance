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
  - target: "ix://agent-ix/engineering-assurance/FR-098"
    type: "references"
---

# FR-094: Cut a signed, verified release tag with one command

## Description

Tracked by Linear EA-192 and EA-195. The `release` command takes the committed `HEAD` to a signed release tag on the remote in one run, with one touch of the signing key:

`engineering-assurance release <tag> [--name <name>] [--decision-owner <principal>] [--snapshot <file>] [--sbom <file> --sbom-path <path>] [--evidence-status <file>] [--soup-report <file>] [--accept-anomaly <id|path>]... [--quoin <program>] [--push | --no-push] [--ix-flow <program>] [--skill-root <dir>] [--second-signature-key <path>]`

`<tag>` is the new tag, of letters, digits, `.`, `_` and `-` that starts with a letter or digit. A name that starts with `-` can be given after `--` and is refused as `release_tag_invalid`. The baseline commit is the commit `HEAD` names, which is why the working tree must be clean; it becomes the single parent of the release commit. `--name` is the release name; without it the name is the last segment of the URL that `git remote get-url origin` reports, after a trailing `/` and a trailing `.git` are removed and the text is split at the last `/` or `:`. A last segment `origin` names the remote and not the repository, as with a local mirror `origin.git`; the name is then the folder name of the working tree. With neither a `--name` nor a usable origin the command refuses with `release_name_unknown`. `--decision-owner` defaults to the git `user.email`. `--snapshot` is a file whose bytes become the release evidence snapshot ([FR-051](./FR-051-release-evidence-snapshot-placement.md)); without it the snapshot is a small JSON object that names the tag and the baseline commit. `--quoin` names the Quoin executable (default `quoin` on `PATH`); the command runs `quoin anomaly report --json` with it at `HEAD`, and the output is the anomaly report of the decision ([quoin FR-162](ix://agent-ix/quoin/FR-162)). Quoin exits 1 when the report has an `unreadable` entry and still writes the JSON, so the command keeps the output whatever the exit status and refuses with `release_input_unreadable` only when Quoin cannot be started or does not write one JSON object. Quoin 0.46.0 is the last Quoin release with `anomaly report`; the command moved to Dossier in Quoin 0.47.0. A Quoin that reports the command as not found is refused with `release_quoin_command_missing`, and the message names the command and says how to install Quoin 0.46.0 outside the repository and pass it with `--quoin`. `--evidence-status` and `--soup-report` are optional Quoin files shown to the decision as supplied. `--accept-anomaly` is repeatable and names an anomaly id or an unreadable path; the command refuses while any anomaly the report lists, or any path it could not read, is not named. Without a flag no anomaly is accepted. Pushing is the default; `--no-push` stops after local verification. `--ix-flow` and `--skill-root` name the `ix-flow` executable and the installed `assurance-onboarding` skill that the decision workflow runs; they default to `ix-flow` on `PATH` and the skill under `IX_HOME` (or `~/.ix`). `--second-signature-key` names the companion key file of [FR-098](./FR-098-second-signature-in-the-tag-message.md); with it the release tag carries a second signature, and a failure to make or verify it removes the tag and refuses with `release_second_signature_failed`. When the temporary folder cannot hold the private copy of the signer list the companion is checked against, the command refuses with `release_temporary_folder_unwritable` ([FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md)) and writes no tag.

`--sbom` supplies the final SBOM bytes, and `--sbom-path` supplies the
repository-relative artifact reference in the release commit. Each requires
the other. The reference follows FR-047. It must be unused at the baseline,
and every existing ancestor must be a directory.
The source is a regular file of at most 8 MiB.

The command runs these steps in the current repository, and a refusal before the signing step creates no tag, no commit reference and no change to the working tree, the index or any branch. The preflight refusals of step 1 write nothing at all; a later refusal leaves only the decision workflow run, the snapshot copy and the anomaly report `anomalies-<tag>.json` under `<git dir>/engineering-assurance/release`, which a repeated run for the same tag and baseline commit resumes.

1. It refuses unless the repository is not a shallow clone (`release_repository_shallow`), the working tree is clean, the tag exists neither locally nor on `origin` (the remote check is skipped with `--no-push`), the git configuration can sign a verifiable tag ([FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md)), and the configured signing key's public key is listed for the decision owner in `.engineering-assurance/allowed_signers`. It makes these checks before any signing so that a person is never asked to touch a key for a release that cannot verify.
2. It captures the optional SBOM bytes and their identity, then runs the `release-decision` workflow ([FR-048](./FR-048-human-release-decision-workflow.md)) in process. It presents `HEAD`, the anomaly report and the SBOM reference, type and digest when supplied. When the presentation has an SBOM, it displays that retained tuple on stderr before recording the choice. It then decides with the choice `release` and the meaning `approved for release`, on the digest of the presentation it has just made. Running the command is the decision owner's choice. The decision workflow state is kept under the repository's git directory so that it never dirties the working tree. A repeated run for the same tag and baseline commit requires the same SBOM binding, decides on the reports as they are at that run, and keeps the release id of the first run.
3. It builds the release commit of [FR-047](./FR-047-release-record-and-signed-release-tag.md) with git plumbing and without touching the current branch, the index or the working tree. The single parent is the baseline. The commit adds the record `release/<tag>.md`, the snapshot `release/<tag>.snapshot.json` and, when supplied, the captured SBOM bytes at the declared reference. The Release record carries the binding presented to the owner.
4. It writes the tag message of the decision workflow with its `Approved-Record-Digest` line completed with the `git-blob:` id git reports for the record in the release commit, and creates the signed annotated tag at the release commit with the same git invocation, read-back and clean-up as `approval-tag`, in the foreground so that the touch prompt reaches the terminal.
5. It runs `release-verify` in process against `.engineering-assurance/allowed_signers` and the record. Unless the status is `released` it deletes the local tag, leaves the release commit unreferenced, pushes nothing and reports the reasons.
6. It pushes only `refs/tags/<tag>` to `origin` (`git push --no-follow-tags origin refs/tags/<tag>:refs/tags/<tag>`, so the person's `push.followTags` cannot add other tags) when the status is `released`, which starts the caller's tag attestation workflow ([FR-070](./FR-070-release-and-receipt-workflow-files.md)). It never pushes a branch.

The result is one JSON line, protocol `engineering-assurance.release-result/v1`, with `tag`, `release_commit`, `baseline_commit` (the release commit's parent), `record_path`, `snapshot_path`, `status` (the `release-verify` status) and `pushed`.

The baseline tier is a repository whose record sink ([FR-055](./FR-055-per-repo-sink-configuration-and-visibility-default.md)) is `none` and whose only continuous integration on release is the tag attestation. It cuts a release with this command alone: no per-pull-request approval statement is needed, because the signed tag and the release record are the approval ([FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md)).

## Behavior

- The command SHALL refuse with `release_working_tree_dirty` when the working tree has any change, tracked or untracked.
- The command SHALL refuse with `release_tag_exists` when the tag exists locally or, unless `--no-push` is given, on `origin`.
- The command SHALL refuse with `release_signer_not_listed` when the decision owner has no line in `.engineering-assurance/allowed_signers` that holds the public key of the configured signing key, and with `release_signing_key_unreadable` when that public key cannot be read.
- The command SHALL refuse with the stable code of the `approval-tag` signing check when git cannot sign a verifiable tag.
- The command SHALL refuse with `release_tag_invalid` for a tag name outside the form above.
- The command SHALL report a refusal of the `release-decision` workflow with that workflow's own code.
- When a repeated run replaces the inputs of an earlier try, the command SHALL name them on stderr before it records the choice.
- The command SHALL refuse with `release_repository_shallow` when the repository is a shallow clone.
- The command SHALL refuse with `release_name_unknown` when no `--name` is given and the origin URL yields no name.
- The command SHALL run `quoin anomaly report --json` at the clean `HEAD`, keep its output whatever its exit status, and refuse with `release_input_unreadable` when Quoin cannot be started or its output is not one JSON object.
- If Quoin writes no JSON object, exits 2 and reports `anomaly report` as a command that is not found, then the command SHALL refuse with `release_quoin_command_missing` instead.
- The `release_quoin_command_missing` message SHALL name the program, the missing command, Quoin 0.46.0, the install line `npm install --prefix $HOME/.local/share/quoin-0.46.0 @agent-ix/quoin@0.46.0` and the option `--quoin $HOME/.local/share/quoin-0.46.0/node_modules/.bin/quoin`.
- When `release` refuses with `release_input_unreadable` because of the anomaly report, the message SHALL name the Quoin program and give the reason the run has: why the program could not be run to its end, or else its exit status and what it wrote to standard error, or to standard output when standard error holds nothing, or that it wrote nothing. The reason is one line: control characters become spaces, and of a longer text the first and the last 1,000 characters are kept. The message SHALL NOT hold the arguments or the environment of the run beyond the fixed words `anomaly report --json`.
- The command SHALL refuse with `anomaly_not_accepted` when a listed anomaly or unreadable path is not named by `--accept-anomaly`.
- The command SHALL refuse with `accepted_anomaly_unknown` when a named id or path is not listed.
- The command SHALL write each named id and path, and only those, as `accepted_anomalies`.
- The command SHALL create the release commit with exactly one parent, the baseline commit, and add only `release/<tag>.md`, `release/<tag>.snapshot.json`, and any bound SBOM.
- If the SBOM reference is invalid, conflicts with either release path or
  already exists at the baseline, then the command SHALL refuse before signing
  with `release_sbom_path_invalid`. If the source cannot be read as a bounded
  regular file, then the command SHALL refuse with `release_input_unreadable`.
- If the source bytes are not a CycloneDX JSON document of specification
  version 1.3 to 1.7, which is what the recorded media type
  `application/vnd.cyclonedx+json` declares, then the command SHALL refuse
  before signing with `release_sbom_invalid`.
- The command SHALL NOT move the current branch, change the index or the working tree, or push anything but `refs/tags/<tag>`.
- The command SHALL complete the `Approved-Record-Digest` line from the object id git reports.
- The command SHALL push the tag only when `release-verify` reported `released`.
- The command SHALL remove the tag it wrote and report `release_not_verified` with the reasons when `release-verify` reported another status.
- The command SHALL create the tag through the code `approval-tag` uses.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-094-AC-1 | In a fixture repository with a software `ed25519` key set up by `release-setup`, `release v0.0.1 --no-push` yields `release-verify` status `released`; the tag peels to a commit whose single parent is the baseline commit and that adds only `release/v0.0.1.md` and `release/v0.0.1.snapshot.json`; the branch, the index and the working tree are unchanged. | Test |
| FR-094-AC-2 | With a local bare repository as `origin`, the same run pushes the tag and no branch, and the remote holds exactly the tag. This holds with `push.followTags=true` and another unpushed annotated tag in the release commit's history. | Test |
| FR-094-AC-3 | A dirty working tree, an existing local tag, an existing tag on `origin` and a signing key whose public key is not listed for the decision owner each yield their stable code, and no tag, no release commit reference and no push result from the run. | Test |
| FR-094-AC-4 | A run whose verification is not `released` (the decision owner's trust entry restricts its namespaces to one other than git, so the tag signature does not verify) removes the tag it wrote, pushes nothing and yields `release_not_verified`. | Test |
| FR-094-AC-5 | A tag name with a `/`, whitespace or (given after `--`) a leading `-` yields `release_tag_invalid`, and a shallow clone yields `release_repository_shallow` with no tag and no release commit. | Test |
| FR-094-AC-6 | `release` runs `quoin anomaly report --json` at the clean `HEAD`: a Quoin that lists an anomaly the command is not told to accept yields `anomaly_not_accepted` naming it and writes no tag, and with `--accept-anomaly` naming it the record's `accepted_anomalies` holds exactly the named ids; output of a real Quoin report that exits 1 with an `unreadable` entry is kept and the entry's `path` must be named; a Quoin that cannot be started, or prints a document that is not a JSON object, yields `release_input_unreadable`. | Test |
| FR-094-AC-7 | The release name is `--name`, else the origin URL's last segment for a URL ending in `/repo.git`, `/repo/`, `host:repo.git` or `file:///path/repo.git`, and the working tree's folder name for a URL whose last segment is `origin`; with neither, `release_name_unknown`. The record's `name` and the tag subject carry it. | Test |
| FR-094-AC-8 | A `release` run in a repository whose `HEAD` is its only commit yields `released`, and the release commit has that commit as its only parent. | Test |
| FR-094-AC-9 | With both SBOM options, the CLI displays the retained reference, media type and exact-byte digest on stderr before signing and writes its usual JSON result on stdout. The signed record contains the same tuple. The release commit includes the originally captured bytes even if the supplied file changes after presentation, and an independent `release-verify` run reports the binding. | Test |
| FR-094-AC-10 | An unpaired SBOM option, a non-regular, missing or oversized source, and a reference that is invalid, exists at the baseline or has a file or directory conflict with a baseline file or another release path each refuse before presentation and signing. | Test |
| FR-094-AC-11 | With the published Quoin 0.46.0, `release` reads the anomaly report of a repository with a listed anomaly and an unreadable document, refuses until both are accepted, and then yields `released`. With a later published Quoin that has no `anomaly report`, `release` yields `release_quoin_command_missing` with a message that names `anomaly report` and Quoin 0.46.0, and writes no tag. When the printed install line is run in the same repository, the next `release` with the printed `--quoin` option yields `released`. Any other Quoin failure keeps `release_input_unreadable`. | Test |
| FR-094-AC-12 | The release guide names the Quoin release that `release` needs and how to install it beside the current Quoin, gives the same install path as the `release_quoin_command_missing` message, and says which Quoin release the other steps use. | Inspection |
| FR-094-AC-13 | A `release` that was refused, repeated on the same commit after the anomaly report, the evidence status file, the SOUP report file or the snapshot file changed, decides on the new content: a new anomaly that is not accepted refuses it with `anomaly_not_accepted` and no tag, and with every anomaly accepted the retained presentation holds the new content, the release id of the first try is kept and stderr names the replaced inputs. | Test |
| FR-094-AC-14 | The commands of the release guide that sign a release tag again, run as printed after an `engineering-assurance release` whose signer has expired since, give the tag a signature by the current key with the same record, digest and meaning, and `release-verify` with `require_current_signer` `true` then reports `released`. The same holds for a tag with a second signature. | Test |
| FR-094-AC-15 | An `--sbom` source that holds `not json`, `[]`, `{}`, `{"components":5}`, a document of another `bomFormat`, without `specVersion`, or with a `components` member that is not a list is refused with `release_sbom_invalid`, with no tag, release commit or decision state. | Test |
| FR-094-AC-16 | In a repository without a `spec/` directory, `release` with a Quoin that writes `./spec: No such file or directory` to standard error and no JSON yields `release_input_unreadable` with a message that holds that text and the exit status, and writes no tag. The published Quoin 0.46.0 is refused with a message that names `spec` and the missing file or directory. Another failure of the anomaly report shows its reason in the same way: a reason on standard output alone, an end by a signal, a program that cannot be started and no output at all each name what happened, and a long reason keeps its first and last 1,000 characters. | Test |

## Dependencies

- **Upstream**: [FR-042](./FR-042-create-signed-approval-tag-for-a-change-assurance-record.md), [FR-047](./FR-047-release-record-and-signed-release-tag.md), [FR-048](./FR-048-human-release-decision-workflow.md), [FR-051](./FR-051-release-evidence-snapshot-placement.md), [FR-093](./FR-093-release-setup-command.md).
- **Downstream**: [FR-067](./FR-067-release-attestations-bind-to-the-signed-release-tag.md).
