# What the policy analysis does not cover

`engineering-assurance cedar-analysis` answers questions about a Cedar access
policy, for example "does this policy ever let a billing clerk view a chart?".
It exits 0 for every verdict, so read the verdicts in the result file. This page
says what each verdict means, what no verdict covers, and what to do about it.

Only `holds` answers a question with yes. Treat every other verdict as "not
shown". Do not write it down as a passed check.

## The verdicts

| Verdict | Meaning | What to do |
| --- | --- | --- |
| `holds` | Cedar and the solver showed it for every request and entity that fits the schema. | Check that the schema is the one your service enforces. |
| `does_not_hold` | There is a request that breaks it. `counterexample` shows one. | Change the policy, or change the question if the access is intended. |
| `analysis_failed` | Cedar could not analyse the policy, or left part of it out. | Read `stderr_excerpt` in the step. It holds the reason that Cedar gave. The next section has the two common causes. |
| `unrecognized_output` | Cedar printed something that this release does not know. | Check that you use the tool versions below, then report the output as a defect. |
| `unavailable` | Cedar or cvc5 could not be started, or this Cedar has no symbolic analysis. | Install the two tools and run again. |
| `timed_out` | A run took more than 120 seconds. | Ask about less in one question, for example one role or one resource type. |

## Policies that Cedar cannot analyse

Both are limits of the symbolic analysis in Cedar 4.14.1. Engineering Assurance
cannot analyse what Cedar leaves out, so it refuses to report such a run as
`holds`. You can rewrite the policy.

### Policy templates

A template is a policy with a slot such as `?principal`. Cedar leaves templates
out of the analysis and says so. The verdict is `analysis_failed`, even where the
other policies would hold.

```text
permit(principal == ?principal, action == ClinicApp::Action::"view", resource);
```

Write one ordinary policy for each link of the template, with the value in place
of the slot, and analyse that file:

```text
permit(principal == ClinicApp::User::"carol", action == ClinicApp::Action::"view", resource);
```

The answer covers the links you wrote out. Links that your service adds while it
runs are not in the file: write the file again from the links in use and repeat
the analysis when they change.

### Optional attributes that the policy does not check

Cedar rejects a policy that reads an optional attribute (`approved?: Bool` in the
schema) without first asking whether it is there. The verdict is
`analysis_failed`.

```text
when { principal.approved == true }
```

Ask with `has` first:

```text
when { principal has approved && principal.approved == true }
```

This is also the safer policy: without `has`, Cedar cannot evaluate it for a user
who lacks the attribute.

## What no verdict tells you

| Not covered | What to do |
| --- | --- |
| Requests and entities that do not fit the schema. A grant through a relation that the schema does not allow is not seen, and the verdict can still be `holds`. | Have the service validate its entities against the same schema before it asks Cedar. Run `cedar validate` as a check of its own; it is not complete either. |
| Whether your service asks Cedar at all, and with this policy. | Test the service: send a request that must be refused, and compare the policy it has loaded with the analysed file. |
| Questions nobody asked. The analysis has three kinds: access that must never be permitted (`never_permits`), an action that is closed for everybody (`action_closed`), and whether a change widened access (`change_impact`). | Write a question for each rule that matters and for each combination of principal type, action and resource type to which it applies, and have the owner of the rule read the list. For other rules, such as "this role must be able to", write an ordinary authorization test. |
| A change of policy and schema together. `--change-impact` compares two policies under one schema and refuses with `schema_changed`. | Make two commits. Change the schema first and analyse the old policy under it, then change the policy and run `--change-impact`. |

`--change-impact` compares every combination of principal type, action and
resource type that your schema allows, also one that the question set does not
list. It names each of these on stderr and gives it a question of its own.

For this, Cedar translates a `.cedarschema` to JSON, which is several times longer.
When every listed question is `analysis_failed` and `stderr_excerpt` says that the
translated schema is larger than 8388608 bytes, nothing was compared. Split the
schema by application.

## Refusals

In these cases the command does not answer any question and writes no result
file:

| Code | Meaning | What to do |
| --- | --- | --- |
| `cedar_question_matches_nothing` | The policy of the question describes no request, so the answer would always be `holds`. | Correct the action, role or type in that policy. |
| `cedar_environment_invalid` | Cedar did not accept an environment for this schema. This includes names that mix two scripts. | Correct the name; the message quotes Cedar. |
| `cedar_analysis_too_many_environments` | `--change-impact` found more than 4096 combinations of principal type, action and resource type in the schema. | Split the schema by application, or name fewer types for each action. |
| `tool_version_mismatch` | The installed tool is not the version that you stated. | This release knows the output of Cedar 4.14.1, built with its `analyze` feature, and cvc5 1.3.1. Install these. |
| `cedar_analysis_input_invalid` | An input file is absent, is a link, or is larger than 8 MiB. | Use an ordinary file below that size. |
