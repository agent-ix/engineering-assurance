# Session: judge a control period

For a control owner or an auditor who did not build the product. You make the
population of one dated, fictional period yourself, take your own sample from it,
look at five changed versions of the period, and say whether you could work with
what you see.

You need this page only. Nobody should explain a result to you during the
session: a result that needs explaining is a finding. Write it down.

The period runs from 2025-01-01 to 2025-04-01. One system, `orders`, had one
change, one production deployment and three changes to access rights. Every name,
account and key in it is made up. The control says: the author, the approver and
the deployer of a change are three different people, and the owner reviews who has
access.

## Prepare

The person who runs the session can do this beforehand. You need a clone of this
repository on Linux, Rust, Git, OpenSSH and `jq`. From the root of the
clone:

```sh
cargo build --locked --features full --bin engineering-assurance \
  --target-dir target
cargo build --locked --manifest-path production-controls-service/Cargo.toml \
  --bin engineering-assurance-production-controls \
  --target-dir production-controls-service/target
export EA="$PWD/target/debug/engineering-assurance"
export CONTROLS="$PWD/production-controls-service/target/debug/engineering-assurance-production-controls"
git rev-parse HEAD
"$EA" --version
```

Write the commit and the version into the table at the end. Then make the files
of the period in a new folder. The command signs the access review with a key
that it makes and deletes again:

```sh
export SESSION="$HOME/control-session"
mkdir "$SESSION"
EA_CONTROL_SESSION_DIR="$SESSION" EA_CONTROL_VERIFIER="$EA" \
  cargo test --locked --manifest-path production-controls-service/Cargo.toml \
  --test production_controls_cli -- --ignored --exact \
  control_period::write_the_session_files
ls "$SESSION"
```

Expected: `1 passed; 0 failed`, and these names:

```text
00-population.json
01-complete.json
02-snapshot-only.json
03-second-grant.json
04-after-removal.json
05-self-deploy.json
06-self-approve.json
corrective-action-closed.json
definition.sha256
review-repository
review-verify-other-signer.json
review-verify.json
```

Define one short command for the rest of the session. It makes the report of one
file. The digest is the one that the control owner approved for the definition of
this control and period; the command refuses a file with another definition.

```sh
report() {
  "$CONTROLS" controls-period-report --request - \
    --control-definition-sha256 "$(cat "$SESSION/definition.sha256")" \
    < "$SESSION/$1"
}
```

Note the time. The session starts here.

## What the reports say

You will see these results. `completeness` is about the whole period: every
stream was collected and a verified access review lists the holder of every
access event of the period. The verdict is about the sampled events, and it is
not `pass` while the reviews leave such a holder out. Access from before the
period with no event in it is not visible to the report; to find it, compare the
signed review with the access system.

| File | Completeness | Verdict on the sample |
| --- | --- | --- |
| `00-population.json` | `complete` | `not_sampled` |
| `01-complete.json` | `complete` | `pass` |
| `02-snapshot-only.json` | `incomplete` | `pass` |
| `03-second-grant.json` | `complete` | `fail` |
| `04-after-removal.json` | `complete` | `pass` |
| `05-self-deploy.json` | `complete` | `fail` |
| `06-self-approve.json` | `complete` | `fail` |

This table, the event lines and the missing times below are checked by the test
`period_session_files_give_the_results_of_the_session_page` in
`production-controls-service/tests/support/control_period_cli.rs`. It also
checks the population digest, the deficiency `id`, the release tag and commit of
step 3 and the findings of step 7 below. The other expected values are those of
`period_ea297_replays_change_to_sampled_control_journey` in the same file.

## 1. The population

```sh
report 00-population.json \
  | jq -r '.population[] | "\(.occurred_at) \(.key.kind) \(.key.stream) \(.key.id)"'
```

Expected:

```text
2025-02-01T01:00:00Z change changes change-1
2025-02-03T03:01:00Z deployment production 789
2025-01-10T00:00:00Z access access access-001-parent-grant
2025-01-20T00:00:00Z access access access-002-nested-grant
2025-02-20T10:00:00Z access access access-004-parent-removal
```

Now make the digest of this population twice:

```sh
report 00-population.json | jq -r .population_digest
report 00-population.json | jq -r .population_digest
```

Expected: the same line twice:

```text
sha256:07d21cbb0e2f091d481e21c0d6a8cbb792c67fc4698f0b71a3c7773b1313c1f8
```

- Can you tell which systems and which time the population covers? The scope is in
  `report 00-population.json | jq .definition`.
