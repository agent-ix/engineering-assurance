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
- The `anthropic_api_key` secret.

## Outputs

- A branch `agent-step/<step>/<request_id>` with the agent's changes, and a draft pull request from it.
- The pull request body records the provenance: step, subject, tracker URL, request id, the agent's reported version,
  the workflow run URL and the base commit.
- The agent's JSON transcript as a workflow artifact.

## Behavior

- The workflow SHALL refuse a step name outside `^[a-z0-9][a-z0-9-]{0,63}$`, a request id outside
  `^[A-Za-z0-9._-]{1,64}$`, and a step with no prompt file, before installing the agent.
- Every input SHALL reach a shell only through an environment variable, never through expression interpolation in a
  script.
- The agent SHALL run with file read and edit tools only: no shell, no network tools.
- When the agent changes no file, the workflow SHALL open no pull request and say so in the run summary.
- The job token SHALL be limited to `contents: write` and `pull-requests: write`. The workflow SHALL NOT approve,
  review, merge or close a pull request, and SHALL NOT push to the calling branch.
- The proposed change goes through the repository's normal pull request checks like a hand-made one.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-104-AC-1 | The workflow is callable with the four step inputs, the version input and the API key secret. | Test |
| FR-104-AC-2 | No `run:` script in the workflow interpolates an input, secret or event field with `${{ }}`. | Test |
| FR-104-AC-3 | The step and request id are checked against their patterns and the prompt file's existence before any install. | Test |
| FR-104-AC-4 | The job permissions are exactly `contents: write` and `pull-requests: write`, and the workflow contains no review, approve, merge or close command. | Test |
| FR-104-AC-5 | The pull request is created as a draft, and its body names step, subject, tracker URL, request id, agent version, run URL and base commit. | Test |
| FR-104-AC-6 | The agent's allowed tools are limited to reading and editing files. | Test |

## Dependencies

- **Upstream**: [FR-062](./FR-062-ai-agents-are-never-approvers.md) and `ix://agent-ix/quoin/FR-248` for the trigger.
