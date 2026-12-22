# Connect a workflow engine

A workflow engine such as n8n can learn when records change in your repository and start agent steps that draft work
for a person to review. Your records, their checks and every signature stay in the repository; the engine only carries
events in and out. The contract the engine uses is published in quoin at
`spec/integration/workflow-engine/openapi.yaml`.

Two reusable workflows do the repository's side:

- `record-events.yml` (FR-105) posts the records created, changed or removed by each push to the engine's webhook.
- `agent-step.yml` (FR-104) runs one agent step when the engine dispatches it, and opens a draft pull request with
  what the agent wrote.

## Send record events after each push

Add `.github/workflows/record-events.yml` to your repository:

```yaml
name: Record events

on:
  push:
    branches: [main]

permissions:
  contents: read

jobs:
  record-events:
    uses: agent-ix/engineering-assurance/.github/workflows/record-events.yml@<tag>
    with:
      base: ${{ github.event.before }}
      head: ${{ github.sha }}
      scope: spec
      quoin-version: 0.46.0
    secrets:
      events_url: ${{ secrets.WORKFLOW_ENGINE_EVENTS_URL }}
      events_secret: ${{ secrets.WORKFLOW_ENGINE_EVENTS_SECRET }}
```

The workflow accepts Quoin 0.45.x and 0.46.x, the only releases with `quoin events`, the command it runs. The command
moved to Dossier in Quoin 0.47.0. For any other version the workflow stops with
`record_events_quoin_version_unsupported` before it installs anything.

Set the two secrets to the engine's webhook URL and a random shared secret. The engine checks the
`X-Quoin-Signature` header against the same secret before it trusts a delivery. Nothing is posted when a push changes
no record.

The first push of a new branch has no previous commit; start from a branch that already exists.

## Let the engine start agent steps

Describe each step as a prompt file at `.github/agent-steps/<step>.md`, for example
`.github/agent-steps/draft-investigation.md`. The step name may use lowercase letters, digits and hyphens.

Add `.github/workflows/agent-step.yml` to your repository:

```yaml
name: Agent step
run-name: agent-step ${{ inputs.request_id }}

on:
  workflow_dispatch:
    inputs:
      step:
        required: true
      subject:
        required: true
      tracker_url:
        required: false
        default: ""
      request_id:
        required: true

permissions:
  contents: read

jobs:
  agent-step:
    permissions:
      contents: write
      pull-requests: write
    uses: agent-ix/engineering-assurance/.github/workflows/agent-step.yml@<tag>
    with:
      step: ${{ inputs.step }}
      subject: ${{ inputs.subject }}
      tracker_url: ${{ inputs.tracker_url }}
      request_id: ${{ inputs.request_id }}
      claude-code-version: <Claude Code version>
    secrets:
      anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}
```

The engine starts a step with the GitHub API (`startAgentStep` in the contract), using a token that may dispatch
workflows in this repository and nothing more. The `run-name` carries the engine's `request_id`, so it can find the run.

The agent reads and edits files only. When it changes something, the workflow pushes a branch
`agent-step/<step>/<request_id>` and opens a draft pull request whose body records the step, subject, tracker issue,
request id, agent version, run and base commit. The pull request goes through your normal checks and reviews. The
workflow never approves, merges or closes anything, and an agent is never an approver.
