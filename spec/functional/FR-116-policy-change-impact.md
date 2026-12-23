---
id: FR-116
title: "Compare an authorization policy at two git revisions using symbolic analysis"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-117"
    type: depends_on
  - target: "ix://agent-ix/engineering-assurance/FR-115"
    type: depends_on
  - target: "ix://agent-ix/quoin/FR-275"
    type: references
---

# FR-116: Compare an authorization policy at two git revisions using symbolic analysis

## Description

Engineering Assurance SHALL compare one authorization policy at two
caller-supplied git revisions for each request environment that its schema
allows and report whether access stayed unchanged, widened, narrowed, or changed in both
directions.

## Inputs

- One document validated against the shared
  `authorization-policy-analysis-question-set/v1` protocol. Engineering
  Assurance consumes its `environments`, exact-environment
  `change_impact_bindings`, `source_policy_path`, and `source_schema_path`; it
  does not require the Quoin generator to be installed, read the originating
  Markdown object or reconstruct `cedar_entities`.
- Caller-supplied `from` and `to` git revision expressions.
- The FR-117 Cedar CLI and cvc5 execution profile.

## Outputs

- One `change_impact` aggregate question for each environment that the question
  set lists, in its order, and then for each other environment that the schema
  allows, sorted. Each child primitive
  request has a caller-owned stable step id and result in FR-115 `steps`; the
  current-operation orchestrator keeps that id beside the FR-019 result. The
  id is not an FR-019 request field or executor result field.
- The aggregate id is `change-impact:<principal_type>:<action>:<resource_type>`
  after percent-encoding each UTF-8 component with uppercase hex and no
  unescaped colon. This encoding is injective and introduces no digest.
- Per-environment classification `unchanged`, `widened`, `narrowed`, or
  `widened_and_narrowed`, with Cedar counterexamples for proven directional
  changes.
- One FR-115 result document containing the aggregate question verdict,
  `change_impact` classification, ordered child results, and the trace ids from
  the single `change_impact_binding` whose exact
  `(principal_type, action, resource_type)` matches the current environment;
  the result carries that selected binding as `trace_binding` beside `traces`
  so a consumer can validate the source from the result bytes. If no such
  binding exists, `trace_binding: null` and `traces: []`. Never-permits and
  action-closed traces are never inherited.

## Behavior

- The CLI accepts the FR-117 command form
  `engineering-assurance cedar-analysis --change-impact --questions
  <question-set.json> --repository <repo-dir> --from <revision> --to
  <revision> --result <result.json>` with the FR-117 tool options. It requires
  at least one `question-set.environments` entry; an empty list returns typed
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
  `GIT_TERMINAL_PROMPT=0`, `GIT_NO_REPLACE_OBJECTS=1`, `GIT_NO_LAZY_FETCH=1`,
  and an empty `GIT_ALLOW_PROTOCOL`. The last two stop a partial clone from
  fetching a missing object from its remote; such an object is a typed path
  refusal. No credential helper, remote URL, network protocol or inherited Git
  environment variable is available. The command uses `git ls-tree` on the
  resolved commit to check the mode and find the blob, and `git cat-file blob`
  to read its stored bytes, which applies no text conversion or other program
  that the repository configures.
- It compares exact schema bytes and regular-file modes from the two resolved
  commits before launching Cedar. A changed schema returns typed
  `schema_changed` refusal, no producer invocation and no result file. It
  creates a new comparison root with private permissions and exclusive
  creation, separate from the question-set root and all other comparisons.
  Each child FR-019 request gets its own exclusively created private capability
  root beneath that comparison root. The runner stages the from/to policy bytes
  and schema into the child root using `inputs/policies-from.cedar`,
  `inputs/policies-to.cedar`, and `inputs/schema.cedarschema` or
  `inputs/schema.cedarschema.json` according to the original suffix. No fixed
  staging path is written beneath the shared question-set directory. Each
  FR-019 request uses input-artifact roles resolved only within its own child
  root; retained input snapshots are captured before that root is removed.
  The comparison root is removed after all child requests complete.
