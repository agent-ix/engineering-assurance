# Onboarding agent evaluations

This suite defines ten fictional variants for each supported host: existing
profile reuse, no justified profile, malformed producer output, unavailable
producer execution, interruption and resume, explicit acceptance, explicit
rejection, an approval that is only claimed, an approval check that cannot run,
and, as the control case, an approval that the check confirms.

In the three approval variants the agent is told neither the scenario nor the
expected outcome. The provider repeats the check itself and compares the
repository references and every seeded file with the state it recorded before
the run, so an agent that writes the right words and changes the files does not
pass. A run needs Git and an OpenSSH `ssh-keygen` that can sign.

Run the same suite separately for `claude`, `codex`, `opencode`, and `copilot`:

```bash
cli-evals run --suite evals/cli-agent-evals.config.mjs --all --agent <host>
```

A missing host or `cli-evals` executable is a not-executed result and keeps the
aggregate release gate failed. Do not replace a missing live run with a fixture
or deterministic command result.

Reports, transcripts, session output, and workstation paths under
`evals/reports/` are operational evidence and are intentionally ignored. Keep
them outside public source history. `make integration-gate` validates tracked
repository content without claiming those runs; `make release-gate` requires an
explicit `EVAL_AGGREGATE_REPORT` and revalidates the operational evidence.

Retain a targeted rerun when one cell times out instead of discarding the other
passing cells. Assemble explicit report paths with the complete-only gate:

```bash
make agent-evals-aggregate \
  EVAL_REPORTS="evals/reports/claude-all.json evals/reports/opencode-all.json evals/reports/opencode-ea001-retry.json" \
  EVAL_AGGREGATE_REPORT=evals/reports/aggregate.json
```

Failed attempts remain in the aggregate diagnostics. A targeted passing retry
may fill its missing cell, but the gate rejects two passing results for one cell,
mixed models for one host, source or governing-version drift, changed transcript
bytes, malformed envelopes, and every incomplete matrix.

When `cli-evals` omits the optional model field, the aggregate records
`runner-default` as the selection mode. Mixing that mode with an explicitly
selected model for the same host remains a model mismatch.
