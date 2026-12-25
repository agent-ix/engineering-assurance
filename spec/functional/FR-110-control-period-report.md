---
id: FR-110
title: "Export private control-period population, sample and deficiencies"
type: FR
relationships:
  - target: "ix://agent-ix/engineering-assurance/FR-106"
    type: "depends_on"
---

# FR-110: Export private control-period population, sample and deficiencies

## Description

When a private caller supplies retained control, collection and assessment evidence for a period, Engineering Assurance SHALL export the population, its completeness verdict, the sample and its evidence, and confirmed exceptions that require corrective action.

## Inputs

- The authorized control-policy maintainer SHALL approve the definition independently of the observed events. It identifies the control, system, owner, risk, corrective-action route, governance and access policies, stable period ID and half-open UTC period. Its mandatory roster lists every in-scope change repository, deployment source and environment, and historical access scope, including provider, query contract and completion method. A change or deployment stream names either a repository or a site register, which is defined below.
- The private launcher SHALL authenticate the approved definition and separately pin its RFC 8785 canonical JSON SHA-256 via `--control-definition-sha256`. The private caller authenticates source records, collection manifests and acquisition records and retains their evidence. The collector establishes provider completion, pagination, cutoff and late-arrival semantics.
- The closed `engineering-assurance.control-period-request/v2` request SHALL carry that definition, event rows, collection receipts, assessment acquisitions, supporting review acquisitions and optional retained selection. Event rows identify kind, stream, stable native ID, exact UTC occurrence, scope-specific facts and immutable source evidence. Evidence references carry SHA-256 digests. The reporter SHALL check exact bytes when the request includes a retained JSON artifact. All digests use `sha256:` and 64 lowercase hexadecimal digits.

The module SHALL generate the private JSON contracts from [TypeSpec](../../engineering_assurance/typespec/main.tsp). The request, retained selection, report and retained review projection schemas are file contracts under `engineering_assurance/schemas/`, with local schema references. The Release archetype retains its existing registered schema. The request and report are version 2: the reporter refuses a version 1 request and writes no version 1 report. The retained selection and review projection stay at version 1. The members for site registers are optional in version 2: a request without them SHALL give the same report bytes as before they existed. The private period contracts have no Markdown archetypes. The CI workflow SHALL run the locked TypeSpec check and reject a difference between generated and checked-in schemas.

## Outputs

The private `controls-period-report` command SHALL accept a request via standard input and emit a single canonical `engineering-assurance.control-period-report/v2` record with a final newline. The record SHALL retain the definition and binding, population identity, ordered events and receipt evidence, incomplete coverage, the grants still held, access review coverage, sample and its evidence, unresolved assessments and known exceptions, and open deficiency directives. Valid incomplete or failed assessments exit 0. Refusals exit 2 with a stable error and no report. Input and encoded output, including the final newline, SHALL each be limited to 8 MiB. The CLI SHALL stage the bounded encoded record before writing it.

## Behavior

### Population and collection

The reporter SHALL reconcile the full approved roster independently of the observed rows. Receipts bind the exact stream, source, query and half-open interval to retained source-read, completion, and event membership evidence. A complete paginated receipt attests contiguous pagination from the first page to a terminal response for a finalized cutoff. A complete checkpoint receipt attests contiguous replay from the expected checkpoint to an authenticated finalized high-water mark. Finality must cover the interval end. A nonterminal read, terminal read over a lagging cutoff, or checkpoint that only represents the items observed cannot supply coverage. A completed empty read can supply coverage.

Only matching nonoverlapping receipts covering the full period for every stream support completeness. The reporter SHALL reconcile each receipt's exact event IDs and evidence digests against the events for that window. Uncovered intervals and unusable or unreconciled receipts remain visible. A change that the release inventory of an assessed deployment lists, authored within the period window, SHALL be a change event of a change stream for the deployment's repository; each one that is not SHALL be named in the collection issues and prevent completeness. The reporter SHALL refuse malformed intervals, duplicate rows or receipt members, overlaps in one stream and foreign source scope. The population identity SHALL bind the approved definition digest, ordered rows and collection evidence.