- Could you make this population again next month and show that it is the same?

## 2. The sample

First your own. Choose one or more of the five events from step 1. Put their ids
into `PICK`, your name or role into `SAMPLER`, and into `INDEPENDENT` whether you
are independent of the people in this period: `true`, `false`, or `null` if you do
not want to say.

```sh
PICK='["change-1", "access-002-nested-grant"]'
SAMPLER="session participant"
INDEPENDENT=null
report 00-population.json | jq -cj --arg sampler "$SAMPLER" \
  --argjson pick "$PICK" --argjson independent "$INDEPENDENT" \
  '(($pick - [.population[].key.id]) | if . == [] then empty
      else error("not in the population: " + join(", ")) end),
   {protocol: "engineering-assurance.control-period-selection/v1",
    definition_digest, population_digest, sampler: $sampler,
    independence_reported: $independent,
    events: [.population[].key | select(.id | IN($pick[]))]}' \
  > "$SESSION/my-selection.json"
DIGEST="sha256:$(sha256sum < "$SESSION/my-selection.json" | cut -d ' ' -f 1)"
jq --rawfile bytes "$SESSION/my-selection.json" --arg digest "$DIGEST" \
  '.selection = {artifact: {reference: "my selection", digest: $digest},
    bytes: $bytes}' "$SESSION/00-population.json" > "$SESSION/07-my-sample.json"
report 07-my-sample.json | jq '{completeness, verdict: .sample.verdict,
  sampler: .sample.sampler_reported, independent: .sample.independence_reported,
  events: [.sample.events[].event.id]}'
```

Expected, whichever events you chose: `completeness` is `complete`, `verdict` is
`pass`, and `events` has exactly your choice. The test
`a_person_can_take_an_own_sample_from_the_session_population` checks this for each
event and for the two above.

If an id is not written as in step 1, the second command stops with
`not in the population:` and the id, and the report after it is refused. Correct
`PICK` and run the block again.

- Would you have liked to choose in another way, for example at random or all
  events of one kind?

Now look at a sample that was made before the session. All later steps use it. This
is the selection, and the population it was taken from:

```sh
jq '.selection.bytes | fromjson' "$SESSION/01-complete.json"
```

Expected: `sampler` is `fictional reviewer`, `events` has the three events that the
next command prints, and `population_digest` is the digest that you made in step 1.
Compare the two. The command refuses a selection with another digest.

```sh
report 01-complete.json | jq '{completeness, verdict: .sample.verdict,
  sampler: .sample.sampler_reported, independent: .sample.independence_reported,
  events: [.sample.events[].event.id], deficiencies}'
```

Expected:

```json
{
  "completeness": "complete",
  "verdict": "pass",
  "sampler": "fictional reviewer",
  "independent": true,
  "events": [
    "change-1",
    "789",
    "access-004-parent-removal"
  ],
  "deficiencies": []
}
```

The sampler and their independence are what the person stated. The product does
not check either.

- Which population was this sample taken from, and how do you know?
- Is the link between your own sample and the population clear to you?

## 3. From the release to the deployment

```sh
report 01-complete.json \
  | jq '.sample.events[] | {event: .event.id, source_evidence, assessment_evidence}'
jq '.deployments[0].request | {event, release}' "$SESSION/01-complete.json"
```

Expected: the source evidence of `change-1` has the reference `fictional tracker
change REG-2025-014 dated 2025-02-01`. Its assessment evidence has an entry
`fictional verified release-to-change linkage`. The second command shows release
`v1` with change `change-1`, written by account `101`, approved by account `102`
and deployed by account `103`.

The report gives the release tag `v1` and the commit in the facts of the
deployment in its population:

```sh
report 01-complete.json \
  | jq '.population[] | select(.key.kind == "deployment") | .facts'
```

The sampled deployment also says what it came from:

```sh
report 01-complete.json | jq '.sample.events[] | select(.release) | .release
  | {tag, commit, deployer: .deployer.account.id,
     changes: [.changes[] | {id, author: .author.account.id,
       approvers: [.approvers[].account.id]}]}'
```

Expected: tag `v1`, the commit of the population, deployer `103`, and one change
`change-1` with author `101` and approvers `102`. The report takes these from the
FR-106 request whose digest it checked. The test
`period_sampled_deployment_states_its_release_from_the_digest_checked_request`
checks them.

- Can you follow the change from the ticket to production without asking anyone?

## 4. A period with missing history

In this file, somebody kept no history of access changes and only read the
current rights on 2025-02-28.