- It uses the already validated, sorted, unique `question-set.environments`
  list first. Each listed environment is exactly its authored `principal_type`,
  action UID, and resource type; no role EntityUID stands in for a principal type.
- It then compares every other environment that the schema allows, so that a
  change which widens access in an environment that nobody listed is reported.
  An action allows each combination of a principal type and a resource type of
  its own `appliesTo`; an action without `appliesTo` allows none. The names come
  from the schema in JSON format: the staged file itself for a
  `.cedarschema.json`, and the output of the FR-117 schema translation for a
  `.cedarschema`. An unqualified type name is the type of that name in the
  namespace of the action when that namespace declares it, and otherwise the type
  without a namespace.
- The command names each environment that it adds on stderr. Its result has
  `traces: []` unless a binding matches it exactly.
- When Cedar does not accept the FR-117 environment guard of an environment that
  the command added, that question is `analysis_failed` with the diagnostic of
  the guard, and the other comparisons run. The caller did not write that name and
  cannot correct it in the question set.
- When the environments of the schema cannot be established, no comparison runs
  and every listed question has the verdict of the translation: a result that
  leaves out an environment must not read as a complete one. This step does not run
  when the guards already left every listed environment without an answer.
- When the translated schema is larger than the FR-117 limit for it, the reason in
  those verdicts SHALL be that limit, in bytes, and not a part of the schema.
- A schema that allows more than 4096 environments is refused with
  `cedar_analysis_too_many_environments`, no comparison and no result file.
- A change-impact aggregate copies `traces` only from the unique explicit
  `change_impact_binding` whose complete request environment exactly matches
  its environment. No matching binding yields `traces: []`. Bindings for
  never-permits or action-closed questions are not eligible: an unchanged
  policy may still violate a never-permits predicate on the same tuple.
- The FR-117 environment guard checks every environment, listed or added, before
  the first comparison.
- For each environment, the aggregate runs one `equivalent` FR-117 request
  with caller-owned step id `<question-id>:equivalent`, `policies1=from`, and
  `policies2=to`. If
  it holds, the aggregate is `unchanged` and no implication request runs. If
  it does not hold, it runs both directional requests in this order:
  `implies(to,from)` with `policies1=to` and `policies2=from`, and caller-owned
  step id `<question-id>:to-implies-from`; then `implies(from,to)` with
  `policies1=from` and `policies2=to`, and caller-owned step id
  `<question-id>:from-implies-to`. Each request
  invokes one primitive with `--policies1`/`--policies2` in the named
  direction.
- If `to-implies-from` does not hold, its non-empty Cedar counterexample is
  the widening witness: a request permitted by `to` and not by `from`. If
  `from-implies-to` does not hold, its non-empty counterexample is the
  narrowing witness: a request permitted by `from` and not by `to`. Both
  witnesses remain attached to their distinct caller-owned step ids when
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
- A `holds` verdict covers only requests and entities that conform to the
  supplied schema. It says nothing about a service that does not validate its
  entities against that schema. [FR-112](./FR-112-cedar-policy-validation-producer.md)
  validation is the separate check that finds a policy which does not fit its
  schema, and it is not complete either. A change that Cedar cannot tell apart
  under the schema is `unchanged`.
- Widening is a failing “no access widened” question and does not auto-accept a
  policy change. Unchanged and narrowed are passing results for that question.

## Acceptance Criteria