### Site changes and deployments

A site register is a retained list of the changes or deployments made to installed equipment at one site. Its events have no repository, commit or deployment system record. The approved definition MAY name a site register as the source of a change stream or of a deployment stream, by register and site scope. A definition that names one SHALL also name the approved site policy, and a definition that names none SHALL NOT name a site policy. Such a stream counts as a stream of its event kind in the roster.

A site event has the event kind `change` or `deployment`, the native record ID as its event ID, and the facts `site_change` or `site_deployment`: the register, the site scope and each item that the record covers, listed once. The reporter SHALL refuse a site event in a stream whose approved scope is a repository, and a repository event in a stream whose approved scope is a site register. Collection, identity, sample and deficiency rules are the same as for every other event.

### Grants and removals

A grant is an access event with the action `grant`, and its actor is who granted it. A removal SHALL name the grant that it ends by that grant's event ID in the same stream. A grant SHALL NOT name one. When the named grant is in the population, the reporter SHALL refuse the request unless it is an earlier grant to the same principal in the same area with the same permission. A named grant that is not in the population was made before the period. The report SHALL list each grant of the population that no removal names, with its event, source, scope, area, principal, permission, actor and time. The list speaks of the collected events only.

### Access review coverage

A holder is a distinct area, principal and permission of any access event in the period. A supporting review covers a holder when its digest-checked FR-106 result is verified for the exact system and period and lists that area, principal and permission. The period has a covering review when at least one supporting review is verified. A supporting review acquisition MAY name no event, when there is none for it to corroborate. The report SHALL state whether the period has a covering review and SHALL name each holder that no covering review lists, with that holder's events. For each supporting review it SHALL give the reported review date, the access that the review lists and, for a verified review, the signer that the FR-106 result names. FR-106 verifies a review only when the approver of its signature is the review owner, so the reporter SHALL refuse a verified result that names no approver or another approver.

The signed review names no system. An entry reaches an approved access stream only through an event of that stream with the same holder. The report SHALL list each approved access stream with its source, its scope and the areas in which a verified review lists a holder of one of its events; a stream that no entry reaches has no area. It SHALL list each entry of a verified review that no event of the population matches: a completed removal matches only a removal event of the same holder, evidence reference and instant, and any other entry matches any event of its holder. Neither list changes completeness or the sample verdict.

A period without a covering review or with an unreviewed holder SHALL NOT be complete, and a sample verdict of such a period SHALL NOT be pass: it is insufficient evidence instead. A failing or absent sample keeps its verdict.

### Assessment and sample

Assessment acquisitions SHALL bind the approved definition and exact event key and evidence digest. For a deployment, the reporter SHALL use FR-106 to assess the retained native request whose digest, repository, environment, deployment and success status identifiers, completion time, release tag and commit, system and effective governance match the event and approved scope. For a change, the reporter SHALL evaluate the associated FR-106 change result for every applicable deployment identified by the authenticated linkage. It SHALL match the source repository, change ID, author event reference and author occurrence to that inventory entry. A missing association or required result remains insufficient. A pass cannot erase a failure or insufficient evidence from another required association.

A historical access event SHALL be assessed using its exact authenticated native evidence and a typed authorization observation against the approved policy. The observation SHALL match the source and event identity, occurrence, action, actor, principal or account, permission and source evidence digest. Authorization requires exact supporting decision evidence and a violation requires affirmative evidence. An unknown decision remains insufficient.

A site event SHALL be assessed with a typed authorization observation of its own against the approved site policy, under the same rules as an access event: exact match of the source event identity, occurrence, facts and evidence digest, and evidence for an authorization and for a violation. An unknown decision or a missing observation remains insufficient. The caller makes the decision and retains the evidence for it, including the evidence for an approval that the site policy permits after the work. The reporter SHALL refuse an FR-106 deployment or change assessment for a site event, and a site observation for a repository event.

