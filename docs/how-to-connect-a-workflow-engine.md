# Connect a workflow engine

A workflow engine such as n8n can learn when records change in your repository and start agent steps that draft work
for a person to review. Your records, their checks and every signature stay in the repository; the engine only carries
events in and out. The contract the engine uses is published in quoin, at tag `v0.46.0`, at
`spec/integration/workflow-engine/openapi.yaml`.

Two reusable workflows do the repository's side:

- `record-events.yml` (FR-105) posts the records created, changed or removed by each push to the engine's webhook. It is
  for Quoin 0.45.x and 0.46.x only.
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

The workflow accepts Quoin 0.45.x and 0.46.x, the only releases with `quoin events`, the command it runs. For any other
version it stops with `record_events_quoin_version_unsupported` before it installs anything.

The command moved to Dossier in Quoin 0.47.0. Later versions use the client sender delivered with the command, not
this workflow.
Ask your Agent IX contact for it.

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
      ea_tooling_tag: <tag>
    secrets:
      anthropic_api_key: ${{ secrets.ANTHROPIC_API_KEY }}
```

`ea_tooling_tag` is the same tag as in `uses:`. The workflow downloads `engineering-assurance` from that release.

The workflow writes `subject` and `tracker_url` into the draft, so it checks them before the agent starts. `subject`
is one line of 1 to 200 characters without control characters, `<`, `>` or backticks (`agent_step_bad_subject`).
`tracker_url` is empty or an `https` URL of ASCII characters without white space, angle or square brackets, backticks or
double quotes (`agent_step_bad_tracker_url`). The draft shows both as code. Its title is cut after 256 characters; the
body holds the whole subject.

The engine starts a step with the GitHub API (`startAgentStep` in the contract), using a token that may dispatch
workflows in this repository and nothing more. The `run-name` carries the engine's `request_id`, so it can find the run.

The agent reads and edits files only, in a job that cannot write to your repository. That job hands over the change as a
patch. A second job, which never ran the agent, compares the patch with the base commit. When there is a change, it
pushes a branch
`agent-step/<step>/<request_id>` and opens a draft pull request whose body records the step, subject, tracker issue,
request id, agent version, run and base commit. The workflow does not approve, merge or close a pull request, and an
agent is never an approver.

### Review the draft

The agent can write anything into a file, also `status: closed` or the name of an approver. The workflow compares the
change with the base commit and puts the result into the pull request:

- every path that was added, changed or removed;
- every frontmatter member of a `.md` file that differs, with the value before and after;
- each file it could not compare, for example one whose frontmatter cannot be read.

It does not judge a value, and it does not read the text below the frontmatter or any other file. An approval written
in a table or in a JSON file is shown only as a changed path. Read the whole change before you accept it.

The workflow refuses the change and pushes nothing when the agent touched a file that decides who signs, who reviews or
what runs: a path under `.github/` or `.engineering-assurance/`, or a file named `allowed_signers`, `CODEOWNERS`,
`.gitattributes` or `.gitmodules`. The error is `agent_step_protected_path`. A patch that is missing or does not
apply gives `agent_step_change_missing` or `agent_step_change_not_applicable`; start the step again. The transcript
stays with the run.

### Run checks on the draft

The agent step opens its draft with the repository's `GITHUB_TOKEN`. GitHub queues Actions workflows configured for the
`pull_request` `opened` event and holds them for approval. To start them, someone with repository write access opens the
draft and selects **Approve workflows to run** in the merge box.

If your validator only uses `workflow_dispatch`, open **Actions**, select the validator, and use **Run workflow** with the
draft's head branch selected. Verify that the run checked the draft's current head commit. Find the result in **Actions**,
since a manually dispatched run can be absent from the pull request's checks.
