---
id: SR-20261222180000
title: "Which release and approval results can a reader rely on?"
type: SpecReview
analysis: gap-analysis
scope: "21cdb1e2...2585919c, including the two service workspaces"
review_set: subset
relationships:
  - target: "ix://agent-ix/engineering-assurance"
    type: references
---

# Which release and approval results can a reader rely on?

## Summary

At `2585919c`, a report could claim completeness after losing a revocation,
a rating or evidence required by the package. A retry could present a release
decision against yesterday's inputs. The Windows inventory job also stopped
before signing could begin. The tables below separate the failures of that
revision from the checks added since then.

## Verdict

**FAIL** for the audited revision. Eight findings affect a release or approval
decision directly. The later source comparison does not certify a release.
In particular, a successful run of the revised Windows job on a hosted runner
is still outstanding.

## Findings

| ID | Severity | Summary | Refs |
| --- | --- | --- | --- |
| FND-001 | high | PowerShell treats variable names without regard to case. Assigning the scan directory to `$home` collides with a constant, so the job that supplies the signing input exits early. | FR-111-AC-3, `.github/workflows/release-attestation.yml:465` |
| FND-002 | high | A policy change could rely on an expired key when the date inside the approval fell within its old validity interval. The gate needed a separate decision about authority at the time of review. | FR-109-AC-2, `src/signer_policy_host.rs::verify_approval` |
| FND-003 | high | A writer with access to retained objects could substitute record content while leaving the original publication outcome intact. A reader could then attribute that outcome to the replacement. | FR-107-AC-3, FR-107-AC-5, `client-evidence-service/src/private_store.rs` |
| FND-004 | medium | Losing an index object could make a query for a known approval return an empty list. The query had no independent way to distinguish lost indexing from absence. | FR-107-AC-3, `client-evidence-service/src/private_store.rs::lookup_approval_statements` |
| FND-005 | medium | A root test run could finish without entering either service workspace. The matrix still discovered tests in both directories. | FR-106, FR-107, FR-110, `Makefile` |
| FND-006 | medium | The release reader rejected a change report reference, and the command inventory provided no way to create the report described by the criteria. | FR-047-AC-21, FR-049-AC-5, FR-102, FR-103, `src/main.rs` |
| FND-007 | medium | A release could identify a particular component inventory while the hosted signing step selected a newly generated document. A verifier comparing the two files had no guarantee of byte equality. | FR-047, `.github/workflows/release-attestation.yml:534` |
| FND-008 | medium | The negative cases for provider identity could fail before reaching role and test signature verification. They would still pass if a later signature refusal disappeared. | FR-111-AC-4, `src/release_provenance_host.rs` |
| FND-009 | medium | The receipt test distinguishes an absent note from an invalid one. It leaves two independent read failures unchecked at this interface, trust configuration and policy. | FR-078-AC-5, `src/receipt_host.rs:2757` |
| FND-010 | medium | Examining the statements after a private signing attempt cannot establish which services were contacted while producing them. | FR-111-AC-7, `src/release_provenance_host.rs::offline_signing_is_one_atomic_four_statement_replay_unit` |
| FND-011 | medium | The workflow assertions could miss both an edit to the inventory before signing and accidental inclusion of the snapshot payload in a statement. | FR-066-AC-3, FR-066-AC-6, `tests/release_attestation_workflow.rs` |
| FND-012 | low | Tests inspect the inputs and script interpolation of the agent step. Neither assertion is discoverable through the corresponding agent criteria. | FR-104-AC-1, FR-104-AC-2, `tests/agent_workflows.rs:95,112` |
| FND-013 | low | The two demonstrations need evidence from their target environments. The repository alone supplies no result for either. | FR-107-AC-7, FR-109-AC-8 |
| FND-014 | low | The token verifier cites a Windows inventory criterion. Its issuer, audience and configuration checks belong to the provider identity criterion. | FR-111-AC-3, FR-111-AC-4, `src/release_provenance.rs:119` |
| FND-015 | low | A test varies serialization order while preserving a valid signed payload. It has no criterion marker, so looking up the summary contract misses this check. | FR-068, `src/attestation_verify.rs:768` |
| FND-016 | high | Git can report a damaged tag outside its normal result stream. Reading only the returned refs could turn an approval followed by a damaged revocation into a complete trail containing only the approval. | FR-043-AC-8, FR-043-AC-20, `src/signature_verify_host.rs::list_tags` |
| FND-017 | high | The parser looked up a single optional property before validating its enclosing document. A spelling error therefore had the same effect as deliberately omitting receipt checks. | FR-043-AC-28, FR-043-AC-32, FR-075, `src/tag_receipt.rs:81` |
| FND-018 | high | The first presentation was retained for the entire run. A newly reported anomaly could be absent from the retry screen and escape the acknowledgement required to release. | FR-048-AC-3, FR-048-AC-4, FR-094-AC-6, `src/release_decision_host.rs::present` |
| FND-019 | high | A report's own completeness field could satisfy verification even if mandatory evidence was absent. A package without results could also obtain a favorable assessment of the tests. | FR-096-AC-6, FR-099-AC-6, `src/assurance_package_host.rs::verify_report` |
| FND-020 | high | An unreadable candidate rating could disappear during discovery. Keeping one accepted rating and damaging a second file made the visible results look unanimous. | FR-090-AC-1, `src/feature_risk_rating_host.rs::collect_rating_files` |
| FND-021 | medium | Fetching a release artifact by name again in the signing job could select different bytes from those examined earlier. The handoff needs an identity check at the point of use. | FR-069-AC-4, FR-066-AC-5, `.github/workflows/release-attestation.yml` |
| FND-022 | medium | Changing one statement field or a prepared digest exercises only part of the decision. More cases must vary revision and proof identity independently, reject other Git object kinds and derive a digest from the file under test. | FR-080-AC-4, FR-080-AC-6, FR-066-AC-5, `tests/proof_checkpoint_verify_cli.rs`, `src/attestation_verify.rs:931` |
| FND-023 | low | The real-tool target selected three adapters. A successful invocation said nothing about Cedar even where the local tool was available. | FR-112-AC-2 through AC-6, `Makefile:21` |
| FND-024 | low | The restriction on building files in a signing workflow does not distinguish compiling a verifier from rebuilding the artifacts whose origin it verifies. The Windows job compiles the verifier. | FR-066-AC-7, FR-111-AC-3, `.github/workflows/release-attestation.yml` |

