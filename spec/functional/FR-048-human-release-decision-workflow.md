---
id: FR-048
title: "Decide a release through a human-gated, resumable release-decision workflow"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-005"
    type: "requires"
  - target: "ix://agent-ix/engineering-assurance/FR-047"
    type: "requires"
---

# FR-048: Decide a release through a human-gated, resumable release-decision workflow

## Description

Engineering Assurance SHALL ship a canonical `release-decision` workflow that
reuses the resumable, human-gated decision mechanics of
[FR-005](./FR-005-resumable-human-decisions.md) and adds no second lifecycle.
The workflow gathers what a person needs to decide a release, presents it, and
stops at a `hitl` gate. No release is decided until the named decision owner
makes the explicit choice. A release exists only once the person has signed the
release tag ([FR-047](./FR-047-release-record-and-signed-release-tag.md)); the
workflow can neither sign nor choose for them.

What the person reviews, each shown as data with its source and as "not
provided" when the source was not supplied (the anomaly report is always supplied), never as "none" or "clean":

- the release: its `name` and the baseline commit hash, the commit the release commit is to have as its single parent;
- the evidence status of every acceptance criterion, in the Evidence Status
  vocabulary of `ix://agent-ix/quoin/FR-115` (the closed set `bound`, `stale`,
  `suspect`, `undischarged`, `no run evidence`), as Quoin reports it;
- the SOUP report the caller supplies;
- the anomaly report: every anomaly it lists, each with its id and status, and every document it could not read;
- the risk management files, each shown verbatim with its source: the risk summary
  (the JSON of `quoin risk-summary --format json`, `ix://agent-ix/spec-objects-safety/FR-305`), the overall
  residual-risk evaluation (`ix://agent-ix/spec-objects-safety/FR-107`) and the risk management review
  (`ix://agent-ix/spec-objects-safety/FR-109`), the last two as the documents people wrote;
- the snapshot file, if supplied, shown verbatim and unparsed with its `snapshot_path`. The owner's signature on the
  tag covers whatever bytes the release commit holds at `snapshot_path`; the workflow does not check that they are
  the bytes shown.

The evidence status, SOUP report and anomaly list are Quoin outputs, supplied
to the workflow as files in the formats that Quoin requirements define: the
evidence status of `ix://agent-ix/quoin/FR-115` (the Evidence Status of
`quoin matrix`), the SOUP report of `ix://agent-ix/quoin/FR-144` and the anomaly
report of `ix://agent-ix/quoin/FR-162`. Engineering Assurance reads only the members it
presents (per acceptance criterion the id and evidence status, the SOUP records and their report
entries, per anomaly the id and status) and computes none of them
([FR-049](./FR-049-release-ownership-split-and-data-contract.md)). A supplied
file that cannot be read, or lacks a member the presentation needs, is refused
with `release_input_unreadable` naming the file, and the run stays before the
gate.

The person's choice is `release` or `reject`. Choosing `release` is
allowed only when the person names every anomaly the report lists, and every
unreadable path, as accepted (an empty report needs none), and an id the person names that is not in the supplied report
is refused; the workflow records the named ids in the release record's
`accepted_anomalies`. Accepting risk is the person's act and is never inferred.

