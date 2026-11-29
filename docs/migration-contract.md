# Contract-campaign assurance migration contract

The reviewed procedure Agents A, B, and C apply to the eight campaign
repositories once the shared interfaces are released. Answers
`agent-ix/engineering-assurance#10`.

## The repositories, and who holds them

| Agent | Repositories |
| --- | --- |
| A | `filament-contract-ir`, `filament-contract-runtime`, `filament-contract-codegen` |
| B | `filament-analyze`, `tl-syntax` |
| C | `tl-parse`, `tl-mltl`, `tl-rewrite` |

The existing allocation is preserved. A repository does not change hands as
part of this migration.

## The two rules that decide the hard cases

**No repository-local generic evidence schema.** If a schema describes an
envelope, a manifest, a collection, a run identity, or an audit — not a domain
artifact — it is generic, and Quoin owns the shape. A repository may keep a
schema that describes *its own domain output*: `tl-mltl`'s differential summary
and `filament-contract-ir`'s conformance manifest both stay.

**No universal stdout corroboration.** A verdict recovered from console text is
a verdict the producer never made. Native structured output is retained when it
exists; a console stream is retained only when it *is* the material diagnostic
artifact, and never as the thing a pass or fail is read from.

## Domain output validation is not evidence intake

They are different jobs and they stay in different places.

| Question | Owner |
| --- | --- |
| Is this a well-formed contract package / MLTL formula / temporal rewrite? | the domain repository, in its own tests |
| Did this producer run, and what did it produce? | Quoin intake |
| Was the evidence sufficient to accept the change? | a human, through ix-flow |

A migration that moves domain validation into Quoin has misread this table. A
migration that leaves intake in a repository-local script has misread it the
other way.

## Procedure

1. **Decide before touching anything.** Mark every script in the repository
   keep, delete, or replace, with a reason, before any deletion.
2. **Preserve the domain.** Runners, oracles, corpora, schemas describing
   domain output, structured result formats, and failure behaviour are not
   touched by this migration.
3. **Register static facts through Quire.** Obligations, symbols, relations,
   and locators come from `quire coverage --json`. The repository stops
   maintaining a second graph.
4. **Register dynamic results through Quoin.** Producer output reaches the
   store through an adapter — `junit`, `cargo-mutants`, `sarif`,
   `audit-script`, `cargo-audit`, `contract-conformance`,
   `differential-report`, or the normalized `entries` shape. Arbitrary stdout
   is not an adapter.
5. **Replace, do not reimplement.** Local envelope, manifest, identity,
   retention, audit, history, traceability, and anchor implementations are
   deleted and their jobs handed to the shared components. A "thin wrapper"
   around a deleted family is the family.
6. **Preserve legacy history.** Existing evidence directories are never
   rewritten, and no field the legacy record never had is synthesized for them.
7. **Simplify the Makefile to native orchestration.** A Makefile calls the
   native toolchain. It is not a trust root, not a self-attesting qualification
   boundary, and not the place a verdict is computed.
8. **Demonstrate every state.** Pass, fail, unavailable, not-computed,
   malformed, stale, and tampered each need a demonstrated case in the
   repository's own evidence. A migration that only demonstrates pass has
   demonstrated nothing about the states that matter.
9. **Delete last.** Old generic code is removed only after the shared path
   passes. Until then both exist, and
   the old one is the fallback.

## Rollback

Per step, and none of it is irreversible:

| If | Then |
| --- | --- |
| the shared path fails | stop at step 9; the old machinery is still there and still runs |
| legacy history is not readable by the shared path | do not edit the legacy record to make it read |
| a domain result has no adapter | file it against `agent-ix/quoin` with a real producer and a real sample; do not scrape stdout as a stopgap |

Legacy history is never rewritten in any of these paths.

## Migration PR review checklist

A migration PR is reviewable only if every line below has an answer in the PR
body, not in a reviewer's head.

- [ ] The script inventory is in the PR, with a decision and a reason per
      family.
- [ ] No repository-local generic evidence schema remains, and no new one is
      introduced.
- [ ] No verdict is read from stdout or stderr anywhere in the change.
- [ ] Domain runners, oracles, corpora, and result formats are unchanged, or
      the change is justified as a domain change and not a migration one.
- [ ] Every existing evidence directory is byte-identical to its pre-migration
      state.
- [ ] Pass, fail, unavailable, not-computed, malformed, stale, and tampered are
      each demonstrated.
- [ ] The shared path and the old path both pass, and the deletion commit is separate and last.
- [ ] The Makefile is native orchestration; no target computes a verdict.
- [ ] No workflow changed from manual dispatch.

## Hosted CI

Every workflow in every campaign repository stays manual-dispatch only. This
playbook dispatches nothing and changes no trigger. A migration PR that enables
automatic CI is out of scope regardless of its other merits.

## What this playbook does not claim

It makes no certification, accreditation, authorization, identity, or
non-repudiation claim, and completing it does not qualify any repository for
anything. Recorded actor labels are attribution. Qualification is use-specific and lives outside this campaign.
