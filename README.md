# Engineering Assurance

[![Discord](https://img.shields.io/badge/Discord-Join%20us-5865F2?logo=discord&logoColor=white)](https://discord.gg/k8DVhuYBR2) [![IX Skills](https://github.com/agent-ix/agent-plugins/raw/refs/heads/main/assets/ix-skills.svg)](https://github.com/agent-ix/agent-plugins)

Engineering Assurance is the Agent IX assurance module for making engineering
decisions explicit, reviewable, and owned by a person. It gives a coding agent
one canonical onboarding skill and six resumable workflows for deciding what
assurance work a repository actually needs.

It is deliberately not a compliance oracle. Engineering Assurance does not
calculate a trust score or import external rules, and it never decides a
release; it records and verifies a named person's signed release decision. The
decision owner remains responsible for the boundary, claims, exceptions,
evidence sufficiency, and terminal decision.

For the intended use, a baseline getting-started path, and known limitations,
see [the regulated assurance path](docs/regulated-assurance-path.md).

## How-to guides

- [First signed release from an existing repository](docs/first-signed-release.md)
- [Sign and check a change approval](docs/how-to-sign-a-change-approval.md)
- [Verify who signed a commit or tag](docs/how-to-verify-a-signature.md)
- [Rate a tool feature for your own use](docs/how-to-accept-a-feature-risk-rating.md)
- [Check pull request reviews against a role policy](docs/how-to-check-reviews-against-a-role-policy.md)
- [Release](docs/how-to-release.md)
- [Release provenance for macOS builds and SLSA build levels](docs/release-provenance.md)
- [Prepare a release assurance package](docs/how-to-prepare-a-release-assurance-package.md)
- [Check a released assurance package](docs/how-to-check-a-released-assurance-package.md)
- [Verify evidence offline](docs/how-to-verify-evidence-offline.md)
- [Run the self-tests on your machine](docs/how-to-run-the-self-tests.md)

## Setup

If this plugin is uninitialized or a command fails, follow the [plugin setup guide](setup.md) for its required CLIs, configuration, and local diagnosis.

## Community help

If the setup checks leave a reproducible Agent IX engineering-assurance bug that blocks progress, [join the Agent IX Discord](https://discord.gg/k8DVhuYBR2). Community help is a last resort for Agent IX product bugs, not a help desk for local credentials, machine setup, third party tools, or unrelated projects. See [setup.md](setup.md#community-help) for what to include.

## How it fits

Engineering Assurance is a small part of the Agent IX documentation toolchain:

| Component | Responsibility |
| --- | --- |
| [quire-rs](https://github.com/agent-ix/quire-rs) | Rust engine that parses and validates Markdown documents against Quire modules. |
| [quire-cli](https://github.com/agent-ix/quire-cli) | CLI distribution of the quire-rs engine used by the validation commands below. |
| [Quoin](https://github.com/agent-ix/quoin) | Installs Quire modules and provides specification, evidence, and planning skills. |
| [ix-flow](https://github.com/agent-ix/ix-flow) | Owns resumable workflow state, event history, and human gates. |
| Engineering Assurance | Supplies assurance artifact schemas, templates, onboarding, and governed workflows. |

Quire-rs validates the artifacts, Quoin installs and composes the modules, and
ix-flow records the workflow lifecycle.

This module uses the Rust `quire-rs` engine through `quire-cli`

This repository is where the artifact **schemas and templates** are defined
and shipped — it is not where any one project's own assurance artifacts live.
Those live in that project's own repo, validated against the schemas this
module ships as an installed Quire module. `agent-ix/quoin`'s
[`spec/assurance/`](https://github.com/agent-ix/quoin/tree/main/spec/assurance)
is a working example: quoin's own `AssuranceProfile` and `MeasurementPlan`
instances. Whether quoin should also *consume* this module's evidence-accounting
and measurement code, not just its schemas, is a separate, still-open question
tracked at [`agent-ix/engineering-assurance#98`](https://github.com/agent-ix/engineering-assurance/issues/98) —
not resolved here.

## Install

### 1. Install the toolchain

The commands name the releases of the
[version table](docs/first-signed-release.md#versions-this-guide-uses) in the
first-release guide.

```bash
npm install --global \
  @agent-ix/quire-cli@0.58.0 \
  @agent-ix/quoin@0.53.0 \
  @agent-ix/ix-flow@0.3.5
```

The guides for releases, risk records and measurement reports also use Quoin
0.46.0. It is the last Quoin release with the commands `anomaly`, `class`,
`dossier`, `events`, `release`, `report`, `risk-summary` and `soup`, which moved
to Dossier in Quoin 0.47.0. Install it beside the current release:

```bash
npm install --prefix "$HOME/.local/share/quoin-0.46.0" @agent-ix/quoin@0.46.0
export QUOIN_0_46="$HOME/.local/share/quoin-0.46.0/node_modules/.bin/quoin"
```

[Versions that work together](docs/how-to-release.md#versions-that-work-together)
lists which step uses which release.

Install the native CLI:

```bash
cargo install \
  --git https://github.com/agent-ix/engineering-assurance \
  --tag v0.20.0 \
  --locked \
  --features full \
  --bin engineering-assurance \
  engineering-assurance
```

`--features full` is required: `cargo install --path .` without it exits 0 but
installs nothing, because the binary requires `full`.

For a separate presentation and decision with this CLI, follow the
[v0.20.0 manual release instructions](https://github.com/agent-ix/engineering-assurance/blob/v0.20.0/docs/how-to-release.md#by-hand).

### 2. Install the Quire module

Install the default modules, which hold the requirement types that `quire
validate` checks, and then the module directory of this repository. The
`//engineering_assurance` suffix selects the module root and `@v0.20.0` the
release:

```bash
quoin module ensure-defaults
quoin module install \
  github:agent-ix/engineering-assurance//engineering_assurance@v0.20.0
```

The v0.20.0 module contains `manifest.yaml`, `schemas/`, and `skeletons/`.
The current module source uses `templates/` for its authoring files. Quire-rs
consumes the manifest and schemas when validating assurance artifacts.

### 3. Install the agent skill

The same `assurance-onboarding` skill is available to Claude Code, Codex,
OpenCode, and GitHub Copilot. Use the section for your agent.

<details>
<summary><b>Claude Code</b></summary>

```text
/plugin marketplace add agent-ix/agent-plugins
/plugin install engineering-assurance@agent-ix
```

From a shell or a script:

```bash
claude plugin marketplace add agent-ix/agent-plugins
claude plugin install engineering-assurance@agent-ix
```

</details>

<details>
<summary><b>OpenAI Codex</b></summary>

```bash
codex plugin marketplace add agent-ix/agent-plugins
codex plugin add engineering-assurance@agent-ix
```

You can also install it from the Codex `/plugins` menu after adding the
marketplace.

</details>

<details>
<summary><b>OpenCode</b></summary>

OpenCode discovers the Agent Skills layout. Install the canonical skill with
GitHub CLI so it is available in every repository:

```bash
gh skill install agent-ix/engineering-assurance \
  engineering_assurance/skills/assurance-onboarding \
  --scope user \
  --agent opencode
```

</details>

<details>
<summary><b>GitHub Copilot</b></summary>

With Copilot CLI:

```bash
copilot plugin marketplace add agent-ix/engineering-assurance
copilot plugin install engineering-assurance@engineering-assurance
```

If you want the skills-only route, use GitHub CLI instead:

```bash
gh skill install agent-ix/engineering-assurance \
  engineering_assurance/skills/assurance-onboarding \
  --scope user \
  --agent github-copilot
```

</details>

### 4. Verify your install

Engineering Assurance has three installed pieces: the Quire module, the native
CLI, and the agent plugin or skill.

| Piece | Check | Ready when |
| --- | --- | --- |
| Quire module | `quoin module list` | `engineering-assurance` is listed. |
| Native CLI | `engineering-assurance --version` | `command not found` means `~/.cargo/bin` is not on `PATH`. |
| Claude Code plugin | `claude plugin list` (or `/plugin` in a session) | `engineering-assurance@agent-ix` is listed as enabled. |
| Codex plugin | `codex plugin list \| grep -F engineering-assurance@agent-ix` | `engineering-assurance@agent-ix` shows `installed, enabled`. |

Check the row for each of Claude Code and Codex that you use. For OpenCode or
GitHub Copilot, confirm the skill appears in that agent's skill list. An agent
finds a newly installed plugin's skill only in a new session, so restart it
after installing.

## Upgrading artifacts from an earlier release

- **AssuranceProfile `profile_version`.** The field is now `schema_version`.
  Only a `status: retired` profile may keep `profile_version`. On any other
  profile Quire reports `{"required":["profile_version"]} is not allowed`;
  rename the field to fix it.
- **MeasurementPlan fields.**
  - `statistical_design.estimator` changed from free text to one of
    `proportion`, `count`, `mean`, `median`, `ratio`;
  - `statistical_design.decision_rule` changed from a string to an object:
    a `comparator` plus either a `threshold` or a `baseline`, and an optional
    `margin`;
  - a plan with a `statistical_design` must state its `metric`;
  - a `gate`-stage plan that is not retired must have `ground_truth_kind`,
    `negative_controls`, and a `statistical_design` with a typed `decision_rule`;
  - `protected_apparatus` is required when the plan declares
    `execution_procedure` or an `apparatus-edit` negative control; otherwise
    it is optional, including at `stage: gate`;
  - `objective`, `subject_identity`, and `preregistration` are new and
    optional.

  The [MeasurementPlan template](engineering_assurance/templates/MeasurementPlan.md)
  shows every field in its current shape.
- **MeasurementPlan with a prose `statistical_design`.** Current plans need
  the typed estimator and decision rule. When the old design cannot be
  expressed in them faithfully, set the plan to `status: retired`, which keeps
  the prose valid, and author a current plan as its successor. Do not invent
  numeric thresholds to convert an old categorical plan.
- **Validating with `--module`.** `quire validate --module <path>` replaces
  module discovery rather than adding to it. Pass every module your documents
  use, for example this module plus `spec-artifacts-iso` and
  `spec-artifacts-process`. `spec-artifacts-iso` supplies the link types this
  module's artifacts declare; without it they are reported as unknown.

## What it provides

### Artifact types

The module supplies Quire schemas and Markdown templates for seven artifact
types:

| Type | Purpose |
| --- | --- |
| `AssuranceProfile` | State a decision boundary, impacts, evidence policy, and exceptions. |
| `MeasurementPlan` | Define a measure, its population, collection procedure, and interpretation. |
| `ArchitectureDescription` | Record system boundaries, views, architecture decisions, and risks. |
| `ComponentAssuranceContract` | State required component behavior, failure handling, controls, and replacement. |
| `AssuranceArgument` | Record a claim, reasoning, sufficiency decision, and challenges. |
| `Release` | Record a release: its name, its baseline commit (the single parent of the release commit), the named decision owner, and the anomalies that person accepted. |

### Agent skill and workflows

The first time `assurance-onboarding` is used in a repository, run its
`onboard` report once:

```bash
engineering-assurance onboard-report --module-root engineering_assurance --repo <repo_root>
```

It explains how this module's `schemas/`/`templates/` relate to the target
repository's own `spec/assurance/`, links the real worked examples in
`agent-ix/qa-corpus`'s `spec/evidence/measurements/` and `agent-ix/quoin`'s `spec/assurance/`
instead of requiring a read of `quoin-measurement`'s Rust source, and lists the
fields each artifact type actually requires — derived live, straight from the
installed schemas — plus the measurement-record field contract, restated (not
derived) from `quoin-measurement`'s Rust validator.

After that, ask the agent to use `assurance-onboarding` and provide the
repository root, exact decision boundary, and human decision owner. The skill
inventories before proposing anything and preserves malformed or conflicting
existing artifacts.

It routes bounded work through these ix-flow definitions:

| Workflow | Use it for | Terminal decisions |
| --- | --- | --- |
| `assurance-intake` | Decide which assurance artifacts a bounded subject needs. | `accepted` / `rejected` |
| `architecture-evaluation` | Evaluate an architecture against declared scenarios. | `accepted` / `rejected` |
| `measurement-promotion` | Decide whether a recorded measure advances one stage. | `promoted` / `not_promoted` |
| `change-assurance` | Decide a bounded change from impact, review, and assurance records. | `approved` / `rejected` |
| `release-decision` | Present a release candidate to its named decision owner for a release or reject choice (`release-decision` command). | `released` / `rejected` |
| `feature-risk-rating` | Present a proposed feature risk rating to its named decision owner; the person's signed commit, not the workflow, accepts the rating. | `recorded` / `abandoned` |

Example prompt:

```text
Use assurance-onboarding for this repository. The decision boundary is the
database migration in this change, and Jane Doe owns the terminal decision.
Inventory the existing assurance context before proposing work.
```

To record a measurement against a `MeasurementPlan` with `quoin measurement
record` and read it back with the `report` command of Quoin 0.46.0, follow the
[measurement walkthrough](docs/measurement-walkthrough.md).

Validate Markdown documents with quire-cli (the quire-rs-backed CLI):

```bash
quire validate --scope . 'spec/**/*.md'
```

## Native CLI reference

The native CLI is primarily an automation boundary. Its versioned request and
result protocols are described by their owning requirements. Only
`producer-execute` currently publishes request and result JSON Schemas through
`--schema request` and `--schema result`; other request commands do not accept
`--schema`.

| Command group | Purpose |
| --- | --- |
| `onboarding` | Inventory a repository and emit a bounded onboarding result. |
| `workflow-host` | Coordinate a bound workflow lifecycle through ix-flow. |
| `manifest-validate` | Qualify the module against explicit repository and registry roots. |
| `integration-evidence` | Verify Quire traceability. |
| `content-rights-tree` | Inspect a Git-selected repository tree for rights violations. |
| `agent-evals` / `agent-evals-provider` | Run or serve the Engineering Assurance evaluation contract. |
| `agent-step-report` | Name every path and frontmatter member that an agent step changed (`--repository <path> --base <commit> --head <commit>`), or refuse a change of signers or workflows. |
| `evaluation-aggregate` | Build a retained evaluation aggregate. |
| `package-audit` / `package-lifecycle` | Audit private distributions and stage or refuse npm publication. |
| `workflow-invariants` | Evaluate a closed workflow projection against named invariants. |
| `producer-execute` | Run one bounded producer-execution request (`--request <json>` or `-`) and print the canonical result line; `--schema request\|result` prints the published schemas. |
| `cedar-analysis` | Answer an authorization policy-analysis question set with Cedar symbolic analysis (`--questions <question-set.json> --result <result.json>`, with `--cedar`, `--cedar-version`, `--cvc5` and `--cvc5-version` naming the two programs and their releases) and write one verdict for each question. With `--change-impact --repository <root> --from <revision> --to <revision>` it reports instead whether the policy widened access between two git revisions. A `holds` verdict covers only requests and entities that conform to the supplied schema. See [what the analysis does not cover](docs/policy-analysis-limits.md). |
| `scope-footprint` | Compare a declared change scope with the changed paths between two git revisions (`--request <json>` or `-`) and print a `complete`, `false_scope` or `incomplete` verdict. |
| `selftest` | List (`--list`) or run (`--run`) the shipped tests of signature, approval and release verification against this installed program, and retain one run record. See [Run the self-tests on your machine](docs/how-to-run-the-self-tests.md). |
| `signature-verify` | Report whether a commit or annotated tag carries a valid SSH signature, by delegating to `git verify-commit`, `git verify-tag` and `ssh-keygen` against an allowed-signers file, or a valid gitsign (Sigstore keyless) signature, by delegating to `gitsign` against a supplied certificate identity and OIDC issuer, mapped to a person by an identity registry read from a committed git revision (`--request <json>` or `-`), and print a `signed_valid`, `signed_untrusted`, `signed_bad`, `unsigned` or `unverifiable` verdict, or the [grade](docs/how-to-verify-a-signature.md#set-how-strong-a-signature-must-be) that replaces `signed_valid` when the key falls short of the verifier policy, with the `signer` principal the allowed-signers file maps the key to, or for gitsign the identity registry maps the identity to and the `Signed-off-meaning:` trailer values. |
| `approval-verify` | Report whether a signed annotated git tag is a named person's approval of one exact change-assurance record, by running the `signature-verify` verification on the tag and comparing the `Approved-Record-Id` and `Approved-Record-Digest` trailers of the tag message to the supplied record id and digest (`--request <json>` or `-`), and print an `approved`, `wrong_record`, `untrusted_signer`, `meaning_missing`, `signed_bad`, `unsigned`, `unverifiable` or signature grade result that echoes the supplied trust input and, when approved, carries the `approver` principal, the `Signed-off-meaning:` values and the signing time as the signer's own claim, neither attested nor checked for plausibility (`signed_at` in UTC with its `signed_at_source`, or `signed_at_missing`). |
| `approval-tag` | Write one signed annotated approval tag for a change-assurance record (`--request <json>` or `-`): the tag message is a subject paragraph, then the `Approved-Record-Id`, `Approved-Record-Digest` (the caller-supplied `sha256:` record digest, copied verbatim and never computed here) and caller-chosen `Signed-off-meaning:` trailers that `approval-verify` accepts. Git signs it through the caller's own configuration (`git tag -s`, SSH or `gitsign`), which signs without a terminal by default (agent or unlocked key); a request that names a `gesture` (`device_touch`, `agent_confirm` or `oidc_interactive`) instead gives git the caller's terminal and a 300 second deadline so a signer can ask a person, adds a fourth `Signing-Gesture` trailer and echoes the value, which is the caller's declaration and is never checked (see Signing gestures); an unsigned result is removed and refused; the command passes no key, never pushes, never edits configuration, and refuses, writing no tag, when the signing configuration, the record, the tag name or the meaning is missing or invalid. |
| `approval-trail` | List, oldest first by the signer's claimed tagger date, every annotated git tag whose `Approved-Record-Id` trailer names a change-assurance record, each with its full `approval-verify` result and the tag object id, nothing hidden (`--request <json>` or `-`; `--format json` for the machine result, `--format table` for people). Annotated tags whose message cannot be read are listed by name in `unreadable` and make the result not `complete`; a truncated listing says so. The trail is read from git itself and from the tag receipts CI wrote under `refs/notes/assurance-tag-receipts` (the `tag_receipts` request member), so a deleted or changed tag is listed as `missing_tag` and a receipt that does not verify as `invalid_receipt`; the command keeps no log of its own and records no digest of the trail. |
| `release-verify` | Report whether a signed annotated git tag is a named person's release of its parent commit (`--request <json>` or `-`), and print a `released` or `not_released` result listing every failed check in `reasons`. The release record is read from the commit the tag peels to, with git object access and never the working tree; its digest is the `git-blob:` object id git reports. The tag is verified as `approval-verify` verifies it, graded under the policy's `release` rule, and that result is carried as `approval`; the record must name the `decision_owner` the signer maps to, the release commit must be the single child of the baseline commit the record names and add only the record and the release evidence snapshot, and the snapshot is checked for presence, never read. A record that names `change_report_path` (with `previous_release_tag`) also has the report added in the release commit, and the report's `## Releases` section must name the two baseline commits; the result's `change_report` member gives `absent`, or the report's path with `present` or the first failed check. A shallow clone is refused. A `released` result carries the release, the `baseline_commit`, the `approver`, the `Signed-off-meaning:` values, the signing time and the accepted anomalies. The command decides nothing: the person's signature is the decision. |
| `release-setup` | Make (or `--reuse`) the maintainer's release signing key with `ssh-keygen -t <key-type> -O resident -O verify-required` (the type is passed through unchanged; default `ed25519-sk`), list it for the maintainer in `.engineering-assurance/allowed_signers` and set the repository's `gpg.format=ssh` and `user.signingkey`. It says on standard error when the key, made or reused, has no passphrase (`key_passphrase` `none`), as happens with a key made with no terminal, or could not be checked (`unknown`). It prints what it changed and commits nothing. |
| `release` | Cut a signed release tag in one run: `quoin anomaly report --json` at the clean `HEAD` (`--quoin <program>` names Quoin 0.46.0, the last release with that command; the output is kept whatever its exit status), `release-decision` present and decide over that report (`--accept-anomaly <id or path>`, repeatable, must name every anomaly it lists and every unreadable path; `--evidence-status` and `--soup-report` are optional Quoin files; `--name` sets the release name, else the origin repository name), a one-parent release commit (record `release/<tag>.md` and snapshot `release/<tag>.snapshot.json`) built without moving the branch, a tag signed with the configured key (one key touch), `release-verify`, and a push of the tag alone when the status is `released`. It refuses a shallow clone, a dirty tree, an existing tag and a signer that `allowed_signers` does not list. |
| `release-history` | List the change-assurance record files (`<records_dir>/<record_id>/<revision>.json`) added on the first-parent history of a baseline commit since the previous release's baseline (`--request <json>` or `-`). The previous release is named by its tag under `refs/tags/` (or `null` for a first release, which lists every record present at the baseline commit); the tag must peel to a one-parent commit, whose parent is the previous baseline. Each listed record carries the first-parent commit that added it (a merge commit for a record merged from a side branch), and the list is ordered by record id, revision (numeric) and commit. Paths alone decide: no record is opened, and no tag signature is checked (that is `release-verify`). Shallow clones are refused. The result is the data the quoin release record takes as its version history. |
| `release-decision` | Drive the `release-decision` workflow (`--request <json>` or `-`). `present` reads the baseline commit from git objects and the evidence status, SOUP report, anomaly report (required), risk summary, overall residual-risk evaluation, risk management review and snapshot from supplied files, shows each as data or `not provided` (the three risk inputs are shown verbatim and never judged), and holds the run at the `hitl` gate. A second `present` reads the files again: before a choice it shows their new content and names the inputs that changed, after a choice it refuses other content. `decide` records the owner's explicit `release` or `reject` on the presentation shown last (`presentation_sha256`); a `release` needs every anomaly the report lists, and every unreadable path, named as accepted, refuses a `snapshot_path` that exists at the baseline commit or is not a repository path, and emits the Release document, its `record_path` and the tag message whose `Approved-Record-Digest: git-blob:` line the owner completes. The command creates no commit or tag, signs nothing and pushes nothing; the owner commits the record and the snapshot and signs with `git tag -s`, and `release-verify` reports whether that tag is the release. |
| `feature-risk-rating` | Drive the human-gated `feature-risk-rating` proposal (`--request <json>` or `-`); the owner decides at the `hitl` gate, and the command emits a draft rating document and `git commit -S` command without committing or signing. `intended_use` is the repository's IntendedUse id (`IU-NNN`), and `assurance_activities` holds an `\| Activity \| Acceptance criterion \|` table; `present` runs `quire validate` on the draft and refuses one it rejects. A second `present` shows the draft of the present input; `decide` needs the `presentation_sha256` of the draft shown last once a second `present` replaced a draft. |
| `rating-acceptance` | Check each FeatureRiskRating document against the commit that last changed it by sending a `signature-verify` request with `approval_kind` `risk_rating`; only a mapped `signed_valid` commit by `rated_by` with the acceptance meaning is accepted. When it finds no rating, it exits 1. |
| `release-changes` | List the paths that differ between the previous release's baseline and a baseline commit, and the evidence run records added in between (`--request <json>` or `-`, protocol `engineering-assurance.release-changes-request/v1`). The previous release is named by its tag and resolved as `release-history` resolves it; `null` is refused, because a first release has nothing to compare with. Each changed path is `added`, `modified`, `deleted` or `renamed` (with `from`), and `max_paths` (1 to 100000) bounds the list and sets `truncated`. `evidence_runs_dir` defaults to `spec/evidence/runs`. The command compares two commits, reads no working tree and opens no run record, and it does not say whether a change matters. |

Run `engineering-assurance --help` or
`engineering-assurance <command> --help` for argument details. Maintainer-only
commands do not make a release decision and should not be invoked as a
substitute for the human workflow gates.

### Signing gestures

The released command signs approval tags and release tags with the signer's Git SSH key,
or an approval tag with `gitsign`. It does not sign through Signet. Only a command built
with the feature `guided-approval` signs an approval tag that way.

By default `approval-tag` signs without a terminal, so any process that can reach an
unlocked `ssh-agent`, including an AI agent in the same session, can sign as a person.
The baseline tier (git, `ssh-keygen` including security keys, and public Sigstore) has
three per-signature gestures. The result tells a reviewer what the signature shows and
what the signer claims; it does not say whether that is enough.

| Gesture | Result value | Reported as |
| --- | --- | --- |
| FIDO security-key SSH key (`ed25519-sk`, `ecdsa-sk`) | `device_touch`, `device_touch_and_pin` | `evidenced`: signature user-presence (0x01) and user-verification (0x04) flags |
| `ssh-add -c` (the agent asks on each use) | `agent_confirm` | `declared` only: no signature shows it |
| Interactive `gitsign` login | `oidc_interactive` | `declared` only: no signature shows it |

- Evidence: `signature-verify` reports `gesture` `{"evidenced": ...}` on a `signed_valid`
  result (and keeps it on `unverifiable` with `key_type_unobserved`), from one extra `ssh-keygen -Y verify -vv` run on the tag's signature block. It
  is read for a signed tag only; a signed commit, a gitsign signature and any software key
  show `none`, and so does a security key created with `-O no-touch-required`.
- Declaration: `approval-tag` takes the optional request member `gesture` and records it
  as the `Signing-Gesture` trailer; `approval-verify` and each approved `approval-trail`
  entry report it as `gesture` `{"declared": ...}` (`none` without a trailer,
  `unrecognized` for another value or a repeated trailer) beside `signature.gesture.evidenced`.
- Limit: a key unlocked in an agent whose socket other processes of the session can reach
  lets each of them, including an AI agent, sign without a person. The result then shows
  `evidenced` `none`. A declared `agent_confirm` or `oidc_interactive` is the signer's claim.
- Engineering Assurance assigns no score, class or acceptability to a gesture. Whether a
  gesture suffices for a rule you are bound by, such as 21 CFR 11.200(a), is your decision.

```json
{"protocol": "engineering-assurance.approval-tag-request/v1", "...": "...", "gesture": "device_touch"}
```

An approved result then carries `"gesture": {"declared": "device_touch"}` and
`"signature": {"gesture": {"evidenced": "device_touch"}, "...": "..."}`.


The existing `device_touch_and_pin` value means user presence and user verification.
User verification can use a PIN or biometric; the flags identify neither the method
nor the authenticator model.

Enroll a key's declared class in the adjacent `allowed_signers.enrollment.json` file.
The versioned document binds its entries to the allowed-signers SHA256 digest:

```json
{"protocol":"engineering-assurance.authenticator-enrollment/v2","allowed_signers_sha256":"sha256:<digest>","entries":[{"principal":"signer@example.invalid","role":"primary","key_type":"ed25519","key_fingerprint":"SHA256:<fingerprint>","authenticator_class":"software"}]}
```

Each entry names the allowed-signers principal of a key, its `role` (`primary` or
`companion`), its OpenSSH `key_type` and its declared class. The file lists one to 4096
keys; each principal has one primary and at most one `mldsa44_ed25519` companion, and a
`macos_se_biometric` or `windows_hello_tpm` primary requires one. A file that breaks a
rule, including one with another `protocol` value, is refused.

The four declared classes are `yubikey_fido2`, `macos_se_biometric`,
`windows_hello_tpm`, and `software`. Accepted SSH results with a matching verified key
carry `authenticator.declared`, its `role`, `key_type` and `key_fingerprint`, and the enrollment and signers
digests. Approval, trail and release results embed the same declaration.

For a committed trust source, both blobs come from the caller-selected reviewed revision;
`enrollment_commit` records that resolved commit. Absolute paths provide a caller-trusted,
non-atomic, digest-bound snapshot without commit provenance. The binding cannot prove a
declaration is true or current. Missing enrollment omits the class; invalid present
metadata is refused. Every class remains declared, including biometric classes.

Enrollment also grades signatures: a key of another type than its entry records is
`key_type_mismatch`, and a key enrolled for another person or role is `role_mismatch`.
A person with an enrolled companion signs each annotated tag with a
[second signature](docs/how-to-sign-a-change-approval.md#add-a-second-signature)
by that key.
See [how strong a signature must be](docs/how-to-verify-a-signature.md#set-how-strong-a-signature-must-be)
for the verifier policy file that sits beside the same allowed-signers source.

## Using as a library: Cargo features

**Default features are empty: enable the capability you need, for example
`features = ["source-audit"]`; the CLI needs `full`.** A bare dependency on the
crate exposes no module. Every module has its own capability feature (for
example `source-audit`, `manifest`, `package-audit`), so a consumer enables only
the modules it uses and pulls only the dependencies they need. The table of
features, modules and dependencies is at the top of the crate documentation in
`src/lib.rs`. The `engineering-assurance` binary requires `full`, so build or
run it with `--features full`. `make rust-features` checks that every feature
compiles alone, and that its unit tests compile.

Why empty: `exact-numbers` turns on `serde_json/arbitrary_precision`, and Cargo
unifies features across the whole build, so a default that enabled it would
switch it on for every crate in a consumer's workspace. Serializers other than
`serde_json` (yaml, toml, ciborium) then re-serialise a `serde_json::Value`
number as a private marker map. `evidence`, `semantics`, `evaluation` and
`evaluation-reports` imply `exact-numbers` because their refusals
depend on exact numbers; nothing else does, and a consumer can opt in
explicitly with `features = ["exact-numbers"]`.

## Development

```bash
make lint
make test
make package-audit
make rust-foundation-gate
make integration-gate
```

`integration-gate` checks the finished repository without requiring every
requirement to be backed by a test. `release-gate` adds the strict
`integration-traceability` check, so a requirement with no backing test is a
blocker for a release.

A bare `cargo test` runs only the tests that need no feature
(`default_features`; default features are empty); use `cargo test --all-features`, which is what CI runs, for the full
suite.

Read [CONTENT_RIGHTS.md](CONTENT_RIGHTS.md) before adding content.
The repository is public. Registry packages remain private and unpublished
until separate, explicit authorization is given.

## License

AGPL-3.0-or-later