| ID | Criteria | Verification |
|----|----------|--------------|
| FR-116-AC-1 | Two fixture commits with semantically equivalent policy sets classify every mapped environment as `unchanged`. | Test |
| FR-116-AC-2 | A `to` revision adding the billing grant produces `widened`; the FR-115 result has aggregate verdict `does_not_hold`, a non-empty witness from failed `to-implies-from` whose `policies1` is `to` and `policies2` is `from`, and ordered `equivalent`, `to-implies-from`, and `from-implies-to` steps with distinct caller-owned step ids and one primitive each. | Test |
| FR-116-AC-3 | A `to` revision removing the clinician grant produces `narrowed` with a non-empty witness from failed `from-implies-to`; adding billing while removing clinician produces `widened_and_narrowed` with separate non-empty witnesses from both failed directional steps, each attributed to its own caller-owned step id. | Test |
| FR-116-AC-4 | A changed schema blob yields `schema_changed` and no producer invocation; an unresolved revision or absent, symlink, non-regular or submodule policy/schema path yields a typed refusal naming revision and path. All reads use the exact single resolved commit ids, never the original moving refs. | Test |
| FR-116-AC-5 | A change-impact question copies trace ids only from an exact `change_impact_binding`; with none it has empty `traces`. An unchanged comparison over a policy that violates a never-permits question cannot inherit or pass that other predicate's trace. Quoin records a widening as failure, and no policy change is auto-accepted. | Test |
| FR-116-AC-6 | Inspection finds no persisted revision id or digest in repository content; both revisions are only current-operation inputs. | Inspection |
| FR-116-AC-7 | If any child request returns a failure category, the FR-115 aggregate has that exact top-level verdict, no `change_impact` classification, and all previously completed child steps remain in order with their own caller-owned step ids. | Test |
| FR-116-AC-8 | A fixture moves a branch ref after the one-time resolution but before the policy/schema reads; the comparison still uses the resolved tree for each side and the result contains only the caller-supplied revision strings, no resolved commit id. | Test |
| FR-116-AC-9 | Git operations run with only the declared scrubbed environment, absolute executable and local repository root; a hostile global config, inherited `GIT_DIR`, credential helper and remote URL cannot alter the selected tree or trigger a network access. In a partial clone whose repository configuration sets `core.sshCommand`, a remote and a textconv driver with its attribute, none of the configured programs runs and the bytes read are the stored ones. | Test |
| FR-116-AC-10 | Two concurrent change-impact comparisons use one unchanged input question-set bundle but create separate private comparison roots and separate child capability roots; each result's retained input snapshots and witnesses match only its own from/to revisions, and neither run overwrites the other's staged files. | Test |
| FR-116-AC-11 | One environment binding supplies only its exact trace ids and is retained as `trace_binding` beside `traces`; the binding tuple equals `request_env` and its trace ids equal `traces`. A different environment's binding and same-environment never-permits/action-closed question traces are excluded. An environment without an explicit binding has `trace_binding: null` and empty traces. | Test |
| FR-116-AC-12 | The `to-implies-from` invocation binds `policies1=to` and `policies2=from`; `from-implies-to` binds `policies1=from` and `policies2=to`. Fixtures with opposite inputs produce opposite direction-specific verdicts and witnesses. | Test |
| FR-116-AC-13 | A `to` revision that widens access only in an environment which the schema allows and the question set does not list yields a second question for that environment with `widened`, the witness, `trace_binding: null` and empty traces, after the unchanged question of the listed one; stderr names the added environment. A set that lists every environment yields no further question. | Test |
| FR-116-AC-14 | The environments of a JSON schema are read for several namespaces, for qualified and unqualified type names, for an action without `appliesTo`, and for an action id with a quote or a backslash; a schema with more than 4096 environments is refused. With real tools, the translation of each fixture schema allows the environments that the replayed answer gives. | Test |
| FR-116-AC-15 | When the schema translation does not complete, no comparison runs and every listed question carries its failure category; one above the FR-117 limit names that limit and shows no part of the schema. A translation larger than the 1 MiB of the other requests is compared as a small one is. When the guard refuses an added environment, only that question is `analysis_failed` and carries the diagnostic. | Test |

## Dependencies

- **Upstream**: [FR-117](./FR-117-cedar-symbolic-analysis-producer.md),
  [FR-115](./FR-115-policy-analysis-result-and-classifier.md). Quoin FR-275
  is a protocol reference; the runner accepts any conforming question set
  independently of the generator feature.
- **Downstream**: Quoin's `cedar-analysis` evidence adapter.