The reporter SHALL parse the retained digest-checked sample selection, binding the selections to the approved control and exact population identity. For each sampled deployment whose FR-106 request matched its digests and was assessed, the report SHALL give the release tag and commit, each change of the release with its author and approver accounts, and the deployer account, all taken from that request. Sampler identity and any independence claim are caller-reported. The report SHALL distinguish no selection, insufficient sample evidence, sample pass and sample failure independently of coverage.

For a supporting access review, the reporter SHALL check the exact retained FR-106 verification result bytes and bind its derived verdict, reviewed system and period, review ID and canonical digest, and nested approval record and signed tag identity to the caller-authenticated acquisition. Only an exact verified review entry matching area, principal and permission can corroborate the event. An acquisition that names no event corroborates nothing. A completed removal also requires the same source evidence and instant. Such evidence cannot replace historical occurrence, authorization or coverage. FR-106's trust boundary, including predecessor authentication by the caller, remains applicable.

The reporter SHALL order supporting reviews by the population event and authenticated acquisition digest. It SHALL refuse repeated acquisitions for the same event and allow distinct acquisitions for distinct signed objects under one tag name.

### Corrective action

The reporter SHALL retain every underlying FR-106 finding. Confirmed overlap, positively identified non-person duty occupancy, unauthorized duty under authenticated effective policy, and positively established absence of mandatory approval are failures. Unknown identities or classifications, unproved approval absence, refused FR-106 assessments, unverified review evidence and unresolved access decisions are insufficient. Both outcomes may coexist for one event.

When an FR-106 finding arises from an actor event, the reporter SHALL retain that occurrence alongside the finding. Non-person classification uses the account type of that occurrence and the finding's governance principal, when resolved.

The reporter SHALL group all confirmed findings for each source event, including events outside the sample, and emit one open deficiency directive with owner, evidence and private corrective-action route. Its ID SHALL be the SHA-256 of the canonical versioned tuple of system, control, period ID and bounds, event kind, stream and native event ID. The private caller SHALL upsert corrective action by that key and owns correction and closure. A replay with a new sample, receipts or findings SHALL preserve the key. An omitted directive does not close corrective action.

### Session of a control owner

One page SHALL let a control owner or auditor who did not build the product reproduce the population and sample of a dated fictional period and judge them. The dated period SHALL carry one corrective action through to closing in a record that the caller keeps: its deficiency ID, due date, the person who closed it, the closing evidence and the retest. The page SHALL say where each of these is kept and which of them the product checks. The page SHALL give each command in order with its expected output and the test that asserts it, the points to judge, a table to fill in, the conditions for stopping and where the notes go. It SHALL supply no judgement.

## Acceptance Criteria