## Coverage

Scope: diff 21cdb1e2035fd6b48b04b9acbed8f396e21bc088...2585919cef0846cb4b7b5be3e2269ecffd2ff2ee

Plan completion: not assessed

Reconciliation: `quoin matrix --repo . --json` with Quoin
`0.53.0-7-g5ed9accc1` and Quire `0.59.0`. The scope is the 43 changed
functional requirements, with related contracts cited where a changed path
depends on them. The totals below were recomputed on the audited checkout.
The matrix reported no run evidence on any row. It warned that conditional
implementations of the same symbol can share an identifier.

| Population | Criteria | Tagged | Untagged | Ignored tests only | Method without a symbol |
| --- | ---: | ---: | ---: | ---: | ---: |
| Changed requirements | 641 | 537 | 25 | 3 | 76 |
| Repository for context | 1257 | 1089 | 41 | 5 | 122 |

The 25 untagged criteria break down as follows.

- FR-102 and FR-103 each have eight untagged criteria. The associated record
  and ownership rules add FR-047-AC-21 and FR-049-AC-5.
- The attestation and signing gaps are FR-066-AC-3, FR-066-AC-6 and FR-111-AC-7.
- The agent assertions lack FR-104-AC-1 and FR-104-AC-2.
- FR-107-AC-7 and FR-109-AC-8 require demonstrations.

FR-036-AC-22, FR-098-AC-1 and FR-101-AC-7 have only ignored tests. Tool
compatibility and live authority checks remain unverified without those runs.
The critical review also skipped the live signature case FR-040-AC-15.
The matrix shows it as tagged, but its sole test at
`tests/signature_verify_gitsign.rs:1208` requires the `real-tool-tests`
feature. Counting that row as a live pass would overstate coverage.

The semantic assessment covered 595 criteria, including searches for missing
tests. Five checks stopped at text inspection (FR-106-CON-1, FR-110-CON-1,
FR-111-AC-8, FR-116-AC-6 and FR-117-AC-7). The remaining 46 were not judged:
all of FR-014, FR-017 and FR-019, the first two constraints of FR-095, and
FR-108-AC-4. Of 484 critical criteria examined separately, 394 named tests, 64 relied on
inspection alone, 24 had gaps and two were skipped. Only 63 of those 484 have a
counterexample or a description of a missing check. Reading an assertion
alone gives no execution result.

A scan of the root and service source trees found no unfinished Rust macros
or explicit work markers. No separate ownerless product behavior was confirmed
in this scope. The misplaced source marker and the untagged test are recorded
separately in FND-014 and FND-015. Discovery across workspaces and incomplete
negative tests can inflate apparent coverage even without stubs.

The original service check reported 19 passing client evidence tests. The
production controls tests were inspected only. The full suite, mutation runs,
proof bounds, fuzz replay and compatibility across versions were outside this
matrix reconciliation.

## Regression checks at a later revision

At `ab77c117dc473b996034f5e728554c4777053f27`, the following executable
checks address the high findings. These are source observations. A release
candidate still needs passing results for its own revision and environment.

| Finding | Executable assertion at the later revision |
| --- | --- |
| FND-001 | [Workflow tests](../tests/release_attestation_workflow.rs#L2148) run the PowerShell step with fixtures. The workflow now uses a dedicated directory variable. A fixture cannot confirm hosted execution. |
| FND-002 | [Signer policy](../tests/signer_policy_cli.rs#L576) expects refusal for a key outside its current window despite a plausible tag date. The test returns early on Git versions without the relevant date behavior. |
| FND-003 | [Private store](../client-evidence-service/src/private_store.rs#L2162) changes an approval's contents while retaining a publication result and checks that lookup cannot combine the two. |
| FND-016 | [Approval trail](../tests/approval_trail_cli.rs#L1695) damages a revocation. The assertion requires both refs to count and the result to be incomplete. |
| FND-017 | [Receipt policy](../tests/approval_trail_cli.rs#L1770) distinguishes an absent optional member from a malformed document. |
| FND-018 | [Release decision](../tests/release_decision_cli.rs#L1643) adds an anomaly between presentations. The release must be refused until that anomaly is explicitly accepted. |
| FND-019 | [Offline verification](../tests/offline_verify_contract.rs#L927) removes required evidence and checks the failing exit status and the names of the missing entries. |
| FND-020 | [Rating acceptance](../tests/feature_risk_rating_cli.rs#L834) distinguishes an unrelated image from an unreadable candidate rating and checks that the latter remains visible. |
