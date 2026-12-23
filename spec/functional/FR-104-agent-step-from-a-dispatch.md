---
id: FR-104
title: "Run one agent step from a dispatch and propose its output as a draft pull request"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-062"
    type: "references"
  - target: "ix://agent-ix/quoin/FR-248"
    type: "references"
---

# FR-104: Run one agent step from a dispatch and propose its output as a draft pull request

## Description

Tracked by Linear EA-283. A workflow engine starts agent work without a person at a keyboard by dispatching the
repository's agent-step workflow (the trigger in quoin FR-248). The reusable workflow
`.github/workflows/agent-step.yml` runs one named step with a coding agent and proposes what it wrote as a draft pull
request for a person to accept, change or close. The step never approves, signs, merges or closes anything, and AI
agents are never approvers ([FR-062](./FR-062-ai-agents-are-never-approvers.md)).

## Inputs

- `step`: the step name. The calling repository defines each step as a prompt file at
  `.github/agent-steps/<step>.md`.
- `subject`: the record id or tracker issue the step works on.
- `tracker_url`: the tracker issue's URL, when the step was started from one.
- `request_id`: an id chosen by the caller, used in the run name and the branch name.
- `claude-code-version`: the exact Claude Code version to install.
- `ea_tooling_tag`: the Engineering Assurance release tag whose `agent-step-report` compares the change with the base.
  Callers use the tag at which they call this workflow.
- The `anthropic_api_key` secret.

## Outputs

- A branch `agent-step/<step>/<request_id>` with the agent's changes, and a draft pull request from it.
- The pull request body records the provenance: step, subject, tracker URL, request id, the requested agent version,
  the workflow run URL and the base commit.
- Below that, the report of `engineering-assurance agent-step-report --repository <path> --base <commit> --head
  <commit>`: Markdown text on stdout and exit 0, or a machine error and exit 2.
- The agent's JSON transcript and its change, as a patch, as workflow artifacts.

## Behavior

- The workflow SHALL refuse a step name outside `^[a-z0-9][a-z0-9-]{0,63}$`, a request id outside
  `^[A-Za-z0-9._-]{1,64}$`, and a step with no prompt file, before installing the agent.
- Every input SHALL reach a shell only through an environment variable, never through expression interpolation in a
  script.
- The agent SHALL run with file read and edit tools only: no shell, no network tools.
- When the agent changes no file, the workflow SHALL open no pull request and say so in the run summary.
- The agent SHALL run in a job of its own, `agent-step`, whose token is limited to `contents: read` and is not kept in
  the checkout. No step of that job after the agent SHALL hold a token or a secret, or run a file that the job had
  before the agent ended, other than the installed programs of the runner. Those steps only write the change as a patch
  and upload it with the transcript.
- A second job, `propose`, SHALL compare, push and open the draft. It never runs the agent, checks out the base commit,
  and installs the Engineering Assurance tooling itself. It SHALL take nothing from the first job but the patch.
- The token of `propose` SHALL be limited to `contents: write` and `pull-requests: write`. The workflow SHALL NOT
  approve, review, merge or close a pull request, and SHALL NOT push to the calling branch.
- The `propose` job SHALL treat the patch as untrusted input: it SHALL apply it to the index of the base commit only and
  write no file of it. If the patch is missing, is not a regular file or does not apply, then the job SHALL push nothing
  and name the reason.
- The workflow SHALL NOT state that nothing was approved, signed or closed. It SHALL state what was compared, and what
  was not read.
- Before it pushes the branch, the workflow SHALL compare the change with the base commit through `agent-step-report`,
  and SHALL push nothing when the command refuses.
- The report SHALL name each path that the change adds, changes or removes.
- For each such `.md` file, the report SHALL name each frontmatter member that differs from the base, with the value
  before and after. It judges no member by its name, so a changed status and an added approver are shown like any other
  member. A value longer than 200 characters is cut and marked as cut. A path and a member name are never cut.
- Before it installs the agent, the workflow SHALL refuse with `agent_step_bad_subject` a `subject` that is empty, is
  longer than 200 characters, or holds a control character, a line break, `<`, `>` or a backtick, and with
  `agent_step_bad_tracker_url` a `tracker_url` that is neither empty nor an `https` URL of ASCII characters without
  white space, `<`, `>`, `[`, `]`, a backtick or a double quote. Both are written into the draft above the report, where
  a line break or markup could hide it.
- The draft body SHALL show `subject` and a non-empty `tracker_url` as code spans, so that nothing else in them has an
  effect there.