Each supplied Quoin file is presented verbatim, as the JSON document it is, within a stated size bound, beside the
members the workflow reads from it; a member the workflow does not read is therefore still shown, and nothing in a
supplied report is dropped from what the person reviews. In the anomaly report every listed anomaly is carried, whatever
its status ([quoin FR-162](ix://agent-ix/quoin/FR-162)), so each must be named as accepted for a `release`; an entry of
the report's `unreadable` list (an anomaly document Quoin could not read, `{ path, code }`) is shown as such and is
named as accepted by its `path`, like a listed anomaly. A matrix document that carries a `reason` and no criteria is
shown verbatim with that reason.

The risk management files are presented and never judged. The workflow reads from them only what
identifies them: the risk summary is a JSON object with a `rows` list, and each of the two documents is a Markdown document
whose frontmatter `type` is `overall_residual_risk_evaluation` and `risk_management_review` respectively, so a document of
another type is refused as `release_input_unreadable` naming the file. It does not read the evaluation's decision, the
review's statements, or any residual-risk decision, and what the owner may choose does not depend on them: accepting or
rejecting the risk is the evaluation's named person's act and releasing is the owner's, and the workflow assigns no score,
class or acceptability to either.

Out of scope: computing evidence, SOUP or anomaly status; computing, aggregating or deciding risk acceptability; any automatic,
scheduled, or agent-made release choice; signing; pushing the tag.

## Inputs

- The FR-005 inputs: workflow name, stable run id and state directory, and the
  named decision owner with their explicit choice.
- The release `name` (a non-empty string; it is the name of the Release document and of the tag subject), the baseline
  commit (any revision git resolves to a commit; the workflow records the full
  hash git reports and binds the run to the string given), the repository directory and
  the repository-relative `snapshot_path` the owner is to commit the snapshot at.
- At presentation: the Release document `release_id` (`REL-` and digits, the id the Release schema requires) and the
  repository-relative `record_path` the owner is to commit the Release document at, which differs from `snapshot_path`.
- With a choice, optionally `presentation_sha256`: the digest that `present` returned for the presentation the owner
  decided on. It is required once the presentation of the run was replaced.
- The optional FR-047 `sbom_artifact`, with `artifact_ref`, `media_type` and
  `digest`. The same tuple accompanies the presentation and every resumed
  choice. Its path can coexist with the record and snapshot as a regular file.
- With the `release` choice: the `meaning`, the text of the `Signed-off-meaning:` trailer, which the owner states
  because the tag has no default meaning ([FR-037](./FR-037-signer-mapping-and-signed-off-meaning.md)), and the
  accepted anomaly ids.
- The anomaly report file at presentation, required, a regular file of at most 8 MiB (8388608 bytes). A `present` request without it is refused as
  `release_decision_request_invalid`, so a release is never decided with the anomaly report "not provided".
- Optional files, each a regular file of at most 8 MiB (8388608 bytes): evidence status, SOUP report, risk summary, overall
  residual-risk evaluation, risk management review, and the snapshot
  file Quoin wrote for the owner to commit ([FR-051](./FR-051-release-evidence-snapshot-placement.md)). The
  workflow reads these members: per criterion `id` and `evidence_status` (`requirements[].criteria[]`), per SOUP report
  row `purl` (`rows[]`), per anomaly `id` and `status` (`anomalies[]`, `status` possibly `null`), and per `unreadable`
  entry `path`, per risk summary the `rows` list, and per overall evaluation and risk management review the frontmatter `type`.

## Outputs

- With every presentation, `presentation_sha256`: `sha256:` and the lowercase hexadecimal digest of the canonical JSON
  (RFC 8785) of the retained presentation. When the call replaced an earlier presentation, also `replaced` with the
  names of the request members whose content differs (`inputs`) and the digest of the replaced presentation
  (`presentation_sha256`).
- The review presentation above, including the `release_id`, the `record_path` and the SBOM tuple when supplied,
  retained with the run. Its size as the workflow engine prints it (indented, at the depth it has in an
  answer) is bounded (8 MiB, the same bound as every supplied input, so that an ix-flow answer carrying it stays within the host read) so that the run stays readable by every later command.
- On `release`: the Release document (decision owner, baseline commit,
  `snapshot_path`, accepted anomaly ids, and `sbom_artifact` when supplied), the repository-relative `record_path` the owner is to
  commit it at, and the tag message text (subject paragraph, `Approved-Record-Id`,
  `Signed-off-meaning:` trailer, and the `Approved-Record-Digest` line to be
  completed with the `git-blob:` id of the record at the release commit). The Release document's `name` is the request's `name`, its `title` is "Release of" and that name, and the tag subject
  paragraph is "Release" and that name with whitespace collapsed. The Release document, `record_path` and tag message are retained with the run when the choice is
  acknowledged and a repeated `release` choice returns them unchanged. The
  workflow ends there. The owner commits the record in a release commit whose
  single parent is the baseline commit and whose only changes are the record,
  the release evidence snapshot ([FR-051](./FR-051-release-evidence-snapshot-placement.md)),
  the exact SBOM file when a binding is supplied, and any distinct change
  report the owner names in the record before signing under FR-103. The owner
  signs the annotated tag with `git tag -s` and their own signing
  configuration; `release-verify` ([FR-047](./FR-047-release-record-and-signed-release-tag.md))
  later reports whether that tag is the release.
- On `reject`: the rejection outcome and no Release document and no tag.
- The FR-005 terminal gate event: run id, workflow identity and version, owner,
  explicit choice, timestamp.

## Behavior

The person decides about what they were shown, and what they were shown is what the supplied files held at the last
`present`.

- The workflow SHALL read every supplied file on every `present`, also when the run holds a presentation.
- While the owner has not made a choice, when `present` finds content other than the retained content, the workflow SHALL
  retain and return the new presentation, keep in it the digest of the one it replaces, and name the inputs that differ.
- When it replaces a presentation, the workflow SHALL withdraw a stored outcome that the owner has not acknowledged, so
  that the gate into `released` stays closed until a new choice.
- If `present` finds other content after the owner made a choice, then the workflow SHALL refuse with
  `release_decision_changed`, name the inputs that differ and change no state.
- The workflow SHALL compare the content of an input and not the name of its file. When the content is the same, the
  workflow SHALL return the retained presentation with the same digest.
- If a choice carries a `presentation_sha256` other than the digest of the retained presentation, or carries none after
  the presentation was replaced, then the workflow SHALL refuse it with `release_presentation_outdated` and change no
  state.
- A presentation without `release_id` was made by an earlier version, which did not read the files again. While the
  owner has not made a choice, the workflow SHALL refuse a choice on it with `release_presentation_outdated`, and the
  next `present` SHALL replace it also when the content is the same.
- The workflow SHALL leave every transition into a terminal phase at the
  `hitl` gate type, as FR-005 requires.
- If no named owner supplies a choice, then the workflow SHALL leave the run at
  the decision gate.
- The workflow SHALL refuse any requested automatic override of the gate.
- The workflow SHALL NOT create, sign, move or push a tag.
- The workflow SHALL NOT create a commit.
- The workflow SHALL present each input source as supplied or "not provided".
- The workflow SHALL present a supplied risk summary, overall evaluation and risk management review verbatim, beside their sources.
- The workflow SHALL read from a supplied risk file only its identity: the `rows` member of the risk summary and the frontmatter `type` of the evaluation and the review.
- The workflow SHALL NOT derive, require or check the risk decision, the plan-executed statement or the readiness statement from a supplied risk file.
- The workflow SHALL NOT refuse or permit a `release` choice because of what a supplied risk file says.
- If a supplied risk summary is not a JSON object with a `rows` list, or a supplied evaluation or review is not a document
  of its type, then the workflow SHALL refuse with `release_input_unreadable` naming the file and leave the run before the gate.
- While an anomaly the report lists, or an unreadable path it lists, is not named as accepted, the workflow SHALL NOT
  write a Release document for the `release` choice, and SHALL refuse it with `anomaly_not_accepted`.
- If the owner names an accepted anomaly id that is not in the supplied anomaly
  report, then the workflow SHALL refuse the choice with `accepted_anomaly_unknown` and write no Release document.
- If `name` is empty or blank, then the workflow SHALL refuse the request with `release_decision_request_invalid`.
- If the baseline commit is not in the repository, then the workflow SHALL refuse `present` with `baseline_commit_unknown`.
- If a supplied input file cannot be read or lacks a member the presentation
  needs, then the workflow SHALL refuse with `release_input_unreadable` and
  leave the run before the gate.
- If `record_path` exists at the baseline commit, then the workflow SHALL refuse the `release` choice with
  `record_path_present_at_baseline` and write no Release document.
- If a repeated `release` choice names a `meaning` or accepted anomaly ids that differ from those acknowledged, then the
  workflow SHALL refuse it with `release_decision_changed` and change no state.
- If a `decide` request names a run that does not exist, then the workflow SHALL refuse it with
  `workflow_run_not_found` and create no run.
- The workflow SHALL NOT accept a release choice for a run that has no retained presentation.
- The gate into `released` SHALL NOT open for a run that has no stored release outcome, whether the run is driven by the workflow
  command or by the generic workflow host.
- A refused `release` choice SHALL change no state.
- The workflow SHALL store the outcome only while the gate is unacknowledged.
- The `release` command SHALL apply the same bound to its `--snapshot` file and to the anomaly report it collects.
- The `release` command SHALL refuse a `--snapshot` file that is not a regular file or is larger than 8 MiB with `release_input_unreadable`.
- If a supplied input file is not a regular file, is larger than 8 MiB (8388608 bytes), or would make the printed presentation larger
  than its bound, then the workflow SHALL refuse with `release_input_unreadable` naming the file, or with
  `release_presentation_too_large`, before it changes the run.
- If `snapshot_path` exists at the baseline commit, then the workflow SHALL refuse the `release` choice with
  `snapshot_path_present_at_baseline` and write no Release document.
- If `snapshot_path` is not a repository-relative path (not empty, no leading `/`, no empty, `.` or `..` segment, no glob or control character), then the workflow SHALL refuse the `release` choice with
  `release_snapshot_path_invalid` and write no Release document.
- The workflow SHALL NOT synthesize the `release` choice from evidence status,
  an empty anomaly list or a missing input.
- The workflow SHALL record an anomaly acceptance only from the owner's explicit
  naming of the anomaly id.
- If a run id is reused with a different repository, `name`, baseline commit,
  `snapshot_path`, decision owner, or FR-047 `sbom_artifact`, then the workflow SHALL refuse the run without changing
  either run, as FR-005 does.
- Where a request supplies `sbom_artifact`, the workflow SHALL include it
  in the run binding and presentation.
- Where the presentation contains `sbom_artifact`, when the owner chooses
  release, the workflow SHALL write that tuple into the Release document.
- If a presentation request supplies an invalid `sbom_artifact` tuple or a
  reference conflicting with the record or snapshot path, then the workflow SHALL
  refuse before retaining a presentation.

## Acceptance Criteria

| ID | Criteria | Verification |
| --- | --- | --- |
| FR-048-AC-1 | The workflow's transitions into terminal phases are all `hitl`, and a requested automatic terminal-gate override fails closed. | Test |
| FR-048-AC-2 | With no owner choice the run stays non-terminal at the gate, no Release document exists and no tag exists. | Test |
| FR-048-AC-3 | The review presentation lists the release name, the baseline commit, each criterion's evidence status, the SOUP report and the anomalies; an optional input file not supplied is shown "not provided", and an empty supplied anomaly report is shown as supplied and empty. | Test |
| FR-048-AC-4 | A `release` choice with a listed anomaly not named as accepted writes no Release document; naming its id writes `accepted_anomalies` with exactly the named ids. | Test |
| FR-048-AC-5 | A `reject` choice retains the rejection outcome and writes no Release document and no tag. | Test |
| FR-048-AC-6 | A `release` choice emits one terminal event with run id, workflow version, owner, choice and timestamp, and the workflow runs no `git tag`, no `git commit`, no signer and no push. | Test |
| FR-048-AC-7 | Evidence in which every criterion is `bound`, an empty anomaly list or a failed input read never produces a `release` choice. | Test |
| FR-048-AC-8 | A run id reused with a different name, baseline commit, repository, `snapshot_path` or owner is refused without changing either run; an interrupted run resumes at its last completed phase. | Test |
| FR-048-AC-9 | An owner-named accepted anomaly id absent from the supplied anomaly list is refused and no Release document is written; an unreadable input file, or one lacking a presented member, yields `release_input_unreadable` naming the file and leaves the run before the gate. | Test |
| FR-048-AC-10 | The `release` outcome carries the Release document, `record_path` and the tag message text with the digest line to complete; committing the record and the snapshot as a single child of the baseline commit and signing a tag with that message by `git tag -s` yields `released` from `release-verify`, with no workflow-run git write. | Test |
| FR-048-AC-11 | A `release` choice with a `snapshot_path` that exists at the baseline commit is refused with `snapshot_path_present_at_baseline`, and one that breaks the repository path rules (absolute, `..`, glob, control character, space-leading segment) is refused with `release_snapshot_path_invalid`; neither writes a Release document. | Test |
| FR-048-AC-12 | A supplied snapshot file is presented verbatim and unparsed with its `snapshot_path`, and an unsupplied one is shown "not provided". | Test |
| FR-048-AC-13 | A repeated `release` choice returns the Release document, `record_path` and tag message retained when the choice was acknowledged, and a repeat whose `meaning` or accepted anomaly ids differ is refused with `release_decision_changed` and changes no state. | Test |
| FR-048-AC-14 | Neither the workflow command nor the generic workflow host takes a run with no retained presentation past `evidence_ready` or to `released`, and the Rust and JavaScript invariant evaluators agree on the presentation invariant. | Test |
| FR-048-AC-15 | A `decide` on a run id that does not exist creates no run; a supplied file that is a FIFO, not UTF-8 or over 8 MiB is refused naming the file, a file just over 1 MiB is accepted; a presentation over its printed bound, by escaping or by nesting, is refused before the run changes, and one just under it stays decidable. | Test |
| FR-048-AC-16 | A `release` choice is refused, writing no Release document, when `record_path` exists at the baseline commit (`record_path_present_at_baseline`); `reject` stays available. | Test |
| FR-048-AC-17 | A non-empty `unreadable` list of the supplied anomaly report is shown, a `release` that does not name each entry's `path` as accepted is refused, and each supplied Quoin document is presented verbatim. | Test |
| FR-048-AC-18 | A supplied risk summary, overall evaluation and risk management review are presented verbatim with their sources and an unsupplied one is shown "not provided". | Test |
| FR-048-AC-19 | A `release` choice is accepted and refused on exactly the same grounds whether the supplied evaluation is `accepted`, `not_accepted` or `undecided` and whatever the review states, and the presentation names no verdict of its own. | Test |
| FR-048-AC-21 | A `present` request with no `anomalies` file or with a blank `name` yields `release_decision_request_invalid`; a baseline commit not in the repository yields `baseline_commit_unknown`; a real `quoin anomaly report --json` document, with its `byHazard`, `byRequirement`, `ungrouped` and `unreadable` members, is accepted and presented verbatim, and a `release` that names each listed anomaly id and each unreadable path as accepted writes a Release document whose `accepted_anomalies` are exactly those. | Test |
| FR-048-AC-20 | A risk summary that is not a JSON object with a `rows` list, an evaluation of another document type and a review of another document type each yield `release_input_unreadable` naming the file and leave the run before the gate. | Test |
| FR-048-AC-22 | A workflow presented with a valid SBOM identity carries it in the presentation and Release record. A resumed run with a different SBOM reference or digest is refused. | Test |
| FR-048-AC-23 | A second `present` of a run without a choice, with other content of any one of the commit that the baseline revision names, the release id, the record path, the evidence status, the SOUP report, the anomaly report, the risk summary, the overall evaluation, the risk review or the snapshot file, returns and retains the new content, names exactly that input in `replaced.inputs` and gives the digest of the replaced presentation. A second `present` with equal content, also from a file with another name, returns the same presentation and digest without `replaced`. | Test |
| FR-048-AC-24 | After the anomaly report gained an open anomaly and the run was presented again, a `release` that does not name it as accepted is refused with `anomaly_not_accepted`, as in a new run. | Test |
| FR-048-AC-25 | A choice with the digest of a replaced presentation, and a choice without a digest after a replacement, are refused with `release_presentation_outdated` and change no state; with the current digest the choice is recorded. A run that was presented once takes a choice without the digest. | Test |
| FR-048-AC-26 | After a choice, `present` with other content is refused with `release_decision_changed` naming the inputs and changes no state, and `present` with the same content returns the retained presentation. An outcome that was stored but not acknowledged is withdrawn when the presentation is replaced, and the generic workflow host cannot then reach `released`. | Test |
| FR-048-AC-27 | A run without a choice whose presentation has no `release_id` refuses a choice, with and without a digest, with `release_presentation_outdated`; after `present` with the same files a choice with the new digest is recorded. | Test |

## Dependencies

- **Upstream**: `ix://agent-ix/spec-objects-safety/FR-109` (the review), `ix://agent-ix/spec-objects-safety/FR-107` (the overall evaluation), `ix://agent-ix/spec-objects-safety/FR-305` (the risk summary), [FR-005](./FR-005-resumable-human-decisions.md),
  [FR-047](./FR-047-release-record-and-signed-release-tag.md).
- **Downstream**: the owner's release commit and `git tag -s` signing, and `release-verify`.