| ID | Criteria | Verification |
|---|---|---|
| FR-110-AC-1 | The export retains a separately digest-pinned control-period definition and all three event kinds. An unapproved digest, foreign scope, duplicate row or overlapping receipt is refused. | Test |
| FR-110-AC-2 | Completed empty reads supply coverage. Missing streams or intervals, nonterminal or lagging reads, unmatched receipts, and a change of the period that an assessed release lists but the population omits, prevent completeness even when a sample passes. The omitted change is named. A reconciled receipt can fill the hole. | Test |
| FR-110-AC-3 | FR-106 assesses exact deployment and change associations and the access evaluator uses matching event-level decision evidence. Substituted event, release, scope or period evidence cannot pass. | Test |
| FR-110-AC-4 | A retained digest-checked selection binds to its population and cites assessed evidence. An absent selection, unresolved evidence or selection for another population cannot pass. | Test |
| FR-110-AC-5 | A review corroborates only when its digest-checked FR-106 result, system, period, signed tag and access facts match. Substituted, unrelated or unverified review evidence cannot corroborate. Distinct authenticated acquisitions of signed objects sharing a tag name remain distinct, and exact duplicate acquisitions for an event are refused. | Test |
| FR-110-AC-6 | Confirmed failures open one stable deficiency per exact source event even outside the sample. Multiple findings are grouped, equal native IDs in distinct streams are distinct, and insufficient evidence alone does not open a deficiency. Separate unknown and bot approval occurrences for one account retain their different classifications. | Test |
| FR-110-AC-7 | Equivalent population replays yield deterministic canonical evidence. An oversized request or export is refused without writing a partial report. | Test |
| FR-110-AC-8 | The generated file contracts accept valid request and retained payload fixtures and the CLI's actual output offline. Unknown alternatives and missing required nullable report members are refused. | Test |
| FR-110-AC-9 | One command writes the request files of the dated fictional period, the digest of its control-period definition, its closing record and its signed review to a new directory that a caller names, and refuses a directory that is not empty. The written files hold no private key. Each file, sent to `controls-period-report` with the written digest, gives the completeness and sample verdict that the control-owner session page states for it. The population digest of the population file and the ID of the open deficiency equal the ones that the page states. The files in which one person holds two roles give findings with the reason, duty and other duty that the page states, and the population row of the deployment gives the release tag and commit. | Test |
| FR-110-AC-10 | The person who reads the control-owner session page takes a sample of their own from the population file: a selection of any of its events, written in any JSON member order and bound to the reported definition and population digests, gives a report with exactly these events and the verdict that the page states. A selection made for another population is refused. The page shows the selection of the prepared sample with its population digest. | Test |
| FR-110-AC-11 | The report lists each grant that no removal names, with who granted it. A removal ends only the grant that it names. A removal that names no grant, a grant that names one, and a removal that names an event in the population which is not an earlier grant of the same access are refused. | Test |
| FR-110-AC-12 | A period without a verified review, and a period with a holder that no verified review lists, is not complete and its sample does not pass; the report names each such holder. A review of a period without access events makes that period covered. Each review row gives its date, its listed access and, when verified, its signer. A verified result whose approver is missing or is not the review owner is refused. | Test |
| FR-110-AC-13 | A sampled deployment gives the release tag and commit, its changes and the author, approver and deployer accounts of the digest-checked FR-106 request. A sampled deployment whose assessment is missing or refused gives none. | Test |
| FR-110-AC-14 | The closing record of the dated period names the deficiency that the reports open, a due date, the closer, the removal event that ends the violating grant and the retest; the deficiency ID, evidence digest, population digest and held grants agree with the reports of the files that it cites, and the report itself still states the deficiency as open. | Test |
| FR-110-AC-15 | A definition can name a site register as the source of a change or deployment stream. Its events are in the population, their collection holes, duplicates and unmatched receipts are treated as for other streams, and they can be sampled. A site event in a stream with a repository scope, a repository event in a stream with a site scope, a register or site scope other than the approved one, an empty, blank or repeated item, a site stream without a site policy and a site policy without a site stream are refused. | Test |
| FR-110-AC-16 | A site event with an authorized decision and its evidence passes. A violation with its rule and evidence is one open deficiency inside and outside the sample. An unknown decision and a missing observation are insufficient evidence, open no deficiency and do not pass. An observation for other facts, another time, another policy or a repository event, and a deployment or change assessment for a site event, are refused. | Test |
| FR-110-AC-17 | A version 2 request without site members validates against the schema and gives a report with no site member, and its report bytes are pinned. Requests and reports with site members validate against the same version 2 schemas. | Test |
| FR-110-AC-18 | The report lists each approved access stream with its source and scope and the areas in which a verified review lists a holder of one of its events. A stream without such an event is listed with no area. | Test |
| FR-110-AC-19 | The report lists each entry of a verified review that no event matches, with its area, principal, permission and decision. This includes a completed removal whose holder, evidence reference or instant matches no removal event. | Test |

## Constraints

| ID | Constraint | Type | Validation |
|---|---|---|---|
| FR-110-CON-1 | The reporter SHALL evaluate retained private data offline. The trusted caller and FR-106 retain their respective responsibilities for source authentication, signature verification and corrective-action state. | Design | Inspection |

## Dependencies

- **Upstream**: [FR-106](./FR-106-production-controls-evidence.md), the independently approved control-period definition and authenticated private acquisitions.
- **Downstream**: private period report retention and corrective-action routing.