```sh
report 02-snapshot-only.json | jq -r '"completeness: \(.completeness)",
  (.collection.issues[] | "\(.stream) \(.reason) \(.window.start) \(.window.end)")'
```

Expected:

```text
completeness: incomplete
access missing_interval 2025-01-01T00:00:00Z 2025-02-28T00:00:00Z
access missing_interval 2025-02-28T00:00:01Z 2025-04-01T00:00:00Z
```

The verdict on the sample is still `pass`: it speaks of the three sampled events
only.

- Is it clear that you may not rely on this period, although the sample passes?

Now take the signed review out of the complete period:

```sh
jq '.reviews = []' "$SESSION/01-complete.json" > "$SESSION/08-no-review.json"
report 08-no-review.json | jq '{completeness, verdict: .sample.verdict,
  reviewed: .review_coverage.period_reviewed,
  unreviewed: [.review_coverage.unreviewed_holders[] | {principal, permission}]}'
```

Expected: `incomplete`, `insufficient_evidence`, `reviewed` is `false`, and the
two holders of the right `deploy`,
`ix://example-org/governance/person-approver` and
`ix://example-org/governance/person-deployer`.

## 5. An access right that should be gone

`access-004-parent-removal` took a right away from the person who had handed it
on. In this file, a second right that this person had handed on is still there.

```sh
report 03-second-grant.json | jq '{verdict: .sample.verdict,
  deficiencies: [.deficiencies[] | {id, event: .event.id, owner, route, status}]}'
```

The rights still held at the end of the period, and who granted each:

```sh
report 03-second-grant.json \
  | jq -r '.grants_held[] | "\(.event.id) \(.principal) \(.granted_by)"'
```

Expected: `access-002-nested-grant` and `access-003-second-survivor`, both held by
`person-deployer` and granted by `person-approver`, although the right of
`person-approver` was removed on 2025-02-20. In `01-complete.json` only
`access-002-nested-grant` is listed.

Expected for the first command of this step: verdict `fail` and one deficiency with event
`access-003-second-survivor`, owner `ix://example-org/governance/person-owner`,
route `private operations corrective actions` and status `open`. Its `id` is
`sha256:6379b1c5a99a7534d8ac1cc11928fe9a73cc500db3adaaa0dff8cb5f8c99cbd1`.

The product did not find this by itself. The file carries the decision that this
right breaks a rule, with its evidence, and the report takes it over. You can see
it with:

```sh
jq '.access[] | {event: .binding.event.id, decision}' "$SESSION/03-second-grant.json"
```

- Do you know who has to act, and through which channel?
- Would you have expected the product to find this right without being told?

## 6. The correction and its closing

The right was taken away on 2025-03-05.

```sh
report 04-after-removal.json | jq '{verdict: .sample.verdict,
  removal: [.population[] | select(.key.id == "access-005-nested-removal")],
  held: [.grants_held[].event.id],
  deficiencies: [.deficiencies[] | {id, event: .event.id, status}]}'
```

Expected: verdict `pass`, the removal with the time `2025-03-05T10:00:00Z` and
`ends_grant` `access-003-second-survivor`, `held` only `access-002-nested-grant`,
and the deficiency from step 5 with the same `id`, still `open`. The report does
not close it.

The owner closes it in their own corrective-action system, the route that the
deficiency names. The file shows what that system keeps for this period:

```sh
jq . "$SESSION/corrective-action-closed.json"
```

Expected:

| Item | Value | Where it is kept | What the product checks |
| --- | --- | --- | --- |
| Deficiency | `deficiency_id`, the `id` of step 5 | Corrective-action system | Derives the same `id` on every replay |
| Due date | `2025-04-15` | Corrective-action system | Nothing |
| Closed by, and when | `ix://example-org/governance/person-owner`, `2025-04-04T09:00:00Z` | Corrective-action system | Nothing: neither the person nor their authority |
| Evidence | the removal event and its digest `sha256:4882e9ce7977cae7cc29f84d4abcd39ce762c8479d23aef53d1db3c981b7d682` | Access system; the record holds reference and digest | That the event names the grant it ends; it repeats the digest and does not read the evidence |
| Retest | `04-after-removal.json`, population `sha256:a345a8876c31b3d611031591abacb8d2c02bc6f463ce8d66ca49eeba1b73010b` | The retained request file | Makes the same population digest, and the grant is not in `grants_held` |

The test `period_session_files_give_the_results_of_the_session_page` checks that
the record agrees with the reports.

- Is it clear who closes the deficiency and what proves it?
- Is what the product does not check acceptable to you?

## 7. One person in two roles