- If the title `Agent step <step>: <subject>` is longer than 256 characters, the most GitHub accepts, then the workflow
  SHALL cut the title to that length. The body holds the whole subject.
- The report SHALL name a `.md` file whose frontmatter cannot be read on either side, a symbolic link and a submodule as
  not compared.
- The report SHALL say that it does not read the text below the frontmatter or any other file.
- If the change touches a path whose first part is `.github` or `.engineering-assurance`, or a file named `allowed_signers`,
  `CODEOWNERS`, `.gitattributes` or `.gitmodules`, compared without regard to case, then the command SHALL refuse with
  `agent_step_protected_path` and name each path. These files decide who signs, who reviews or what runs.
- If the change has more than 1000 paths, a compared file is larger than 1 MiB or the report is larger than 60000 bytes,
  then the command SHALL refuse with `agent_step_change_too_large`. A shortened report could leave out an approval.
- If git cannot read a commit or the comparison, then the command SHALL refuse with `agent_step_change_unreadable`.
- Before it installs the agent, the workflow SHALL refuse an `ea_tooling_tag` that is not `v` and three numbers, and a
  release without `agent-step-report`.
- The pull request body SHALL say that its checks wait for a person. GitHub creates the runs of a pull request opened with
  the workflow token in an approval-required state; a person with write access starts them.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-104-AC-1 | The workflow is callable with the four step inputs, the two version inputs and the API key secret. | Test |
| FR-104-AC-2 | No `run:` script in the workflow interpolates an input, secret or event field with `${{ }}`. | Test |
| FR-104-AC-3 | The step and request id are checked against their patterns and the prompt file's existence before any install. | Test |
| FR-104-AC-4 | The permissions are exactly `contents: read` for the job `agent-step`, and `contents: write` and `pull-requests: write` for `propose`. The workflow has no other job, and contains no review, approve, merge or close command. | Test |
| FR-104-AC-5 | The pull request is created as a draft, and its body names step, subject, tracker URL, request id, agent version, run URL and base commit. | Test |
| FR-104-AC-6 | The agent's allowed tools are limited to reading and editing files. | Test |
| FR-104-AC-7 | A change that closes a record and adds `approved_by` and `signed_at` gives a draft whose body names the three members with both values and does not say that nothing was approved or signed. | Test |
| FR-104-AC-8 | A change of a path whose first part is `.github` or `.engineering-assurance`, of any kind, or to a signer list elsewhere, is refused by name with `agent_step_protected_path`; no branch is pushed and no pull request is opened. | Test |
| FR-104-AC-9 | A change of the text below the frontmatter gives a draft that names the path, says that no frontmatter member differs and says what was not read. A new signature file is named by its path. | Test |
| FR-104-AC-10 | Unreadable frontmatter, a symbolic link and a removed record are named; a change over a limit and an unknown commit are refused; a member name or value cannot end its code span or change the reading direction in the report. | Test |
| FR-104-AC-11 | The tooling tag and its `agent-step-report` are checked before the agent is installed. The body says that the checks of the pull request wait for a person. | Test |
| FR-104-AC-12 | After the agent, the job `agent-step` has only the step that writes the patch and the uploads of the patch and the transcript. No such step has a token, a secret or a path of the tooling, and the patch is written without the Git configuration and hooks of the checkout. The checkout keeps no token. | Test |
| FR-104-AC-13 | The job `propose` runs only after `agent-step` and installs the tooling with the same script. It refers to no output of `agent-step`, runs no agent, and downloads only the patch. | Test |
| FR-104-AC-14 | A patch that is missing, a symbolic link, damaged, or names a path outside the repository or inside `.git` is refused with a named reason; nothing is pushed, no draft is opened and no file outside the repository changes. A patch that adds a symbolic link writes no file: the draft names the link as not compared. The change of the agent, with binary files, removed files and file modes, arrives as it was. An empty patch opens no draft, and the run summary says so. | Test |
| FR-104-AC-15 | A changed path longer than 200 characters is named whole in both lists of the report. | Test |
| FR-104-AC-16 | A `subject` or `tracker_url` with a line break or with `<!--` fails the check before the install with its code, as do a subject with another control character, a backtick or 201 characters; a record id, a tracker key, an issue URL, a URL with a single quote, a subject with `=`, `@` and `\|` and a subject of 200 characters outside ASCII pass. | Test |
| FR-104-AC-17 | The draft body shows `subject` and `tracker_url` as code, and the draft of a 200-character subject opens with a title of at most 256 characters. | Test |

## Dependencies

- **Upstream**: [FR-062](./FR-062-ai-agents-are-never-approvers.md) and `ix://agent-ix/quoin/FR-248` for the trigger.
