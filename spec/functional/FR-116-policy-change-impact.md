---
id: FR-116
title: "Compare an authorization policy at two git revisions using symbolic analysis"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-114"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-115"
    type: depends_on
  - target: "ix://agent-ix/quoin/FR-275"
    type: depends_on
  - target: "ix://agent-ix/spec-objects-security/FR-054"
    type: depends_on
---

# FR-116: Compare an authorization policy at two git revisions using symbolic analysis

## Description

Engineering Assurance SHALL compare one authorization policy at two
caller-supplied git revisions for each mapped request environment and report
whether access stayed unchanged, widened, narrowed, or changed in both
directions.

## Inputs

- One validated Quoin FR-275
  `authorization-policy-analysis-question-set/v1` document. Engineering
  Assurance consumes its `environments`, `source_policy_path`, and
  `source_schema_path`; it does not read the originating Markdown object or
  reconstruct `cedar_entities`.
- Caller-supplied `from` and `to` git revision expressions.
- The FR-114 Cedar CLI and cvc5 execution profile.

## Outputs

- One `change_impact` aggregate question for each unique mapped
  `(principal_type, action, resource_type)` environment. Each child primitive
  request has its own stable step id, result in FR-115 `steps`, and distinct
  FR-019 `request_id` for its process evidence.
- The aggregate id is `change-impact:<principal_type>:<action>:<resource_type>`
  after percent-encoding each UTF-8 component with uppercase hex and no
  unescaped colon. This encoding is injective and introduces no digest.
- Per-environment classification `unchanged`, `widened`, `narrowed`, or
  `widened_and_narrowed`, with Cedar counterexamples for proven directional
  changes.
- One FR-115 result document containing the aggregate question verdict,
  `change_impact` classification, ordered child results, and the sorted unique
  union of authored `traces` from question-set questions whose complete
  `request_env` tuple equals that environment. If none match, aggregate traces
  are empty; traces are never inferred from policy-wide links or Cedar output.

## Behavior

- The CLI accepts the FR-114 command form
  `engineering-assurance cedar-analysis --change-impact --questions
  <question-set.json> --repository <repo-dir> --from <revision> --to
  <revision> --result <result.json>`. It requires at least one
  `question-set.environments` entry; an empty list returns typed
  `cedar_analysis_no_environments` before any Git or Cedar launch.
- The command resolves each caller ref exactly once using
  `git rev-parse --verify --end-of-options <revision>^{commit}`. It uses only
  those resolved commit ids for every subsequent read. It verifies the exact
  source policy and schema paths from the question set are regular blobs with
  mode `100644` or `100755` in both trees; absent paths, symlinks, submodules,
  trees and other modes return a typed path refusal before Cedar launches.
- Git runs locally under the selected repository root with an allowlisted
  environment: absolute `git` executable path, `GIT_CONFIG_NOSYSTEM=1`,
  `GIT_CONFIG_GLOBAL` set to the platform null device,
  `GIT_TERMINAL_PROMPT=0`, and `GIT_NO_REPLACE_OBJECTS=1`. No credential helper,
  remote URL, network protocol or inherited Git environment variable is
  available. The command uses `git ls-tree` to check modes and
  `git show <resolved-commit>:<source-path>` to read bytes.
- It compares exact schema bytes and regular-file modes from the two resolved
  commits before launching Cedar. A changed schema returns typed
  `schema_changed` refusal, no producer invocation and no result file. It
  stages from/to policy bytes and the schema beneath the question-set
  capability root using fixed paths `inputs/policies-from.cedar`,
  `inputs/policies-to.cedar`, and `inputs/schema.cedarschema` or
  `inputs/schema.cedarschema.json` according to the original suffix.
- It uses the already validated, sorted, unique `question-set.environments`
  list. Each environment is exactly its authored `principal_type`, action UID,
  and resource type; no Cartesian product substitutes a role EntityUID for a
  principal type or infers a value from Cedar source.
- The aggregate's `traces` are the sorted unique union of the question-level
  `traces` from every question whose `request_env` exactly equals the current
  environment tuple. This uses only explicit FR-275 question-specific trace
  bindings. An environment with no matching authored question has `traces: []`.