```sh
for file in 05-self-deploy.json 06-self-approve.json; do
  report "$file" | jq '{verdict: .sample.verdict, findings: [.assessments[]
    | select(.event.kind == "deployment") | .findings[]
    | {reason: .finding.reason, duty: .finding.duty,
       other_duty: .finding.other_duty, who: .finding.principal,
       at: .source_event.at}]}'
done
```

Expected: verdict `fail` twice. Both have a finding with the reason
`overlapping_duties` and the duty `author`; its `other_duty` is `deployer` in the
first file and `approver` in the second. Each also has a finding with the reason
`unauthorized` for that other duty. Every one of them names `person-author` under
`who`. In an `overlapping_duties` finding, `at` is the time of authoring,
`2025-02-01T01:00:00Z`, in both files. In an `unauthorized` finding, `at` is the
time of the act in that duty: `2025-02-03T03:00:00Z` for the deployment in the
first file and `2025-02-02T02:00:00Z` for the approval in the second.

- Would these findings be enough for you to write up an exception?

## 8. The signed access review

```sh
report 01-complete.json | jq '.reviews[0] | {status, corroborated, identity,
  signer, reviewed_at,
  lists: [.access | to_entries[] | .key as $area | .value[]
    | "\($area) \(.principal) \(.permission) \(.decision.decision)"]}'
for file in review-verify.json review-verify-other-signer.json; do
  "$CONTROLS" controls-access-review-verify --request - \
    --approval-verifier "$EA" < "$SESSION/$file" \
    | jq '{status, review: .review.id, approver: .approval.approver}'
done
```

Expected for the first command: status `verified`, `corroborated` is `true`, the
signer is `ix://example-org/governance/person-owner`, the date is
`2025-04-02T00:00:00Z`, and four entries are listed, among them the `deploy` right
of `person-deployer`.
For the two files:

| File | Status |
| --- | --- |
| `review-verify.json` | `verified` |
| `review-verify-other-signer.json` | `unverified` |

The approver of the first is `ix://example-org/governance/person-owner`, the owner
of the system. In the second file another person signed the same review. The tag
id is different in every session, because the key is.

The report also says how far the review reaches. The signed review names no
system: an entry reaches a system of the definition only through an access event
of that system with the same person and right.

```sh
report 01-complete.json | jq -r '.review_coverage
  | (.scopes[] | "\(.source) \(.scope): \(
      if .reviewed_areas == [] then "no entry" else .reviewed_areas | join(" ") end)"),
    (.unmatched_entries[] | "\(.area) \(.principal | split("/") | last) \(
      .permission) \(.decision.decision) \(.decision.removed_at // "-")")'
```

Expected:

```text
fictional-access orders-production: production
fictional-access orders-backup: no entry
code person-author code-write retain -
data person-approver data-write remove_completed 2025-01-01T00:00:00Z
```

The first two lines are the systems of the definition and the areas that the
review reaches in each. `orders-backup` had no access event, so no entry reaches
it, although its history was collected: compare the signed review with that
system yourself. The other lines are entries that match no event of the period:
a right that no access history shows, and a removal that the review states and
the population does not hold. Neither changes `completeness` or the verdict.

- Does this show you that the owner confirmed the access list of this period?

## Stop when

- you cannot make the population of step 1 again from the dated files;
- you cannot take a sample of your own from it in step 2;
- a period reads `complete` although a part of it is missing;
- you cannot tell what the sample was taken from;
- a command gives something other than this page says. Copy the command and its
  whole output.

If you stop, write down the step and the reason. That is a result.

## What to write down

Copy this table into the ticket that asked for the session, PLAT-2860, and fill it
in there. Do not add it to this repository.

| Field | Entry |
| --- | --- |
| Name and role | |
| Date | |
| Commit and version | |
| Start and end time | |
| Steps done; step at which you stopped, and why | |

For each point, write "enough", "not enough" or "not clear", and your reason:

| Point | Judgement | Reason |
| --- | --- | --- |
| The population: complete, and can be made again (steps 1 and 4) | | |
| Your own sample, and what a sample was taken from (step 2) | | |
| Release, change and deployment belong together (step 3) | | |
| Removal of access (steps 5 and 6) | | |
| The signed access review and who it covers (steps 4 and 8) | | |
| Exceptions, such as one person in two roles (step 7) | | |
| Who owns the deficiency (step 5) | | |
| Closing the corrective action (step 6) | | |

Last question: what would you ask for next in a real audit, that you did not get
here?

Afterwards you can delete the folder `control-session` in your home directory.