- For each environment, the aggregate runs one `equivalent` FR-114 request
  with id `<question-id>:equivalent`, `policies1=from`, and `policies2=to`. If
  it holds, the aggregate is `unchanged` and no implication request runs. If
  it does not hold, it runs both directional requests in this order:
  `implies(to,from)` with id `<question-id>:to-implies-from`, then
  `implies(from,to)` with id `<question-id>:from-implies-to`. Each request
  invokes one primitive with `--policies1`/`--policies2` in the named
  direction.
- If `to-implies-from` does not hold, its non-empty Cedar counterexample is
  the widening witness: a request permitted by `to` and not by `from`. If
  `from-implies-to` does not hold, its non-empty counterexample is the
  narrowing witness: a request permitted by `from` and not by `to`. Both
  witnesses remain attached to their distinct step ids and request ids when
  both directions change. A hold then failure yields `narrowed`; failure then
  hold yields `widened`; two failures yield `widened_and_narrowed`.
- If equivalence says `does_not_hold` but both implication checks say `holds`,
  the primitive results contradict; the aggregate is `analysis_failed` and
  has no classification. The aggregate retains all child results and evidence.
- Any child result other than `holds` or `does_not_hold` stops that
  environment's aggregation and is propagated as its exact failure category;
  it is never treated as a false implication or collapsed to `unchanged`.
- An unresolved revision or absent/non-regular policy or schema input returns
  a typed refusal naming the revision and path before Cedar launches. The
  result includes revision strings only as question inputs; no repository file
  stores them or any policy/schema digest.
- Widening is a failing “no access widened” question and does not auto-accept a
  policy change. Unchanged and narrowed are passing results for that question.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-116-AC-1 | Two fixture commits with semantically equivalent policy sets classify every mapped environment as `unchanged`. | Test |
| FR-116-AC-2 | A `to` revision adding the billing grant produces `widened`; the FR-115 result has aggregate verdict `does_not_hold`, a non-empty witness from failed `to-implies-from`, and ordered `equivalent`, `to-implies-from`, and `from-implies-to` steps with distinct request ids and one primitive each. | Test |
| FR-116-AC-3 | A `to` revision removing the clinician grant produces `narrowed` with a non-empty witness from failed `from-implies-to`; adding billing while removing clinician produces `widened_and_narrowed` with separate non-empty witnesses from both failed directional steps, each attributed to its own request id. | Test |
| FR-116-AC-4 | A changed schema blob yields `schema_changed` and no producer invocation; an unresolved revision or absent, symlink, non-regular or submodule policy/schema path yields a typed refusal naming revision and path. All reads use the exact single resolved commit ids, never the original moving refs. | Test |
| FR-116-AC-5 | Quoin records a widening as failure and an unchanged comparison as pass on the sorted unique union of exact-environment question trace ids; an unrepresented environment has no trace ids and no inferred trace. No change is auto-accepted. | Test |
| FR-116-AC-6 | Inspection finds no persisted revision id or digest in repository content; both revisions are only current-operation inputs. | Inspection |
| FR-116-AC-7 | If any child request returns a failure category, the FR-115 aggregate has that exact top-level verdict, no `change_impact` classification, and all previously completed child steps remain in order with their own request ids. | Test |
| FR-116-AC-8 | A fixture moves a branch ref after the one-time resolution but before the policy/schema reads; the comparison still uses the resolved tree for each side and the result contains only the caller-supplied revision strings, no resolved commit id. | Test |
| FR-116-AC-9 | Git operations run with only the declared scrubbed environment, absolute executable and local repository root; a hostile global config, inherited `GIT_DIR`, credential helper and remote URL cannot alter the selected tree or trigger a network access. | Test |

## Dependencies

- **Upstream**: [FR-114](./FR-114-cedar-symbolic-analysis-producer.md),
  [FR-115](./FR-115-policy-analysis-result-and-classifier.md), and
  spec-objects-security FR-054.
- **Downstream**: Quoin's `cedar-analysis` evidence adapter.
