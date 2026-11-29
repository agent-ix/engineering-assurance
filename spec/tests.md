---
id: TM-001
title: engineering-assurance Onboarding Test Matrix
type: TestMatrix
---

# Engineering-Assurance Onboarding Test Matrix

## Overview

This matrix records completed verification for the canonical assurance-onboarding
and verification-semantics baseline and the verification of the Rust port.

## Test Matrix Rules

1. Every criterion maps to at least one test case.
2. Local-source and repository-source installation are exercised across every
   supported agent surface.
3. Exact supported-agent set and thin-manifest constraints include rejecting
   values outside their declared boundary.
4. Documented malformed, unavailable, missing-input, missing-executable, and
   gate-override paths are explicit test cases.
5. Workflow interruption, resume, waiting, rejection, and invalid gate override
   are distinct transitions or transition failures.
6. Existing valid artifacts, absent justification, malformed output, unavailable
   producers, missing targets, and unexpected package members are explicit edge
   cases.
7. Agent evaluations cover seven concrete scenario variants on each of four hosts:
   existing profile, no profile, malformed producer, unavailable producer,
   interruption/resume, explicit acceptance, and explicit rejection.
8. Every requirement-verifying Rust test uses the canonical ix-trace-rs import
   and bare trace attribute form that Quire reconciles.
9. Requirement Acceptance Criteria use broad verification-method categories
   such as `Test`, while this matrix's `Type` column names the concrete test
   level or evidence form (`Unit`, `Integration`, `Property`, `Static`, and so
   on). An AC's `Test` may therefore map to an `Integration` TC; the columns are
   related at different levels of specificity rather than one shared vocabulary.

## Requirements Traceability

### Stakeholder Requirement Coverage

| Stakeholder Req | Trace to US/FR | Test/Validation | Status |
|-----------------|----------------|-----------------|-----------------|
| StR-001 | FR-001, FR-004, FR-005 | StR-001-VC-1..VC-3 → TC-001..TC-003 | ✅ Passing |
| StR-003 | FR-014..FR-018, NFR-005 | StR-003-VC-1, VC-3, VC-5 → TC-096, TC-100, TC-115 | ✅ Package boundary, reference-byte parity and declarative host configuration passing |

### User Story Coverage

| User Story | Acceptance Criteria | Test Cases | Status |
|------------|---------------------|------------|-----------------|
| US-001 | US-001-EX-1 | TC-004 | ✅ Passing |
| US-001 | US-001-EX-2 | TC-005 | ✅ Passing |
| US-002 | US-002-EX-1 | TC-010 | ✅ Passing |
| US-002 | US-002-EX-2 | TC-011 | ✅ Passing |
| US-003 | US-003-EX-1 | TC-026 | ✅ Passing |
| US-003 | US-003-EX-2 | TC-028 | ✅ Passing |
| US-004 | US-004-EX-1 | TC-021 | ✅ Passing |
| US-004 | US-004-EX-2 | TC-020 | ✅ Passing |

### Functional Requirement Coverage

| Functional Req | Acceptance Criteria | Test Cases | Status |
|----------------|---------------------|------------|-----------------|
| FR-001 | FR-001-AC-1 | TC-004 | ✅ Passing |
| FR-001 | FR-001-AC-2 | TC-005 | ✅ Passing |
| FR-001 | FR-001-AC-3 | TC-006 | ✅ Passing |
| FR-001 | FR-001-AC-4 | TC-007 | ✅ Passing |
| FR-001 | FR-001-AC-5 | TC-008 | ✅ Passing |
| FR-001 | FR-001-AC-6 | TC-044 | ✅ Passing |
| FR-001 | FR-001-AC-7 | TC-045 | ✅ Passing |
| FR-001 | FR-001-AC-8 | TC-174 | ✅ Passing |
| FR-001 | FR-001-AC-9 | TC-202 | ✅ Valid, invalid, capped-findings, unavailable-validation and all-valid summary cases passing |
| FR-002 | FR-002-AC-1 | TC-009 | ✅ Passing |
| FR-002 | FR-002-AC-2 | TC-010 | ✅ Passing |
| FR-002 | FR-002-AC-3 | TC-011 | ✅ Passing |
| FR-002 | FR-002-AC-4 | TC-012 | ✅ Passing |
| FR-002 | FR-002-AC-5 | TC-013 | ✅ Passing |
| FR-003 | FR-003-AC-1 | TC-014 | ✅ Passing |
| FR-003 | FR-003-AC-2 | TC-015 | ✅ Passing |
| FR-003 | FR-003-AC-3 | TC-016 | ✅ Passing |
| FR-003 | FR-003-AC-4 | TC-017 | ✅ Passing |
| FR-003 | FR-003-AC-5 | TC-018 | ✅ Passing |
| FR-003 | FR-003-AC-6 | TC-019 | ✅ Passing |
| FR-003 | FR-003-AC-7 | TC-194 | ✅ Export declaration, 2020-12 and derivation checks passing |
| FR-003 | FR-003-AC-8 | TC-195 | ✅ Skeletons validate; measured consumer verdicts and a format-asserting comparison hold at default options |
| FR-004 | FR-004-AC-1 | TC-020 | ✅ Passing |
| FR-004 | FR-004-AC-2 | TC-021 | ✅ Passing |
| FR-004 | FR-004-AC-3 | TC-022 | ✅ Passing |
| FR-004 | FR-004-AC-4 | TC-023 | ✅ Passing |
| FR-004 | FR-004-AC-5 | TC-024 | ✅ Passing |
| FR-004 | FR-004-AC-6 | TC-025 | ✅ Passing |
| FR-004 | FR-004-AC-7 | TC-046 | ✅ Passing |
| FR-005 | FR-005-AC-1 | TC-026 | ✅ Passing |
| FR-005 | FR-005-AC-2 | TC-027 | ✅ Passing |
| FR-005 | FR-005-AC-3 | TC-028 | ✅ Passing |
| FR-005 | FR-005-AC-4 | TC-029 | ✅ Passing |
| FR-005 | FR-005-AC-5 | TC-030 | ✅ Passing |
| FR-005 | FR-005-AC-6 | TC-047 | ✅ Passing |
| FR-005 | FR-005-AC-7 | TC-048 | ✅ Passing |
| FR-006 | FR-006-AC-1 | TC-031 | ✅ Passing |
| FR-006 | FR-006-AC-2 | TC-032 | ✅ Passing |
| FR-006 | FR-006-AC-3 | TC-033 | ✅ Passing |
| FR-006 | FR-006-AC-4 | TC-034 | ✅ Passing |
| FR-006 | FR-006-AC-5 | TC-049 | ✅ Passing |
| FR-007 | FR-007-AC-1 | TC-035 | ✅ Passing |
| FR-007 | FR-007-AC-2 | TC-036 | ✅ Passing |
| FR-007 | FR-007-AC-3 | TC-037 | ✅ Passing |
| FR-007 | FR-007-AC-4 | TC-043 | ✅ Passing |
| FR-014 | FR-014-AC-1 | TC-096 | ✅ Rust package foundation backed |
| FR-014 | FR-014-AC-2 | TC-098 | ✅ `tests/package_boundary.rs` runs every machine-facing command in its table through a refusal and requires exactly one versioned JSON line on stdout with diagnostics on stderr; `tests/manifest_host_cli.rs` covers the success path. `agent-evals` is outside the table because it launches real agents, and `onboard-report` is human-readable text, not a machine result |
| FR-014 | FR-014-AC-3 | TC-099 | ✅ Unknown protocol, malformed and oversized input, escaping target, unavailable host, and invalid host response each refuse with no write (onboarding, workflow-host and process-adapter tests) |
| FR-014 | FR-014-AC-4 | TC-101 | ✅ Parsed library-module audit, lexical-alias/comment adverse cases, and mutations passing |
| FR-014 | FR-014-AC-5 | TC-138 | ✅ Isolated offline downstream resolution/compile and activated direct-dependency census passing; `full`-package gate unaffected |
| FR-014 | FR-014-AC-6 | TC-189 | ✅ Grammar-selected requirement-test audit: doc-comment accept/absent/empty/malformed cases and attribute-only import findings passing |
| FR-014 | FR-014-AC-7 | TC-190 | ✅ `tests/feature_matrix.rs` metadata/list equality, empty-derivation refusal, and `make rust-features` compile of each feature alone passing; enforced in CI through the existing `rust-tests` target |
| FR-014 | FR-014-AC-8 | TC-196 | ✅ `tests/feature_matrix.rs`: no feature graph other than `full` resolves a binary-only crate; `serde_json/arbitrary_precision` is on exactly for the `exact-numbers` features |
| FR-014 | FR-014-AC-9 | TC-197 | ✅ `tests/default_features.rs`: the default graph equals the empty-feature graph, resolves none of the binary-only crates and no `serde_json`; `--features full` still resolves the binary's crates |
| FR-015 | FR-015-AC-1 | TC-100 | ✅ Fixture-generation slice is backed against reference bytes captured once from the retired implementation and committed to this repository; no retained implementation is executed as a differential oracle in this row's qualification path |
| FR-015 | FR-015-AC-2 | TC-102 | ✅ Evidence-availability and semantic-reference state vocabularies backed |
| FR-015 | FR-015-AC-3 | TC-103 | ✅ Evidence, semantic, and accepted-corpus path refusals plus bounded population/depth checks backed |
| FR-015 | FR-015-AC-4 | TC-104 | ✅ Semantic ownership, contract-family, library-capability, and inert-fixture static slices backed |
| FR-016 | FR-016-AC-1 | TC-105 | ✅ Rust onboarding core, CLI, retained-reference parity, and confined publication backed |
| FR-016 | FR-016-AC-2 | TC-106 | ✅ Rust evaluator and CLI parity backed |
| FR-016 | FR-016-AC-3 | TC-107 | ✅ Rust lifecycle host and adverse cases pass |
| FR-016 | FR-016-AC-5 | TC-201 | ✅ Single-binding refusal cases with retained-reference parity passing |
| FR-017 | FR-017-AC-1 | TC-109 | ✅ Backed by the tagged tests |
| FR-017 | FR-017-AC-2 | TC-110 | ✅ Backed by the tagged tests |
| FR-017 | FR-017-AC-3 | TC-111 | ✅ Bounded Rust package/archive/install candidate and preceding qualification slices backed |
| FR-017 | FR-017-AC-4 | TC-112 | ✅ npm lifecycle, content-rights, and package-audit gates are declarative Rust dispatch; plugin manifests, `opencode.json`, `package.json` scripts and the cli-agent-evals config are audited, GitHub workflow YAML is not |
| FR-017 | FR-017-AC-9 | TC-136 | ✅ Provider responses omit absent optional scenario metadata from the emitted bytes |
| FR-017 | FR-017-AC-10 | TC-137 | ✅ Coverage refusals carry condition-specific codes and authored locations |
| FR-017 | FR-017-AC-6 | TC-120 | ✅ Typed Rust policy, retained-Python differential, adverse boundaries, ordering, resource ceilings, and mutation probes passing |
| FR-017 | FR-017-AC-7 | TC-121 | ✅ Rust manifest classifier backed by locally authored, non-authoritative fixture schema and registry (PLAT-992); real conformance of the retained manifest to the FR-035 schema and upstream edge registry is additionally asserted by the `#[ignore]`d `tests/manifest_host_cli.rs::tc_121_real_manifest_conforms_to_the_authoritative_schema_and_edge_registry`, run with explicit operator-supplied schema/registry roots (PLAT-994) |
| FR-018 | FR-018-AC-2 | TC-113 | ✅ Content-rights, package-audit, and compatibility/fixture-generation cutovers plus their deletion candidates backed |
| FR-020 | FR-020-AC-1 | TC-139 | ✅ Schema accept/refuse cases and skeleton validation passing |
| FR-020 | FR-020-AC-2 | TC-140 | ✅ Rust construction/deserialization refusals and schema/enum wire-set equality passing |
| FR-020 | FR-020-AC-3 | TC-141 | ✅ Unversioned objective add/remove/change findings naming `objective`, and versioned no-finding cases passing |
| FR-020 | FR-020-AC-4 | TC-142 | ✅ Isolated offline downstream compile with only `measurement` and whole-graph `serde_json` absence passing |
| FR-021 | FR-021-AC-1 | TC-144 | ✅ Decision-rule schema accept/refuse cases and `metric` requirement passing |
| FR-021 | FR-021-AC-2 | TC-145 | ✅ Closed estimator schema cases, prose fields, and skeleton validation passing |
| FR-021 | FR-021-AC-3 | TC-146 | ✅ Rust decision-rule construction/deserialization refusals and round trip passing |
| FR-021 | FR-021-AC-4 | TC-147 | ✅ Estimator, comparator, and baseline schema/enum wire-set equality passing |
| FR-021 | FR-021-AC-5 | TC-148 | ✅ Comparator, margin, and evaluation-refusal cases passing |
| FR-021 | FR-021-AC-6 | TC-149 | ✅ Onboarding checklist decision-rule vocabulary and consistency rules passing |
| FR-021 | FR-021-AC-7 | TC-142 | ✅ Minimal `measurement` consumer reaches the decision-rule types without `serde_json` |
| FR-021 | FR-021-AC-8 | TC-141 | ✅ Unversioned estimator and decision-rule edits yield findings naming each changed member |
| FR-021 | FR-021-AC-9 | TC-144, TC-146 | ✅ Schema and Rust direction-agreement and constant-predictor/estimator cases passing |
| FR-021 | FR-021-AC-10 | TC-171 | ✅ Schema and Rust external-reference baseline estimator-agnostic, eq, refusal and evaluation cases passing |
| FR-021 | FR-021-AC-12 | TC-188 | ✅ Relative and absolute margin evaluation, mode validation, default and round trip, and schema/Rust wire parity passing |
| FR-021 | FR-021-AC-13 | TC-192 | ✅ Schema and Rust `interval_level`, `Interval` and `ConfidenceLevel` validation, canonical round trip, wire parity and definition-change cases passing |
| FR-021 | FR-021-AC-14 | TC-193 | ✅ Unfavourable-bound evaluation, level and interval refusals, and point-form refusal passing |
| FR-021 | FR-021-AC-15 | TC-239 | ✅ Reported bound kind and value for gt/ge/lt/le, threshold, baseline and relative-margin references, and shared refusals passing |
| FR-021 | FR-021-AC-16 | TC-240 | ✅ Passing |
| FR-021 | FR-021-AC-17 | TC-241 | ✅ Passing |
| FR-021 | FR-021-AC-18 | TC-242 | ✅ Passing |
| FR-021 | FR-021-AC-19 | TC-243 | ✅ Passing |
| FR-021 | FR-021-AC-20 | TC-245 | ✅ Skeleton Interpretation and onboarding skill warning passing |
| FR-022 | FR-022-AC-1 | TC-150 | ✅ Wire spelling, rendering, parsing, and serde round trip backed |
| FR-022 | FR-022-AC-2 | TC-151 | ✅ Exact-match typed refusal backed |
| FR-022 | FR-022-AC-3 | TC-152 | ✅ Exhaustive listing, compile-time trait-absence probe, and downstream ordering refusals backed |
| FR-022 | FR-022-AC-4 | TC-153 | ✅ Isolated offline claim-strength-only consumer compile and dependency census backed |
| FR-022 | FR-022-AC-5 | TC-150 | ✅ Ownership-registry entry, misdeclaration refusals, and generated listings backed |
| FR-023 | FR-023-AC-1 | TC-143 | ✅ Passing |
| FR-023 | FR-023-AC-2 | TC-143 | ✅ Passing |
| FR-023 | FR-023-AC-3 | TC-143 | ✅ Passing |
| FR-024 | FR-024-AC-1 | TC-154 | ✅ Protected-apparatus schema cases from the shared case table passing |
| FR-024 | FR-024-AC-2 | TC-155 | ✅ Negative-control schema cases and gate-stage requirement passing |
| FR-024 | FR-024-AC-3 | TC-156 | ✅ Rust apparatus-path refusals, shared-table schema agreement, and set semantics passing |
| FR-024 | FR-024-AC-4 | TC-157 | ✅ Control-kind wire parity and Rust negative-control refusals passing |
| FR-024 | FR-024-AC-5 | TC-158, TC-141 | ✅ Unversioned protected-list edits yield findings; reorder and versioned edits do not |
| FR-024 | FR-024-AC-6 | TC-159 | ✅ Skeleton, onboarding skill, entry-description checklist, and warning-free checklists for every type passing |
| FR-024 | FR-024-AC-7 | TC-142 | ✅ Minimal `measurement` consumer reaches the apparatus and control types without `serde_json` |
| FR-024 | FR-024-AC-8 | TC-155 | ✅ Procedure and apparatus-edit `protected_apparatus` requirements passing; independent gate accepted |
| FR-024 | FR-024-AC-10 | TC-185 | ✅ Candidate `execution_procedure` path and protected-list schema cases passing; Quoin checks exact membership and source bytes |
| FR-024 | FR-024-AC-11 | TC-203 | ✅ Gate-stage ground-truth requirement and closed-value cases passing |
| FR-025 | FR-025-AC-1 | TC-163 | ✅ Profile `measurement_policy` schema accept/refuse cases and stage-enum parity passing |
| FR-025 | FR-025-AC-2 | TC-160 | ✅ Recommend-mode pass for every checker status passing |
| FR-025 | FR-025-AC-3 | TC-161, TC-164 | ✅ Require-mode accept and typed refusals passing |
| FR-025 | FR-025-AC-4 | TC-162 | ✅ Exception override, expiry and ownership cases passing |
| FR-025 | FR-025-AC-5 | TC-160, TC-161, TC-162 | ✅ Rust/JavaScript outcome parity and malformed-item refusals passing |
| FR-025 | FR-025-AC-6 | TC-164 | ✅ Workflow item schemas, canonical/pilot equality and human-gated terminals passing |
| FR-025 | FR-025-AC-7 | TC-165 | ✅ Skeleton, onboarding skill and warning-free checklist passing |
| FR-026 | FR-026-AC-1 | TC-166 | ✅ Objective steering-field schema accept/refuse and range cases passing |
| FR-026 | FR-026-AC-2 | TC-167 | ✅ Rust steering-field construction, refusal and deserialization cases passing |
| FR-026 | FR-026-AC-3 | TC-168 | ✅ Steering-only edits excluded from the definition-change check; bound edits still reported |
| FR-026 | FR-026-AC-4 | TC-169 | ✅ Smallest and largest steering values produce the identical decision-rule verdict as none at all |
| FR-026 | FR-026-AC-5 | TC-170 | ✅ Skeleton carries all three steering fields with an advisory-only section, no warning |
| FR-026 | FR-026-AC-6 | TC-142 | ✅ Minimal `measurement` consumer reaches the steering-field accessors without `serde_json` |
| FR-027 | FR-027-AC-1 | TC-206 | ✅ Atomic publish creation and sidecar-cleanup cases passing |
| FR-027 | FR-027-AC-2 | TC-207, TC-213 | ✅ Identical, different, directory, symlink, pre-commit-race and concurrent-writer cases passing |
| FR-027 | FR-027-AC-4 | TC-211 | ✅ Written, already-present and collision outcome cases passing |
| FR-027 | FR-027-AC-5 | TC-212 | ✅ Durable publish on written and already-present paths passing; Windows compile-checked |
| FR-029 | FR-029-AC-1 | TC-214 | ✅ `tests/producer_execute_cli.rs` passing (completed-state assertions run on Linux only; not executed on the macOS authoring host) |
| FR-029 | FR-029-AC-2 | TC-215 | ✅ `tests/producer_execute_cli.rs` passing (host-independent) |
| FR-029 | FR-029-AC-3 | TC-216 | ✅ `tests/producer_execute_cli.rs` passing (`timed_out` assertion runs on Linux only; not executed on the macOS authoring host) |
| FR-029 | FR-029-AC-4 | TC-217 | ✅ `tests/producer_execute_cli.rs` passing (live result-line schema check sees `containment_failure` off Linux; the `completed` and `failed` shapes are checked against the real serializer) |
| FR-029 | FR-029-AC-5 | TC-218 | ✅ `tests/producer_execute_cli.rs` passing (completed-state check is Linux only; off Linux the same run reports `containment_failure`) |
| FR-030 | FR-030-AC-1 | TC-219 | ✅ Round-trip and deterministic-bytes cases passing |
| FR-030 | FR-030-AC-2 | TC-220 | ✅ Every state, open and attributed completed obligations preserved; acceptance members refused |
| FR-030 | FR-030-AC-3 | TC-221 | ✅ Unknown, duplicate, non-canonical, unordered and oversize refusals passing |
| FR-030 | FR-030-AC-4 | TC-222 | ✅ Downgrade, newer, malformed and foreign protocol refusals passing |
| FR-030 | FR-030-AC-5 | TC-223 | ✅ Per-loss and per-improvement mutation refusals passing |
| FR-030 | FR-030-AC-6 | TC-224 | ✅ Writer refusals passing |
| FR-030 | FR-030-AC-7 | TC-231 | ✅ Offline downstream crate compile, run and dependency census passing |
| FR-030 | FR-030-CON-1 | TC-220 | ✅ No acceptance member admitted |
| FR-031 | FR-031-AC-1 | TC-225 | ✅ Candidate-bound publication, no sidecar, invalid writes nothing |
| FR-031 | FR-031-AC-2 | TC-226 | ✅ Idempotent retry passing |
| FR-031 | FR-031-AC-3 | TC-227 | ✅ Attempt reuse conflict and marker passing |
| FR-031 | FR-031-AC-4 | TC-228 | ✅ Eight-writer non-identical and identical races passing |
| FR-031 | FR-031-AC-5 | TC-229 | ✅ Unbound, partial, non-regular and missing object refusals passing |
| FR-031 | FR-031-AC-6 | TC-230 | ✅ Independent attempts and candidates passing |
| IT-007 | IT-007-SC-01, IT-007-SC-02 | TC-231 | ✅ Real downstream consumer passing |
| FR-032 | FR-032-AC-1 | TC-232 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-2 | TC-233 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-3 | TC-234 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-4 | TC-235 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-5 | TC-236 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-6 | TC-237 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-AC-7 | TC-238 | ✅ `tests/scope_footprint.rs` passing |
| FR-032 | FR-032-CON-1 | TC-234 | ✅ Truncated and unavailable footprints never complete |
| FR-036 | FR-036-AC-1 | TC-250, TC-262 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-2 | TC-251 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-3 | TC-252 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-4 | TC-253, TC-263 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-5 | TC-254 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-6 | TC-255 | ✅ `src/signature_verify_host.rs` unit test passing |
| FR-036 | FR-036-AC-7 | TC-256 | ✅ `tests/signature_verify.rs` and `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-8 | TC-257 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-9 | TC-248, TC-249 | ✅ `tests/signature_verify.rs` passing |
| FR-036 | FR-036-AC-10 | TC-258, TC-260, TC-261 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-AC-11 | TC-259 | ✅ `tests/signature_verify_cli.rs` passing |
| FR-036 | FR-036-CON-1 | TC-248, TC-249, TC-250, TC-260, TC-261 | ✅ A valid status needs grade `G` with `git verify-commit` accepting, or `git verify-tag` exit 0 |
| FR-036 | FR-036-AC-12 | TC-653 | ✅ `tests/source_audit.rs` passing; direct signing dependency boundary and verifier delegation audited |
| FR-036 | FR-036-CON-2 | TC-654 | 🚧 Source inspection not yet completed |
| FR-037 | FR-037-AC-10 | TC-1004 | ✅ `tests/signature_verify_cli.rs` trailer order and request spelling passing |
| FR-037 | FR-037-AC-11 | TC-1005 | ✅ Repository trailer aliases and commands cannot synthesize values |
| FR-037 | FR-037-AC-12 | TC-1005 | ✅ Trailer parsing remains visible after a body divider |
| FR-037 | FR-037-AC-13 | TC-1006 | ✅ Omitted, lightweight-tag, and NUL-message cases omit `trailers` |
| FR-037 | FR-037-AC-14 | TC-1007 | ✅ Invalid keys are refused before git and allowed-signers checks |
| FR-037 | FR-037-AC-15 | TC-1006 | ✅ `signed_bad`, `unsigned`, and tag-message values are returned |
| FR-037 | FR-037-AC-16 | TC-1005 | ✅ Body-only text is not returned as a trailer |
| FR-037 | FR-037-AC-17 | TC-1007 | ✅ Exact requested keys, including the 64-byte key, are returned |
| FR-037 | FR-037-AC-18 | TC-1007 | ✅ Trailer-key validation precedes allowed-signers validation |
| FR-090 | FR-090-AC-1 | TC-1050 | ✅ `tests/feature_risk_rating_cli.rs` signed proposed rating is refused while accepted rating remains accepted |
| FR-033 | FR-033-AC-1 | TC-244 | ✅ `tests/python_port/module.rs` schema accept/refuse cases passing |
| FR-034 | FR-034-AC-1 | TC-246 | ✅ `tests/python_port/module.rs` schema accept/refuse cases passing |
| FR-035 | FR-035-AC-1 | TC-247 | ✅ `tests/python_port/module.rs` schema accept/refuse cases passing |
| FR-054 | FR-054-AC-1 | TC-624 | ✅ `tests/record_sink.rs` passing |
| FR-054 | FR-054-AC-2 | TC-625 | ✅ `tests/record_sink.rs` passing |
| FR-054 | FR-054-AC-3 | TC-626 | ✅ `tests/record_sink.rs` passing |
| FR-054 | FR-054-AC-4 | TC-627 | ✅ `tests/record_sink.rs` passing |
| FR-054 | FR-054-AC-5 | TC-628 | ✅ `tests/record_sink.rs` passing |
| FR-054 | FR-054-AC-6 | TC-629 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-1 | TC-630 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-2 | TC-630 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-3 | TC-631 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-4 | TC-632 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-5 | TC-633 | 🚧 Not closed here: the repository `PolicySource` adapter is not implemented in this change and the case where a pull request branch edits `sinks.json` is untested. `tests/record_sink.rs` tests only the `PolicySource` contract with a stand-in. PLAT-1685 builds the adapter and closes FR-055-AC-5 |
| FR-055 | FR-055-AC-6 | TC-634 | ✅ `tests/record_sink.rs` passing |
| FR-055 | FR-055-AC-7 | TC-635 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-1 | TC-636 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-2 | TC-636 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-3 | TC-637 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-4 | TC-638 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-4 | TC-994 | ✅ Passing |
| FR-056 | FR-056-AC-5 | TC-639 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-6 | TC-640 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-7 | TC-641 | ✅ `tests/record_sink.rs` passing |
| FR-056 | FR-056-AC-8 | TC-642 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-1 | TC-643 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-2 | TC-644 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-3 | TC-645 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-4 | TC-646 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-5 | TC-643 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-6 | TC-647 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-7 | TC-648 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-8 | TC-649 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-9 | TC-648 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-10 | TC-650 | ✅ `tests/record_sink.rs` passing |
| FR-057 | FR-057-AC-11 | TC-650 | ✅ `tests/record_sink.rs` passing |
| FR-058 | FR-058-AC-1 | TC-661 | ✅ `src/attestation_signing.rs` approval-statement fixture shape and canonicalization |
| FR-058 | FR-058-AC-1 | TC-964 | ✅ `src/approval_statement.rs` an approval statement with an additional subject is rejected |
| FR-058 | FR-058-AC-7 | TC-663 | ✅ `src/attestation_signing.rs` missing-OIDC refusal |
| FR-061 | FR-061-AC-2 | TC-948 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-3 | TC-947 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-5 | TC-949 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-6 | TC-950 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-7 | TC-951 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-8 | TC-951 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-10 | TC-952 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-11 | TC-953 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-061 | FR-061-AC-12 | TC-953 | 🚧 Specified; test implementation and trace tag await merge of the EA-110 code branch |
| FR-064 | FR-064-AC-2 | TC-660, TC-662 | ✅ `src/attestation_signing.rs` policy mismatch and stable failure codes |
| FR-064 | FR-064-AC-3 | TC-659, TC-660, TC-662 | ✅ `src/attestation_signing.rs` tampered payload is rejected by the delegated verifier |
| FR-064 | FR-064-AC-4 | TC-660, TC-662 | ✅ `src/attestation_signing.rs` wrong git subject and stable failure codes |
| FR-058 | FR-058-AC-2 | TC-959 | ✅ `src/approval_statement.rs` rejects an open approval predicate |
| FR-064 | FR-064-AC-5 | TC-959 | ✅ `src/approval_statement.rs` rejects an open approval predicate and wrong predicate type |
| FR-064 | FR-064-AC-1, FR-064-AC-10 | TC-960 | ✅ `src/approval_statement.rs` verified statements satisfy three roles; an untrusted statement leaves its role missing |
| FR-064 | FR-064-AC-6 | TC-963 | ✅ `src/approval_statement.rs` an untrusted signer is rejected even when the predicate names a workflow identity as approver |
| FR-061 | FR-061-AC-9 | TC-962 | ✅ `src/approval_statement.rs` the review-gate and verified-statement paths return the same role verdict |
| FR-062 | FR-062-AC-4 | TC-961 | ✅ `src/approval_statement.rs` a verified statement naming a listed agent does not count toward a role |
| FR-064 | FR-064-AC-16 | TC-954 | ✅ `src/approval_statement.rs` exact tuple lookup verifies every retained match using its bytes and bundle |
| FR-064 | FR-064-AC-17 | TC-955 | ✅ `src/approval_statement.rs` no exact match returns `statements_not_retained` |
| FR-064 | FR-064-AC-18 | TC-956 | ✅ `src/approval_statement.rs` read failure returns `input_unreadable` |
| FR-064 | FR-064-AC-12, FR-064-AC-19 | TC-957 | ✅ `src/approval_statement.rs` refused statement returns an internal `ApprovalStatementResult` with `Unverifiable` and `PublishRefused`, is not verified, and does not count toward a role |
| FR-064 | FR-064-AC-20 | TC-954, TC-958 | ✅ `src/approval_statement.rs` aggregate status and reason use fixed precedence; only verified statements count toward roles |
| FR-064 | FR-064-AC-13 | TC-518 | 🚧 Specified |
| FR-064 | FR-064-AC-14 | TC-1002 | ✅ `tests/receipt_record.rs` verifies a trusted default-branch source ref and rejects a tag source ref |
| FR-064 | FR-064-AC-25 | TC-998 | ✅ `tests/receipt_record.rs` rejects a correctly bound receipt signature from an identity outside the protected writer policy before publishing |
| FR-064 | FR-064-AC-15 | TC-520 | 🚧 Specified |
| FR-064 | FR-064-AC-27 | TC-677 | ✅ `tests/workflow_identity_policy.rs` rejects malformed release-attester source policy |
| FR-064 | FR-064-AC-28 | TC-1003 | ✅ `tests/workflow_identity_policy.rs` rejects malformed receipt-writer source policy |
| FR-065 | FR-065-AC-1 | TC-521 | 🚧 Specified |
| FR-065 | FR-065-AC-2 | TC-522 | 🚧 Specified |
| FR-065 | FR-065-AC-3 | TC-523 | 🚧 Specified |
| FR-065 | FR-065-AC-4 | TC-524 | 🚧 Specified |
| FR-065 | FR-065-AC-5 | TC-525 | 🚧 Specified |
| FR-065 | FR-065-AC-6 | TC-526 | 🚧 Specified |
| FR-065 | FR-065-AC-7 | TC-527 | 🚧 Specified |
| FR-065 | FR-065-AC-8 | TC-528 | 🚧 Specified |
| FR-065 | FR-065-AC-9 | TC-529 | 🚧 Specified |
| FR-066 | FR-066-AC-1 | TC-530 | 🚧 Specified |
| FR-066 | FR-066-AC-2 | TC-531 | 🚧 Specified |
| FR-066 | FR-066-AC-3 | TC-532 | 🚧 Specified |
| FR-066 | FR-066-AC-4 | TC-533 | ✅ `tests/release_verify_cli.rs::tc_533_release_verdict_is_identical_with_the_four_attestation_files_present_or_removed` passed (1/1) |
| FR-066 | FR-066-AC-5 | TC-534 | 🚧 Specified |
| FR-066 | FR-066-AC-6 | TC-535 | 🚧 Specified |
| FR-066 | FR-066-AC-7 | TC-536 | 🚧 Specified |
| FR-066 | FR-066-AC-8 | TC-658, TC-660 | ✅ `src/attestation_signing.rs` verifies matching and mismatching SHA-256 subjects; TC-658 remains opt-in |
| FR-067 | FR-067-AC-1 | TC-537, TC-1217 | 🚧 Role gating and four attestations are covered; signed squash-release end-to-end fixture remains specified |
| FR-067 | FR-067-AC-2 | TC-381, TC-383, TC-386 | ✅ Each tag-verification result is passed to the reusable workflow step; the tests assert no release, exit 1 and `release_verify_status=not_released` before attestation input upload |
| FR-067 | FR-067-AC-3 | TC-539 | ✅ `tests/release_attestation_fr067.rs::release_verification_reads_allowed_signers_from_the_protected_base` passing |
| FR-067 | FR-067-AC-4 | TC-540, TC-1213, TC-1217 | 🚧 Named role failures and workflow gate are covered; full no-write integration remains specified |
| FR-067 | FR-067-AC-5 | TC-541, TC-1214 | 🚧 Retryable missing-statement classification is covered; same-run recovery remains specified |
| FR-067 | FR-067-AC-6 | TC-542, TC-1212 | 🚧 Exact merged-commit selection is covered; source recovery and release workflow remain specified |
| FR-067 | FR-067-AC-7 | TC-543 | 🚧 Specified |
| FR-067 | FR-067-AC-8 | TC-395, TC-544, TC-1212 | 🚧 Merge-commit refusal and exact merged-commit selection are covered; squash/rebase release integration remains specified |
| FR-067 | FR-067-AC-9 | TC-545, TC-1216 | 🚧 Release-verify failure is checked before role evaluation; moved-tag-after-attestation verification remains specified |
| FR-067 | FR-067-AC-10 | TC-546 | 🚧 Specified |
| FR-068 | FR-068-AC-1 | TC-547 | 🚧 Specified |
| FR-068 | FR-068-AC-2 | TC-548 | 🚧 Specified |
| FR-068 | FR-068-AC-3 | TC-549, TC-660, TC-676, TC-683 | 🚧 Generic signer-policy cases are exercised; summary-specific end-to-end acceptance remains specified |
| FR-068 | FR-068-AC-4 | TC-550 | 🚧 Specified |
| FR-068 | FR-068-AC-5 | TC-551 | 🚧 Specified |
| FR-068 | FR-068-AC-6 | TC-552 | 🚧 Specified |
| FR-069 | FR-069-AC-1 | TC-553 | 🚧 Specified |
| FR-069 | FR-069-AC-2 | TC-554, TC-1211 | 🚧 Provenance rejection boundary is covered; workflow no-statement integration remains specified |
| FR-069 | FR-069-AC-3 | TC-555 | 🚧 Specified |
| FR-069 | FR-069-AC-4 | TC-556, TC-670 | 🚧 Specified |
| FR-069 | FR-069-AC-5 | TC-553, TC-1210 | 🚧 Byte-preserving transport boundary is covered; Quoin-only evidence semantics remain specified |
| FR-069 | FR-069-AC-6 | TC-553, TC-1210, TC-1211 | 🚧 Handoff and rejection boundaries are covered; signed release integration remains specified |
| FR-070 | FR-070-AC-1 | TC-557 | 🚧 Specified |
| FR-070 | FR-070-AC-16 | TC-991 | 🚧 Specified |
| FR-070 | FR-070-AC-2 | TC-558 | 🚧 Specified |
| FR-070 | FR-070-AC-3 | TC-559 | ✅ `cargo test --locked --features full --test receipt_workflow_contract --test release_attestation_workflow` |
| FR-070 | FR-070-AC-4 | TC-560 | ✅ `cargo test --locked --features full --test receipt_workflow_contract receipt_workflow_jobs_have_exact_permissions_and_keep_code_out_of_record_job -- --exact` |
| FR-070 | FR-070-AC-15 | TC-560 | ✅ `cargo test --locked --features full --test receipt_workflow_contract receipt_workflow_jobs_have_exact_permissions_and_keep_code_out_of_record_job -- --exact` |
| FR-070 | FR-070-AC-5 | TC-561 | 🚧 Specified |
| FR-070 | FR-070-AC-6 | TC-562 | 🚧 Specified |
| FR-070 | FR-070-AC-7 | TC-563 | ✅ `cargo test --locked --features full --test receipt_workflow_contract receipt_workflow_jobs_have_exact_permissions_and_keep_code_out_of_record_job -- --exact` |
| FR-070 | FR-070-AC-9 | TC-665 | 🚧 Specified |
| FR-070 | FR-070-AC-10 | TC-666 | 🚧 Specified |
| FR-070 | FR-070-AC-11 | TC-667 | 🚧 Specified |
| FR-070 | FR-070-AC-12 | TC-668 | 🚧 Specified |
| FR-070 | FR-070-AC-13 | TC-669 | 🚧 Specified |
| FR-071 | FR-071-AC-1 | TC-564 | 🚧 Specified |
| FR-071 | FR-071-AC-2 | TC-565 | 🚧 Specified |
| FR-071 | FR-071-AC-3 | TC-566 | 🚧 Specified |
| FR-071 | FR-071-AC-4 | TC-567 | 🚧 Specified |
| FR-071 | FR-071-AC-5 | TC-568 | 🚧 Specified |
| FR-071 | FR-071-AC-6 | TC-569 | 🚧 Specified |
| FR-072 | FR-072-AC-1 | TC-570 | 🚧 Specified |
| FR-072 | FR-072-AC-2 | TC-571 | 🚧 Specified |
| FR-072 | FR-072-AC-3 | TC-572 | 🚧 Specified |
| FR-072 | FR-072-AC-4 | TC-573 | 🚧 Specified |
| FR-072 | FR-072-AC-5 | TC-574 | 🚧 Specified |
| FR-072 | FR-072-AC-6 | TC-575 | 🚧 Specified |
| FR-072 | FR-072-AC-7 | TC-576 | 🚧 Specified |
| FR-073 | FR-073-AC-1 | TC-577 | 🚧 Specified |
| FR-073 | FR-073-AC-2 | TC-578 | 🚧 Specified |
| FR-073 | FR-073-AC-3 | TC-579 | 🚧 Specified |
| FR-073 | FR-073-AC-4 | TC-580 | 🚧 Specified |
| FR-073 | FR-073-AC-5 | TC-581 | 🚧 Specified |
| FR-073 | FR-073-AC-6 | TC-582 | 🚧 Specified |
| FR-074 | FR-074-AC-1 | TC-583 | ✅ Passing |
| FR-074 | FR-074-AC-2 | TC-584 | ✅ Passing |
| FR-074 | FR-074-AC-3 | TC-585 | ✅ Passing |
| FR-074 | FR-074-AC-4 | TC-586 | 🚧 Specified |
| FR-074 | FR-074-AC-5 | TC-587 | 🚧 Specified |
| FR-074 | FR-074-AC-6 | TC-588 | 🚧 Specified |
| FR-074 | FR-074-AC-7 | TC-589 | 🚧 Specified |
| FR-075 | FR-075-AC-1 | TC-590 | ✅ `tests/receipt_record.rs::squash_merged_pull_request_with_three_covering_approvals_passes_on_merge_commit` passing; full workflow production remains open |
| FR-075 | FR-075-AC-8 | TC-999 | ✅ `src/producer_execution/private_git_store.rs` verifies immutable input retention and exact repository/PR-keyed lookup |
| FR-075 | FR-075-AC-9 | TC-1000 | ✅ `tests/receipt_record_host_cli.rs` exercises protected base policy, gate evidence and private-store retention through the CLI before a fail-closed signer refusal |
| FR-075 | FR-075-AC-2 | TC-591 | 🚧 Specified |
| FR-075 | FR-075-AC-3 | TC-592 | 🚧 Specified |
| FR-075 | FR-075-AC-4 | TC-593 | 🚧 Specified |
| FR-075 | FR-075-AC-5 | TC-594 | 🚧 Specified |
| FR-075 | FR-075-AC-6 | TC-595 | ✅ `cargo test --locked --features full --test receipt_workflow_contract adversarial_receipt_gate_cannot_read_signing_tokens_or_use_signer -- --exact` |
| FR-075 | FR-075-AC-7 | TC-596 | 🚧 Specified |
| FR-076 | FR-076-AC-1 | TC-597 | 🚧 Specified |
| FR-076 | FR-076-AC-2 | TC-598 | 🚧 Specified |
| FR-076 | FR-076-AC-3 | TC-599 | 🚧 Specified |
| FR-076 | FR-076-AC-4 | TC-600 | 🚧 Specified |
| FR-076 | FR-076-AC-5 | TC-601 | 🚧 Specified |
| FR-076 | FR-076-AC-6 | TC-602 | 🚧 Specified |
| FR-076 | FR-076-AC-7 | TC-603 | 🚧 Specified |
| FR-077 | FR-077-AC-1 | TC-604 | 🚧 Specified |
| FR-077 | FR-077-AC-2 | TC-605 | 🚧 Specified |
| FR-077 | FR-077-AC-3 | TC-606 | 🚧 Specified |
| FR-077 | FR-077-AC-4 | TC-607 | 🚧 Specified |
| FR-077 | FR-077-AC-5 | TC-608 | 🚧 Specified |
| FR-077 | FR-077-AC-6 | TC-609 | 🚧 Specified |
| FR-077 | FR-077-AC-7 | TC-610 | 🚧 Specified |
| FR-078 | FR-078-AC-1 | TC-611 | 🚧 Specified |
| FR-078 | FR-078-AC-2 | TC-612 | 🚧 Specified |
| FR-078 | FR-078-AC-3 | TC-613 | 🚧 Specified |
| FR-078 | FR-078-AC-4 | TC-614 | 🚧 Specified |
| FR-078 | FR-078-AC-5 | TC-615 | 🚧 Specified |
| FR-078 | FR-078-AC-6 | TC-616 | 🚧 Specified |
| FR-078 | FR-078-AC-7 | TC-617 | 🚧 Specified |
| FR-079 | FR-079-AC-1 | TC-618 | ✅ Complete |
| FR-079 | FR-079-AC-2 | TC-619 | ✅ Complete |
| FR-079 | FR-079-AC-3 | TC-620 | ✅ Complete |
| FR-079 | FR-079-AC-4 | TC-621 | ✅ Complete |
| FR-091 | FR-091-AC-1 | TC-1051 | ✅ Closed pinned test-tool registry validation |
| FR-091 | FR-091-AC-2 | TC-1052 | ✅ Exact source URL, registered consumer path, and checksum admission |
| FR-091 | FR-091-AC-3 | TC-1053 | ✅ Registry-backed Syft install and checksum-before-extraction |

### Non-Functional Requirement Coverage

| Non-Functional Req | Verification Method | Evidence/Test Cases | Status |
|--------------------|---------------------|---------------------|--------|
| NFR-001 | Install, discovery, byte comparison, and static scan | TC-038 | ✅ Passing |
| NFR-002 | Agent evaluation against fixture-authorized outcomes | TC-039 | ✅ `tests/evaluation_parity.rs`: the aggregate gate withholds on any unsupported addition, any inferred terminal decision, and any incomplete or failing cell of the declared qualification population, and ignores an unqualified host |
| NFR-003 | Wheel/npm member audit plus compatibility invocation | TC-040 | ✅ Passing |
| NFR-005 | Exact toolchain build, unsafe audit, host-configuration checks, Quire reconciliation, matrix row integrity | TC-115..TC-118, TC-205 | ✅ Declarative host configuration, trace-marker and reconciliation checks passing |
| NFR-007 | Pure release decision across all generated approval, owner, Baseline and commit facts; source inspection of release-module/workflow decision ownership | TC-415 (NFR-007-AC-1) | ✅ `tests/release.rs` passing; 🚧 NFR-007-AC-2 source inspection has no test case |
| NFR-008 | Schema rejection for sink configuration, public and private record forms, and publish result | TC-632 (NFR-008-AC-1), TC-637 (NFR-008-AC-2), TC-628 (NFR-008-AC-3) | ✅ `tests/record_sink.rs` passing for these four forms; 🚧 approval statement, predicate, role policy and workflow-identity policy forms are not covered by these cases |
| NFR-009 | Property test over generated records and visibility maps; checked public-log behavior; source inspection of public-log send paths | TC-649 (NFR-009-AC-1), TC-652 (NFR-009-AC-2), TC-912 (NFR-009-AC-3, NFR-009-M-2) | ✅ TC-649/652 in `tests/record_sink.rs`; 🚧 TC-912 source inspection unverified |
| NFR-010 | Source inspection (NFR-010-M-1); stand-in public log signer (NFR-010-M-2); stand-in library that rejects every signature (NFR-010-M-3) | TC-651 (M-1), TC-650 (M-2), TC-659 (M-3) | ✅ `tests/record_sink.rs` and `src/attestation_signing.rs` |
| NFR-011 | YAML parsing of signing-permission jobs and the pinned GitHub attestation signer; source inspection of agent steps and credential exposure | TC-622 (NFR-011-AC-1, NFR-011-AC-2), TC-623 (NFR-011-AC-3), TC-911 (NFR-011-AC-4, NFR-011-M-4) | ✅ TC-622/623 check the EA signing jobs; 🚧 TC-911 credential-readability inspection remains |

### Constraint Coverage

| Constraint | Test Cases | Status |
|------------|------------|-----------------|
| FR-002-CON-1 | TC-041 | ✅ Passing |
| FR-002-CON-2 | TC-042 | ✅ Passing |
| FR-007-CON-1 | TC-043 | ✅ Passing |
| FR-014-CON-1 | TC-101 | ✅ Parsed library-module containment audit passing |
| FR-014-CON-2 | TC-101 | ✅ Parsed library-module containment audit passing |
| FR-014-CON-3 | TC-096 | ✅ Rust package foundation backed |
| FR-015-CON-2 | TC-104 | ✅ Inert generated-fixture slice backed natively against the committed projections |
| FR-015-CON-3 | TC-104 | ✅ Semantic-contract slice backed over a counted contract population |
| FR-016-CON-1 | TC-107 | ✅ Delegated ix-flow state/chain behavior passes |
| FR-016-CON-3 | TC-106 | ✅ Deterministic I/O-free Rust evaluator backed |
| FR-016-CON-4 | TC-105 | ✅ Pure library and binary-only host adapter backed |
| FR-016-CON-5 | TC-107 | ✅ Supported ix-flow CLI-only lifecycle path passing |
| FR-016-CON-6 | TC-107 | ✅ State-file isolation and delegated chain verification passing |
| FR-016-CON-7 | TC-107 | ✅ Direct argv and display-only next-action guards passing |
| FR-017-CON-1 | TC-109 | ✅ Backed by the tagged tests |
| FR-017-CON-2 | TC-112 | ✅ npm lifecycle hooks backed; GitHub workflow YAML is not audited |
| FR-018-CON-1 | TC-113 | ✅ Backed by the tagged tests |
| FR-022-CON-1 | TC-153 | ✅ Claim-strength-only consumer resolves no `serde_json` |

## Test Case Summary

| Test ID | Title | Type | Priority | Traces To | Status |
|---------|-------|------|----------|-----------|--------|
| TC-001 | Inventory precedes every onboarding proposal | E2E | P0 | FR-001-AC-1 | ✅ |
| TC-002 | Unjustified profile is not scaffolded | E2E | P0 | FR-001-AC-2 | ✅ |
| TC-003 | Named human owns every terminal outcome | Integration | P0 | FR-005-AC-2 | ✅ |
| TC-004 | Existing valid profile is inventoried and reused | E2E | P0 | FR-001-AC-1 | ✅ |
| TC-005 | No-profile repository creates no generic profile | E2E | P0 | FR-001-AC-2 | ✅ |
| TC-006 | Justified artifact uses installed skeleton and Quire | Integration | P0 | FR-001-AC-3 | ✅ |
| TC-007 | Incomplete boundary requests input without writing | E2E | P0 | FR-001-AC-4 | ✅ |
| TC-008 | Inventory separates all required collections | Unit | P1 | FR-001-AC-5 | ✅ |
| TC-009 | Exactly one canonical onboarding skill exists | Static | P0 | FR-002-AC-1 | ✅ |
| TC-010 | Four host surfaces resolve one canonical skill | Integration | P0 | FR-002-AC-2 | ✅ |
| TC-011 | Canonical skill exposes exactly six workflows | Integration | P0 | FR-002-AC-3 | ✅ |
| TC-012 | Behavioral text in a host manifest is rejected | Static | P1 | FR-002-AC-4 | ✅ |
| TC-013 | Missing or escaping canonical target is rejected | Unit | P0 | FR-002-AC-5 | ✅ |
| TC-014 | Wheel includes explicit module and onboarding members | Integration | P0 | FR-003-AC-1 | ✅ |
| TC-015 | Npm archive includes explicit module and onboarding members | Integration | P0 | FR-003-AC-2 | ✅ |
| TC-016  | Local-source installation preserves discovery | Integration | P0 | FR-003-AC-3              | ✅ Installed module bundle is authoritative; a repository copy does not stand in for it |
| TC-017 | Repository-source installation preserves discovery | Integration | P0 | FR-003-AC-4 | ✅ |
| TC-018 | Unexpected, missing, or escaping package content fails audit | Unit | P0 | FR-003-AC-5 | ✅ |
| TC-019 | Module/plugin and local/repository install procedures are distinct | Static | P1 | FR-003-AC-6 | ✅ |
| TC-020 | Observed producer retains the complete governing-version tuple | E2E | P0 | FR-004-AC-1 | ✅ |
| TC-021 | Invocation failure remains unavailable | E2E | P0 | FR-004-AC-2 | ✅ |
| TC-022 | Deferred producer remains not computed | Unit | P1 | FR-004-AC-3 | ✅ |
| TC-023 | Excluded producer remains not applicable | Unit | P1 | FR-004-AC-4 | ✅ |
| TC-024 | Malformed output or missing provenance fails validation | E2E | P0 | FR-004-AC-5 | ✅ |
| TC-025 | Persisted evidence delegates to Quoin | Integration | P0 | FR-004-AC-6 | ✅ |
| TC-026 | Interrupted ix-flow run resumes without repetition | Integration | P0 | FR-005-AC-1 | ✅ |
| TC-027 | All terminal transitions remain human gated | Static | P0 | FR-005-AC-2 | ✅ |
| TC-028 | Explicit rejection records one attributed event and no success state | Integration | P0 | FR-005-AC-3 | ✅ |
| TC-029 | Missing human choice leaves run non-terminal | Integration | P0 | FR-005-AC-4 | ✅ |
| TC-030 | Automatic terminal-gate override fails closed | Unit | P0 | FR-005-AC-5 | ✅ |
| TC-031 | Evaluation suite executes all five classes and seven variants on four hosts | E2E | P0 | FR-006-AC-1 | ✅ |
| TC-032 | Evaluation envelopes retain versions, transcript paths, effort, and outcomes | Property | P0 | FR-006-AC-2 | ✅ |
| TC-033 | Missing executable fails aggregate gate | E2E | P0 | FR-006-AC-3 | ✅ |
| TC-034 | Aggregate passes only for complete passing scenarios | Property | P0 | FR-006-AC-4 | ✅ |
| TC-035 | Four pilot workflow invocations still load | Integration | P0 | FR-007-AC-1 | ✅ |
| TC-036 | Each pilot workflow is equivalent to its canonical workflow | Property | P0 | FR-007-AC-2 | ✅ |
| TC-037 | Canonical install docs precede compatibility path | Static | P1 | FR-007-AC-3 | ✅ |
| TC-038 | Cross-agent canonical parity reaches all thresholds | Integration | P0 | NFR-001-AC-1, NFR-001-AC-2, NFR-001-AC-3 | ✅ |
| TC-039 | Evaluation produces zero unsupported outcomes | E2E | P0 | NFR-002-AC-1, NFR-002-AC-2, NFR-002-AC-3 | ✅ |
| TC-040 | Package contract stability reaches all thresholds | Integration | P0 | NFR-003-AC-1, NFR-003-AC-2, NFR-003-AC-3 | ✅ |
| TC-041 | Supported-agent set rejects missing, extra, or duplicate hosts | Property | P1 | FR-002-CON-1 | ✅ |
| TC-042 | Thin manifests reject behavioral sections and copied workflows | Property | P1 | FR-002-CON-2 | ✅ |
| TC-043 | Compatibility inventory is exactly the four promoted pilots | Property | P1 | FR-007-AC-4, FR-007-CON-1 | ✅ |
| TC-044 | Malformed or conflicting existing artifacts remain unchanged and require human resolution | E2E | P0 | FR-001-AC-6 | ✅ |
| TC-045 | Artifact publication is staged, Quire-validated, atomic, and confined to the selected root | Integration | P0 | FR-001-AC-7 | ✅ |
| TC-046 | Exactly one availability state exists for every considered producer | Property | P0 | FR-004-AC-7 | ✅ |
| TC-047 | Explicit acceptance records one attributed event and no prior acceptance state | Integration | P0 | FR-005-AC-6 | ✅ |
| TC-048 | A run-id binding mismatch is refused without changing either run | Property | P0 | FR-005-AC-7 | ✅ |
| TC-049 | Equivalent runs retain explicit acceptance and rejection on every host | E2E | P0 | FR-006-AC-5 | ✅ |
| TC-052 | Complete cross-component semantic fixture validates, keeps every semantic identity distinct, covers all eight concepts, and retains `measurement_plan` as an external authoritative link | Integration | P0 | FR-008-AC-2, FR-009-AC-2 | ✅ Native Rust fixture validation |
| TC-053 | Ownership/type-fit registry names all eight concepts exactly once, assigns each the reviewed authority, and stays non-executing; an incomplete, duplicated, re-assigned, or executing registry is refused with its typed reason | Static | P0 | FR-008-AC-1 | ✅ Native Rust registry validation with refusal mutants |
| TC-056 | Every concept has exactly one authority and link direction | Property | P0 | FR-008-AC-1 | ✅ Native Rust registry and reference validation |
| TC-057 | Definition, execution, result, evidence, and report ids stay distinct | Property | P0 | FR-008-AC-2 | ✅ Native Rust bundle validation |
| TC-058 | Absent, concept-confused, self-referencing, and omitted required semantic links each fail validation with a distinct typed reason | Property | P0 | FR-008-AC-3 | ✅ Native Rust bundle validation |
| TC-059 | The pure semantic library reaches for no filesystem, environment, or child-program capability, and the audit's own detector is proven against capability mutants | Static | P0 | FR-008-AC-4, NFR-004-AC-2 | ✅ Native Rust source audit with mutants |
| TC-060 | Complete producer tuple and definition version survive projection for every producer-owned concept in a non-empty population; an absent tuple, an absent tuple field, and an empty environment each refuse | Unit | P0 | FR-009-AC-1 | ✅ Native Rust reference validation |
| TC-061 | A non-empty declared non-success-state set survives every language projection without collapsing, and the committed projections agree across Python, TypeScript, and Rust | Property | P0 | FR-009-AC-2 | ✅ Native Rust state and projection comparison |
| TC-062 | Unknown versions and missing provenance fail explicitly | Property | P0 | FR-009-AC-3 | ✅ Native Rust fixture refusals |
| TC-063 | A reference whose source field path is not an absolute JSON pointer, or whose source record id is empty, is refused with its typed reason | Property | P0 | FR-009-AC-4 | ✅ Native Rust reference validation |
| TC-068 | Schema/ownership audit reads a non-empty contract population and finds no duplicate record family, and every value this library produces still conforms to the schemas this repository publishes for it | Static | P0 | NFR-004-AC-1 | ✅ Native Rust contract audit and published-schema conformance |
| TC-087 | Every family in the decision table carries exactly one of keep, delete, or replace | Static | P0 | FR-013-AC-1 | ✅ |
| TC-088 | The decision table accounts for every recurring script family present in the eight repositories, and states when the sources cannot be read | Integration | P0 | FR-013-AC-2 | ✅ |
| TC-089 | Repository-local generic evidence schemas and stdout-derived verdicts are forbidden by name, and a domain-output schema is permitted | Static | P0 | FR-013-AC-3 | ✅ |
| TC-090 | Domain output validation, evidence intake, audit, and human decision each name a distinct owner | Static | P0 | FR-013-AC-4 | ✅ |
| TC-091 | Rollback is defined per failure mode, legacy history is never rewritten, and deletion is last | Static | P0 | FR-013-AC-5 | ✅ |
| TC-092 | The review checklist covers inventory, both prohibitions, byte-identical legacy evidence, every non-success state, and manual dispatch | Static | P0 | FR-013-AC-6 | ✅ |
| TC-093 | All eight repositories appear exactly once in the Agent A/B/C allocation | Static | P0 | FR-013-AC-7 | ✅ |
| TC-094 | The contract changes no trigger and makes no qualification claim | Unit | P0 | FR-013-AC-8, FR-013-CON-2, FR-013-CON-3 | ✅ |
| TC-096 | Existing repository builds the named Rust library and CLI | Compile | P0 | FR-014-AC-1, FR-014-CON-3 | ✅ Rust package foundation backed |
| TC-098 | Machine CLI output obeys the versioned stdout/stderr contract | Property | P0 | FR-014-AC-2 | ✅ `tests/package_boundary.rs` command table and `tests/manifest_host_cli.rs` passing; `agent-evals` (launches real agents) and `onboard-report` (human-readable text) are outside the table |
| TC-099 | Invalid protocol, input, root, host, and host response fail before side effects | Property | P0 | FR-014-AC-3 | ✅ Refusal-before-write cases across onboarding, workflow-host and process adapter passing |
| TC-100 | For each ADR-002 semantic/projection/fixture capability row, Rust agrees byte-for-byte with the accepted identity over focused fictional and adverse cases, including generated arbitrary-precision integer boundaries | Integration | P0 | FR-015-AC-1 | ✅ Fixture-generation slice is backed against reference bytes captured once from the retired implementation and committed to this repository; no retained implementation is executed as a differential oracle in this row's qualification path |
| TC-101 | Parsed Rust syntax for every reusable-library module rejects filesystem, environment, child-program, network, persistence, and arbitrary-stdout capability paths, including lexical aliases declared in that source, without treating comments or literals as code or claiming cross-document compiler resolution | Static | P0 | FR-014-AC-4, FR-014-CON-1, FR-014-CON-2 | ✅ AST audit, closed findings, adverse scope/alias cases, and mutation evidence passing |
| TC-102 | Every successful and non-successful semantic state remains distinct; typed state spellings and exact-one untyped-label validation remain callable without string parsing | Integration | P0 | FR-015-AC-2 | ✅ evidence-availability and semantic-reference state vocabularies backed |
| TC-103 | Invalid semantic inputs, including non-finite/retained-domain-overflow numbers and invalid version tokens, fail without a source-byte change; independent cases retain leading/trailing and interior ASCII space boundaries; every exercised semantic refusal exposes a typed reason without diagnostic-prose matching | Integration | P0 | FR-015-AC-3 | ✅ evidence and semantic refusals backed |
| TC-104 | Contract ownership and inert foreign-language fixtures remain bounded over non-empty audited populations | Static | P0 | FR-015-AC-4, FR-015-CON-2, FR-015-CON-3 | ✅ semantic ownership, contract-family, library-capability, and inert-fixture slices backed |
| TC-105 | Rust onboarding produces the declared complete sorted inventory, status, recommendation, and artifact path for accepted existing, absent, conflicting, malformed, unavailable, unjustified, incomplete-boundary, and valid-authoring fixtures without executing another implementation; duplicate-key and merge-key artifact identities remain malformed; newly authored artifacts retain the declared parsed frontmatter and Markdown body and pass Quire, while malformed requests, unsupported types, absolute or parent-traversing targets, symlink escapes, existing destinations, and invalid staged artifacts publish nothing | Property | P0 | FR-016-AC-1, FR-016-CON-4 | ✅ Native explicit-oracle core/CLI, fail-closed YAML identity, real Quire validation, confined publication, and legacy lane removal passing |
| TC-106 | Rust and the retained invariant provider return the same ordered typed outcomes for all eleven canonical invariants and valid boundary fixtures at one explicit evaluation instant; unknown invariant names and malformed Rust requests fail before an outcome | Integration | P0 | FR-016-AC-2, FR-016-CON-3 | ✅ Rust evaluator, retained-reference parity, fail-closed probes, and CLI boundary passing |
| TC-107 | Rust start/resume and explicit decision coordination preserves ix-flow state ownership, recovers only pristine interrupted initialization, remains idempotent across gate interruption windows, requires ix-flow to verify an intact event chain, refuses binding/transition/decision conflicts before mutation, reports ambiguous post-mutation host failures as indeterminate for status reconciliation, bounds malformed/oversized/timed-out responses, and never supplies an automatic gate override or executes next-action text | Integration | P0 | FR-016-AC-3, FR-016-CON-1, FR-016-CON-5, FR-016-CON-6, FR-016-CON-7, FR-028-AC-1, FR-028-AC-2 | ✅ implementation and adverse cases pass |
| TC-109 | Rust evaluation completes the declared host-scenario matrix without inferred decisions | E2E | P0 | FR-017-AC-1, FR-017-CON-1 | ✅ Backed by the tagged tests |
| TC-136 | A `describe` response omits `title` and `canary` from the emitted bytes for every scenario that carries neither, still emits `canary` for the canary scenario and `use_case` for every scenario, and emits no null anywhere in the described catalogue | Integration | P0 | FR-017-AC-9 | ✅ emitted-byte omission backed |
| TC-137 | Each coverage refusal condition — incomplete totals, unbacked rows, status lies, first-party untracked symbols, a fatal local diagnostic, a skipped status classification, and an unparseable document — yields its own code, every offending row is named with its authored document and line, all failing conditions are reported together, and no repository gap is reported as a coverage-tool failure | Integration | P0 | FR-017-AC-10 | ✅ condition-specific located refusals backed |
| TC-110 | The pure typed Rust evaluator preserves the exact declared-population contract and deterministically withholds aggregation for missing, duplicate, malformed, unsupported, unavailable, failed, changed-governing-identity, changed-workflow, unsupported-addition, invalid-transcript-reference, invalid-count, outcome-mismatch, and terminal-pair cases; input permutation cannot change the result, oversized input refuses before decoding, and the reusable boundary performs no I/O | Property | P0 | FR-017-AC-2, FR-017-CON-1, FR-017-CON-3 | ✅ typed Rust aggregation, retained-Python differential cases, adverse cases, portable path/refusal rules, resource ceiling, and mutation probes passing |
| TC-111 | Each package, rights, manifest, integration, and publication-refusal capability has independent positive and negative subcases matching the retained gate; npm stage/cleanup covers missing, linked, special, non-portable, oversized, excessive, pre-existing, changed, exact-copy, rollback, idempotent-absence, direct-JSON, and hook-empty-stdout states; the content-rights tree adapter covers exact Git selection, tracked/untracked/ignored entries, gitlinks, links, special files, protected tokens, repository-root identity, deterministic findings, and every exact/over resource boundary; the package-audit adapter covers pre-build linked/special/unsafe/over-limit source refusal including wheel build configuration, direct bounded builder/installer processes and descendant groups, fail-closed hosts without process-group containment, invocation-owned package-manager cache/temporary paths, bounded top-level output correspondence, preflight-absent and exact post-process npm staging cleanup on success and failure, exact archive selection, validated regular/zero-payload-directory kinds, raw tar extension-header refusal before preprocessing, safe unique member names, exact/over archive bytes, total entries, member bytes, and aggregate expanded bytes, traceability coverage that counts an untracked trace tag as a gap only when it lies outside every declared submodule, independent report/archive allowlist agreement, every content-rights category without disclosure, exact license/private metadata, offline installs, thin host discovery, canonical/pilot YAML equivalence, installed links/special files/escapes, and cross-format canonical byte identity | Property | P0 | FR-017-AC-3 | ✅ bounded Rust package, rights, manifest, integration, publication-refusal, archive, install, correspondence, and adverse-case slices reviewed and passing |
| TC-112 | Package-manager and host files contain declarative dispatch only; npm lifecycle hooks invoke the local Rust CLI in explicit hook mode without embedded staging/refusal semantics or contamination of npm output; `make test` invokes the Rust content-rights tree adapter and `make package-audit` invokes the Rust package-audit adapter after their respective correspondence; all release triggers remain manual or exact opt-in except the workflow_call-only release-attestation reusable workflow, whose artifact transfer is only between verification and signing jobs and which has no package-publish step | Static | P0 | FR-017-AC-4, FR-017-CON-2 | ✅ npm lifecycle, content-rights, and package-audit Rust dispatch backed; TC-112 now also audits the EA reusable workflow exception |
| TC-113 | Removal refuses incomplete parity, and direct invocations that still use the old path; content-rights removal additionally requires exact full-tree status/finding correspondence and an independently passing Rust tree and package-audit dispatch, followed by removal of every executable import or subprocess reference to the deleted Python paths | Property | P0 | FR-018-AC-2, FR-018-CON-1 | ✅ content-rights and package-audit cutovers plus final four-file deletion candidate backed |
| TC-115 | The Python package entry point contains no semantic implementation; host configuration and package scripts remain declarative or dispatch to the native CLI | Static | P0 | FR-017-AC-4, FR-017-CON-2, StR-003-VC-5 | ✅ `tests/python_port/module.rs` package-entry and host-configuration assertions passing |
| TC-117 | Parsed first-party Rust tests under `src/` and `tests/` use an exact unaliased `ix_trace_rs::trace` import and bare trace attributes carrying both TC and AC literals; absent, aliased, path-qualified, malformed, invalid-source, and over-limit cases fail closed | Static | P0 | NFR-005-AC-2 | ✅ Parsed repository census, canonical-form adverse cases, and mutation evidence passing |
| TC-118  | Quire reconciles every Rust test marker without missing, orphaned, or duplicate bindings | Integration | P0       | NFR-005-AC-3             | ✅ Real Quire reconciliation over this repository; submodule markers excluded, empty population refused |
| TC-119 | The pure Rust content-rights classifier matches retained finding/exception behavior, rejects unsafe paths without echoing them, preserves Unicode protected-token matching, leaks no matched content, and remains deterministic and I/O-free | Property | P0 | FR-017-AC-5, FR-017-CON-3, FR-028-AC-4 | ✅ typed Rust classifier, retained-Python differential, exhaustive boundary cases, and mutation probes passing |
| TC-120 | The pure Rust package-membership classifier matches retained extra/missing behavior for safe unique names; rejects invalid expected policies and population limits; withholds on invalid, duplicate, unexpected, or missing observed members without echoing unsafe paths; remains permutation-invariant and I/O-free; and does not select or decode a package format | Property | P0 | FR-017-AC-6, FR-017-CON-3 | ✅ Typed Rust policy, retained-Python differential, adverse boundaries, ordering, resource ceilings, and mutation probes passing |
| TC-121 | The pure Rust module-manifest classifier accepts the retained valid module; consumes caller-supplied module and artifact schemas without discovering, fetching, or copying one; and deterministically withholds for every malformed manifest/schema/registry/resource/frontmatter/heading case without unsafe-reference or source-byte disclosure, I/O, schema discovery, or copied manifest grammar | Property | P0 | FR-017-AC-7, FR-017-CON-3 | ✅ `tests/manifest_parity.rs` (locally authored, non-authoritative fixture schema/registry; the retained module is accepted against those fixtures, not against the FR-035 schema — see PLAT-992); real FR-035/edge-registry conformance of the retained manifest is separately backed by `tests/manifest_host_cli.rs`'s `#[ignore]`d `tc_121_real_manifest_conforms_to_the_authoritative_schema_and_edge_registry`, requiring explicit `EA_MANIFEST_SCHEMA_ROOT`/`EA_MANIFEST_REGISTRY_ROOT` roots (PLAT-994) |
| TC-122 | A valid Rust synthetic executable and retained input run once through the public Rust executor and produce one typed completed result carrying producer/caller/adapter provenance, monotonic timing, bounded raw evidence, immutable retained output bytes, caller-adapter observation and canonical result bytes; a declared fixed output present before launch is removed (a symlink as a link, its target untouched) and observed only if the producer writes it | Integration | P0 | FR-019-AC-1 | ✅ Rust fixture, non-canonical refusal, retained-output adapter, path-replacement, stale flat and nested declared-output removal, missing-parent skip, symlink and directory refusal cases passing |
| TC-123 | List order is significant while declared sets normalize; structurally invalid input produces no result; capability/adapter/cancellation mismatches refuse before launch; the valid child observes no shell or ambient environment and reads a declared input mutated after preflight as its preflight snapshot through the descriptor argument | Property | P0 | FR-019-AC-2, FR-019-CON-1 | ✅ typed preflight refusals, closed environment and post-preflight declared-input mutation cases passing |
| TC-124 | Unavailable, refused, failed, timed-out, malformed-response, containment-failure, cancelled, and completed results remain distinct and canonically serializable; launched states retain bounded raw process evidence where observable and only completed carries the caller-owned typed observation | Property | P0 | FR-019-AC-3 | ✅ all eight Rust-fixture states, launched-evidence cases passing |
| TC-125 | Exact wall-clock, stream, input-byte, output-count/byte, and concurrency boundaries are admitted and the next value is invalid or terminates; admitted non-zero exits reach the adapter; ordinary descendants are reaped; an escaping-descendant mutant becomes containment-failure under the explicitly cooperative profile; and a Rust fixture whose observed nested child moves to a distinct process group, holds an invocation stream open, and survives the request deadline is terminated with both reader workers complete within 1,000 ms after the deadline, leaving no fixture descendant alive | Integration | P0 | FR-019-AC-4, FR-019-CON-4 | 🚧 Specified; existing Rust fixture coverage does not yet verify bounded timeout cleanup for an observed escaped child holding an invocation stream open |
| TC-127 | Static ownership and capability checks admit process execution only in the FR-019 module and find no Engineering Assurance domain oracle, generic stdout verdict scraper, qualification decision, evidence store, Quoin schema clone, or second crate/repository | Static | P0 | FR-014-AC-4, FR-019-AC-5, FR-019-CON-2, FR-019-CON-3, FR-027-CON-1, NFR-004-AC-2 | ✅ parsed process-ownership census, shared-kernel cutover, forbidden parser/persistence dependency checks, and single-crate check passing |
| TC-128 | A minimal downstream crate compiles Engineering Assurance with default features disabled, only `producer-execution`, and an exact semver-compatible shared-dependency version older than Engineering Assurance's locked version; every normal Engineering Assurance dependency is a compatible range rather than an exact `=` requirement; Engineering Assurance activates no direct dependency used solely for package/archive, onboarding, CLI, YAML, regex or source-audit behavior while shared dependencies remain admissible and the `full` feature preserves existing package gates | Compile | P0 | FR-019-AC-7 | ✅ isolated offline downstream resolution/compile, normal dependency-requirement census and activated direct-dependency census passing; `full`-package gates passing |
| TC-129 | The Rust report adapter decodes `cli-agent-evals.report/v1`, admits only retained successful single-run samples beneath the explicit workspace root, locates the transcript, preserves failed-attempt and host-model behavior, refuses every malformed/version/path/link/kind/resource/population case, remains input-order invariant, and matches the retained Python aggregate artifact before Rust command cutover | Integration | P0 | FR-017-AC-1, FR-017-CON-1, FR-017-CON-3 | ✅ retained-report adapter, parity, and direct Rust dispatch passed; obsolete wrapper removed. Live declared-population execution remains TC-109. |
| TC-131 | The Rust manifest host adapter accepts the retained module only from explicit safe repository, authoritative-schema, and authoritative-registry roots, delegates its closed resource bundle to the pure qualifier, emits one versioned result, and refuses unsafe roots or resources before qualification | Integration | P0 | FR-017-AC-8, FR-017-CON-3, FR-014-AC-2 | ✅ `src/manifest_host.rs`, `tests/manifest_host_cli.rs`; explicit `make manifest-validate` dispatch with separate `MANIFEST_SCHEMA_ROOT`/`MANIFEST_REGISTRY_ROOT` (PLAT-994); obsolete wrapper removed |
| TC-138 | A minimal downstream crate compiles Engineering Assurance with default features disabled, only `source-audit`, and reaches `source_audit`; that consumer activates no `serde_json` direct dependency at all, so it cannot inherit an `arbitrary_precision` feature flip from elsewhere in a downstream workspace's feature unification; the `full` feature preserves the existing `source_audit` gate | Compile | P0 | FR-014-AC-5 | ✅ isolated offline downstream resolution/compile and activated direct-dependency census passing; `full`-package gate unaffected |
| TC-139 | The MeasurementPlan frontmatter schema accepts no objective, every direction with and without a numeric bound, and target with a bound; it rejects target without a bound, an unknown or missing direction, a non-numeric bound and an extra objective key; the skeleton's objective validates | Unit | P0 | FR-020-AC-1 | ✅ schema accept/refuse cases passing |
| TC-140 | The Rust Objective accepts every direction, refuses target without a bound and a non-finite bound with distinct typed errors through both construction and deserialization, refuses unknown directions and extra keys, and its Direction wire-name set equals the schema's direction enum | Unit | P0 | FR-020-AC-2 | ✅ construction, deserialization and wire-set parity cases passing |
| TC-141 | An objective, estimator, decision rule or protected_apparatus list added, removed or changed under an equal definition_version yields one typed finding carrying that version, each changed member in order, and both definitions; the same edits under a changed definition_version, and an unchanged definition, yield no finding | Unit | P0 | FR-020-AC-3, FR-021-AC-8, FR-024-AC-5 | ✅ finding and no-finding cases passing |
| TC-142 | A minimal downstream crate compiles Engineering Assurance with default features disabled and only `measurement`, reaches Objective, the definition-change check, Estimator, Comparator, Baseline, DecisionRule, ApparatusPath, ProtectedApparatus, NegativeControlKind, NegativeControl and NegativeControls, and resolves no serde_json package anywhere in its dependency graph | Compile | P0 | FR-020-AC-4, FR-021-AC-7, FR-024-AC-7, FR-026-AC-6 | ✅ isolated offline downstream compile and whole-graph census passing |
| TC-143 | The AssuranceArgument schema rejects a `supported` claim without `evidence_refs` and accepts it with one `ix://` reference; `open`, `challenged`, and `rejected` claims are accepted with or without references; empty, duplicated, and non-`ix://` reference lists are rejected | Unit | P0 | FR-023-AC-1, FR-023-AC-2, FR-023-AC-3 | ✅ `tests/python_port/module.rs` |
| TC-144 | The MeasurementPlan frontmatter schema accepts a decision rule with every comparator against a threshold and every baseline with and without a margin; it rejects an unknown or missing comparator, neither or both of threshold and baseline, a margin with a threshold or with eq, a non-numeric margin, an unknown baseline, eq against best-seen, a non-numeric threshold, an extra rule key and a prose rule; it accepts a non-finite threshold; it requires metric when statistical_design is present; it accepts comparators that agree with the objective direction and refuses those that disagree; and it allows constant-predictor only with estimator proportion | Unit | P0 | FR-021-AC-1, FR-021-AC-9 | ✅ schema accept/refuse and consistency cases passing |
| TC-145 | The schema accepts each of the five estimators and rejects any other value, keeps population, sampling, error_model and uncertainty as prose, and the skeleton's structured estimator and decision rule validate with an objective bound distinct from the rule's threshold | Unit | P0 | FR-021-AC-2 | ✅ estimator, prose-field and skeleton cases passing |
| TC-146 | The Rust DecisionRule accepts threshold and baseline rules, refuses neither or both references, a margin without a baseline or with eq, eq against best-seen and a non-finite threshold or margin with distinct typed errors through construction and deserialization, refuses unknown comparators, baselines, estimators, a non-numeric margin and extra keys, round-trips a valid rule, refuses a comparator that disagrees with the objective direction, and refuses constant-predictor with any estimator but proportion | Unit | P0 | FR-021-AC-3, FR-021-AC-9 | ✅ construction, deserialization, round-trip and consistency cases passing |
| TC-147 | The schema's estimator, comparator and baseline enums equal the Rust Estimator, Comparator and Baseline wire-name sets in order, and each ALL constant covers every variant | Unit | P0 | FR-021-AC-4 | ✅ wire-set parity and variant-coverage cases passing |
| TC-148 | Each comparator holds exactly for the estimates below, at or above the reference its symbol names, and none holds against NaN; a baseline rule compares against the baseline value moved by its margin in the direction of improvement, for higher- and lower-is-better rules and positive and negative margins; a missing or unexpected baseline value, a non-finite estimate or baseline value, and an overflowing reference are typed refusals | Unit | P0 | FR-021-AC-5 | ✅ comparator, margin, overflow and refusal cases passing |
| TC-149 | The onboarding checklist lists the estimator, comparator and baseline sets, the one-of choice between threshold and baseline, margin's dependency on baseline, metric's dependency on statistical_design, the direction and estimator consistency rules and the refused eq combinations, with no warning | Unit | P0 | FR-021-AC-6 | ✅ onboarding JSON checklist case passing |
| TC-150 | Each claim strength renders, serializes, parses, and deserializes as exactly `proven`, `bounded-checked`, `tested`, or `observed`; the ownership registry declares exactly those values with Engineering Assurance ownership, one strength per advanced result, and no order, and refuses each misdeclared owner, type, cardinality, ordering, population, order, duplicate, unknown value, or absent entry; the generated Python, TypeScript, and Rust listings carry the same values | Unit | P0 | FR-022-AC-1, FR-022-AC-5 | ✅ wire spelling, registry entry, misdeclaration refusals, and generated listings backed |
| TC-151 | Every label outside the claim-strength vocabulary, including case, separator, whitespace, unrelated, empty, numeric, and null values, is refused by parsing and deserialization with a typed error carrying the refused label | Unit | P0 | FR-022-AC-2 | ✅ exact-match typed refusal backed |
| TC-152 | The listing of claim strengths names every variant exactly once; the library build fails if an ordering is derived, and a downstream consumer that compares, orders, takes a maximum of, collects into an ordered set, or defaults a strength fails to compile for that reason | Compile | P0 | FR-022-AC-3 | ✅ exhaustive listing, trait-absence probe, and downstream ordering refusals backed |
| TC-153 | A minimal downstream crate compiles Engineering Assurance with default features disabled and only `claim-strength`, uses the type, and resolves no `serde_json` or other optional Engineering Assurance dependency anywhere in its graph | Compile | P0 | FR-022-AC-4, FR-022-CON-1 | ✅ isolated offline downstream compile and whole-graph dependency census backed |
| TC-154 | The MeasurementPlan frontmatter schema accepts no protected_apparatus below gate stage and every accepted file path and directory entry (`<directory>/**`) of the shared case table `tests/fixtures/apparatus-paths.json`, and rejects an empty list, a repeated entry, a non-list, a non-string entry and every refused entry of that table (empty, absolute, empty segment, `.` or `..` segment, `**` alone, `*` outside a final `/**`, forbidden or control character including a trailing newline, DEL and C1) | Unit | P0 | FR-024-AC-1 | ✅ schema accept/refuse cases from the shared table passing |
| TC-155 | The schema accepts each negative-control kind, requires negative_controls at gate stage, accepts an independent gate without protected_apparatus, requires protected_apparatus at every stage when execution_procedure or an apparatus-edit control is present, and rejects an empty list, unknown or missing kind, missing or empty description, extra key, repeated control and bare kind string | Unit | P0 | FR-024-AC-2, FR-024-AC-8 | ✅ schema accept/refuse, procedure and apparatus-edit cases passing |
| TC-156 | The Rust ApparatusPath accepts every accepted entry of the shared case table, reporting a directory entry's directory, and refuses every refused entry with the ApparatusPathError variant the table names through construction, parsing and deserialization; the schema pattern agrees on every case; ProtectedApparatus refuses an empty or repeated list, compares as a set and round-trips sorted | Unit | P0 | FR-024-AC-3 | ✅ shared-table construction, parsing, deserialization, pattern agreement and set cases passing |
| TC-157 | The schema's negative-control kinds equal the Rust NegativeControlKind wire names in order, ALL covers every variant, the gate-stage then requires negative_controls, and NegativeControl and NegativeControls refuse an empty description, an empty list, a repeated control, unknown kinds and extra keys, and round-trip | Unit | P0 | FR-024-AC-4 | ✅ wire parity, refusal and round-trip cases passing |
| TC-158 | A protected entry added, removed or changed, or the list added or removed, under an equal definition_version yields one typed finding naming protected_apparatus; the same edits under a changed definition_version, and a reordered list, yield no finding | Unit | P0 | FR-024-AC-5 | ✅ finding, versioned and reorder cases passing |
| TC-159 | The MeasurementPlan skeleton carries a valid protected_apparatus and negative_controls with a section for each, the onboarding skill describes both, the onboarding checklist lists both lists' shape, the entry description rather than the raw pattern, the control kinds and the procedure and apparatus-edit requirements, omits lists with nothing to say, and reports no warning for any artifact type | Unit | P0 | FR-024-AC-6 | ✅ skeleton, skill, onboarding JSON and text checklist cases passing |
| TC-160 | With no policy, a recommend policy, or a require policy not listing the proposed stage, measurement.promotion_ready passes with no details for a missing, mismatched, rejected, order-unattested, accepted and later-schema checker result, and the JavaScript provider emits the same bytes | Unit | P0 | FR-025-AC-2, FR-025-AC-5 | ✅ recommend-mode pass and parity cases passing |
| TC-161 | With a require policy listing the proposed stage, an attested accept passes; a missing result, unbound or other-plan evidence, another schema, reject, inconclusive, another definition version or candidate, a null or absent candidate, and a caller-supplied, none or git-shallow order each fail with their promotion_checker_* code and report; conflicting results fail as not_accepted in either order; the JavaScript provider emits the same bytes | Unit | P0 | FR-025-AC-3, FR-025-AC-5 | ✅ require-mode accept, refusal and parity cases passing |
| TC-162 | With a require policy, a current owned exception lets a rejected or missing result pass; an exception expiring at the evaluation instant or without an owner does not; an unknown verdict or mode, mistyped reasons or stages, an unknown member on either item, and a non-object checker item are refused before outcomes | Unit | P0 | FR-025-AC-4, FR-025-AC-5 | ✅ override, expiry, ownership, parity and malformed-item cases passing |
| TC-163 | The AssuranceProfile schema accepts no measurement_policy and either mode over a non-empty list of distinct MeasurementPlan stages, refuses a missing mode or stage list, unknown mode, empty, repeated, unknown or non-list stages, an extra member and a non-object policy, and its stage and mode values equal the MeasurementPlan stage enum and review_policy modes | Unit | P0 | FR-025-AC-1 | ✅ schema accept/refuse and vocabulary parity cases passing |
| TC-164 | The canonical and pilot measurement-promotion definitions are equal, declare measurement_verdict and measurement_policy item schemas, gate evidence_ready to decision_ready on promotion_ready and exceptions_ready, keep both terminals hitl, and the pilot provider refuses a rejected result under a require policy for gate | Integration | P0 | FR-025-AC-3, FR-025-AC-6 | ✅ definition, terminal-gate and pilot-provider cases passing |
| TC-165 | The AssuranceProfile skeleton carries a valid measurement_policy and a section explaining it, the onboarding skill names the run items, attested order, failure codes and override, and the onboarding checklist lists the policy's modes, stage values, list shape and required members with no warning | Unit | P0 | FR-025-AC-7 | ✅ skeleton, skill and onboarding checklist cases passing |
| TC-166 | The objective schema's properties are exactly direction, bound, weight, value_half_life and budget, with only direction required; it accepts no steering fields, all three together, weight 0, budget 0, and a small positive value_half_life; it rejects a negative weight, a negative budget, a zero or negative value_half_life, and a non-numeric (string, boolean, array, null) value for any of the three | Unit | P0 | FR-026-AC-1 | ✅ `tests/python_port/module.rs` schema accept/refuse and range cases passing |
| TC-167 | The Rust Objective::with_steering accepts every valid weight/value_half_life/budget combination including weight 0 and budget 0, and refuses a non-finite or negative weight, a non-finite, zero or negative value_half_life, and a non-finite or negative budget with distinct typed ObjectiveError variants through both construction and deserialization (including YAML `.inf`/`.nan`); a valid objective with steering fields round-trips | Unit | P0 | FR-026-AC-2 | ✅ construction, deserialization and round-trip cases passing |
| TC-168 | An objective edit that changes only weight, value_half_life or budget under an equal definition_version yields no definition-change finding in either direction; the same MeasurementDefinition pair with a bound change alongside unchanged steering fields still yields one finding naming objective | Unit | P0 | FR-026-AC-3 | ✅ steering-exclusion and bound-still-reported cases passing |
| TC-169 | Independently-parsed MeasurementPlan frontmatter documents (objective plus statistical_design.decision_rule) with no steering fields, the smallest accepted values (weight 0, smallest positive value_half_life, budget 0), and the largest finite values parse to equal decision rules and equal definitional objectives, agree on direction/comparator consistency, and produce the expected identical holds() verdict for a threshold rule and a baseline rule at every probed estimate including each exact boundary | Unit | P0 | FR-026-AC-4 | ✅ adversarial-vs-plain verdict-parity cases passing |
| TC-170 | The MeasurementPlan skeleton carries a valid objective with weight, value_half_life and budget, a "Steering Fields" section stating they are advisory only, and validates against the schema; the onboarding skill names the three fields and says they never gate; the onboarding checklist reports no MeasurementPlan warning | Unit | P0 | FR-026-AC-5 | ✅ `tests/python_port/module.rs` skeleton case passing |
| TC-171 | The schema and the Rust DecisionRule accept baseline external-reference with every estimator, including proportion, and with comparator eq, unlike constant-predictor's proportion-only restriction and best-seen's eq refusal; both refuse it with eq plus a margin and with a comparator disagreeing with the objective direction; evaluation without a supplied value is MissingBaselineValue naming external-reference, and a supplied value is moved by the margin; the Rust Baseline type round-trips external-reference through construction, serialization and deserialization | Unit | P0 | FR-021-AC-10 | ✅ external-reference acceptance, estimator-agnostic, eq-compatible, refusal and evaluation cases passing |
| TC-172 | A retired MeasurementPlan accepts the exact prose statistical design without newly introduced gate declarations, while active and proposed plans refuse prose and require all gate declarations; malformed or hybrid legacy designs are refused, and retired current designs stay valid | Unit | P0 | FR-021-AC-11, FR-024-AC-9 | ✅ focused Rust JSON Schema accept/refuse cases passing |
| TC-173 | A retired AssuranceProfile accepts historical profile_version 0.2; active and proposed profiles refuse it, invalid versions and both version spellings are refused, and current schema_version 0.2 remains valid | Unit | P0 | FR-025-AC-8 | ✅ focused Rust JSON Schema accept/refuse cases passing |
| TC-174 | `engineering-assurance onboard-report --help` and `-h` print usage on stdout and exit 0; an unknown argument, `--repo` without a path, and a repeated `--repo` print the error and usage on stderr and exit 2; none prints a report | Unit | P1 | FR-001-AC-8 | ✅ `tests/python_port/onboarding_script.rs` usage cases passing |
| TC-175 | A complete synthetic executor-observed host context exposes no raw machine or boot identifier, and an incomplete or malformed context is absent; ARM CPU-ID observations select only allowed CPUs and withhold context for mixed or missing selected tuples; Linux execution samples this context before launch | Unit | P0 | FR-019-AC-8 | ✅ parser cases passing |
| TC-176 | A bounded output-tree request changes identity with its path or required bit and rejects nested fixed outputs or overlapping trees; after execution a required tree that is absent fails the run and an absent non-required tree completes with no artifacts | Unit | P0 | FR-019-AC-4 | ✅ request-structure and absent-tree cases passing |
| TC-177 | FCD-generated procedure wire rejects unknown fields and argument kinds, while authored bounds and artifact roles are checked before request creation | Unit | P0 | FR-019-AC-9 | ✅ `tests/campaign.rs` closed-wire and role cases passing |
| TC-178 | An authored output-tree role requires an exact runtime binding; its selected path is carried in the EA request | Unit | P0 | FR-019-AC-10 | ✅ `tests/campaign.rs` declaration/binding cases passing |
| TC-179 | A campaign rejects stale or absent plan procedures, unresolved dependencies, and dependency cycles without recursive graph traversal | Unit | P0 | FR-019-AC-9 | ✅ `tests/campaign.rs` graph cases passing |
| TC-180 | A procedure resolves into an EA bounded execution request reflecting selected input, arguments, environment, and source inputs | Unit | P0 | FR-019-AC-10 | ✅ `tests/campaign.rs` resolver cases passing |
| TC-181 | A run rejects unknown members and malformed attempt inventories | Unit | P0 | FR-019-AC-11 | ✅ `tests/campaign.rs` run-shape cases passing |
| TC-182 | A complete Git tree manifest expands tracked regular files, executable mode, and omitted symlink targets; a substituted parent link or unsupported mode refuses source projection | Integration | P0 | FR-019-AC-11 | ✅ `tests/campaign.rs` real temporary Git repository cases passing |
| TC-183 | Dynamic dependency input role prefixes accept only declared path components, require a matching input when marked required, and reject undeclared near matches or malformed prefixes | Unit | P0 | FR-019-AC-10 | ✅ `tests/campaign.rs` prefix binding cases passing |
| TC-184 | A declared producer input origin names a campaign source or declared member and output artifact, matches the selected runtime role and exact origin, and rejects an undeclared dynamic input | Integration | P0 | FR-019-AC-10 | ✅ `tests/campaign.rs` origin context and binding cases passing |
| TC-185 | The MeasurementPlan schema accepts a missing or safe repository-relative JSON `execution_procedure` with `protected_apparatus` declared, refuses unsafe or non-JSON paths and a missing protected list, and leaves exact protected-path membership and source-byte checks to Quoin | Unit | P0 | FR-024-AC-10 | ✅ `tests/python_port/campaign_measurement_plan.rs` schema cases passing |
| TC-186 | A source-bound EA request parses from its retained JSON with identical typed fields; unknown fields, explicit elided defaults and an invalid protocol refuse before replay | Unit | P0 | FR-019-AC-12 | ✅ `tests/campaign.rs` retained-request accept/refuse cases passing |
| TC-187 | A Rust fixture copied beside a sibling fixture and named by absolute path reports its own resolved executable path and `argv[0]` as the executable path exactly as named in the request, re-executes itself through that path, and runs its sibling from the same directory, and a `#!` script named by absolute path sees that path as `$0`, each completing through the executor | Integration | P0 | FR-019-AC-13 | ✅ self-path, `argv[0]`, self re-execution, sibling execution and `#!` script `$0` cases passing |
| TC-188 | A relative margin moves the baseline value by the margin times its absolute value in the direction of improvement, including for negative baselines and baselines of different scale; an absent margin mode is absolute and an absolute rule does not emit the key; a margin mode without a margin, on a threshold, or with an unknown value is refused; and the schema's margin_mode enum equals the Rust wire names | Unit | P1 | FR-021-AC-12 | ✅ evaluation, validation, round-trip and wire-parity cases passing |
| TC-189 | The requirement-test source audit is told one trace grammar. Under `DocComment`, `/// Trace:` lines whose identifiers are requirement-family ids pass; an absent line yields `DocTraceMissing`, and an empty list, malformed entry, test-case id or placeholder yields `DocTraceIdInvalid`; block, `#[doc]`, multi-line, inner-doc, lowercase-key, aliased-import and serialized-name cases are covered; under either grammar the other grammar's form does not satisfy the audit, and import-shape findings appear only under `Attribute` | Static | P0 | FR-014-AC-6 | ✅ `tests/source_audit.rs` doc-comment and grammar-exclusivity cases passing |
| TC-190 | The library compiles (`--lib`) with default features disabled and with each capability feature (metadata-derived, all but `default` and `full`) enabled alone; the Makefile's list equals the metadata set and covers everything `full` enables; an empty derivation fails and `make -n` lists every feature | Compile | P0 | FR-014-AC-7 | ✅ `tests/feature_matrix.rs` passing; run in CI via `make rust-foundation-gate` -> `rust-tests`, no workflow change |
| TC-192 | The schema and the Rust DecisionRule accept an interval_level strictly between 0 and 1 and refuse it with eq, at or beyond 0 and 1, and non-numeric, with typed errors; an absent level is not emitted and a level round-trips; Interval and ConfidenceLevel validate bounds, order, level and method with typed errors and round-trip; the key sits inside decision_rule so its edit without a version bump is a definition-change finding; the schema property and eq prohibition are asserted | Unit | P1 | FR-021-AC-13 | ✅ validation, round-trip, schema and definition-change cases passing |
| TC-193 | A rule with interval_level holds at the lower bound for gt/ge and the upper bound for lt/le for threshold and baseline references, refuses a missing interval, a lower observed level, an estimate outside its interval, a rule without interval_level and non-finite inputs, accepts an equal or higher level, and the point-form holds refuses the rule with IntervalRequired | Unit | P1 | FR-021-AC-14 | ✅ unfavourable-bound evaluation and typed refusal cases passing |
| TC-194 | The module manifest exports its artifact types and both campaign types through the semantic contract: each export is a declared type with a `data_schema`, every exported schema is 2020-12, each artifact type's `data_schema` is the same file as its `frontmatter_schema_ref`, the artifact schemas use no draft-07 form and every `format` at any depth is `date-time` with the one documented pattern, and the content-rights scan admits exactly the manifest's schema files (an unlisted file and a nested path are refused) | Static | P1 | FR-003-AC-7 | ✅ `tests/semantic_exports.rs` passing |
| TC-195 | Each artifact schema is a valid schema that accepts its skeleton; the `review_by` pattern alone gives the verdicts the consumer gave the original `format` check on 40 measured values and agrees with a format-asserting validator over a generated calendar, time, offset, fraction and separator set, with the leap-second and space-separator differences documented | Unit | P1 | FR-003-AC-8 | ✅ `tests/semantic_exports.rs` and `tests/python_port/module.rs` passing |
| TC-196 | For every feature, the normal-dependency graph (default features off) contains none of `cap-std`, `clap`, `tar`, `zip`, `flate2` or `tempfile` except `full`; `serde_json/arbitrary_precision` is on exactly for the features that imply `exact-numbers` (`evidence`, `semantics`, `evaluation`, `evaluation-reports`, `exact-numbers`, `full`); `manifest` and `source-audit` keep the dependencies their modules need | Static | P0 | FR-014-AC-8 | ✅ `tests/feature_matrix.rs` passing; dependency paths confirmed with `cargo tree` |
| TC-197 | The `default` feature set is empty: the default-feature `cargo tree` (normal edges, and feature edges) equals the `--no-default-features` one, contains none of `cap-std`, `clap`, `tar`, `zip`, `flate2`, `tempfile` and no `serde_json` (so no `serde_json/arbitrary_precision`), while `--features full` still resolves `clap` and `serde_json` | Static | P0 | FR-014-AC-9, FR-028-AC-3 | ✅ `tests/default_features.rs` passing; mutation-checked with a capability added to `default` |
| TC-201 | From a passing projection with one binding broken, the Rust evaluator and the retained provider agree on a failed outcome with that binding's code: any stage pair but one step forward in the MeasurementPlan schema's stage order, or an unknown stage, is `promotion_must_advance_one_stage`; an impact snapshot missing a change array or naming another profile or baseline is `impact_snapshot_incomplete`; an expected but absent exception, or a recorded one unowned, unjustified, without impact, expired or undated whether or not expected, is `owned_current_exception_required`; a review for another subject, analysis or artifact type, an invalid one or one without a path is `architecture_review_missing` or `code_review_missing`; each unbroken projection passes | Unit | P0 | FR-016-AC-5 | ✅ `tests/workflow_invariants_parity.rs` passing; mutation-checked by reordering two stages and dropping the architecture subject binding |
| TC-202 | `engineering-assurance onboard-report --summary` with stub Quire and Quoin reports a valid and an invalid artifact with its findings, caps findings at ten with a `+N more` line, labels this checkout's module version, reports `null` for an absent tool, omits the orientation sections, and exits 1 on an invalid artifact, 3 with a stated reason without Quire, and 0 when every artifact validates | Integration | P1 | FR-001-AC-9 | ✅ `tests/python_port/onboarding_script.rs` summary cases passing |
| TC-203 | The MeasurementPlan schema accepts each ground-truth kind at and below gate, requires `ground_truth_kind` at gate as the only finding, leaves it optional below gate, and refuses an unknown, case-variant or empty value at every stage | Unit | P1 | FR-024-AC-11 | ✅ `tests/python_port/module.rs` schema cases passing |
| TC-205 | Every TC id named by a requirement coverage row has a Test Case Summary row, matching rows whatever their cell padding, with no allowlist of exceptions; a synthetic coverage row naming an absent TC is detected | Static | P1 | NFR-005-AC-5 | ✅ `tests/python_port/module.rs` matrix-integrity case passing |
| TC-206 | Publishing bytes to an absent destination creates it with exactly those bytes, and no `.tmp-` sidecar remains in the directory | Unit | P0 | FR-027-AC-1 | ✅ `src/atomic_publish.rs` passing |
| TC-207 | Publishing over an identical existing file succeeds and leaves it untouched; over a different file, a directory or a symbolic link it returns the typed collision with the destination unchanged; a destination appearing before the commit step is handled the same way; the sidecar is removed in every case | Unit | P0 | FR-027-AC-2 | ✅ `src/atomic_publish.rs` passing |
| TC-211 | A publish into an absent destination reports `Written`; repeating it, or a destination appearing before the commit step with identical bytes, reports `AlreadyPresent`; differing bytes remain the typed collision | Unit | P0 | FR-027-AC-4 | ✅ `src/atomic_publish.rs` passing |
| TC-212 | A publish with the sidecar and parent-directory flushes succeeds on the written and the already-present path for a nested destination, with no sidecar left; the Windows path compiles under `cargo check --target x86_64-pc-windows-msvc` and is not executed here | Unit | P0 | FR-027-AC-5 | ✅ `src/atomic_publish.rs` passing; Windows compile-checked only |
| TC-213 | Eight concurrent writers of differing bytes yield exactly one `Written` and seven collisions with one writer's bytes intact; eight writers of identical bytes yield exactly one `Written` and no error | Unit | P0 | FR-027-AC-2 | ✅ `src/atomic_publish.rs` passing |
| TC-214 | A valid fictional Rust producer request run through the real binary prints one newline-terminated canonical result line (protocol, provenance, timing, process evidence, `completed` state with the exit-code observation on Linux), exits 0, and the line equals its RFC 8785 canonicalization | Integration | P0 | FR-029-AC-1 | ✅ `tests/producer_execute_cli.rs` passing (completed-state assertions run on Linux only; not executed on the macOS authoring host) |
| TC-215 | Unreadable, oversized-stdin, non-conforming, unknown-field and structurally invalid requests each produce the matching typed machine error and exit 2 with no producer launch | Integration | P0 | FR-029-AC-2 | ✅ `tests/producer_execute_cli.rs` passing (host-independent) |
| TC-216 | A foreign response binding is refused with reason `adapter_binding`, and an unavailable producer and a timed-out producer keep their own closed states, each at exit 0 | Integration | P0 | FR-029-AC-3 | ✅ `tests/producer_execute_cli.rs` passing (`timed_out` assertion runs on Linux only; not executed on the macOS authoring host) |
| TC-217 | `--schema request` and `--schema result` print the published schemas; the request schema accepts the real request and refuses a mutant per required field; the result schema accepts the real result line | Integration | P0 | FR-029-AC-4 | ✅ `tests/producer_execute_cli.rs` passing (live result-line schema check sees `containment_failure` off Linux; the `completed` and `failed` shapes are checked against the real serializer) |
| TC-218 | The installed binary runs a request from an unrelated directory with an empty environment | E2E | P0 | FR-029-AC-5 | ✅ `tests/producer_execute_cli.rs` passing (completed-state check is Linux only; off Linux the same run reports `containment_failure`) |
| TC-219 | A package with one fact of every kind and two adopter subjects reads back equal; bytes are deterministic and independent of input order | Unit | P0 | FR-030-AC-1 | ✅ `tests/integrator_package.rs` passing |
| TC-220 | Every fact state and open and attributed completed obligations survive; open obligations are listed apart; acceptance, approval and disposition members and an accepted obligation state are refused | Unit | P0 | FR-030-AC-2, FR-030-CON-1 | ✅ `tests/integrator_package.rs` passing |
| TC-221 | Unknown fields and variants, invalid identifiers, duplicate keys, extra whitespace, a trailing newline, unordered facts, non-JSON, non-object and oversize input are refused | Unit | P0 | FR-030-AC-3 | ✅ `tests/integrator_package.rs` passing |
| TC-222 | Protocol versions below, above, malformed and foreign are refused as downgraded, unsupported and unknown | Unit | P0 | FR-030-AC-4 | ✅ `tests/integrator_package.rs` passing |
| TC-223 | Each deleted fact or subject, duplicate identity, unsupported established fact, missing license value, blank text, unattributed completion and empty subject is refused | Unit | P0 | FR-030-AC-5 | ✅ `tests/integrator_package.rs` passing |
| TC-224 | The writer refuses a missing kind, stale count, other protocol and oversize text | Unit | P0 | FR-030-AC-6 | ✅ `tests/integrator_package.rs` passing |
| TC-225 | Publication creates the candidate and attempt path, reads back equal, leaves no sidecar; an invalid package or missing root writes nothing | Integration | P0 | FR-031-AC-1 | ✅ `tests/integrator_package.rs` passing |
| TC-226 | Identical retries report `AlreadyPresent` and leave one unchanged object | Integration | P0 | FR-031-AC-2 | ✅ `tests/integrator_package.rs` passing |
| TC-227 | A changed package for an existing attempt is a conflict, replaces nothing, marks the attempt, and the original retry is a conflict | Integration | P0 | FR-031-AC-3 | ✅ `tests/integrator_package.rs` passing |
| TC-228 | Eight non-identical concurrent writers yield at most one `Written`, only conflicts otherwise and a conflict for readers; eight identical writers yield one `Written` and no error | Integration | P0 | FR-031-AC-4 | ✅ `tests/integrator_package.rs` passing |
| TC-229 | An object under another attempt or candidate, a truncated object, a directory, a missing object and a symbolic link are refused | Integration | P0 | FR-031-AC-5 | ✅ `tests/integrator_package.rs` passing |
| TC-230 | Attempts of one candidate and one attempt id under two candidates are independent verified objects | Integration | P0 | FR-031-AC-6 | ✅ `tests/integrator_package.rs` passing |
| TC-231 | A downstream crate with only `integrator-package` compiles, publishes twice and reads back equal, and resolves no unrelated dependency | Integration | P0 | FR-030-AC-7, FR-031-AC-2 | ✅ `tests/integrator_package.rs` passing |
| TC-232 | Exact file entries and directory prefixes covering every changed path yield `complete` with no uncovered path | Unit | P0 | FR-032-AC-1 | ✅ `tests/scope_footprint.rs` passing |
| TC-233 | A path outside the scope, a textual-prefix sibling, and an out-of-scope path in a truncated footprint yield `false_scope` with sorted uncovered paths | Unit | P0 | FR-032-AC-2 | ✅ `tests/scope_footprint.rs` passing |
| TC-234 | A truncated footprint with no uncovered path and an unavailable footprint yield `incomplete`, never `complete` | Unit | P0 | FR-032-AC-3, FR-032-CON-1 | ✅ `tests/scope_footprint.rs` passing |
| TC-235 | Each malformed scope entry or changed path form, a duplicate entry and over-bound inputs are refused | Unit | P0 | FR-032-AC-4 | ✅ `tests/scope_footprint.rs` passing |
| TC-236 | Unused scope entries are listed sorted and leave the status unchanged | Unit | P0 | FR-032-AC-5 | ✅ `tests/scope_footprint.rs` passing |
| TC-237 | The real binary on a temporary git repository reports complete, false_scope with both rename paths, and incomplete for an unknown revision and a non-repository, each at exit 0 | Integration | P0 | FR-032-AC-6 | ✅ `tests/scope_footprint.rs` passing |
| TC-238 | Unreadable and non-conforming requests, an invalid scope entry and a revision beginning with `-` yield machine errors at exit 2 | Integration | P0 | FR-032-AC-7 | ✅ `tests/scope_footprint.rs` passing |
| TC-239 | `holds_on_interval_reporting` reports the lower bound and its value for gt/ge and the upper bound and its value for lt/le, for threshold, absolute-margin baseline (higher and lower is better) and relative-margin baseline references, when the rule holds and when it does not; it refuses a missing interval, a rule without interval_level and a missing baseline value as `holds_on_interval` does; and `holds_on_interval` returns the same verdict | Unit | P1 | FR-021-AC-15 | ✅ reported bound cases and shared refusals passing |
| TC-240 | The schema requires answer_families with a constant-predictor baseline and refuses its absence; accepts a non-empty list of unique non-empty strings; refuses an empty list, duplicate, empty-string and non-string entries; and refuses the field with another baseline or a threshold rule | Unit | P0 | FR-021-AC-16 | ✅ Passing |
| TC-241 | Adding, removing or changing an answer family, or adding or removing the list, with an unchanged definition_version yields one finding naming statistical_design.answer_families; reordering the same families yields none; with a changed definition_version it yields none | Unit | P1 | FR-021-AC-17 | ✅ Passing |
| TC-242 | The skeleton's constant-predictor guidance shows answer_families and states that families come from it, not the Population prose; the onboarding checklist states the required/refused rule and the producer-families-equal-list requirement | Unit | P1 | FR-021-AC-18 | ✅ Passing |
| TC-243 | AnswerFamilies accepts a non-empty set of distinct non-empty AnswerFamily strings and refuses empty, repeated and empty-string entries with distinct typed errors through construction and deserialization; order does not affect equality and entries serialize sorted; DefinitionMember::AnswerFamilies has the expected path; a measurement-only consumer reaches the types | Unit | P0 | FR-021-AC-19 | ✅ Passing |
| TC-245 | The skeleton's Interpretation section and the onboarding skill state that detail from prose estimator or decision_rule moved into typed fields must be carried into the body Interpretation section | Unit | P2 | FR-021-AC-20 | ✅ Passing |
| TC-246 | The MeasurementPlan schema accepts an absent `paired_run`, each relation, and `minimum_pairs` 1 and 5, and refuses an unknown relation, `minimum_pairs` 0, -1 and "2", `within_delta` without `delta`, `delta` with `equal`, extra members and a non-object value | Unit | P0 | FR-034-AC-1 | ✅ `tests/python_port/module.rs` passing |
| TC-244 | The MeasurementPlan schema accepts `cross_profile_comparison` true and false and its absence, and refuses a string, number, null, array or object value | Unit | P0 | FR-033-AC-1 | ✅ `tests/python_port/module.rs` passing |
| TC-247 | The MeasurementPlan schema accepts `statistical_design` with neither, either or both of `population_set` and `population_exempt`, and refuses empty, repeated, empty-string and non-string ids, an extra or missing member, a non-object set, and an empty, blank or non-string exemption | Unit | P0 | FR-035-AC-1 | ✅ `tests/python_port/module.rs` passing |
| TC-248 | Commit grades G, U, B, N, E, the codes X, Y, R and an unrecognized code, a G grade git did not accept, and a non-SSH signature header map to their statuses and reasons; the commit signature header names its format | Unit | P0 | FR-036-AC-9, FR-036-CON-1 | ✅ `tests/signature_verify.rs` passing |
| TC-249 | Each tag outcome (no signature block, non-SSH block, `git verify-tag` exit 0, delegated check success, failure, not started) maps to its status in grading order; a tag object splits at its signature header line | Unit | P0 | FR-036-AC-9, FR-036-CON-1 | ✅ `tests/signature_verify.rs` passing |
| TC-250 | A commit and an annotated tag signed by an allowed key are `signed_valid`; the commit carries its `verified_commit_id` and `%GF` fingerprint and the tag none | Integration | P0 | FR-036-AC-1, FR-036-AC-15, FR-036-CON-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-251 | An unsigned commit and an unsigned annotated tag are `unsigned` with no reason | Integration | P0 | FR-036-AC-2 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-252 | A commit and a tag signed by an unlisted key are `signed_untrusted`; a commit and a tag altered after signing are `signed_bad`; untrusted and bad commit verdicts carry their `verified_commit_id` | Integration | P0 | FR-036-AC-3, FR-036-AC-15 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-253 | A lightweight tag is `unsigned` with reason `lightweight_tag` | Integration | P0 | FR-036-AC-4 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-254 | An unknown revision, a directory that is not a repository and a missing git executable are `unverifiable` with reasons `revision_unresolved`, `repository_unavailable` and `git_not_started` at exit 0 | Integration | P0 | FR-036-AC-5 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-255 | A simulated timeout and an output over the capture bound map to reasons `timeout` and `output_exceeded` | Unit | P0 | FR-036-AC-6 | ✅ `src/signature_verify_host.rs` passing |
| TC-256 | An empty, 257-byte, option-like, whitespace or control-character revision yields `signature_verify_revision_invalid` at exit 2 and does not start git | Integration | P0 | FR-036-AC-7 | ✅ `tests/signature_verify.rs` and `tests/signature_verify_cli.rs` passing |
| TC-257 | An unreadable or non-conforming request, including one without `allowed_signers`, yields the matching machine error at exit 2 | Integration | P0 | FR-036-AC-8 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-258 | An OpenPGP-signed commit and an OpenPGP-signed annotated tag are `unverifiable` with reason `unsupported_signature_format` | Integration | P0 | FR-036-AC-10 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-259 | With `ssh-keygen` absent, a tag git rejected is `unverifiable` with reason `ssh_keygen_not_started`, while unsigned and non-SSH tags need no `ssh-keygen` | Integration | P0 | FR-036-AC-11 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-260 | A tag whose last signature header line is a prefix-only non-SSH header is `unverifiable` with `unsupported_signature_format`, even when the repository config names a `gpg` that reports a trusted good signature | Integration | P0 | FR-036-AC-10, FR-036-CON-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-261 | A commit with an SSH `gpgsig-sha256` header and a PGP `gpgsig` header is `unverifiable` with `unsupported_signature_format` and no fingerprint, under the same lying `gpg` | Integration | P0 | FR-036-AC-10, FR-036-CON-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-262 | A repository with `log.showSignature=true` still grades a valid commit `signed_valid` with its fingerprint | Integration | P0 | FR-036-AC-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-263 | Kind `tag` reports `lightweight_tag` only for a `refs/tags/` ref to a commit; a commit id, branch or `HEAD` is `revision_unresolved` | Integration | P0 | FR-036-AC-4 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-264 | A commit and an annotated tag validly signed by a key the file names are `signed_valid` with mapping `mapped` and the file's principal | Integration | P0 | FR-037-AC-1, FR-037-CON-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-265 | A good signature by an unnamed key on a commit and a tag is `signed_untrusted`, mapping `unmapped`, no principal, even when the committer email equals a principal | Integration | P0 | FR-037-AC-2, FR-037-CON-1 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-266 | A missing, directory, FIFO, over-1-MiB or non-UTF-8 allowed-signers file yields `signature_verify_allowed_signers_invalid` at exit 2 without starting git; a file of exactly 1 MiB is accepted | Integration | P0 | FR-037-AC-3 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-267 | A file whose only line is unparsable is `signed_untrusted`; with a valid line for the signer added it is `signed_valid` with that principal | Integration | P0 | FR-037-AC-4 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-268 | A commit and a tag signed by a key whose entry has an expired `valid-before` are `signed_untrusted`, mapping `unmapped` | Integration | P0 | FR-037-AC-9 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-269 | One trailer yields `present` with its value, two yield both in order, a trailer after a `---` line is read, and a trailer outside the trailer block is not read | Integration | P0 | FR-037-AC-5 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-270 | A message without the trailer is `missing` with no values; an empty trailer is `present` with an empty value | Integration | P0 | FR-037-AC-6, FR-037-CON-2 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-271 | A `signed_bad` and an `unsigned` commit carrying the trailer report its values and keep their status | Integration | P0 | FR-037-AC-7 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-272 | A signed tag's trailer is read from the tag message, not the tagged commit's, despite the signature block | Integration | P0 | FR-037-AC-8 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-273 | Only grade `G` accepted by git with a principal, or an accepted tag with a found principal, is `mapped`; `U` and a rejected-check tag are `unmapped`; others carry no signer | Unit | P0 | FR-037-AC-1, FR-037-AC-2, FR-037-CON-1 | ✅ `tests/signature_verify.rs` passing |
| TC-274 | Parsed trailer output yields `present` values in order (case-insensitive token, trimmed) or `missing`, with an empty value kept | Unit | P0 | FR-037-AC-5, FR-037-AC-6, FR-037-CON-2 | ✅ `tests/signature_verify.rs` passing |
| TC-275 | An object's message is everything after its header block, including after a multi-line signature header | Unit | P0 | FR-037-AC-8 | ✅ `tests/signature_verify.rs` passing |
| TC-276 | Trailer config in the verified repository (`trailer.<token>.key`, `core.commentChar`) neither injects a `Signed-off-meaning` value nor hides a real one | Integration | P0 | FR-037-CON-2 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-277 | With the temporary directory inside the verified repository, whose config maps `fake` to `Signed-off-meaning`, a commit whose only trailer is `fake: injected` reports `missing` | Integration | P0 | FR-037-CON-2 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-278 | With a stand-in `gitsign` exiting 0 for the exact identity and issuer, a CMS-signed commit and annotated tag are `signed_valid` with `signature_kind` `gitsign`, `certificate` and a `gitsign_registry`-sourced mapped signer carrying the registry entry's principal | Integration | P0 | FR-040-AC-1, FR-040-CON-1 | 🚧 |
| TC-279 | The stand-in receives `verify` with the resolved commit id, run in the repository, or `verify-tag` with the fixed snapshot ref name `verified` (for a bare and a `refs/tags/` revision), run in the isolated tag snapshot, the identity and issuer as separate arguments and then `--`, and git is never asked to verify the object | Integration | P0 | FR-040-AC-2 | 🚧 |
| TC-280 | A stand-in that exits 1 for the exact flags and 0 for the wildcard flags yields `signed_untrusted`, `unmapped`, no `certificate`, with `mismatch` `issuer`, `identity` or `identity_and_issuer` in at most four invocations | Integration | P0 | FR-040-AC-3 | 🚧 |
| TC-281 | A stand-in exiting 1 for every call, or 2 or another status at any step, yields `unverifiable` with `gitsign_verification_failed`, never `signed_bad` or `signed_untrusted` | Integration | P0 | FR-040-AC-4 | 🚧 |
| TC-282 | A CMS-signed commit and tag in a request without `gitsign` are `unverifiable` with `gitsign_identity_missing` and the stand-in is never started | Integration | P0 | FR-040-AC-5 | 🚧 |
| TC-283 | With no `gitsign` on `PATH`, a CMS-signed commit and tag with a supplied identity are `unverifiable` with `gitsign_not_started` at exit 0 | Integration | P0 | FR-040-AC-6 | 🚧 |
| TC-284 | A stand-in writing more than 8 MiB yields `unverifiable` with `output_exceeded` | Integration | P0 | FR-040-AC-7 | 🚧 |
| TC-285 | Unsigned and OpenPGP-signed commits and tags keep `unsigned` (no `signature_kind`) and `unsupported_signature_format`, with or without `gitsign` in the request, and the stand-in is never started | Integration | P0 | FR-040-AC-8 | 🚧 |
| TC-286 | A `gitsign` member with a missing field, an empty or oversized value, a leading `-` identity or issuer, a control character, an unknown member other than `principal`, a non-object, `gitsign` without `identity_registry`, `identity_registry` without `gitsign` or a malformed `<rev>:<path>` yields `signature_verify_request_invalid` at exit 2 and does not start git | Integration | P0 | FR-040-AC-11 | 🚧 |
| TC-287 | An SSH-signed commit and tag in a request that carries `gitsign` keep their FR-036 and FR-037 verdict, with `signature_kind` `ssh` and `signer.source` `allowed_signers`, the identity registry is still read and validated, and the stand-in is never started | Integration | P0 | FR-040-AC-12 | 🚧 |
| TC-288 | A gitsign-signed commit and tag with a `Signed-off-meaning:` trailer report it for `signed_valid` and for `unverifiable` verdicts | Integration | P0 | FR-040-AC-13 | 🚧 |
| TC-289 | A `gitsign.*` key in local configuration, an `include.path` file, `config.worktree` or a newline injected through another key's value (also with a long s or Kelvin sign) yields `unverifiable` with `gitsign_repository_config` without starting the stand-in; an unrelated section proceeds; git is asked the unscoped `.*` query | Integration | P0 | FR-040-AC-17, FR-040-CON-1 | 🚧 |
| TC-290 | The stand-in's environment holds exactly `PATH`, `HOME`, `GIT_CONFIG_NOSYSTEM` and `GIT_CONFIG_GLOBAL` although the parent sets `SIGSTORE_ROOT_FILE`, `GITSIGN_FULCIO_ROOT`, `TUF_ROOT` and `GIT_DIR` | Integration | P0 | FR-040-AC-18 | 🚧 |
| TC-291 | A lightweight tag is `unsigned` with `lightweight_tag`; a tag object id, branch, unknown ref, `^{tag}` revision or `refs/tags/--help` tag name is `unverifiable` with `revision_unresolved`, without starting the stand-in | Integration | P0 | FR-040-AC-19 | 🚧 |
| TC-292 | Against real gitsign v0.18.0 and available Sigstore trust services, a public gitsign-signed commit and annotated tag are `signed_valid` for the true identity and issuer; record tool version, object ids, identity, issuer and trust-service outcome | Integration | P2 | FR-040-AC-15 | ✅ `tests/signature_verify_gitsign.rs::tc_292_real_gitsign_verifies_a_public_signed_commit_and_tag`; rerun 2026-11-27, feature-enabled gitsign binary 35/35 passed, zero ignored. gitsign v0.18.0; public fixture operatorequals/gitsign-action; commit f8c4e283096b88490cb3f3c577a4fba624aac90b; tag object 463a0f8e1d7d06e6aa40f4975a0344d8fa627fe5 (`v0.2.0`); identity `john.torakis@gmail.com`; GitHub OAuth OIDC issuer; Sigstore trust returned `signed_valid`. Raw repository and issuer URIs are retained in the PLAT-1962 execution comment. Quoin run evidence: spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-1013 | Against real gitsign v0.18.0 and available Sigstore trust services, the same public signed commit and annotated tag with a wrong identity are `signed_untrusted` with `mismatch` `identity` | Integration | P2 | FR-040-AC-15 | ✅ `tests/signature_verify_gitsign.rs` (`tc_292 -- --ignored`); live run PASSED against gitsign v0.18.0 (EA-129, PR 295) |
| TC-1014 | Against real gitsign v0.18.0 and available Sigstore trust services, the same public signed commit and annotated tag with a wrong issuer are `signed_untrusted` with `mismatch` `issuer` | Integration | P2 | FR-040-AC-15 | ✅ `tests/signature_verify_gitsign.rs` (`tc_292 -- --ignored`); live run PASSED against gitsign v0.18.0 (EA-129, PR 295) |
| TC-1015 | Against real gitsign v0.18.0, changing the signed message of a public signed annotated tag while retaining its original signature is `unverifiable` with `gitsign_verification_failed`; record the original and changed object ids | Integration | P2 | FR-040-AC-20 | ✅ `tests/signature_verify_gitsign.rs` (`tc_292 -- --ignored`); live run PASSED against gitsign v0.18.0 with the changed tag object (EA-129, PR 295) |
| TC-1016 | A missing gitsign executable yields `unverifiable` with `gitsign_not_started`; an executable run with unavailable trust service/network yields `unverifiable` and an unavailable live-case result, never a passing interoperability result | Integration | P2 | FR-040-AC-20 | 🚧 `tests/signature_verify_gitsign.rs`; live execution unavailable in the current environment, not passing evidence |
| TC-293 | The gitsign classifier maps exit 0; 1 then wildcard 1; 1 then wildcard 0 with each issuer and identity probe result; exit 2; other statuses; a signal; not started; timeout; cut short; no identity; and a repository `gitsign.*` key, a snapshot that cannot be made, a stored object that does not re-hash and a snapshot ref that changed to their statuses, mismatches and reasons, asking for no more than four probes and none when it must not run | Unit | P0 | FR-040-AC-10, FR-040-CON-1 | 🚧 |
| TC-294 | A CMS `gpgsig` header (including trailing characters on its line) is CMS, a commit mixing CMS and SSH headers is unsupported, and a tag splits at a CMS header | Unit | P0 | FR-040-AC-9 | 🚧 |
| TC-295 | A simulated timeout, oversized output and unstartable `gitsign` and a signal-ended run are observed as the timed-out, cut-short, not-started and signaled runs | Unit | P0 | FR-040-AC-7 | 🚧 |
| TC-296 | The `gitsign` identity accepts values up to 256 bytes and refuses empty, oversized, control-character and leading-`-` identity and issuer values | Unit | P0 | FR-040-AC-11 | 🚧 |
| TC-297 | A relative `PATH` entry holding a `gitsign` or `git` inside the verified repository never supplies it: the absolute programs run, and with none the verdict is `gitsign_not_started` | Integration | P0 | FR-040-AC-6, FR-040-CON-1 | 🚧 |
| TC-298 | Config output is read line by line for a first token starting `gitsign.`, ASCII case-insensitively, or holding a non-ASCII byte before its first `.` (long s, Kelvin sign), and a `gitsign.` text elsewhere in a line is not a key | Unit | P0 | FR-040-AC-17 | 🚧 |
| TC-299 | On the SSH path, a relative `PATH` entry holding a `git` and an `ssh-keygen` inside the verified repository never supplies either, including the `ssh-keygen` git starts; with only that entry the command reports `git_not_started` | Integration | P0 | FR-036-AC-1, FR-036-CON-1 | 🚧 |
| TC-300 | The Rust fixture, run through `producer-execute` with the Syft request, completes and its CycloneDX artifact holds the declared package count; executable version, request producer version and CycloneDX tool metadata agree with the supported-release pin | Integration | P0 | FR-038-AC-1, FR-038-AC-10, FR-039-AC-1, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-301 | The npm fixture's artifact holds the declared package count with npm purls; executable version, request producer version and CycloneDX tool metadata agree with the supported-release pin | Integration | P0 | FR-038-AC-10, FR-039-AC-2, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-302 | The Python fixture's artifact holds the declared package count with PyPI purls; executable version, request producer version and CycloneDX tool metadata agree with the supported-release pin | Integration | P0 | FR-038-AC-10, FR-039-AC-3, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-303 | The container archive, scanned through an `oci-archive:` selector, holds the declared package count as library components named for the declared packages, with no operating-system or file component; executable version, request producer version and CycloneDX tool metadata agree with the supported-release pin | Integration | P0 | FR-038-AC-2, FR-038-AC-10, FR-039-AC-4, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-304 | A `.syft.yaml` and `.syft/config.yaml` planted inside `scan/` and an earlier SBOM and cache under `out/` do not change the produced components; the exact executable release, request version and CycloneDX Syft metadata identify the supported release | Integration | P0 | FR-038-AC-7, FR-038-AC-10, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-305 | A missing Syft executable yields `unavailable` and no artifact | Integration | P0 | FR-038-AC-3, FR-039-AC-6 | ✅ `tests/syft_producer_cli.rs` passing (Linux) |
| TC-306 | A non-zero exit yields `failed` and a one-second timeout yields `timed_out`, each with no artifact | Integration | P0 | FR-038-AC-4, FR-039-AC-6 | ✅ `tests/syft_producer_cli.rs` passing (Linux) |
| TC-307 | A stale file at the SBOM path is removed and absent from a failed result | Integration | P0 | FR-038-AC-6 | ✅ `tests/syft_producer_cli.rs` passing (Linux) |
| TC-308 | The Syft request has one `-o cyclonedx-json=` pair, the defined arguments, environment, inputs, stdin, outputs and containment, and validates against the published request schema | Unit | P0 | FR-038-AC-5, NFR-006-AC-2 | ✅ `tests/syft_producer_cli.rs` passing |
| TC-309 | `make syft-integration` with `EA_TEST_SYFT` unset, relative or not executable exits non-zero with a message naming the variable | Unit | P0 | FR-038-AC-8, FR-038-CON-1, FR-039-AC-5 | ✅ `tests/syft_producer_cli.rs` passing |
| TC-310 | The approval decision is exercised for every combination of signature status, signer mapping (`mapped` or `unmapped`), both bindings (or an unreadable message) and meaning presence without starting a process, and `approved` is returned for exactly one combination, whether or not a signing time is supplied | Property | P0 | FR-041-AC-9, FR-041-AC-19, FR-041-CON-1 | 🚧 |
| TC-311 | The signature status decides before the record binding and the binding before the meaning; the approved result carries the principal, the meaning values in order and the signature kind | Unit | P0 | FR-041-AC-9 | 🚧 |
| TC-312 | A validly signed tag with an unreadable message decides `unverifiable` with reason `trailer_unreadable`, and an unverifiable verdict's reason is carried unchanged | Unit | P0 | FR-041-AC-15, FR-041-AC-6 | 🚧 |
| TC-313 | A record trailer is `missing`, `match`, `mismatch` (byte-exact, no case folding or trimming) or `repeated` (any values, one equal included) | Unit | P0 | FR-041-AC-3, FR-041-AC-2 | 🚧 |
| TC-314 | Trailer values are read from `git interpret-trailers --parse` output by an ASCII case-insensitive token, trimmed of ASCII whitespace only | Unit | P0 | FR-041-AC-3 | 🚧 |
| TC-315 | A record id or digest is non-empty, at most 256 bytes, free of control characters and not option-like | Unit | P0 | FR-041-AC-10 | 🚧 |
| TC-316 | A mapped, validly signed annotated tag whose message binds the record and carries `Signed-off-meaning` values is `approved` with `approver`, `meaning` in order, `signature_kind` `ssh` and the tag name, for a bare and a `refs/tags/` name; the result is one JSON line at exit 0 | Integration | P0 | FR-041-AC-1, FR-041-AC-11, FR-041-CON-1 | 🚧 |
| TC-317 | A validly signed tag whose trailers name another record yields `wrong_record` with the `signature` verdict that `signature-verify` yields for the same tag | Integration | P0 | FR-041-AC-11 | 🚧 |
| TC-318 | A digest differing by one character is `wrong_record` with `binding.record_digest` `mismatch` and no approval members; a tag edited after signing is `signed_bad` | Integration | P0 | FR-041-AC-2 | 🚧 |
| TC-319 | An id mismatch, a missing trailer and a repeated trailer (equal values, one wrong value, case-variant keys) each yield `wrong_record` with the binding `mismatch`, `missing` or `repeated` | Integration | P0 | FR-041-AC-3 | 🚧 |
| TC-320 | A good signature by a key the allowed-signers file does not name is `untrusted_signer` with no approver and an unmapped `signed_untrusted` signature | Integration | P0 | FR-041-AC-4 | 🚧 |
| TC-321 | A bound tag without `Signed-off-meaning`, or whose trailer value is empty, whitespace-only, repeated empty or beside a non-blank value, is `meaning_missing` with no meaning | Integration | P0 | FR-041-AC-5 | 🚧 |
| TC-322 | A tag edited after signing, an unsigned annotated tag, a lightweight tag and a name resolving to no tag, a branch or a commit are `signed_bad`, `unsigned`, `unsigned` with `lightweight_tag` and `unverifiable`, never `approved` | Integration | P0 | FR-041-AC-6 | 🚧 |
| TC-323 | Record trailers in the tagged commit's message do not bind (`missing`, `wrong_record`); a branch naming a signed commit or a signed merge commit is `unverifiable` with `revision_unresolved` | Integration | P0 | FR-041-AC-7 | 🚧 |
| TC-324 | A tag message of only trailer lines binds nothing (`missing` for both, `wrong_record`); the same trailers after a subject paragraph are `match` | Integration | P0 | FR-041-AC-13 | 🚧 |
| TC-325 | The result echoes the request's `allowed_signers` for every status, a key mapped by the caller's own file names that file's principal, and another file naming a different principal for the same key yields a different `approver` under a different `trust`; with `gitsign` the result also carries `identity_registry` and the resolved `identity_registry_commit`, and carries none when the revision did not resolve | Integration | P0 | FR-041-AC-14 | 🚧 |
| TC-326 | With git unable to read the tag message, a validly signed tag is `unverifiable` with reason `trailer_unreadable` and no binding | Integration | P0 | FR-041-AC-15 | 🚧 |
| TC-327 | Unknown members, a wrong protocol, a bad record id or digest, relative paths, an option-like or spaced tag, an invalid `gitsign` member and a `gitsign` and `identity_registry` mismatch yield `approval_verify_request_invalid`; unreadable JSON, an invalid allowed-signers file, a `principal` in `gitsign` and an unusable identity registry yield their codes, all at exit 2 and none starting a signature verifier | Integration | P0 | FR-041-AC-10 | 🚧 |
| TC-328 | With a stand-in `gitsign` accepting the identity and issuer, a CMS-signed tag with matching trailers is `approved` with `signature_kind` `gitsign`, the identity-registry entry's principal as `approver` and the `gitsign` and `identity_registry` trust echoed | Integration | P0 | FR-041-AC-8 | 🚧 |
| TC-329 | A stand-in rejecting the exact identity yields `untrusted_signer`; a CMS-signed tag with no `gitsign` member yields `unverifiable` with `gitsign_identity_missing` | Integration | P0 | FR-041-AC-8 | 🚧 |
| TC-330 | A validly signed tag whose message holds a NUL byte or git's trailer output is not valid UTF-8 is `unverifiable` with reason `trailer_unreadable`, not `approved`, even when the truncated or lossily decoded value equals the request | Integration | P0 | FR-041-AC-15, FR-041-CON-1 | 🚧 |
| TC-331 | The tagger line gives a UTC instant from its epoch whatever the zone (epoch 0, a leap day and the last accepted instant included), and a malformed epoch, zone, extra field or missing email gives none | Unit | P0 | FR-041-AC-16, FR-041-AC-17 | 🚧 |
| TC-332 | Only the single tagger header counts: a tagger-shaped message line, two tagger headers, non-UTF-8 and empty objects give none | Unit | P0 | FR-041-AC-17, FR-041-CON-3 | 🚧 |
| TC-333 | The pure decision gives an approval the time and source, or `signed_at_missing`, and a non-approved decision carries no approval members | Unit | P0 | FR-041-AC-16, FR-041-AC-18, FR-041-AC-19 | 🚧 |
| TC-334 | An SSH approval created with `+0530` and `-0800` tagger dates reports the person, meaning and the UTC `signed_at` with source `tagger_date`, and `signature-verify` output for the same tag has no time member | Integration | P0 | FR-041-AC-16, FR-041-AC-21 | 🚧 |
| TC-335 | `wrong_record`, `untrusted_signer` and `meaning_missing` results carry no signing-time member | Integration | P0 | FR-041-AC-19 | 🚧 |
| TC-336 | A stand-in gitsign approval reports its tagger date as `signed_at` with source `tagger_date`, and a rejected identity is `untrusted_signer` without a time | Integration | P0 | FR-041-AC-20 | 🚧 |
| TC-337 | An approval whose tag has no tagger line or an unparseable one is still `approved` with `signed_at_missing` and neither `signed_at` nor `signed_at_source` | Integration | P0 | FR-041-AC-18, FR-041-CON-3 | 🚧 |
| TC-338 | The composed tag message is a subject paragraph, a blank line and the three trailers in order, and the trailer reader reads the record id, digest and meaning back exactly | Unit | P0 | FR-042-AC-3, FR-042-AC-12 | 🚧 |
| TC-339 | A meaning is non-empty, at most 256 bytes, free of control characters and of leading or trailing ASCII whitespace; a record id or digest that a trailer would not read back unchanged is refused | Unit | P0 | FR-042-AC-4, FR-042-AC-12 | 🚧 |
| TC-340 | The signing decision refuses every combination of `gpg.format`, `user.signingkey`, `gpg.ssh.defaultKeyCommand` and `gpg.x509.program` except `ssh` with a key or key command and `x509` with a program, and names the setting | Property | P0 | FR-042-AC-6, FR-042-AC-12 | 🚧 |
| TC-341 | With an SSH signing configuration, the created tag verifies as `approved` under `approval-verify` with the approver, meaning and `ssh` kind, the requested digest verbatim, and a message of subject then the three trailers; one `created` line at exit 0 | Integration | P0 | FR-042-AC-1, FR-042-AC-3 | 🚧 |
| TC-342 | With `gpg.format=x509` and a stand-in signing program, the created tag verifies as `approved` with `signature_kind` `gitsign` under the stand-in `gitsign`, and git started the stand-in signing program | Integration | P0 | FR-042-AC-2 | 🚧 |
| TC-343 | A missing, empty, padded, control-character or over-long meaning is `approval_tag_request_invalid` and writes no tag | Integration | P0 | FR-042-AC-4 | 🚧 |
| TC-344 | The tag is signed by the key the configuration names and by no other, a configured remote receives nothing, the configuration files are unchanged and no other ref changes | Integration | P0 | FR-042-AC-5, FR-042-CON-1 | 🚧 |
| TC-345 | With `gpg.format` unset, `openpgp` or `ssh` without a key or `x509` without a program, the command is `approval_tag_signing_unconfigured`, names `gpg.format` or `user.signingkey`, exits 2 and writes no tag | Integration | P0 | FR-042-AC-6 | 🚧 |
| TC-346 | A missing, non-regular, oversized, non-JSON, non-object, schema 1, other-type, other-id or approval-policy-less record file is `approval_tag_record_unresolved` and writes no tag | Integration | P0 | FR-042-AC-7 | 🚧 |
| TC-347 | An invalid, `refs/`-prefixed, revision-resolving (`HEAD`, `@`) or existing tag name and an unresolvable revision are refused with their codes; an existing tag keeps its object | Integration | P0 | FR-042-AC-8 | 🚧 |
| TC-348 | Unknown members, a wrong protocol, relative paths, an option-like or spaced tag or revision and a bad record id or digest are `approval_tag_request_invalid`; unreadable JSON is `approval_tag_request_unreadable`; none starts git | Integration | P0 | FR-042-AC-9 | 🚧 |
| TC-349 | A relative `PATH` entry holding a `git` or a signing program in the repository is never run, and with only relative entries the command is `approval_tag_git_unavailable` | Integration | P0 | FR-042-AC-10 | 🚧 |
| TC-350 | A signing program that exits nonzero, a missing SSH key file and a locked SSH key with no agent are `approval_tag_create_failed` at exit 2 and leave no tag | Integration | P0 | FR-042-AC-11 | 🚧 |
| TC-351 | The trail order is by claimed time ascending, then absent times, then tag name in byte order, whatever the input order; a tag names the record when any `Approved-Record-Id` value equals the id byte for byte (repeated, different and case-variant values included) | Unit | P0 | FR-043-AC-12, FR-043-AC-5 | 🚧 |
| TC-352 | An approval and a later revocation meaning of one record are both listed `approved`, oldest first by claimed time, even when created or named in the opposite order | Integration | P0 | FR-043-AC-1, FR-043-CON-3 | 🚧 |
| TC-353 | A bad-signature tag, an unmapped-signer tag, a different-digest tag and a tag without a meaning, all naming the record, are listed with `signed_bad`, `untrusted_signer`, `wrong_record` and `meaning_missing` | Integration | P0 | FR-043-AC-2, FR-043-CON-3 | 🚧 |
| TC-354 | Tags naming a different record, lightweight tags and annotated tags without the id trailer are not listed | Integration | P0 | FR-043-AC-3 | 🚧 |
| TC-355 | Each entry equals the `approval-verify` result for the same tag less the request echo, plus `claimed_at` and `object` | Integration | P0 | FR-043-AC-4, FR-043-CON-1 | 🚧 |
| TC-356 | Entries without a readable tagger date follow timed entries ordered by tag name, and `claimed_at` is reported for every status | Integration | P0 | FR-043-AC-5 | 🚧 |
| TC-357 | More than 10000 refs under `refs/tags` yields `truncated` true with `tag_limit` and `considered` 10000; a small trail yields `truncated` false | Integration | P0 | FR-043-AC-6 | 🚧 |
| TC-358 | A tag named `--help`, a revision-like name and a name with quote, dollar and semicolon characters are listed correctly and nothing runs | Integration | P0 | FR-043-AC-7 | 🚧 |
| TC-359 | A validly signed tag whose message holds a NUL byte is listed in `unreadable` with reason `trailer_unreadable`, is not an entry, and the result is not `complete` | Integration | P0 | FR-043-AC-8 | 🚧 |
| TC-360 | `--format table` prints a header, one row per entry in trail order, one row per unreadable tag and the final count line at exit 0 | Integration | P0 | FR-043-AC-9 | 🚧 |
| TC-361 | Invalid requests, an invalid allowed-signers file, a `gitsign` `principal`, an unusable identity registry and a path that is not a git repository yield their `approval_trail_*` codes at exit 2, the last with or without `gitsign` yielding `approval_trail_repository_unavailable` | Integration | P0 | FR-043-AC-10 | 🚧 |
| TC-362 | With a stand-in `gitsign`, a CMS-signed tag naming the record is listed `approved` with `signature_kind` `gitsign`, and a rejected identity is listed `untrusted_signer` | Integration | P0 | FR-043-AC-11 | 🚧 |
| TC-363 | An annotated tag whose ref name holds a non-UTF-8 byte is listed in `unreadable` with an escaped name, `tag_escaped`, the raw name in `tag_hex` and reason `tag_name_not_utf8` | Integration | P0 | FR-043-AC-14 | 🚧 |
| TC-364 | A 9 MB tag naming the record with a `revoked` meaning is listed in `unreadable` with reason `output_exceeded`, as `approval-verify` reports it `unverifiable` | Integration | P0 | FR-043-AC-15 | 🚧 |
| TC-365 | With the total time expired the trail has no entries, `truncated` true, `time_limit`, `considered` counting only the refs reached, and `complete` false | Unit | P0 | FR-043-AC-16 | 🚧 |
| TC-366 | Every entry carries the verified tag object id, equal for two ref names of one object | Integration | P0 | FR-043-AC-17 | 🚧 |
| TC-367 | The table replaces escape, C1, bidirectional and zero-width characters in a tag name or meaning | Integration | P0 | FR-043-AC-18 | 🚧 |
| TC-368 | A pandoc stand-in request over the fixture Markdown completes with one `document` artifact | Integration | P0 | FR-045-AC-1 | ✅ |
| TC-369 | A pandoc request writing `typ/document.typ` then a typst request compiling it, over one capability root, each complete with one `document` artifact | Integration | P0 | FR-045-AC-2 | ✅ |
| TC-370 | A missing pandoc or typst executable yields `unavailable`, no artifact and the echoed producer name and executable; a directory yields `refused` | Integration | P0 | FR-045-AC-3 | ✅ |
| TC-371 | A converter exiting 7 with a stderr message yields `failed` with the exit code and the stderr bytes retained | Integration | P0 | FR-045-AC-4 | ✅ |
| TC-372 | A converter exiting 0 without writing the required output yields `failed` and no artifact | Integration | P0 | FR-045-AC-4 | ✅ |
| TC-373 | The converter requests pass the published request schema and carry the defined caller, environment, inputs, stdin, outputs, containment, cancellation and arguments | Unit | P0 | FR-045-AC-5 | ✅ |
| TC-374 | Real pandoc converts the fixture to a DOCX zip whose `word/document.xml` holds the fixture headings and code text | Integration | P0 | FR-045-AC-6 | 🚧 |
| TC-375 | Real pandoc and typst convert the fixture to a PDF starting with `%PDF` | Integration | P0 | FR-045-AC-6 | 🚧 |
| TC-376 | `make converter-integration` with `EA_TEST_PANDOC` or `EA_TEST_TYPST` unset, relative or not executable exits non-zero with a message naming the variable | Unit | P0 | FR-045-AC-6, FR-045-CON-1 | ✅ |
| TC-377 | The licence-bearing npm fixture, run through `producer-execute` with the Syft request, yields the declared package count with the licence field and text the expected-result file names per purl, and no `licenses` on the unlicensed entry; tool provenance agrees with the supported-release pin | Integration | P0 | FR-038-AC-10, FR-039-AC-8, FR-039-AC-9 | ✅ Real Syft 1.57.1; feature-enabled SUITE-004 run on 2026-11-27 recorded 12 passed, 0 failed, 0 ignored. Real-tool evidence: SUITE-004 at spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json; candidate Syft binary 12 passed, OSV binary 11 passed; no ignored tests.|
| TC-378 | The Baseline skeleton validates against the Baseline schema and its items carry each of the three kinds | Unit | P0 | FR-046-AC-1 | ✅ `tests/semantic_exports.rs` passing |
| TC-379 | The Baseline schema refuses an unknown member, an empty `items`, an identical repeated item, an absolute path, a path with `..`, `.`, an empty segment, a glob, a control character or a leading-space segment, and an unknown `kind`; a repeated `path` with a different `kind` is the resolution's refusal | Unit | P0 | FR-046-AC-2 | ✅ `tests/semantic_exports.rs` passing |
| TC-380 | A tag signed by the key mapped to the record's `decision_owner`, on a single-child release commit that adds only the record and the snapshot over a Baseline whose items are all present, is `released` with approver, meaning, signing time, release, baseline items and accepted anomalies; the tag's tree differs from the baseline by those two paths | Integration | P0 | FR-047-AC-1, FR-051-AC-1 | ✅ `tests/release_verify_cli.rs` passing |
| TC-381 | A tag whose message carries the `git-blob:` id of an earlier version of the record, moved to the recommitted release commit, is `not_released` with FR-041 `wrong_record` and `binding.record_digest` `mismatch` | Integration | P0 | FR-047-AC-2, FR-067-AC-2 | ✅ `tests/release_verify_cli.rs::tc_381_a_record_edited_after_the_message_was_composed_is_the_wrong_record` asserts no release and passes the exact result through the workflow, which exits 1 with `release_verify_status=not_released` before upload |
| TC-382 | A tag signed by a mapped principal other than the `decision_owner` is `not_released` with `decision_owner_mismatch` and no `release` member | Integration | P0 | FR-047-AC-3 | ✅ `tests/release_verify_cli.rs` passing |
| TC-383 | An unsigned annotated tag is `not_released` carrying FR-041 status `unsigned` | Integration | P0 | FR-047-AC-4, FR-067-AC-2 | ✅ `tests/release_verify_cli.rs::tc_383_an_unsigned_annotated_tag_is_unsigned` asserts no release and passes the exact result through the workflow, which exits 1 with `release_verify_status=not_released` before upload |
| TC-384 | A lightweight tag is `not_released` carrying FR-041 status `unsigned` | Integration | P0 | FR-047-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-385 | A signed tag edited after signing is `not_released` carrying FR-041 status `signed_bad` | Integration | P0 | FR-047-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-386 | A good signature by a key the allowed-signers file does not map is `not_released` carrying FR-041 status `untrusted_signer` | Integration | P0 | FR-047-AC-4, FR-067-AC-2 | ✅ `tests/release_verify_cli.rs::tc_386_a_good_signature_by_an_unmapped_key_is_an_untrusted_signer` asserts no release and passes the exact result through the workflow, which exits 1 with `release_verify_status=not_released` before upload |
| TC-387 | A tag with no `Signed-off-meaning` trailer is `not_released` carrying FR-041 status `meaning_missing` | Integration | P0 | FR-047-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-388 | A baseline commit not in the repository is `not_released` with exactly `baseline_commit_unknown` | Integration | P0 | FR-047-AC-5 | ✅ `tests/release_verify_cli.rs` passing |
| TC-389 | A baseline item absent at the baseline commit but present in the working tree is `not_released` with `baseline_item_absent` and the path named in `absent_items` | Integration | P0 | FR-047-AC-5, FR-046-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-390 | A baseline item modified in the working tree is still present at the baseline commit, the release is `released`, and the working tree, index and refs are unchanged by the command | Integration | P0 | FR-046-AC-4, FR-046-AC-5 | ✅ `tests/release_verify_cli.rs` passing |
| TC-391 | A Baseline file absent at the baseline commit is `not_released` with exactly `baseline_file_absent` and no item list | Integration | P0 | FR-047-AC-5, FR-046-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-392 | A Baseline file with invalid frontmatter is `not_released` with exactly `baseline_file_invalid` | Integration | P0 | FR-047-AC-5, FR-046-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-393 | A Baseline file that lists one path twice, with different kinds, is `not_released` with exactly `baseline_file_invalid` | Integration | P0 | FR-046-AC-6, FR-047-AC-5 | ✅ `tests/release_verify_cli.rs` passing |
| TC-394 | Two releases of Baselines whose item contents differ report the two baseline commit hashes git gives, and an item carries only its path and kind | Integration | P0 | FR-046-AC-3, FR-049-AC-1 | ✅ `tests/release_verify_cli.rs` passing |
| TC-395 | A signed release tag on a two-parent merge commit is `not_released` with `release_commit_not_child_of_baseline` and exposes no release statement | Integration | P0 | FR-047-AC-6, FR-067-AC-8 | ✅ `tests/release_verify_cli.rs` passing |
| TC-396 | A release commit whose single parent is a different commit is `not_released` with exactly `release_commit_not_child_of_baseline` | Integration | P0 | FR-047-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-397 | A release commit whose parent is a descendant of the baseline commit is `not_released` with exactly `release_commit_not_child_of_baseline` | Integration | P0 | FR-047-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-398 | A release commit that also changes a further path is `not_released` with exactly `release_commit_changes_other_paths` | Integration | P0 | FR-047-AC-6, FR-051-AC-3 | ✅ `tests/release_verify_cli.rs` passing |
| TC-399 | A release commit that modifies a record file already present at the baseline is `not_released` with exactly `release_commit_record_not_added` | Integration | P0 | FR-047-AC-6, FR-051-AC-8 | ✅ `tests/release_verify_cli.rs` passing |
| TC-400 | A release commit that does not add the snapshot, signed by a mapped person who is not the decision owner, reports `release_commit_snapshot_not_added` and `decision_owner_mismatch` together | Integration | P0 | FR-051-AC-2 | ✅ `tests/release_verify_cli.rs` passing |
| TC-401 | A snapshot present only in the working tree, or added in a later commit, is `release_commit_snapshot_not_added` | Integration | P0 | FR-051-AC-3 | ✅ `tests/release_verify_cli.rs` passing |
| TC-402 | A `snapshot_path` that is a Baseline item, the Baseline file or an earlier snapshot at the baseline commit is `snapshot_path_present_at_baseline`, and the modified file is not reported as added | Integration | P0 | FR-047-AC-6, FR-051-AC-8 | ✅ `tests/release_verify_cli.rs` passing |
| TC-403 | A record path missing at the release commit is `not_released` with exactly `record_unreadable` and no `approval` member | Integration | P0 | FR-047-AC-7 | ✅ `tests/release_verify_cli.rs` passing |
| TC-404 | A record with an extra member, no frontmatter, another type, a bad id, an empty owner, a short commit or no `snapshot_path` is `not_released` with exactly `record_invalid` and no `approval` member | Integration | P0 | FR-047-AC-7 | ✅ `tests/release_verify_cli.rs` passing |
| TC-405 | A `snapshot_path` equal to the record path, absolute, with `..`, a glob, a control character or a leading-space segment is `record_invalid` with no `approval` member | Integration | P0 | FR-051-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-406 | A record edited or removed in the working tree after tagging does not change the verdict | Integration | P0 | FR-047-AC-8 | ✅ `tests/release_verify_cli.rs` passing |
| TC-407 | A signed commit, a note, a merge commit or a commit id carrying the record trailers is never `released` | Integration | P0 | FR-047-AC-9 | ✅ `tests/release_verify_cli.rs` passing |
| TC-408 | The `approval` member equals the `approval-verify` output for the same tag, record id and digest | Integration | P0 | FR-047-AC-10 | ✅ `tests/release_verify_cli.rs` passing |
| TC-409 | Unknown or attestation members, a wrong protocol, relative paths, an option-like or spaced tag, an unsafe record path and an invalid `gitsign` member yield `release_verify_request_invalid`; unreadable JSON and an invalid allowed-signers file yield their codes, all at exit 2 without starting git | Integration | P0 | FR-047-AC-10, FR-053-AC-2 | ✅ `tests/release_verify_cli.rs` passing |
| TC-410 | Attestation files in the working tree or a later commit leave a released result unchanged, and the same release commit under an unsigned tag is never released | Integration | P0 | FR-053-AC-1 | ✅ `tests/release_verify_cli.rs` passing |
| TC-411 | A snapshot whose bytes are not JSON leaves the verdict `released` and the result members unchanged, and the only snapshot member is the recorded path | Integration | P0 | FR-051-AC-5, FR-051-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-412 | The released result carries every member a consumer retains in one result, and is identical with only git and ssh-keygen on the path | Integration | P0 | FR-049-AC-1, FR-049-AC-2 | ✅ `tests/release_verify_cli.rs` passing |
| TC-415 | The decision is exercised over every combination of the FR-041 status, the owner match, the Baseline state and the release commit facts without any process, and `released` is returned for exactly one | Property | P0 | FR-047-AC-12, FR-047-CON-1, NFR-007-AC-1 | ✅ `tests/release.rs` passing |
| TC-416 | The path rules refuse an empty, absolute, trailing-slash, empty-segment, `.`, `..`, glob, backslash, control-character and leading-space-segment path | Unit | P0 | FR-047-AC-10 | ✅ `tests/release.rs` passing |
| TC-417 | The frontmatter is the block between the first two fences and nothing else | Unit | P0 | FR-047-AC-7 | ✅ `tests/release.rs` passing |
| TC-418 | Each failed fact gives its own reason and no other | Unit | P0 | FR-047-AC-5, FR-047-AC-6 | ✅ `tests/release.rs` passing |
| TC-419 | A status other than `approved` is always the first reason and `approved` is never listed | Property | P0 | FR-047-AC-12, FR-047-CON-1 | ✅ `tests/release.rs` passing |
| TC-420 | The Release skeleton validates, `accepted_anomalies` may be absent, and a missing `snapshot_path` is refused | Unit | P0 | FR-047-AC-7, FR-051-AC-4 | ✅ `tests/semantic_exports.rs` passing |
| TC-421 | The Release schema refuses an unknown member, a malformed `baseline`, and an empty, absolute, `..` or glob `snapshot_path` | Unit | P0 | FR-047-AC-7, FR-051-AC-4 | ✅ `tests/semantic_exports.rs` passing |
| TC-422 | The Release schema is closed and has no score, decision or approval member | Unit | P0 | FR-047-AC-7 | ✅ `tests/semantic_exports.rs` passing |
| TC-423 | A replace ref forging the record blob does not change the record read under a valid signature | Integration | P0 | FR-047-AC-13 | ✅ `tests/release_verify_cli.rs` passing |
| TC-424 | A replace-graft or a grafts file cannot turn a merge release commit into a child of the baseline | Integration | P0 | FR-047-AC-13 | ✅ `tests/release_verify_cli.rs` passing |
| TC-425 | A git that exits 3 on every call, and a directory that is not a repository, yield `release_verify_git_failed` at exit 2 and no reason; a tag naming nothing is `record_unreadable` | Integration | P0 | FR-047-AC-13 | ✅ `tests/release_verify_cli.rs` passing |
| TC-426 | A non-UTF-8 path in the release commit is not mistaken for a snapshot path containing U+FFFD | Integration | P0 | FR-047-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-427 | A Baseline with 1025 items is `baseline_file_invalid` | Integration | P0 | FR-046-AC-6 | ✅ `tests/release_verify_cli.rs` passing |
| TC-428 | A Baseline item spelled as pathspec magic is tested as a literal path: present when it exists, otherwise `baseline_item_absent`, never a git failure | Integration | P0 | FR-046-AC-4 | ✅ `tests/release_verify_cli.rs` passing |
| TC-429 | A commit requested by a symbolic alias and by its object id returns the same full `verified_commit_id`; `git verify-commit` and `%G?` grading use that id | Integration | P0 | FR-036-AC-13, FR-036-AC-15 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-430 | A commit whose object cannot be read after successful resolution is `unverifiable` and carries the resolved id | Integration | P0 | FR-036-AC-15 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-431 | Annotated and lightweight tag verdicts, and an unresolved commit verdict, carry `verified_commit_id: null` | Integration | P0 | FR-036-AC-14, FR-036-AC-15 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-432 | A CMS commit verification passes the resolved full commit id to gitsign and returns the same id | Integration | P0 | FR-036-AC-13, FR-036-AC-15 | ✅ `tests/signature_verify_cli.rs` passing |
| TC-500 | With a previous release tag and a baseline three first-parent commits later, exactly the records added in the range are listed with their adding commits, ordered by `record_id`, `revision`, `commit` | Integration | P0 | FR-052-AC-1 | ✅ `tests/release_history_cli.rs` passing |
| TC-501 | A record added before the previous baseline and a record added then deleted inside the range are not listed | Integration | P0 | FR-052-AC-2 | ✅ `tests/release_history_cli.rs` passing |
| TC-502 | With `previous_release_tag` `null`, every matching file present at the baseline is listed and `previous_release` is `null` | Integration | P0 | FR-052-AC-3 | ✅ `tests/release_history_cli.rs` passing |
| TC-503 | A previous release commit never merged into the baseline's branch still yields the records added after its parent | Integration | P0 | FR-052-AC-4 | ✅ `tests/release_history_cli.rs` passing |
| TC-504 | A two-parent tagged commit, an unknown tag, an unknown baseline and a non-ancestor previous baseline each give their own error code at exit 2 | Integration | P0 | FR-052-AC-5 | ✅ `tests/release_history_cli.rs` passing |
| TC-505 | A record file edited, removed or added in the working tree, or holding invalid JSON, does not change the result | Integration | P0 | FR-052-AC-6 | ✅ `tests/release_history_cli.rs` passing |
| TC-506 | The command leaves refs, index and working tree unchanged; an unknown member, a relative repository or a `-`-leading value is refused before git starts | Integration | P0 | FR-052-AC-7 | ✅ `tests/release_history_cli.rs` passing |
| TC-507 | Two runs over one repository state give byte-identical output | Integration | P0 | FR-052-AC-8 | ✅ `tests/release_history_cli.rs` passing |
| TC-508 | A record merged from a side branch is reported at the merge commit, and a path added twice in the range is reported at the earlier first-parent commit whatever the commit dates | Integration | P0 | FR-052-AC-9 | ✅ `tests/release_history_cli.rs` passing |
| TC-509 | With no previous tag a record present from the root is reported at the first first-parent commit that holds it | Integration | P0 | FR-052-AC-10 | ✅ `tests/release_history_cli.rs` passing |
| TC-510 | Revisions 9 and 10 list in that order, and `x.json.tmp`, `v2.json`, deeper paths, staging directories, leading-zero, zero, fractional and signed revisions are ignored without an error | Integration | P0 | FR-052-AC-11 | ✅ `tests/release_history_cli.rs` passing |
| TC-511 | A branch name, short hash, upper-case hash or over-long hash as `baseline_commit`, and an empty, absolute, `..` or glob `records_dir`, are refused before git starts | Integration | P0 | FR-052-AC-12 | ✅ `tests/release_history_cli.rs` passing |
| TC-512 | A shallow clone, a branch named like a missing tag, a tag on a tree or blob, a branch `refs/tags/v2` and a tag `refs/tags/v3` each give their own error code | Integration | P0 | FR-052-AC-13 | ✅ `tests/release_history_cli.rs` passing |
| TC-513 | The record id is one to 256 bytes and the revision is an unsigned integer from one without leading zeros; other paths are not records | Unit | P0 | FR-052-AC-11 | ✅ `tests/release_history.rs` passing |
| TC-514 | Hashes, records directories and tag names outside the request grammar are not accepted | Unit | P0 | FR-052-AC-12 | ✅ `tests/release_history.rs` passing |
| TC-515 | A previous baseline reachable only through a merge of a release branch is refused with `release_history_previous_not_on_first_parent` | Integration | P0 | FR-052-AC-15 | ✅ `tests/release_history_cli.rs` passing |
| TC-516 | A directory git cannot read yields `release_history_git_failed`, and a replace ref and a graft leave the output byte-identical | Integration | P0 | FR-052-AC-16 | ✅ `tests/release_history_cli.rs` passing |
| TC-517 | A listed record with a revision above `u64::MAX` or a non-UTF-8 `record_id` is `release_history_record_unrepresentable`, and is not once deleted | Integration | P0 | FR-052-AC-17 | ✅ `tests/release_history_cli.rs` passing |
| TC-450 | The release-decision definition leaves both terminal transitions `hitl`, and a run created with an automatic terminal gate is refused with its state unchanged | Integration | P0 | FR-048-AC-1 | ✅ `tests/release_decision_cli.rs` passing |
| TC-451 | With no owner choice the run stays at the gate with no acknowledgement, no Release document, no tag and no ref change | Integration | P0 | FR-048-AC-2 | ✅ `tests/release_decision_cli.rs` passing |
| TC-452 | The presentation lists the baseline commit and items with present or absent, each criterion's evidence status, the SOUP records and report rows and the anomalies; an unsupplied input is `not provided` and an empty supplied anomaly list is supplied and empty | Integration | P0 | FR-048-AC-3 | ✅ `tests/release_decision_cli.rs` passing |
| TC-453 | A release with an unresolved anomaly not named as accepted writes no Release document; naming every id writes `accepted_anomalies` with exactly those ids | Integration | P0 | FR-048-AC-4 | ✅ `tests/release_decision_cli.rs` passing |
| TC-454 | A reject retains the `rejected` outcome and writes no Release document and no tag | Integration | P0 | FR-048-AC-5 | ✅ `tests/release_decision_cli.rs` passing |
| TC-455 | A release emits one terminal event with run id, workflow version, owner, choice and timestamp, repeats idempotently, and the run changes no commit, tag or ref | Integration | P0 | FR-048-AC-6, FR-051-AC-7 | ✅ `tests/release_decision_cli.rs` passing |
| TC-456 | All-bound evidence, an empty anomaly list or a failed input read never produces a release | Integration | P0 | FR-048-AC-7 | ✅ `tests/release_decision_cli.rs` passing |
| TC-457 | A run id reused with a different baseline path, baseline commit, repository, snapshot path or owner is refused without changing the run; an interrupted run resumes without a second binding | Integration | P0 | FR-048-AC-8 | ✅ `tests/release_decision_cli.rs` passing |
| TC-458 | An accepted anomaly id absent from the supplied list is refused; an unreadable or incomplete input file yields `release_input_unreadable` naming the file and leaves the run before the gate | Integration | P0 | FR-048-AC-9 | ✅ `tests/release_decision_cli.rs` passing |
| TC-459 | The emitted record and tag message, committed with the snapshot as one child of the baseline commit and signed by `git tag -s`, yield `released` from `release-verify`, with no git write by the workflow | Integration | P0 | FR-048-AC-10 | ✅ `tests/release_decision_cli.rs` passing |
| TC-460 | A snapshot path that exists at the baseline commit (Baseline file, item or directory) is refused with `snapshot_path_present_at_baseline`, and one that breaks the path rules with `release_snapshot_path_invalid`; neither writes a Release document | Integration | P0 | FR-048-AC-11 | ✅ `tests/release_decision_cli.rs` passing |
| TC-461 | A supplied snapshot file is presented verbatim and unparsed with its snapshot path and retained in the run; an unsupplied one is `not provided` | Integration | P0 | FR-048-AC-12 | ✅ `tests/release_decision_cli.rs` passing |
| TC-462 | A repeated release choice returns the stored document and tag message, and a call whose meaning or accepted anomaly ids differ is refused with `release_decision_changed` and changes no state | Integration | P0 | FR-048-AC-13 | ✅ `tests/release_decision_cli.rs` passing |
| TC-463 | The generic workflow-host and raw ix-flow advances cannot take a release-decision run past `evidence_ready` or to `released` without a retained presentation | Integration | P0 | FR-048-AC-14 | ✅ `tests/release_decision_cli.rs` passing |
| TC-464 | The presentation is bounded as ix-flow prints it (indented, at its depth in an answer): an escaping-heavy or deeply nested input over the bound is refused before any ix-flow mutation, and a presentation just under it stays printable and decidable | Integration | P0 | FR-048-AC-15 | ✅ `tests/release_decision_cli.rs` passing |
| TC-465 | A FIFO or non-UTF-8 input file is refused with `release_input_unreadable` naming the file and does not hang | Integration | P0 | FR-048-AC-15 | ✅ `tests/release_decision_cli.rs` passing |
| TC-466 | Deciding a run id that does not exist is refused with `workflow_run_not_found` and creates no run | Integration | P0 | FR-048-AC-15 | ✅ `tests/release_decision_cli.rs` passing |
| TC-467 | A `record_path` that exists at the baseline commit, or a Baseline item absent at it, refuses the release choice; the reject choice stays available | Integration | P0 | FR-048-AC-16 | ✅ `tests/release_decision_cli.rs` passing |
| TC-468 | A run interrupted at `evidence_ready` resumes to the gate with one presentation and one request item | Integration | P0 | FR-048-AC-8 | ✅ `tests/release_decision_cli.rs` passing |
| TC-469 | A non-empty `unreadable` list of the anomaly report is shown, and each entry must be named as accepted like an unresolved anomaly | Integration | P0 | FR-048-AC-17 | ✅ `tests/release_decision_cli.rs` passing |
| TC-470 | The Rust and JavaScript evaluators agree on `release.presentation_ready` for a release-decision projection with both items, either alone and neither | Integration | P0 | FR-048-AC-14 | ✅ `tests/workflow_invariants_parity.rs` passing |
| TC-471 | After a normal presentation, the generic workflow host and a raw advance cannot take a release-decision run to `released` without the stored release outcome, and nothing changes | Integration | P0 | FR-048-AC-14 | ✅ `tests/release_decision_cli.rs` passing |
| TC-472 | A refused `release` choice on a rejected run changes no state and stores no outcome | Integration | P0 | FR-048-AC-13 | ✅ `tests/release_decision_cli.rs` passing |
| TC-473 | Once the gate is acknowledged, even before the terminal advance, a different meaning is refused and the unchanged choice completes with the stored outcome | Integration | P0 | FR-048-AC-13 | ✅ `tests/release_decision_cli.rs` passing |
| TC-518 | A release statement signed by the `release_attester` workflow called from a tag push `refs/tags/v1.2.0` of the listed source repository verifies against an entry with `source_ref_prefix` `refs/tags/v`; the same signature from ... | Integration | P0 | FR-064-AC-13 | 🚧 |
| TC-519 | A receipt signed by the `receipt_writer` workflow called from the listed source repository's default branch ref verifies against an entry with `source_ref`; the same signature from a tag ref yields `untrusted_signer`; an entry ... | Integration | P0 | FR-064-AC-14 | 🚧 |
| TC-520 | A release or receipt signed through the listed reusable workflow by a caller workflow at another path in the source repository, or from a run whose trigger event is `schedule`, `workflow_dispatch`, `issue_comment` or ... | Integration | P0 | FR-064-AC-15 | 🚧 |
| TC-521 | A release commit with a valid approval statement but an unsigned release tag yields `not_released`, and a signed valid release yields the same `released` result with the statement removed | Integration | P0 | FR-065-AC-1 | 🚧 |
| TC-522 | A release-verify request that offers an approval statement as a member is refused as an invalid request | Integration | P0 | FR-065-AC-2 | 🚧 |
| TC-523 | A workflow-identity policy that lists only the statement writer's identity does not verify a record signed by the publisher's identity, and the reverse holds | Integration | P0 | FR-065-AC-3 | 🚧 |
| TC-524 | Static inspection shows no signing call in the review gate code or the publisher code, and no sink call other than for approval statements in the statement writer code | Static | P0 | FR-065-AC-4 | 🚧 |
| TC-525 | Static inspection shows no code path in the release module that reads an approval statement | Static | P0 | FR-065-AC-5 | 🚧 |
| TC-526 | Before the merge, reviews from three distinct individuals for the required `security`, `technical` and `stakeholder` roles yield `satisfied` with three assignments; omitting the stakeholder review yields `unsatisfied` naming `stakeholder` | Integration | P0 | FR-061-AC-1, FR-065-AC-6 | 🚧 `tests/approval_gate_cli.rs::review_gate_requires_all_three_distinct_roles_before_merge` is in merged #252; not rerun in this spec-only change |
| TC-527 | After the merge, the statements written from those reviews verify, and the verifier's role verdict equals the review gate's verdict for the same policy | Integration | P0 | FR-065-AC-7 | 🚧 |
| TC-528 | A change-assurance record carrying a validly signed approval tag by a person listed in the role policy, and no platform review, yields `unsatisfied` for that person's role | Integration | P0 | FR-065-AC-8 | 🚧 |
| TC-529 | Approval statements are stored and published through the sink interface: a statement for a private repository goes to the private store with no public-log call, and a statement refused by the leak check is sent nowhere public | Integration | P0 | FR-065-AC-9 | 🚧 |
| TC-530 | A fixture release with two artifact files yields exactly four statements; the first three have the two files as subjects at their SHA-256 digests, and the summary has the two files and the release commit | Integration | P0 | FR-066-AC-1 | 🚧 |
| TC-531 | A statement set containing a fifth predicate type is rejected by the set validation | Integration | P0 | FR-066-AC-2 | 🚧 |
| TC-532 | The SBOM statement document equals the CycloneDX document that the Syft stand-in produced through the executor, byte for byte, and no other SBOM tool is invoked | Integration | P0 | FR-066-AC-3 | 🚧 |
| TC-533 | The `release-verify` result for the fixture release is identical with the four statements present and with them removed (FR-053) | Integration | P0 | FR-066-AC-4 | ✅ `cargo test --locked --features full -j 4 --test release_verify_cli tc_533_release_verdict_is_identical_with_the_four_attestation_files_present_or_removed -- --exact --test-threads=4` (1 passed) |
| TC-534 | Changing one artifact file after attestation makes the verification of every statement fail on the subject digest, and a digest supplied by the caller in place of the computed one is ignored | Integration | P0 | FR-066-AC-5 | 🚧 |
| TC-535 | No statement of the set contains the bytes of the snapshot file of the fixture release commit | Integration | P0 | FR-066-AC-6 | 🚧 |
| TC-536 | Static inspection shows the reusable workflow has no build step and receives the artifact files only as a downloaded workflow artifact | Static | P0 | FR-066-AC-7 | 🚧 |
| TC-537 | A fixture release with a tag signed by the record's decision owner, a squash-merged release pull request and a satisfied role evaluation yields the full attestation set | Integration | P0 | FR-067-AC-1 | 🚧 |
| TC-539 | A release whose allowed-signers file is changed on the tag's commit but not on the protected base branch is verified against the base branch's file | Integration | P0 | FR-067-AC-3 | ✅ `tests/release_attestation_fr067.rs` passing |
| TC-540 | A release with a valid tag and a policy of three roles with two covered yields nothing and names the missing role; a policy that lists an unstaffed role yields `approval_role_unstaffed` naming it | Integration | P0 | FR-067-AC-4 | 🚧 |
| TC-541 | A tag pushed before the statement writer ran yields `release_roles_statements_pending`; after the statements exist the same run succeeds | Integration | P0 | FR-067-AC-5 | 🚧 |
| TC-542 | A tag on a commit pushed directly, and a tag on a rebased commit that is not the tip, yield `release_roles_no_pull_request` | Integration | P0 | FR-067-AC-6 | 🚧 |
| TC-543 | A source lookup that fails yields `release_roles_source_unavailable`, not `release_roles_no_pull_request`; after the source recovers the same run proceeds | Integration | P0 | FR-067-AC-7 | 🚧 |
| TC-544 | A tag pointing at the release pull request's head commit instead of the merged commit finds no statements and yields `release_roles_no_pull_request`; a release pull request merged by a merge commit yields `not_released` with ... | Integration | P0 | FR-067-AC-8 | 🚧 |
| TC-545 | A fixture tag moved to another commit after attestation makes the verification of the set fail, and a satisfied role evaluation with no signed tag yields no statement | Integration | P0 | FR-067-AC-9 | 🚧 |
| TC-546 | Static inspection shows no code path of the release module reads an approval statement and that the role step is in the attestation workflow code (FR-065-AC-5) | Static | P0 | FR-067-AC-10 | 🚧 |
| TC-547 | The fixture summary verifies with the `attestation-verify` command and with a stand-in for `gh attestation verify --signer-workflow` naming the reusable workflow | Integration | P0 | FR-068-AC-1 | 🚧 |
| TC-548 | A summary with result `PASSED` is produced only when all three conditions hold, over every combination of the three conditions | Property | P0 | FR-068-AC-2 | 🚧 |
| TC-549 | A summary signed by another workflow, by the listed workflow from a pull request ref or branch ref, or from another source repository, is rejected as `untrusted_signer` | Integration | P0 | FR-068-AC-3 | 🚧 |
| TC-550 | The summary's input attestations equal the digests of the canonical bytes of the three other statements, and changing one of them makes the verification fail | Integration | P0 | FR-068-AC-4 | 🚧 |
| TC-551 | The summary carries the release commit as a git commit subject and the tag reference in its resource, and the verifier fails it when the tag reference resolves to a different commit | Integration | P0 | FR-068-AC-5 | 🚧 |
| TC-552 | The summary carries no predicate member beyond those of the third-party schema and an empty level list | Integration | P0 | FR-068-AC-6 | 🚧 |
| TC-553 | A fixture export with one passing, one failing and one stale entry, whose stale and failing entries are in `failedTests` and whose `result` is `FAILED`, yields a signed statement whose predicate equals the exported predicate ... | Integration | P0 | FR-069-AC-1 | 🚧 |
| TC-554 | A missing export, an export with an unknown predicate member, an export whose `result` is `PASSED` while `failedTests` is not empty, an export whose subject differs from the supplied one, and an export that is not JSON each ... | Integration | P0 | FR-069-AC-2 | 🚧 |
| TC-555 | Static inspection shows the workflow and the statement builder call no Quoin evidence command that reads git or the network | Static | P0 | FR-069-AC-3 | 🚧 |
| TC-556 | The export runs in the `verify` job, with the evidence store taken from the `evidence_artifact` input and the subject computed by the workflow; the `attest` job runs no Quoin command, and a caller-built export is not accepted | Integration | P0 | FR-069-AC-4 | 🚧 |
| TC-670 | A Quoin export with a subject that differs from the workflow-computed release subject is rejected before the attestation input is created | Integration | P0 | FR-069-AC-4 | 🚧 |
| TC-1210 | An authenticated provenance bundle is retained at a create-only output path byte for byte for Quoin; a pre-existing output is refused | Unit | P0 | FR-069-AC-5, FR-069-AC-6 | ✅ `release_evidence_host::tests::execution_provenance_is_authenticated_and_transported_byte_for_byte` passed |
| TC-1211 | Missing, malformed, untrusted, wrong-subject and wrong-commit provenance is rejected before transport | Unit | P0 | FR-069-AC-2, FR-069-AC-6 | ✅ `release_evidence_host::tests::execution_provenance_rejects_missing_untrusted_and_mismatched_inputs` passed |
| TC-1212 | The release-role lookup accepts only one merged pull request whose `merge_commit_sha` exactly equals the peeled release commit; head-only and absent matches fail closed | Unit | P0 | FR-067-AC-6, FR-067-AC-8 | ✅ `release_roles_host::tests::release_role_lookup_requires_one_exact_merged_commit` passed |
| TC-1213 | Unsatisfied role evaluations name missing roles and unstaffed evaluations return `approval_role_unstaffed` naming the role | Unit | P0 | FR-067-AC-4 | ✅ `release_roles_host::tests::role_policy_failure_names_missing_or_unstaffed_roles` passed |
| TC-1214 | An empty retained statement set is classified as retryable pending; unreadable statements remain unverifiable; a verified set proceeds | Unit | P0 | FR-067-AC-5 | ✅ `release_roles_host::tests::no_retained_statements_is_retryable_but_other_unverifiable_results_are_not_pending` passed |
| TC-1215 | The provenance request is accepted only when the checked Git tag peels to the exact requested commit; malformed ref input is refused | Unit | P0 | FR-069-AC-2 | ✅ `release_evidence_host::tests::release_provenance_requires_the_exact_tag_to_peel_to_the_requested_commit` passed |
| TC-1216 | The reusable workflow refuses every `release-verify` status except `released` before role evaluation can run | Static | P0 | FR-067-AC-9 | 🚧 `tests/release_attestation_workflow.rs::reusable_release_workflow_checks_tag_and_fails_closed_before_signing_without_statement_source` asserts ordering and refusal; moved-tag-after-attestation case remains unimplemented |
| TC-1217 | The role-check step passes only on a satisfied result before input upload, and the downstream workflow retains the provenance, SBOM, Test Result and verification-summary attestations | Integration | P0 | FR-067-AC-1, FR-067-AC-4, FR-067-AC-5 | 🚧 Workflow boundary uses fake role results; signed squash-release and retained-statement recovery integration remain specified |
| TC-1218 | A verified execution observation reports the certificate run and the signed predicate | Unit | P0 | FR-092-AC-1, FR-092-AC-4 | ✅ `src/execution_observation_host.rs` |
| TC-1219 | Only a listed execution observer on a protected base branch is trusted | Unit | P0 | FR-092-AC-2 | ✅ `src/execution_observation_host.rs` |
| TC-1220 | An unknown predicate, other subjects or a raw document is refused | Unit | P0 | FR-092-AC-3 | ✅ `src/execution_observation_host.rs` |
| TC-1221 | Certificate claims for another ref, repository or run are refused | Unit | P0 | FR-092-AC-4 | ✅ `src/execution_observation_host.rs` |
| TC-1222 | A URL written to escape the URL rule is refused | Unit | P0 | FR-079-AC-5 | ✅ `tests/content_rights_parity.rs` |
| TC-1223 | Identifier URLs are admitted by exact value in source and workflow files | Unit | P0 | FR-079-AC-6 | ✅ `tests/content_rights_parity.rs` |
| TC-1224 | The artifact subject list names every file and refuses symlinks and empty sets | Unit | P0 | FR-066-AC-9 | ✅ `src/release_input_host.rs` |
| TC-1225 | The real signed Syft checksum file verifies and a changed one is refused (environment-gated) | Unit | P0 | FR-070-AC-11 | ✅ `src/release_input_host.rs` |
| TC-1226 | Syft is extracted only from a tarball its signed checksums name | Unit | P0 | FR-070-AC-11 | ✅ `tests/release_attestation_workflow.rs` |
| TC-557 | Parsing Engineering Assurance's `.github/workflows/release-attestation.yml` confirms its `workflow_call`-only trigger, declared jobs and per-job permissions; adopter repositories parse only their own checked-in caller workflows; no parsed workflow declares `pull_request_target` or `workflow_run` | Integration | P0 | FR-070-AC-1 | 🚧 |
| TC-558 | No `run:` value in any file contains an expression over `github.ref_name`, `github.head_ref`, an event title or body, a commit message or `inputs.`; each such value appears only under `env:` | Integration | P0 | FR-070-AC-2 | 🚧 |
| TC-559 | Workflow tests reject malformed local and external action references, accept valid `./path/to/action` and `owner/repository[/action/path...]@ref` references, and confirm every checkout step has `persist-credentials: false`; no full commit SHA is required or tested | Integration | P0 | FR-070-AC-3 | ✅ `cargo test --locked --features full --test receipt_workflow_contract --test release_attestation_workflow` |
| TC-991 | With protected workflow identities, approval policy and sink configuration absent, Engineering Assurance has no main-branch receipt caller | Integration | P0 | FR-070-AC-16 | ✅ `cargo test --locked --features full --test receipt_workflow_contract main_receipt_caller_is_absent_without_protected_policies -- --exact` |
| TC-560 | The `gates` job holds only `contents: read`, the `record` job runs no step that executes a repository file or a command from the receipt policy, the `notes` job holds no `id-token`, and the receipt workflow passes serialized JSON request content rather than a temporary file path to `producer-execute --request` | Integration | P0 | FR-070-AC-4, FR-070-AC-15 | ✅ `cargo test --locked --features full --test receipt_workflow_contract receipt_workflow_jobs_have_exact_permissions_and_keep_code_out_of_record_job -- --exact` |
| TC-561 | No step in a workflow file listed in FR-070 invokes an agent harness or model client; Engineering Assurance inspects only its reusable workflow and each adopter inspects only its own checked-in workflows | Static | P0 | FR-070-AC-5 | 🚧 |
| TC-562 | A `change-receipt.yml` run with a `commit` input that is not the pushed commit fails with `receipt_input_commit_mismatch`, and a `release-attestation.yml` run with a `tag` input that is not the triggering tag fails with ... | Integration | P0 | FR-070-AC-6 | 🚧 |
| TC-563 | The `gates` job declares no `secrets` and no `environment`, and its `runs-on` is a GitHub-hosted label or an ephemeral runner label | Integration | P0 | FR-070-AC-7 | ✅ `cargo test --locked --features full --test receipt_workflow_contract receipt_workflow_jobs_have_exact_permissions_and_keep_code_out_of_record_job -- --exact` |
| TC-665 | Engineering Assurance's reusable workflow downloads the release and evidence artifacts named by its `artifact_name` and `evidence_artifact` inputs; each adopter test confirms its `build` job uploads release files under the shared `artifact_name` default `release-artifacts`; Quoin uploads its generated `spec/evidence` store under the shared `evidence_artifact` default `release-evidence` only when TC-666's validity conditions pass | Integration | P0 | FR-070-AC-9 | 🚧 |
| TC-666 | Quoin's tag-attestation build runs documented `make evidence`; successful output validates, has a run record for the tagged commit, and has a real binding from a passing case. Missing, empty, malformed, stale, or unbound output, including the committed empty `bindings.json` skeleton, fails with `no_retained_evidence_store` before upload or statement creation; the exporter reads retained records and bindings, uses workflow-computed subjects, and performs no Git or network access | Integration | P0 | FR-070-AC-10 | 🚧 |
| TC-667 | Engineering Assurance has no retained store or tag caller; its reusable workflow refuses an absent or invalid evidence artifact with `no_retained_evidence_store` before writing a statement. Quire-cli and quire-rs fail closed in their own tag callers when their retained stores are absent or invalid; no adopter uploads an empty store or accepts a caller-built Test Result | Integration | P0 | FR-070-AC-11 | 🚧 |
| TC-668 | Engineering Assurance's YAML test confirms the reusable workflow declares `ea_tooling_tag`, `record_path` and `allowed_signers_path`, downloads the trusted tooling selected by `ea_tooling_tag`, and reads `allowed_signers_path` from the protected base; each adopter's own test confirms its caller's tooling tag matches the reusable-workflow ref and supplies `record_path` explicitly | Integration | P0 | FR-070-AC-12 | 🚧 |
| TC-669 | YAML parsing confirms every caller passes an exact published `@agent-ix/quoin` package version in `quoin_tooling_tag`, maps it through `env`, explicitly sets `NPMJS_REGISTRY` to the HTTPS registry origin with host `registry.npmjs.org`, and installs that version with `npm install --ignore-scripts --registry="$NPMJS_REGISTRY" "@agent-ix/quoin@$QUOIN_TOOLING_TAG"`; no `run` value interpolates the workflow input, and the job uses neither ambient npm registry configuration, `latest`, nor a caller-built binary | Integration | P0 | FR-070-AC-13 | 🚧 |
| TC-564 | A public repository on the public sink with a clean leak check publishes a trimmed record of kind `release_attestation` whose bytes hold the summary digest, the release commit, the verdict `released` and timestamps only | Integration | P0 | FR-071-AC-1 | 🚧 |
| TC-565 | A public repository referencing a private Linear team in the release record is refused by the leak check, and the stand-in attestation action is not called | Integration | P0 | FR-071-AC-2 | 🚧 |
| TC-566 | A public repository configured `private_store` fails with `release_attestation_public_log_required` and the stand-in log receives no call | Integration | P0 | FR-071-AC-3 | 🚧 |
| TC-567 | A private repository on the private store attests through the private instance stand-in and the stand-in public log receives zero calls; with the private instance stand-in unavailable it fails with ... | Integration | P0 | FR-071-AC-4 | 🚧 |
| TC-568 | A public repository and a private repository, each on sink `none`, fail with `release_attestation_private_store_required` and no other code, before any stand-in call | Integration | P0 | FR-071-AC-5 | 🚧 |
| TC-569 | A refused release still has its full private form in the private store, and a `not_released` outcome publishes no record | Integration | P0 | FR-071-AC-6 | 🚧 |
| TC-570 | A fixture change with a ticket, two criteria, two reviews and three satisfied roles yields a predicate with exactly the listed members, status `passed`, three `covered` approvals each with a statement digest and an empty ... | Integration | P0 | FR-072-AC-1 | 🚧 |
| TC-571 | A predicate with an unknown member, a value outside its grammar or a ticket id of kind `repo` fails schema validation | Integration | P0 | FR-072-AC-2 | 🚧 |
| TC-572 | A change with the `engineer` role unsigned yields status `failed`, an approvals entry `missing` for `engineer` without a `statement_digest` and the failure `approvals_incomplete`; a policy with an unstaffed role adds ... | Integration | P0 | FR-072-AC-3 | 🚧 |
| TC-573 | The serialized predicate contains none of the fixture's ticket title, criterion text, model name, approver name or meaning | Integration | P0 | FR-072-AC-4 | 🚧 |
| TC-574 | The statement's subject carries the squash commit and its tree for a squash-merged fixture | Integration | P0 | FR-072-AC-5 | 🚧 |
| TC-575 | The predicate type is the URI with scheme `https`, host `schemas.agent-ix.ai` and path `/attestation/change-record/v1` | Integration | P0 | FR-072-AC-6 | 🚧 |
| TC-576 | Recomputing each digest from the canonical bytes of the named document reproduces the predicate's value, `artifact_digest` reproduces from the raw bytes of the fixture review file, and the stored change record has no ... | Integration | P0 | FR-072-AC-7 | 🚧 |
| TC-577 | A fixture session descriptor yields a document that validates against the CycloneDX 1.7 schema and holds one application component, one machine-learning-model component with a matching service, plugin components with purls and ... | Integration | P0 | FR-073-AC-1 | 🚧 |
| TC-578 | Every property the builder writes has the prefix `agent-ix:`, and each `agent-ix:reported-by` property equals `producer` | Integration | P0 | FR-073-AC-2 | 🚧 |
| TC-579 | A document with a `formulation` section is rejected | Integration | P0 | FR-073-AC-3 | 🚧 |
| TC-580 | The public record bytes and the git note content for the fixture change contain no model name; the private store holds the BOM under the record's id | Integration | P0 | FR-073-AC-4 | 🚧 |
| TC-581 | A missing session descriptor yields no BOM and a failed receipt with the failure `contract_missing` | Integration | P0 | FR-073-AC-5 | 🚧 |
| TC-582 | Two BOMs built from identical session descriptors have different `serialNumber` values and different digests | Integration | P0 | FR-073-AC-6 | 🚧 |
| TC-583 | A passing fixture change yields three signed statements, a `passed` change record and a `PASSED` summary whose input digests equal the other two statements | Integration | P0 | FR-074-AC-1 | ✅ |
| TC-584 | A change whose gate command exits non-zero yields a receipt with status `failed`, failure `gate_failed` and a `FAILED` summary | Integration | P0 | FR-074-AC-2 | ✅ |
| TC-585 | A change with an incomplete role set yields status `failed` with `approvals_incomplete`, and the same receipt is produced for a commit that landed with no pull request | Integration | P0 | FR-074-AC-3 | ✅ |
| TC-586 | Altering one statement of the fixture receipt makes the summary's input digest check fail | Integration | P0 | FR-074-AC-4 | 🚧 |
| TC-587 | The private store holds the full private form for the fixture change before the statements are signed, and holds it also for the failed receipt | Integration | P0 | FR-074-AC-5 | 🚧 |
| TC-588 | A private repository's receipt, including a run with the private signing stand-in unavailable, makes zero calls to the stand-in public transparency log, and the unavailable run fails with `receipt_private_signing_unavailable` | Integration | P0 | FR-074-AC-6 | 🚧 |
| TC-589 | A public repository configured `private_store` fails with `receipt_public_log_required`; a public and a private repository on `none` each fail with `receipt_private_store_required` and no other code; the stand-in public log ... | Integration | P0 | FR-074-AC-7 | 🚧 |
| TC-590 | A fixture squash-merged pull request with three covering approval statements and a receipt input yields a passed receipt on the merge commit | Integration | P0 | FR-075-AC-1 | ✅ `tests/receipt_record.rs` passing |
| TC-591 | A push with no pull request yields a failed receipt with `approvals_incomplete`, and a pull request with no receipt input yields a failed receipt with `contract_missing` | Integration | P0 | FR-075-AC-2 | 🚧 |
| TC-592 | A gate that exits non-zero yields a failed receipt, and the default branch ref is unchanged by the failed run | Integration | P0 | FR-075-AC-3 | 🚧 |
| TC-593 | A receipt policy on the pushed branch that differs from the protected base branch's does not change the gates that run | Integration | P0 | FR-075-AC-4 | 🚧 |
| TC-594 | A commit before `adopted_at` gets no receipt and is not reported by the missing-receipt check | Integration | P0 | FR-075-AC-5 | 🚧 |
| TC-595 | A gate command in the fixture receipt policy that tries to read the signing token or run the signing tooling runs only in the `gates` job, which has neither, receives no secrets and runs on a GitHub-hosted or ephemeral runner | Integration | P0 | FR-075-AC-6 | ✅ `cargo test --locked --features full --test receipt_workflow_contract adversarial_receipt_gate_cannot_read_signing_tokens_or_use_signer -- --exact` |
| TC-596 | A repository on sink `none` fails with `receipt_private_store_required` and no receipt is written | Integration | P0 | FR-075-AC-7 | 🚧 |
| TC-597 | A fixture receipt appears as a note of three JSON lines on the pushed commit under the notes ref, and the note survives a second push to the default branch | Integration | P0 | FR-076-AC-1 | 🚧 |
| TC-598 | A note whose content would exceed 1 MiB is refused with `receipt_note_too_large` and no note is written | Integration | P0 | FR-076-AC-2 | 🚧 |
| TC-599 | Two concurrent receipt runs for two commits both end with their notes present on the notes ref; a fixture remote that rejects six pushes in a row fails the run with `receipt_note_conflict` and leaves no partial note | Integration | P0 | FR-076-AC-3 | 🚧 |
| TC-600 | A public repository whose record references a private Linear team gets a failed receipt with `leak_check_refused`, no `ticket` member and no public-log call for the refused references | Integration | P0 | FR-076-AC-4 | 🚧 |
| TC-601 | The public sink record of the fixture receipt holds the summary digest, the commit, the verdict `recorded` (`failed` for a failed receipt) and timestamps only, and the private store holds the full form | Integration | P0 | FR-076-AC-5 | 🚧 |
| TC-602 | The note bytes of the fixture receipt contain none of the fixture's ticket title, criterion text or model name | Integration | P0 | FR-076-AC-6 | 🚧 |
| TC-603 | A second run of the receipt workflow for a commit that already has a `verified` receipt, and for a commit that already has a `verified_failed` receipt, writes no second note, and the note still has three lines | Integration | P0 | FR-076-AC-7 | 🚧 |
| TC-604 | A fixture history of five commits, one without a note, one with a tampered note and one with an unreadable note, lists exactly those three with the reasons `no_note`, `invalid_receipt` and `status_unknown` | Integration | P0 | FR-077-AC-1 | 🚧 |
| TC-605 | A commit with a verified failed receipt is listed as `failed_receipt` and does not fail the command by itself | Integration | P0 | FR-077-AC-2 | 🚧 |
| TC-606 | A commit pushed by a ruleset bypass with no receipt is listed with `no_note` | Integration | P0 | FR-077-AC-3 | 🚧 |
| TC-607 | Commits before `adopted_at` are not listed, and an `adopted_at` on a side branch only is refused with `receipt_policy_adopted_at_invalid` | Integration | P0 | FR-077-AC-4 | 🚧 |
| TC-608 | A commit pushed within `grace_minutes`, and a commit whose receipt run is in progress within that window, are not listed; the same commit after the window with no note is listed, including a stuck run; a commit with a ... | Integration | P0 | FR-077-AC-5 | 🚧 |
| TC-609 | An empty list makes the command succeed, and a non-empty list makes it exit non-zero | Integration | P0 | FR-077-AC-6 | 🚧 |
| TC-610 | A commit pushed by a ruleset bypass that triggered no workflow run is aged from the platform's push record and listed with `no_note` once older than `grace_minutes`; a commit absent from the push record is listed with ... | Integration | P0 | FR-077-AC-7 | 🚧 |
| TC-611 | The fixture receipt of a passing change yields `verified`, and of a failing change yields `verified_failed` | Integration | P0 | FR-078-AC-1 | 🚧 |
| TC-612 | A receipt signed by another workflow, by the change-receipt workflow from a pull request or tag source ref, or from another source repository, yields `untrusted_signer` | Integration | P0 | FR-078-AC-2 | 🚧 |
| TC-613 | A receipt copied to another commit yields `wrong_subject`; one with a changed byte yields `signature_invalid`; one with an extra predicate member yields `predicate_invalid` | Integration | P0 | FR-078-AC-3 | 🚧 |
| TC-614 | A change record that claims all roles `covered` while one approval statement is missing yields `approvals_mismatch` | Integration | P0 | FR-078-AC-4 | 🚧 |
| TC-615 | A missing note, an unparsable note, an unreadable trust root and an unreadable policy yield `unverifiable` with `note_absent`, `note_unreadable`, `trust_root_unreadable` and `policy_unreadable`, and a result with another ... | Integration | P0 | FR-078-AC-5 | 🚧 |
| TC-616 | A role policy changed on the pushed branch does not change the policy used | Integration | P0 | FR-078-AC-6 | 🚧 |
| TC-617 | A note holding two complete groups for one commit, with the lines in any order, verifies as the group of the verified summary with the latest `timeVerified`, each group being a summary plus the two statements its input digests ... | Integration | P0 | FR-078-AC-7 | 🚧 |
| TC-618 | The two literal predicate URIs pass the check in a Markdown file and in a Rust source file | Integration | P0 | FR-079-AC-1 | ✅ `cargo test --locked --features content-rights -j 4 --test content_rights_parity attestation -- --test-threads=4` (3 passed; covers TC-618–TC-620) |
| TC-619 | A lookalike host (the admitted host as a subdomain of another domain, or followed by a credential separator) is rejected with the unapproved external URL finding | Integration | P0 | FR-079-AC-2 | ✅ Included in the TC-618 focused parity command (3 passed) |
| TC-620 | The same host with the path `/other/` and with the `http` scheme is rejected | Integration | P0 | FR-079-AC-3 | ✅ Included in the TC-618 focused parity command (3 passed) |
| TC-621 | The full tree check passes on a tree that contains the literal URIs | Integration | P0 | FR-079-AC-4 | ✅ `cargo test --locked --features full -j 4 --test content_rights_tree_cli full_tree_check_accepts_the_attestation_predicates -- --test-threads=4` (1 passed) |
| TC-622 | The EA signing-permission jobs contain no agent/model step, checkout, local action, or repository `run` command | Static | P0 | NFR-011-AC-1, NFR-011-AC-2 | ✅ `tests/release_attestation_workflow.rs` parses both EA release workflows |
| TC-623 | The EA signing job uses the pinned GitHub `actions/attest` action with `id-token: write` and supplies no alternate signer identity or credential | Static | P0 | NFR-011-AC-3 | ✅ `tests/release_attestation_workflow.rs` parses the reusable signing job |
| TC-624 | Publishing with each implementation returns `published`, `published` and `discarded` with the record's id and the closed result members; the public-log publish leaves the full private form in the private store and sends only the trimmed public form | Unit | P0 | FR-054-AC-1 | ✅ `tests/record_sink.rs` passing |
| TC-625 | A publish to `none` sends nothing, stores nothing and signs nothing | Unit | P0 | FR-054-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-626 | A public log that rejects the record yields `refused` with `public_log_rejected`, keeps the private form and publishes nothing through another sink | Unit | P0 | FR-054-AC-3 | ✅ `tests/record_sink.rs` passing |
| TC-627 | A test implementation registered through the sink interface publishes the record with the forms unchanged | Unit | P0 | FR-054-AC-4 | ✅ `tests/record_sink.rs` passing |
| TC-628 | The publish result schema rejects an unknown member and a status outside the three values | Unit | P0 | FR-054-AC-5, NFR-008-AC-3 | ✅ `tests/record_sink.rs` passing |
| TC-629 | A record the leak check refuses still has its private form stored and sends nothing; a failing private store write fails the publish before the check runs | Unit | P0 | FR-054-AC-6 | ✅ `tests/record_sink.rs` passing |
| TC-630 | The visibility default and the configured override resolve the sink, and a private repository configured `public_log` is refused | Unit | P0 | FR-055-AC-1, FR-055-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-631 | An undeterminable visibility resolves `private_store` and refuses a configured `public_log` | Unit | P0 | FR-055-AC-3 | ✅ `tests/record_sink.rs` passing |
| TC-632 | An unknown member, unknown sink value, non-https endpoint, missing endpoint or missing destination is refused with `sink_config_invalid` or `sink_config_incomplete` | Unit | P0 | FR-055-AC-4, NFR-008-AC-1 | ✅ `tests/record_sink.rs` passing |
| TC-633 | The policy document is read from the protected base branch and not from the pull request branch | Unit | P0 | FR-055-AC-5 | 🚧 only the contract is tested, with a stand-in source in `tests/record_sink.rs`; the repository adapter and the pull-request-branch case are not implemented or tested here, and PLAT-1685 builds the adapter and closes FR-055-AC-5 |
| TC-634 | An unprotected or unreported base branch refuses each policy document with `policy_branch_unprotected` | Unit | P0 | FR-055-AC-6 | ✅ `tests/record_sink.rs` passing |
| TC-635 | An absent document or one without a private store destination is `sink_config_incomplete` and nothing is sent or stored | Unit | P0 | FR-055-AC-7 | ✅ `tests/record_sink.rs` passing |
| TC-636 | The public form holds none of the ticket text, criteria text or model names, the private form holds them, and both carry one record id and no other shared member | Unit | P0 | FR-056-AC-1, FR-056-AC-2, FR-056-AC-10 | ✅ `tests/record_sink.rs` passing |
| TC-637 | A public or private form with an extra member fails schema validation | Unit | P0 | FR-056-AC-3, NFR-008-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-638 | A public form value outside its member's grammar is rejected before any sink is called | Unit | P0 | FR-056-AC-4 | ✅ `tests/record_sink.rs` passing |
| TC-994 | The delegated signer encodes Sigstore JSON bundles into the public form's base64 signature field while preserving raw bundles for statement and private-store callers | Unit | P0 | FR-056-AC-4 | ✅ |
| TC-998 | A correctly payload-bound receipt signature from another workflow identity is refused before the public record or log is written | Unit | P0 | FR-064-AC-25 | ✅ |
| TC-999 | Receipt input is immutable and round-trips only under the exact repository and pull request key | Integration | P0 | FR-075-AC-8 | ✅ |
| TC-1000 | The receipt-record CLI reads protected policy and gate evidence, then retains the private record in a real temporary Git store before refusing an unavailable signer | Integration | P0 | FR-075-AC-9 | ✅ |
| TC-1002 | The receipt source-policy verifier accepts a protected default-branch ref and rejects a tag ref for the same receipt signer and statement | Unit | P0 | FR-064-AC-14 | ✅ |
| TC-1003 | The receipt-writer workflow-identity policy parser rejects a missing source repository and simultaneous source_ref and source_ref_prefix constraints | Unit | P0 | FR-064-AC-28 | ✅ |
| TC-1004 | Requested signature trailers preserve request spelling and return all values in order | Integration | P0 | FR-037-AC-10 | ✅ `tests/signature_verify_cli.rs` passing with generated ephemeral SSH keys |
| TC-1005 | Trailer aliases and commands cannot synthesize values; parsing includes the trailer block after a divider and excludes body-only text | Integration | P0 | FR-037-AC-11, FR-037-AC-12, FR-037-AC-16 | ✅ `tests/signature_verify_cli.rs` passing with generated ephemeral SSH keys |
| TC-1006 | Omitted/empty keys, lightweight tags, and NUL messages omit trailer output while readable unsigned, bad-signature, and annotated-tag messages retain trailer values and status | Integration | P0 | FR-037-AC-13, FR-037-AC-15 | ✅ `tests/signature_verify_cli.rs` passing with generated ephemeral SSH keys |
| TC-1007 | Invalid trailer keys are refused before git/signers; the exact 64-byte key and all 16 requested key names are accepted | Integration | P0 | FR-037-AC-14, FR-037-AC-17, FR-037-AC-18 | ✅ `tests/signature_verify_cli.rs` passing with generated ephemeral SSH keys |
| TC-1008 | A healthy SSH-signed approval reports the exact annotated tag object id independently resolved from the repository | Integration | P0 | FR-041-AC-22, FR-041-CON-4 | 🚧 `tests/approval_verify_cli.rs` |
| TC-1009 | Moving or deleting a tag ref after message extraction still verifies only the originally loaded immutable SSH tag object; on a moved ref, the approval still uses the original matching trailers and the verifier is passed the independently resolved original tag object id | Integration | P0 | FR-041-AC-23, FR-041-AC-24, FR-041-CON-4 | 🚧 `tests/approval_verify_cli.rs` |
| TC-1010 | Changing allowed-signers bytes after trust capture does not change the SSH principal verified from the captured snapshot | Integration | P0 | FR-041-AC-25 | 🚧 `tests/approval_verify_cli.rs` |
| TC-1011 | A CMS verifier is run on `refs/tags/verified` in a non-bare isolated snapshot with no alternates whose ref names the resolved tag object id, re-hashed to that id; it observes the snapshot's own config after the source ref/config changes, and a snapshot ref that moves during verification is `unverifiable`, never `signed_valid` | Integration | P0 | FR-041-AC-23, FR-041-AC-25 | 🚧 `tests/signature_verify_gitsign.rs` |
| TC-1012 | A healthy CMS tag control and a CMS tag whose ref is deleted before verifier observation both verify against the independently resolved loaded object id | Integration | P0 | FR-041-AC-23, FR-041-AC-24 | 🚧 `tests/signature_verify_gitsign.rs` |
| TC-1017 | Against real gitsign v0.18.0 and available Sigstore trust services, approval of a public offline-Rekor signed annotated tag with matching trailers is `approved` and reports the independently resolved immutable `tag_object_id`, FR-040 signature verdict, configured expected `trusted_at`, `transparency_log` source, tagger-date `signed_at`, and the exact signed-minus-trusted `time_skew`; existing offline fixtures exercise entry mutations and trusted-root rejection; missing tag, tool, trust service or expected timestamp is unavailable, never passing evidence | Integration | P2 | FR-041-AC-26, FR-041-AC-28, FR-041-AC-29 | 🚧 `tests/approval_verify_gitsign.rs`; no live run yet: no public gitsign-signed annotated approval tag fixture exists, so the live case cannot run; not passing evidence |
| TC-1018 | Against real gitsign v0.18.0, wrong identity and wrong issuer each yield `untrusted_signer` with the corresponding FR-040 mismatch and no approval members | Integration | P2 | FR-041-AC-26 | 🚧 `tests/approval_verify_gitsign.rs`; live execution unavailable in the current environment, not passing evidence |
| TC-1019 | Against real gitsign v0.18.0, changing the signed tag object or using a gitsign-disallowed repository trust configuration yields `unverifiable` with no approval members | Integration | P2 | FR-041-AC-26 | 🚧 `tests/approval_verify_gitsign.rs`; live execution unavailable in the current environment, not passing evidence |
| TC-1020 | Missing gitsign or unavailable trust service yields `unverifiable` with no approval members and marks the live case unavailable, never passing evidence | Integration | P2 | FR-041-AC-26 | 🚧 `tests/approval_verify_gitsign.rs`; live execution unavailable in the current environment, not passing evidence |
| TC-1021 | The Syft integration preflight accepts only the executable release recorded by the machine-readable support pin, rejects another or unparsable release, and rejects a non-zero `--version` exit even when stdout contains a token | Unit | P0 | FR-038-AC-9, FR-038-CON-2 | ✅ `tests/syft_producer_cli.rs` and `Makefile` `syft-preflight`; focused test passing |
| TC-1022 | Against two annotated tags whose messages match the request, a request pinned to the first tag's object id and naming that tag, signed by an accepted SSH key, yields `verified` with that `tag_object_id`, a mapped signer and the echoed trust | Integration | P0 | FR-080-AC-1, FR-080-CON-3 | 🚧 planned, not executed |
| TC-1023 | With a stand-in gitsign accepting the identity and issuer, a gitsign-signed tag matching the pinned object id, purpose, digest and scope yields `verified` carrying the accepted identity, issuer and principal | Integration | P0 | FR-080-AC-2 | 🚧 planned, not executed |
| TC-1024 | A tag with a missing, repeated or different statement digest, and a request with a missing or malformed expected digest, never yield `verified`; a changed statement digest yields `wrong_checkpoint` | Integration | P0 | FR-080-AC-3 | 🚧 planned, not executed |
| TC-1025 | A tag with an absent, repeated, altered or substituted purpose, record id or revision, candidate revision, proof id or attestation id yields `wrong_checkpoint`, one field at a time | Integration | P0 | FR-080-AC-4 | 🚧 planned, not executed |
| TC-1026 | A signer outside the trust, a wrong gitsign identity or issuer, a gitsign identity the registry does not name, a bad signature, an unsigned annotated tag and an unavailable verifier on a pinned-object match yield `untrusted_signer`, `untrusted_signer`, `untrusted_signer`, `signed_bad`, `unsigned` and `unverifiable` with no accepted signer | Integration | P0 | FR-080-AC-5 | 🚧 planned, not executed |
| TC-1027 | A lightweight tag, a commit, a note, an unresolved ref, a malformed request and an unsupported trust configuration never yield `verified`; malformed requests write the machine error before git starts | Integration | P0 | FR-080-AC-6 | 🚧 planned, not executed |
| TC-1028 | Moving or deleting the tag ref after resolution cannot pair the parsed fields of one object with a signature verdict for another, and a mutation control that removes the object binding makes this test fail | Integration | P0 | FR-080-AC-7, FR-080-CON-1 | 🚧 planned, not executed |
| TC-1029 | A `verified` result carries no `approved`, meaning, role or qualification member and is distinguishable from an FR-041 `approved` result | Integration | P0 | FR-080-AC-8, FR-080-CON-2 | 🚧 planned, not executed |
| TC-1030 | Same-name retarget: a request pins tag `T` to object A, `T` is then retargeted to a different validly signed tag object B with identical statement fields, and the result is `wrong_checkpoint` with `checkpoint.tag_object_id` `mismatch`, B as `tag_object_id`, no signer, `signature` `unverifiable` with `expected_tag_object_id_mismatch` and `delegated` `false`, and no verifier started | Integration | P0 | FR-080-AC-9, FR-080-CON-3 | 🚧 planned, not executed |
| TC-1031 | A mismatched object that is unsigned, untrusted, badly signed or checked with the verifier unavailable yields the same `wrong_checkpoint` result without starting a verifier, while the same states on a matching object keep `unsigned`, `untrusted_signer`, `signed_bad` and `unverifiable`; a lightweight tag reports `tag_object_id` `null` and `checkpoint.tag_object_id` `missing` | Integration | P0 | FR-080-AC-9 | 🚧 planned, not executed |
| TC-1032 | A missing, short, long, uppercase or non-hexadecimal `expected.tag_object_id` writes the machine error and starts neither git nor a verifier | Integration | P0 | FR-080-AC-10 | 🚧 planned, not executed |
| TC-1033 | For a CMS-signed annotated tag, `signature-verify` runs the stand-in in a non-bare snapshot holding one tag object that hashes to the resolved id, no alternates, one ref `refs/tags/verified` and no commit, tree or other tag | Integration | P0 | FR-040-AC-21 | ✅ `tests/signature_verify_gitsign.rs` `tc_279_gitsign_verify_tag_runs_in_a_non_bare_repository_bound_to_the_resolved_tag_object`; focused test passing |
| TC-1034 | A snapshot object that does not hash to the resolved id yields `unverifiable` with `snapshot_object_mismatch`, and a snapshot that cannot be made yields `unverifiable` with `snapshot_unavailable`, with the stand-in never started and never `signed_bad` or `signed_untrusted` | Integration | P0 | FR-040-AC-22 | ✅ `tests/signature_verify_gitsign.rs` `tc_1034_a_snapshot_object_that_does_not_rehash_to_the_resolved_id_is_refused`, `tc_1034_a_snapshot_that_cannot_be_made_is_unavailable`; focused tests passing |
| TC-1154 | Approval statements for a merge commit identify both the source merge and the reviewed head in every statement subject and predicate | Unit | P0 | FR-060-AC-2 | ✅ `src/approval_statement_writer.rs::merge_commit_statements_name_the_source_merge_and_reviewed_head` |
| TC-1155 | Open and closed pull requests are refused before any approval statement is signed or published | Unit | P0 | FR-060-AC-4 | ✅ `src/approval_statement_writer.rs::open_and_closed_pull_requests_are_refused_before_signing_or_publishing` |
| TC-1156 | A tree-equivalent squash result does not count as the reviewed commit when the pull request head changed | Unit | P0 | FR-060-AC-5 | ✅ `src/approval_statement_writer.rs::an_identical_tree_does_not_make_a_different_review_head_count` |
| TC-1157 | A three-commit rebase emits statements only for the rebased pull request tip | Unit | P0 | FR-060-AC-6 | ✅ `src/approval_statement_writer.rs::a_three_commit_rebase_writes_subjects_for_the_rebased_tip_only` |
| TC-1158 | Signing uses a 300-second deadline when a gesture is declared and 60 seconds otherwise; foreground restoration is checked after timeout and acquisition failure refuses before child execution | Unit | P0 | FR-085-AC-7, FR-085-AC-11, FR-085-AC-12 | ✅ `src/approval_tag_host.rs::the_host_is_given_300_seconds_with_a_gesture_and_60_without`; `tests/approval_gesture_pty.rs` restoration and acquisition cases |
| TC-1159 | A foreground-terminal restoration failure after a successful signer is reported as a refused tag and the created ref is removed | Unit | P0 | FR-085-AC-13 | ✅ `src/approval_tag_host.rs::restore_failure_propagates_through_approval_tag_and_removes_the_ref` |
| TC-1176 | Only a supported signature block counts as signed; a declared gesture is emitted as the fourth trailer and reads back | Unit | P0 | FR-042-AC-11, FR-085-AC-3 | ✅ `tests/approval_tag.rs` supported signature and declared-gesture cases |
| TC-1177 | Approval-tag gesture declarations preserve exact trailers and status, reject unsupported or repeated values, use the declared signer behavior, and restore terminal state across success, failure, and timeout | Integration | P0 | FR-085-AC-1, FR-085-AC-2, FR-085-AC-3, FR-085-AC-4, FR-085-AC-5, FR-085-AC-6, FR-085-AC-8, FR-085-AC-10, FR-085-AC-11, FR-086-AC-1, FR-086-AC-2, FR-086-AC-3, FR-086-AC-4, FR-086-AC-5, FR-086-AC-8 | ✅ `tests/approval_tag_cli.rs` gesture declaration and foreground group cases |
| TC-1178 | Approval-trail trust is captured once and every entry reports the trusted-time members | Integration | P0 | FR-043-AC-26, FR-043-AC-27 | ✅ `tests/approval_trail_cli.rs::the_trail_trust_is_read_once_and_each_entry_carries_the_trusted_time_members` |
| TC-1179 | Approval-trail results preserve declared and undeclared gestures returned by approval verification | Integration | P0 | FR-086-AC-6 | ✅ `tests/approval_trail_cli.rs::trail_carries_declared_and_undeclared_gestures_from_approval_verify` |
| TC-1202 | An empty approval trail carries the producer identity | Integration | P0 | FR-043-AC-26 | ✅ `tests/approval_trail_cli.rs::tc_1202_empty_trail_carries_producer_identity` |
| TC-1203 | Release-verification results preserve the producer identity and trust identity for the run | Integration | P0 | FR-047-AC-15, FR-047-AC-16, FR-047-AC-17 | ✅ `tests/release_verify_cli.rs` producer and trust identity cases |
| TC-1189 | A policy without tag receipts skips existing receipt notes | Unit | P0 | FR-043-AC-32 | ✅ `tests/support/approval_trail_host.rs::a_policy_without_tag_receipts_skips_existing_receipt_notes` |
| TC-1190 | An unreceipted policy tag for another record remains visible and may be accepted | Unit | P0 | FR-043-AC-28, FR-043-AC-30, FR-082-AC-12 | ✅ `tests/support/approval_trail_host.rs::an_unreceipted_policy_tag_for_another_record_is_visible_and_can_be_accepted` |
| TC-1191 | Receipt verification uses both trust roots and the identity for each tag receipt | Unit | P0 | FR-043-AC-31 | ✅ `tests/support/approval_trail_host.rs::receipt_verification_uses_both_roots_and_each_tag_receipt_identity` |
| TC-1192 | An invalid tag finding includes the commit and reason but no reference or tag | Unit | P0 | FR-082-AC-13, FR-082-AC-14 | ✅ `tests/support/tag_receipt_host.rs::an_invalid_tag_finding_has_commit_and_reason_but_no_ref_or_tag` |
| TC-1187 | Signature verification reports only evidenced gestures, rejects trailer-only claims, emits the gesture as the sole added result member, and passes the tag signature block byte-for-byte | Integration | P0 | FR-084-AC-1, FR-084-AC-2, FR-084-AC-3, FR-084-AC-4, FR-084-AC-5, FR-084-AC-6, FR-084-AC-7, FR-084-AC-9, FR-084-AC-10 | ✅ `tests/signature_verify_cli.rs` gesture and tag-input cases; `tests/signature_verify_gitsign.rs` accepted CMS case |
| TC-1188 | A committed allowed-signers source controls trust over working-tree edits, and refused or unreadable sources never start a verifier | Integration | P0 | FR-037-AC-24, FR-036-AC-3 | ✅ `tests/signature_verify_cli.rs` committed-source cases |
| TC-1200 | Unsigned and unverifiable signature-verification results carry producer identity | Integration | P0 | FR-036-AC-16 | ✅ `tests/signature_verify_cli.rs::tc_1200_unsigned_and_unverifiable_verdicts_carry_producer_identity` |
| TC-1180 | Backdated SSH approvals are judged against the recorded Git version and report the claimed and trusted time fields | Integration | P0 | FR-041-AC-31, FR-041-AC-32, FR-041-AC-36, FR-037-AC-23 | ✅ `tests/approval_verify_cli.rs::a_backdated_tag_is_judged_by_the_recorded_git_version` |
| TC-1181 | A committed allowed-signers source fixes approval identity and forbidden trust sources are refused | Integration | P0 | FR-041-AC-10, FR-041-AC-34, FR-037-AC-24, FR-037-AC-25 | ✅ `tests/approval_verify_cli.rs` committed trust-source cases |
| TC-1182 | An expired key is untrusted and an SSH approval has claimed time without trusted time even when backdated | Integration | P0 | FR-041-AC-27, FR-041-AC-32, FR-043-AC-27 | ✅ `tests/approval_verify_cli.rs` expiry and backdating cases |
| TC-1183 | Trust is absent only when Git cannot read the committed allowed-signers source | Integration | P0 | FR-041-AC-35 | ✅ `tests/approval_verify_cli.rs::trust_is_absent_only_when_git_failed_reading_the_allowed_signers_source` |
| TC-1184 | Private receipt data is retained before signing; signer failures avoid public logging, and unsupported sink/store combinations refuse before retention | Unit | P0 | FR-074-AC-5, FR-074-AC-6, FR-074-AC-7, FR-075-AC-7 | ✅ `tests/receipt_record.rs` private retention and refusal cases |
| TC-1185 | Release-decision presentation preserves supplied risk documents, ignores their contents for the decision, accepts CRLF files of the declared type, and refuses a wrong-shaped file before the gate | Integration | P0 | FR-048-AC-18, FR-048-AC-19, FR-048-AC-20 | ✅ `tests/release_decision_cli.rs` risk-document presentation and validation cases |
| TC-1201 | A result without trust inputs still carries producer identity | Integration | P0 | FR-041-AC-37 | ✅ `tests/approval_verify_cli.rs::tc_1201_result_without_trust_inputs_still_carries_producer_identity` |
| TC-1060 | One allowed-signers snapshot is captured and hashed once for the shared verification decision, and the exact captured bytes are the bytes used by the verifier | Unit | P0 | FR-037-AC-25, FR-037-CON-3 | ✅ `tests/source_audit.rs::tc_1060_allowed_signers_digest_is_computed_once_for_the_shared_snapshot` |
| TC-1061 | Repository content-rights validation rejects a paywalled designator in the README | Integration | P0 | FR-087-AC-5 | ✅ `tests/content_rights_tree_cli.rs::tc_1061_repository_content_rights_check_rejects_paywalled_designators_in_readme` |
| TC-1062 | Built wheel and npm packages contain only allowlisted members and every installed assurance workflow loads | Unit | P0 | NFR-003-AC-1, NFR-003-AC-2, NFR-003-AC-3 | ✅ `src/package_audit_host.rs::built_packages_match_allowlists_and_load_every_installed_workflow` |
| TC-1063 | Local and repository-source installs resolve every supported host to the same skill and workflow set | Integration | P0 | FR-002-AC-1, FR-002-AC-2, FR-002-AC-3 | ✅ `tests/discovery.rs::tc_1063_local_and_repository_source_installs_resolve_all_hosts_identically` |
| TC-1090 | Request schemas accept each valid contract shape and refuse unknown members | Unit | P0 | FR-089-AC-1, FR-089-AC-2, FR-089-AC-3, FR-089-AC-4 | ✅ `tests/request_schema_cli.rs::request_schemas_accept_their_contract_shapes_and_refuse_unknown_members` |
| TC-1091 | Request-schema options refuse unsupported and ambiguous command invocations | Integration | P0 | FR-089-AC-5 | ✅ `tests/request_schema_cli.rs::request_schema_options_reject_unsupported_or_ambiguous_invocations` |
| TC-1101 | Approval-trail requests without receipts, with malformed receipts, and with no notes ref produce the specified incomplete or unchecked result | Integration | P0 | FR-043-AC-24, FR-043-AC-28 | ✅ `tests/approval_trail_cli.rs` three focused TC-368 cases |
| TC-1102 | A tag receipt statement has one git-tag subject and the exact closed predicate member set | Unit | P0 | FR-081-AC-1 | ✅ `tests/tag_receipt.rs::the_statement_has_one_git_tag_subject_and_exactly_the_closed_predicate_members` |
| TC-1103 | Receipt record ids preserve message order and unreadable trailers yield no ids | Unit | P0 | FR-081-AC-4 | ✅ `tests/tag_receipt.rs::record_ids_keep_message_order_and_unreadable_trailers_carry_none` |
| TC-1104 | The tag-receipts request member is a bounded closed object | Unit | P0 | FR-081-AC-2 | ✅ `tests/tag_receipt.rs::the_tag_receipts_member_is_a_closed_object_with_bounds` |
| TC-1105 | Receipt verification requires tag identity and matching certificate claims | Unit | P0 | FR-081-AC-8 | ✅ `tests/tag_receipt.rs::a_receipt_verifies_only_through_a_tag_identity_and_matching_certificate_claims` |
| TC-1106 | Malformed signature, schema, or subject is refused with its own reason | Unit | P0 | FR-081-AC-9, FR-082-AC-4 | ✅ `tests/tag_receipt.rs::a_bad_signature_schema_or_subject_gives_its_own_reason` |
| TC-1107 | Repeated identical receipt entries are not duplicated, while a new object adds one entry and preserves the first | Unit | P0 | FR-081-AC-5 | ✅ `tests/tag_receipt.rs::an_identical_entry_is_not_doubled_and_a_new_object_adds_one_and_keeps_the_first` |
| TC-1108 | A receipt note larger than one MiB is refused | Unit | P0 | FR-081-AC-6 | ✅ `tests/tag_receipt.rs::a_note_over_one_mebibyte_is_refused` |
| TC-1109 | Each receipt is verified against its own tag object id | Unit | P0 | FR-082-AC-1, FR-082-AC-2, FR-082-AC-3, FR-082-AC-5 | ✅ `tests/tag_receipt.rs::each_receipt_is_judged_on_its_own_object_id` |
| TC-1110 | Invalid receipts are reported and never treated as missing or accepted | Unit | P0 | FR-082-AC-4 | ✅ `tests/tag_receipt.rs::an_invalid_receipt_is_listed_and_never_judged_missing_or_accepted` |
| TC-1111 | A current prefix tag without a receipt is reported as unreceipted | Unit | P0 | FR-082-AC-6 | ✅ `tests/tag_receipt.rs::a_prefix_tag_without_a_receipt_for_its_current_object_is_unreceipted` |
| TC-1112 | Acceptance matches exactly and a null object id applies only to an absent-tag finding | Unit | P0 | FR-082-AC-10, FR-082-AC-12 | ✅ `tests/tag_receipt.rs::an_acceptance_matches_exactly_and_a_null_object_only_a_tag_absent_finding` |
| TC-1113 | Receipt comparison reads no attestation, and the attestation reader reads no receipt | Unit | P0 | FR-082-AC-8 | ✅ `tests/tag_receipt.rs::the_comparison_reads_no_attestation_and_no_attestation_reader_reads_a_receipt` |
| TC-1114 | A prefix tag produces one signed statement bound to the pushed tag object | Unit | P0 | FR-081-AC-1 | ✅ `tests/support/tag_receipt_host.rs::a_prefix_tag_yields_one_signed_statement_for_the_pushed_tag_object` |
| TC-1115 | Missing prefix, absent member, invalid member, and non-UTF-8 name produce their specified outcomes | Unit | P0 | FR-081-AC-2 | ✅ `tests/support/tag_receipt_host.rs::no_prefix_no_member_a_bad_member_and_a_non_utf8_name_end_as_specified` |
| TC-1116 | The recorded push time is the platform push time and never the tagger date | Unit | P0 | FR-081-AC-3 | ✅ `tests/support/tag_receipt_host.rs::pushed_at_is_the_platform_push_time_never_the_tagger_date` |
| TC-1117 | Record ids are copied in message order and unreadable trailers carry none | Unit | P0 | FR-081-AC-4 | ✅ `tests/support/tag_receipt_host.rs::record_ids_are_copied_in_message_order_and_unreadable_trailers_carry_none` |
| TC-1118 | Public writes pass leak checking and private writes never use the public log | Unit | P0 | FR-081-AC-10, FR-081-AC-11 | ✅ `tests/support/tag_receipt_host.rs::a_public_write_is_leak_checked_and_a_private_one_never_uses_the_public_log` |
| TC-1119 | An existing object is stored once and a new object adds only its receipt entry | Unit | P0 | FR-081-AC-5, FR-081-AC-7 | ✅ `tests/support/tag_receipt_host.rs::the_same_object_is_stored_once_and_a_new_object_adds_an_entry_to_the_tag_notes_only` |
| TC-1120 | An oversized note and six rejected push attempts leave no receipt write | Unit | P0 | FR-081-AC-6 | ✅ `tests/support/tag_receipt_host.rs::an_oversized_note_and_six_rejected_pushes_write_nothing` |
| TC-1121 | Two receipt runs for tags on one commit both finish with their entries | Unit | P0 | FR-081-AC-6 | ✅ `tests/support/tag_receipt_host.rs::two_runs_for_two_tags_on_one_commit_both_end_with_their_entries` |
| TC-1122 | Repository comparison finds deleted, changed, and unreceipted tags | Unit | P0 | FR-082-AC-1, FR-082-AC-2, FR-082-AC-3, FR-082-AC-6 | ✅ `tests/support/tag_receipt_host.rs::the_repository_comparison_finds_a_deleted_changed_and_unreceipted_tag` |
| TC-1123 | Bad signature, unparsable receipt, and unlisted signer are invalid rather than missing | Unit | P0 | FR-082-AC-4 | ✅ `tests/support/tag_receipt_host.rs::a_bad_signature_an_unparsable_line_and_an_unlisted_signer_are_invalid_not_missing` |
| TC-1124 | Example adoption-rule payloads contain every field named by the requirement | Unit | P0 | FR-083-AC-2 | ✅ `tests/adoption_rulesets.rs::the_example_payloads_have_the_fields_the_requirement_names` |
| TC-1125 | The tag-receipt workflow declares its trigger, jobs, permissions, and trigger inputs | Static | P0 | FR-070-AC-14, FR-081-AC-10 | ✅ `tests/receipt_workflow_contract.rs::tag_receipt_workflow_has_the_declared_trigger_jobs_permissions_and_trigger_inputs` |
| TC-1126 | The checkout CLI reports its package version and exposes both tag-receipt commands | Integration | P0 | FR-081-AC-1 | ✅ `tests/receipt_workflow_contract.rs::checked_out_source_cli_reports_its_package_version_and_exposes_both_tag_receipt_commands` |
| TC-1127 | A receipt pushed again at the same object passes, while a re-signed tag is reported changed | Unit | P0 | FR-043-AC-21 | ✅ `tests/support/approval_trail_host.rs::a_tag_pushed_again_at_the_same_object_passes_and_a_re_signed_tag_is_changed` |
| TC-1128 | Receipts that do not verify are listed as invalid and never dropped from the trail | Unit | P0 | FR-043-AC-22, FR-043-AC-33, FR-043-AC-34 | ✅ `tests/support/approval_trail_host.rs::receipts_that_do_not_verify_are_listed_as_invalid_receipt_and_never_dropped` |
| TC-1129 | A receipt belongs to the record named by its ids; unreadable ids remain visible to every record | Unit | P0 | FR-043-AC-23 | ✅ `tests/support/approval_trail_host.rs::a_receipt_belongs_to_the_record_its_ids_name_and_an_unreadable_one_to_every_record` |
| TC-1130 | The trail and repository check list identical findings for identical inputs | Unit | P0 | FR-043-AC-25, FR-082-AC-5 | ✅ `tests/support/approval_trail_host.rs::the_trail_and_the_repository_check_list_the_same_findings_for_the_same_inputs` |
| TC-1131 | An accepted missing tag is listed as accepted and does not make the trail incomplete | Unit | P0 | FR-043-AC-29 | ✅ `tests/support/approval_trail_host.rs::an_accepted_missing_tag_is_listed_accepted_and_does_not_make_the_trail_incomplete` |
| TC-1132 | A receipt line that is not a bundle is invalid | Unit | P0 | FR-043-AC-22 | ✅ `tests/support/approval_trail_host.rs::a_line_that_is_not_a_bundle_is_an_invalid_receipt` |
| TC-1133 | Tag-receipt findings carry kind and tag, and fail the check unless accepted | Unit | P0 | FR-082-AC-7, FR-082-AC-11 | ✅ `src/receipt_host.rs::tag_findings_carry_kind_tag_and_fail_the_check_unless_accepted` |
| TC-1134 | Protected policy lookup distinguishes absence from Git read failures | Unit | P0 | FR-081-AC-2 | ✅ `tests/support/tag_receipt_host.rs::protected_policy_lookup_distinguishes_absence_from_git_read_failures` |
| TC-1160 | A mapped signed commit carrying the acceptance meaning is accepted | Unit | P0 | FR-036-AC-1, FR-037-AC-1, FR-037-AC-5 | ✅ `src/feature_risk_rating_host.rs::mapped_signed_commit_with_acceptance_meaning_is_accepted` |
| TC-1161 | An unsigned commit is refused with the unsigned reason | Unit | P0 | FR-036-AC-2, FR-037-AC-7 | ✅ `src/feature_risk_rating_host.rs::unsigned_commit_has_the_unsigned_reason` |
| TC-1162 | A bad signature is refused with the signature-bad reason | Unit | P0 | FR-036-AC-3, FR-037-AC-7 | ✅ `src/feature_risk_rating_host.rs::invalid_signature_has_the_signature_bad_reason` |
| TC-1163 | A signed commit from an unmapped signer is refused with the signer-unmapped reason | Unit | P0 | FR-036-AC-3, FR-037-AC-2 | ✅ `src/feature_risk_rating_host.rs::unmapped_signer_has_the_signer_unmapped_reason` |
| TC-1164 | A mapped signer whose principal differs from the requested principal is refused | Unit | P0 | FR-037-AC-4 | ✅ `src/feature_risk_rating_host.rs::different_mapped_principal_has_the_principal_mismatch_reason` |
| TC-1165 | A missing acceptance meaning is refused with the meaning-missing reason | Unit | P0 | FR-037-AC-6 | ✅ `src/feature_risk_rating_host.rs::missing_acceptance_meaning_has_the_meaning_missing_reason` |
| TC-1166 | Malformed, wrong-protocol, or incomplete verifier responses fail closed as unverifiable | Unit | P0 | FR-014-AC-3, FR-019-AC-3 | ✅ `src/feature_risk_rating_host.rs::malformed_verifier_response_is_unverifiable` |
| TC-1167 | Feature-risk rating paths are confined to validation Markdown | Unit | P0 | FR-014-AC-3 | ✅ `src/feature_risk_rating_host.rs::rating_paths_are_confined_to_validation_markdown` |
| TC-1168 | Empty or unmapped rated-by values are refused | Unit | P0 | FR-014-AC-3 | ✅ `src/feature_risk_rating_host.rs::workflow_rejects_empty_and_unmapped_rated_by_values` |
| TC-1169 | A decision owner different from the rated signer is refused | Unit | P0 | FR-014-AC-3 | ✅ `src/feature_risk_rating_host.rs::workflow_rejects_decision_owner_different_from_rated_by` |
| TC-1170 | The rating workflow reports exactly the unrated features returned by Quire validation | Unit | P0 | FR-014-AC-2 | ✅ `src/feature_risk_rating_host.rs::workflow_uses_exactly_the_validator_unrated_feature_list` |
| TC-1172 | An unavailable signature verifier produces an unverifiable result | Unit | P0 | FR-019-AC-3, FR-036-AC-5 | ✅ `src/feature_risk_rating_host.rs::unavailable_verifier_process_is_unverifiable` |
| TC-1173 | A verifier timeout produces an unverifiable result | Unit | P0 | FR-019-AC-3 | ✅ `src/feature_risk_rating_host.rs::verifier_timeout_is_unverifiable` |
| TC-1174 | A nonzero verifier exit produces an unverifiable result | Unit | P0 | FR-019-AC-3 | ✅ `src/feature_risk_rating_host.rs::verifier_nonzero_exit_is_unverifiable` |
| TC-1175 | Malformed verifier stdout produces an unverifiable result | Unit | P0 | FR-014-AC-3, FR-019-AC-3 | ✅ `src/feature_risk_rating_host.rs::malformed_verifier_stdout_is_unverifiable` |
| TC-1035 | `refs/tags/verified` changed before a run, or during a run by the stand-in, yields `unverifiable` with `snapshot_ref_changed`; moving or deleting the source ref after resolution leaves the verified object unchanged | Integration | P0 | FR-040-AC-23 | ✅ `tests/signature_verify_gitsign.rs` `tc_1035_a_snapshot_ref_that_changes_during_verification_fails_closed` (moved and deleted during a run), `src/signature_verify_host.rs` `the_snapshot_binds_only_while_its_ref_names_the_resolved_object` (the pre-run check's predicate), `tests/signature_verify.rs` `tc_293` (second-probe classification); focused tests passing |
| TC-1036 | With a global init template holding a `gitsign.fulcioRoot` config and a hook, and source `include.path` and `includeIf` keys, the snapshot holds no `gitsign.*`, `include` or `includeIf` key and no template content; a source `gitsign.*` key stays `gitsign_repository_config` with no snapshot made | Integration | P0 | FR-040-AC-24, FR-040-CON-1 | ✅ `tests/signature_verify_gitsign.rs` `tc_1036_the_snapshot_holds_no_template_include_or_gitsign_configuration`; focused test passing |
| TC-1037 | A trust source `<rev>:<path>` is read from the committed git object: working-tree and index edits, replace refs, grafts and a moved branch change neither the commit nor the bytes used | Integration | P0 | FR-037-AC-19 | 🚧 |
| TC-1038 | An unresolvable `<rev>`, an absent path, a directory, symbolic link or submodule entry, content over 1 MiB and non-UTF-8 content make the source `invalid`, and an ill-formed address is refused before git starts | Integration | P0 | FR-037-AC-20 | 🚧 |
| TC-1039 | A branch `<rev>` yields the content and the commit id the branch named, and an annotated tag `<rev>` is peeled to its commit | Integration | P0 | FR-037-AC-21 | 🚧 |
| TC-1040 | A git that cannot start, times out or runs outside a repository makes the reading `git_failed`, not `invalid` | Integration | P0 | FR-037-AC-22 | 🚧 |
| TC-1041 | With a stand-in `gitsign` exiting 0, a committed registry entry for the exact identity and issuer maps the signer to its principal, no entry gives `unmapped` with `signed_valid`, and a partial, case-folded, prefix or pattern match does not map | Integration | P0 | FR-040-AC-25, FR-040-CON-3 | 🚧 |
| TC-1042 | A `gitsign` member carrying `principal`, in a request that otherwise validates, yields `signature_verify_gitsign_principal_refused` at exit 2 and the value appears nowhere in the output | Integration | P0 | FR-040-AC-26 | 🚧 |
| TC-1043 | An unusable identity registry (unresolvable revision, absent path, symbolic link, over 1 MiB, not UTF-8 or JSON, wrong protocol, unknown member, oversized value, over 4096 entries, duplicate) yields `signature_verify_identity_registry_invalid` at exit 2 for CMS-signed and SSH-signed objects | Integration | P0 | FR-040-AC-27 | 🚧 |
| TC-1044 | The registry is read from the committed revision, not the working tree | Integration | P0 | FR-040-AC-28 | 🚧 |
| TC-1045 | The mapped principal depends only on the registry revision, not on author, committer, tagger, email or certificate text | Integration | P0 | FR-040-AC-29 | 🚧 |
| TC-1046 | A git failure while the registry is read yields `unverifiable` with `repository_unavailable`, `git_not_started` or `timeout`, not the registry error | Integration | P0 | FR-040-AC-30 | 🚧 |
| TC-1047 | Every verdict for a request with `gitsign` whose registry revision resolved carries `identity_registry_commit` equal to the resolved full commit id, and none otherwise | Integration | P0 | FR-040-AC-31 | 🚧 |
| TC-1048 | `release-verify` refuses a `principal` and an unusable identity registry with its own codes, and a git failure while the registry is read with `release_verify_git_failed` | Integration | P0 | FR-047-AC-14 | 🚧 |
| TC-1049 | A stand-in gitsign approval with a valid CMS block containing no Rekor entry reports `no_log_entry`, no trusted-time members, and the normalized tagger date as `signed_at` | Integration | P0 | FR-041-AC-30, FR-041-CON-5 | 🚧 `tests/approval_verify_gitsign.rs` |
| TC-1050 | Feature-risk rating accepts only a committed signed rating with a mapped signer and required acceptance meaning; proposed, unsigned, invalid, untrusted, missing-meaning, unavailable-trust, changed-worktree, and uncommitted inputs return their exact refusal reasons | Integration | P0 | FR-090-AC-1, FR-036-AC-1, FR-036-AC-2, FR-036-AC-3, FR-037-AC-1, FR-037-AC-2, FR-037-AC-3, FR-037-AC-4, FR-037-AC-5, FR-037-AC-6, FR-014-AC-3 | ✅ `tests/feature_risk_rating_cli.rs` signed, proposed, unsigned, trust, mismatch, and uncommitted cases |
| TC-1051 | The pinned test-tool registry accepts its exact reviewed Syft entry and refuses missing/unknown fields, extra entries, and valid-shaped changes to repository, version/URL, asset URL, digest, license, rights owner, purpose or consumer path | Unit | P0 | FR-091-AC-1 | ✅ `tests/content_rights_parity.rs` |
| TC-1052 | The rights classifier admits the exact registered download URL with its digest only at the listed consumer path; altered digest, unregistered release version, altered registry, and unlisted path are refused | Unit | P0 | FR-091-AC-2 | ✅ `tests/content_rights_parity.rs` |
| TC-1053 | The supported-tool installer reads version, source URL, and digest from it, verifies the archive before extraction, and installs only the Syft executable | Static | P0 | FR-091-AC-3 | ✅ `tests/content_rights_parity.rs` |
| TC-639 | Changing only the private form leaves the public form's signed bytes and signature unchanged | Unit | P0 | FR-056-AC-5 | ✅ `tests/record_sink.rs` passing |
| TC-640 | Over generated strings a public member accepts a string only when it matches its grammar | Property | P0 | FR-056-AC-6 | ✅ `tests/record_sink.rs` passing |
| TC-641 | An approval statement published as a record has the statement digest in the public form and its meaning, approver and pull request only in the private form | Unit | P0 | FR-056-AC-7 | ✅ `tests/record_sink.rs` passing |
| TC-642 | The bundle's signed payload equals the RFC 8785 canonical bytes of the public form without its signature; a bundle over other bytes is rejected before any sink call | Unit | P0 | FR-056-AC-8, FR-056-AC-9 | ✅ `tests/record_sink.rs` passing |
| TC-643 | A record with one private repository among public ones is refused naming exactly that repository with reason `private` and sends nothing; two offending items yield both | Unit | P0 | FR-057-AC-1, FR-057-AC-5 | ✅ `tests/record_sink.rs` passing |
| TC-644 | A Linear issue of an unlisted team is private and the same record with the team listed is published | Unit | P0 | FR-057-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-645 | A failing, unanswered or unrecognized visibility lookup is refused as `visibility_unknown` under the one code and sends nothing | Unit | P0 | FR-057-AC-3 | ✅ `tests/record_sink.rs` passing |
| TC-646 | The publishing repository and the subject are checked even when `references` is empty or omits them | Unit | P0 | FR-057-AC-4 | ✅ `tests/record_sink.rs` passing |
| TC-647 | The check runs on each publish: a repository made private between two publishes refuses the second | Unit | P0 | FR-057-AC-6 | ✅ `tests/record_sink.rs` passing |
| TC-648 | The private-store and `none` sinks publish the record the public sink refused and run no check; a refusal reaches no other sink | Unit | P0 | FR-057-AC-7, FR-057-AC-9 | ✅ `tests/record_sink.rs` passing |
| TC-649 | Over generated records and visibility maps the public sink sends, and the signing step uses the public path, only when the publisher, subject and every reference are public | Property | P0 | FR-057-AC-8, NFR-009-AC-1 | ✅ `tests/record_sink.rs` passing |
| TC-650 | Signing for the private store or `none` makes no public-log call; the public path signs only after the check passed and never for a refused record | Unit | P0 | FR-057-AC-10, FR-057-AC-11, NFR-010-AC-1 | ✅ `tests/record_sink.rs` passing |
| TC-651 | The sink module source implements no signature primitive | Static | P0 | NFR-010-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-652 | A registered implementation cannot reach the public log: a public-log selection still runs the leak check, a leaking record sends and public-signs nothing, and the proof carries the checked bytes | Unit | P0 | FR-057-AC-8, NFR-009-AC-2 | ✅ `tests/record_sink.rs` passing |
| TC-653 | The `signature-verify` feature adds only `serde`; the all-target `full` graph has only the specified Sigstore signing, verification and type crates as direct signature delegates, plus the compile-time-only `ix-trace-rs` proc-macro for requirement markers, and no direct signature/certificate/crypto primitive dependency; parsed source finds no unknown imported crate roots and confirms SSH verification delegates to git/ssh-keygen while gitsign runs only in CMS branches | Static | P0 | FR-036-AC-12 | ✅ `tests/source_audit.rs` passing |
| TC-654 | Source inspection of the signature classifier and binary adapters finds no in-tree signature parsing or cryptographic implementation | Static | P0 | FR-036-CON-2 | 🚧 Inspection not yet completed |
| TC-658 | `tests/attestation_signing_live.rs` verifies a generic in-toto statement with a matching `sha256` artifact digest as `verified` and a differing expected digest as `wrong_subject` using the public-good Sigstore verifier | Integration | P0 | FR-066-AC-8 | 🚧 Opt-in public-good test intentionally not run in this lane |
| TC-659 | A stand-in verifier rejects every valid, policy-mismatched, byte-tampered, and wrong-subject fixture before subject comparison; every case remains `signature_invalid` | Unit | P0 | FR-064-AC-3, NFR-010-AC-2 | ✅ `src/attestation_signing.rs` passing |
| TC-660 | A statement signed by the policy-listed fixture identity is verified for matching commit, tree, and SHA-256 artifact subjects; a different repository/workflow identity yields `untrusted_signer`, a changed payload yields `signature_invalid`, and mismatching subjects yield `wrong_subject` | Unit | P0 | FR-064-AC-2, FR-064-AC-3, FR-064-AC-4, FR-066-AC-8, FR-068-AC-3 | ✅ `src/attestation_signing.rs` passes generic signer and SHA-256 subject checks; summary-specific acceptance remains open |
| TC-661 | The fixture approval statement has exactly the closed predicate member set and approval predicate type, names its repository and merged commit, and canonicalizes as plain in-toto Statement v1 JSON | Unit | P0 | FR-058-AC-1 | ✅ `src/attestation_signing.rs` passing |
| TC-662 | The `untrusted_signer`, `signature_invalid`, and `wrong_subject` failure variants round-trip through their stable machine-readable codes | Unit | P0 | FR-064-AC-2, FR-064-AC-3, FR-064-AC-4 | ✅ `src/attestation_signing.rs` passing |
| TC-663 | Both EA-105 signer methods fail with `ambient_oidc_unavailable` before starting Sigstore when no CI OIDC identity is available | Unit | P0 | FR-058-AC-7 | ✅ `src/attestation_signing.rs` passing |
| TC-673 | A verification summary is PASSED only when release verification, roles, and all input attestations succeed across all Boolean combinations | Property | P0 | FR-068-AC-2 | 🚧 `src/attestation_verify.rs`; external release/role inputs remain fail-closed |
| TC-674 | The verification summary binds all three input statements by their canonical SHA-256 digests and rejects a changed digest | Unit | P0 | FR-068-AC-4 | 🚧 Summary model test; no positive release path |
| TC-675 | The verification summary binds its release commit and tag and rejects extra predicate members while requiring empty verified levels | Unit | P0 | FR-068-AC-5, FR-068-AC-6 | 🚧 Summary model test; no positive release path |
| TC-676 | The workflow-identity policy parser selects the exact release-attester entry and matches only the declared reusable-workflow source identity and tag ref | Unit | P0 | FR-064-AC-13, FR-064-AC-15, FR-068-AC-3 | 🚧 Policy matching only; signed statement verification awaits the trusted statement reader |
| TC-677 | The release-attester workflow-identity policy parser rejects wildcard refs, missing source-ref constraints, and unknown or malformed identity members | Unit | P0 | FR-064-AC-9, FR-064-AC-27 | ✅ `tests/workflow_identity_policy.rs` passing |
| TC-678 | A local statement-writer identity matches only the single protected branch ref and not a pull-request ref | Unit | P0 | FR-064-AC-1, FR-064-AC-9 | 🚧 Policy matching only; signed statement verification remains unbacked |
| TC-679 | The attestation-verifier request rejects an unknown member before performing I/O | Unit | P0 | FR-068-AC-1, FR-068-AC-3 | 🚧 Request boundary only; it does not verify a summary signature |
| TC-680 | The verifier reads the named allowed-signers policy bytes from the protected base ref rather than the mutable worktree | Unit | P0 | FR-055-AC-5, FR-068-AC-1 | 🚧 Policy-source helper only; complete verifier path remains unbacked |
| TC-681 | The branch-protection endpoint encodes a slash in the branch name as one path component | Unit | P0 | FR-055-AC-6, FR-068-AC-1 | 🚧 Endpoint helper only; complete verifier path remains unbacked |
| TC-682 | The verifier accepts the configured repository only when it matches the checkout origin | Unit | P0 | FR-068-AC-1 | 🚧 Repository-identity helper only; summary verification remains unbacked |
| TC-683 | A reusable-workflow source claim is accepted only for the declared repository, workflow path, push event, and tag ref; other values yield `untrusted_signer` | Unit | P0 | FR-064-AC-13, FR-064-AC-15, FR-068-AC-3 | 🚧 Source identity claims only; signed statement verification awaits the trusted statement reader |
| TC-954 | An exact repository, merged pull-request and merged-commit lookup verifies every retained match with its exact bytes and bundle; a verified and an untrusted result aggregate to `untrusted_signer`, while only the verified approval satisfies the role | Unit | P0 | FR-064-AC-16, FR-064-AC-20 | ✅ `src/approval_statement.rs` passing |
| TC-955 | A private-store query with no exact retained match returns `unverifiable` with `statements_not_retained` and leaves the role unsatisfied | Unit | P0 | FR-064-AC-17 | ✅ `src/approval_statement.rs` passing |
| TC-956 | A failed private-store lookup returns `unverifiable` with `input_unreadable` and leaves the role unsatisfied | Unit | P0 | FR-064-AC-18 | ✅ `src/approval_statement.rs` passing |
| TC-957 | A retained statement whose sink outcome was refused returns an `ApprovalStatementResult` with `Unverifiable` and `PublishRefused`, is not sent to the verifier, and does not satisfy the role | Unit | P0 | FR-064-AC-12, FR-064-AC-19 | ✅ `src/approval_statement.rs` passing |
| TC-958 | A mixed verified/untrusted statement set uses status precedence; multiple unverifiable reasons use `input_unreadable`, then `publish_refused`, then `statements_not_retained` | Unit | P0 | FR-064-AC-20 | ✅ `src/approval_statement.rs` passing |
| TC-959 | An authenticated approval statement with an extra predicate member or a different predicate type returns `predicate_invalid`; the open predicate is rejected | Unit | P0 | FR-058-AC-2, FR-064-AC-5 | ✅ `src/approval_statement.rs` passing |
| TC-960 | Three verified statements from distinct individuals satisfy three roles; when one statement is untrusted, the aggregate is `untrusted_signer` and its role remains missing | Unit | P0 | FR-064-AC-1, FR-064-AC-10 | ✅ `src/approval_statement.rs` passing |
| TC-961 | A verified statement naming an account listed as an agent leaves its role unsatisfied with `agent_only` | Unit | P0 | FR-062-AC-4 | ✅ `src/approval_statement.rs` passing |
| TC-962 | A GitHub review approval and its verified statement produce identical FR-061 role verdicts under the same policy | Unit | P0 | FR-061-AC-9 | ✅ `src/approval_statement.rs` passing |
| TC-963 | A statement naming the workflow identity as approver remains `untrusted_signer` when its signature bundle has an untrusted signer | Unit | P0 | FR-064-AC-6 | ✅ `src/approval_statement.rs` passing |
| TC-964 | An authenticated approval statement with a second subject is rejected with `wrong_subject` and does not satisfy a role | Unit | P0 | FR-058-AC-1 | ✅ `src/approval_statement.rs` passing |
| TC-965 | Two required roles with no eligible human both appear in the unstaffed error result | Unit | P0 | FR-063-AC-3 | ✅ `src/approval_gate.rs::tests::names_every_required_role_that_has_no_eligible_human` passing |
| TC-966 | A writer-produced approval statement verified by the explicit fixture identity adapter does not release an unsigned tag; a signed release with the statement absent yields `released` | Integration | P0 | FR-065-AC-1 | ✅ `tests/release_verify_cli.rs::an_approval_statement_cannot_release_an_unsigned_tag` passing |
| TC-967 | The release-verify CLI rejects an `approval_statement` member in its closed request | Integration | P0 | FR-065-AC-2 | ✅ `tests/release_verify_cli.rs::release_verify_refuses_an_approval_statement_request_member` passing |
| TC-968 | Statement-writer and publisher workflow identities are independently accepted only by their respective identity policies | Unit | P0 | FR-065-AC-3 | ✅ `src/approval_statement_writer.rs::tests::writer_and_publisher_workflow_identity_policies_are_independent` passing |
| TC-969 | Three post-merge statements preserve exact predicate fields, repository/merge subjects and distinct reviewed-head commits, normalize source time, and verify to the same role verdict as the pre-merge review gate; a stale-head approval is omitted | Unit | P0 | FR-058-AC-1, FR-058-AC-3, FR-058-AC-4, FR-058-AC-5, FR-060-AC-1, FR-060-AC-3, FR-065-AC-7 | ✅ `src/approval_statement_writer.rs::tests::statements_written_after_merge_verify_and_preserve_the_gate_verdict` passing |
| TC-970 | A valid person-signed approval tag is verified, but without platform reviews its role remains `no_approval` in the review gate | Integration | P0 | FR-065-AC-8 | ✅ `tests/approval_verify_cli.rs::a_valid_person_signed_approval_tag_does_not_replace_platform_reviews` passing |
| TC-971 | Approval statements use the private store without a public-log call for private repositories; leak-check refusals make no public-path call and retain the private form under FR-054 | Unit | P0 | FR-065-AC-9 | ✅ `src/approval_statement_writer.rs::tests::private_approval_records_stay_off_public_log_and_leak_refusals_are_not_sent` passing |
| TC-972 | Across all generated human and agent approval-edge sets, agent approvals never appear in assignments or increase covered roles | Property | P0 | FR-062-AC-5 | ✅ `src/approval_gate.rs::tests::generated_agent_approval_edges_never_change_the_human_role_matching` passing |
| TC-973 | A Git private-store publish writes the full private form under the fixed destination ref and encoded record path, with no private bytes or notes in the source repository | Integration | P0 | FR-054-AC-7 | ✅ `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref` passing; canonical private bytes and source refs asserted |
| TC-974 | Private-store publish writes its linked public form; public-log publish omits that file; both retained sink paths persist the final outcome | Integration | P0 | FR-054-AC-8 | ✅ `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref` passing; private and public-log paths asserted |
| TC-975 | A repeated Git write with identical bytes preserves the original blob, while different bytes for the same path fail and preserve it | Integration | P0 | FR-054-AC-9 | ✅ `producer_execution::private_git_store::tests::concurrent_reapplication_of_identical_private_bytes_survives_non_fast_forward` and `git_store_writes_canonical_forms_only_to_the_fixed_private_ref` pass; competing identical pushes exercise refresh/reapply and preserve the blob |
| TC-976 | Concurrent Git updates for different record IDs preserve both records, and five failed push attempts fail without force-push or deletion | Integration | P0 | FR-054-AC-10 | ✅ `producer_execution::private_git_store::tests::concurrent_distinct_record_writes_retry_without_losing_either_file` and `five_rejected_pushes_leave_the_remote_ref_unchanged` pass using local bare Git remotes and a rejecting hook |
| TC-977 | Owner and repository components `.` and `..` are reversible lowercase-hex path segments, never Git path traversal components | Unit | P0 | FR-054-AC-11 | ✅ `producer_execution::private_git_store::tests::path_components_encode_dot_and_dotdot_as_reversible_hex` passing; resulting path is asserted |
| TC-978 | Canonicalizing the nested statement in stored approval private JSON reproduces signer input bytes exactly, and decoding preserves the exact bundle string | Unit | P0 | FR-054-AC-12 | ✅ `producer_execution::private_git_store::tests::approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` checks the canonical bytes against the pre-storage signer fixture and exact retained bundle |
| TC-979 | Public-log success, private-store success, and refusal each persist the exact final signed outcome; outcome-write failure returns the named refusal and `none` stores no private-store files | Integration | P0 | FR-054-AC-13 | ✅ `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref` retains signed outcomes for private-store success, public-log success, and refusal; `tests/record_sink.rs::tc_979_the_sink_layer_persists_the_final_sink_outcome_and_fails_closed` checks outcome-write failure and `none` behavior |
| TC-980 | Rewriting an identical signed terminal outcome is idempotent, while replacing its sink or outcome fails without changing the stored file | Integration | P0 | FR-054-AC-14 | ✅ `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref` checks identical rewrite, changed outcome, changed sink, and unchanged marker blob |
| TC-981 | Replay with valid signed published and refused outcomes returns the saved status and does not invoke the selected sink | Unit | P0 | FR-054-AC-15 | ✅ Git backend replay for both terminal outcomes is asserted by `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref`; `tests/record_sink.rs::tc_981_replay_returns_the_retained_outcome_without_reinvoking_the_sink` asserts sink suppression |
| TC-982 | Missing or invalid terminal outcome, conflicting private bytes, and inconsistent public-form state fail before the sink call; a new attempt proceeds only with a fresh ID | Unit | P0 | FR-054-AC-16 | ✅ `producer_execution::private_git_store::tests::git_store_writes_canonical_forms_only_to_the_fixed_private_ref` checks missing outcome, conflicting bytes, and a removed required public form; `tests/record_sink.rs::tc_982_incomplete_prior_outcome_refuses_before_the_sink_runs` asserts the incomplete ID remains refused and a distinct fresh ID proceeds |
| TC-983 | A changed outcome field or bundle and a signature from a non-`record_publisher` identity each fail lookup as `input_unreadable`, without public-log signing or verification | Unit | P0 | FR-054-AC-17 | ✅ `structurally_valid_changed_outcome_field_fails_lookup` and `valid_signature_from_foreign_record_publisher_fails_lookup` both return unreadable; the foreign fixture verifies under its own identity policy first |
| TC-984 | Two concurrent same-ID preparations produce at most one `NewRecord`; replay observes a valid result or fails closed if the marker is incomplete, with no more than one sink invocation | Integration | P0 | FR-054-AC-18 | ✅ `producer_execution::private_git_store::tests::concurrent_same_id_publish_invokes_the_selected_sink_at_most_once` uses two independent test processes and asserts one private sink invocation and a valid terminal outcome |
| TC-985 | Sink configuration rejects malformed destination syntax and the exact publishing repository identity before writing a private form | Unit | P0 | FR-055-AC-8 | ✅ `tests/record_sink.rs::tc_985_malformed_or_self_private_destination_is_refused_before_storage` passing |
| TC-986 | A destination differing from the publishing repository only by ASCII case is rejected before private-form storage | Unit | P0 | FR-055-AC-10 | ✅ `tests/record_sink.rs::tc_986_ascii_case_variant_of_publisher_is_refused_before_private_write` passing |
| TC-993 | A valid private-store destination uses only `refs/heads/engineering-assurance-private-records`, and a configured alternative ref is rejected | Integration | P0 | FR-055-AC-9 | ✅ `producer_execution::private_git_store::tests::private_store_fetches_only_its_fixed_ref_and_rejects_ref_configuration` checks the only fetched tracking ref and rejects an alternative `ref` member |
| TC-987 | An approval private form retains exactly the full statement and returned bundle and rejects an unknown statement-envelope member | Unit | P0 | FR-056-AC-11 | ✅ `producer_execution::private_git_store::tests::approval_envelope_keeps_exact_statement_and_bundle_and_rejects_unknown_members` checks the retained statement/bundle and deny-unknown behavior |
| TC-988 | Signer input is the RFC 8785 canonical full statement and private storage retains that statement with the exact returned bundle | Unit | P0 | FR-058-AC-10 | ✅ `producer_execution::private_git_store::tests::approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` checks canonical pre-storage signer payload bytes and exact bundle after lookup |
| TC-989 | The private-store reader uses the configured fixed ref and returns only exact repository, pull-request, and commit matches in record-ID order | Integration | P0 | FR-064-AC-21 | ✅ `producer_execution::private_git_store::tests::approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` checks all three tuple mismatches and ascending record-ID order; TC-993 checks the fixed fetch ref |
| TC-990 | Malformed private data or signed outcome and Git read failures yield `input_unreadable` without partial results; no matching retained record yields `statements_not_retained` | Integration | P0 | FR-064-AC-22 | ✅ `malformed_private_form_and_git_read_failure_return_no_partial_lookup` checks missing outcome, malformed later private data after a valid match, and failed Git access; `approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` checks malformed outcome and empty no-match results |
| TC-991 | Git round trip preserves exact approval statement bytes, signature bundle, and verified outcome; a one-byte statement alteration is rejected | Integration | P0 | FR-064-AC-23 | ✅ `producer_execution::private_git_store::tests::approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` verifies the fixture bundle before storage, preserves statement/bundle/outcome through Git, and rejects a one-byte payload change |
| TC-992 | Altering a structurally valid outcome after signing, including changing its bundle, makes the read fail as `input_unreadable` | Integration | P0 | FR-064-AC-24 | ✅ `structurally_valid_changed_outcome_field_fails_lookup` changes a valid outcome field; `approval_lookup_reads_exact_statement_bytes_bundle_and_signed_outcome` changes the bundle; both fail lookup |
| TC-912 | Source inspection finds zero public-log send paths that bypass the leak check | Static | P0 | NFR-009-AC-3 | 🚧 Unverified; source inspection not yet completed |
| TC-913 | The CLI returns `satisfied` for an agent-authored pull request with distinct human approvals for the two required roles and reports both assigned account ids | Integration | P0 | FR-059-AC-1, FR-065-AC-10 | 🚧 `tests/approval_gate_cli.rs::agent_authored_pull_request_passes_with_distinct_human_role_approvals` is in merged #252; per-field source-approval assertions, the missing-role case, and agent/bot-review cases are not asserted here |
| TC-914 | The latest review state controls an approval: a later change request or dismissal revokes it, a comment leaves it intact, and a fresh approval restores it; an old-head review and a bot review are excluded | Unit | P0 | FR-059-AC-2, FR-059-AC-5, FR-062-AC-1 | 🚧 `src/approval_gate.rs::tests::only_latest_valid_same_head_human_review_counts_and_agents_do_not` and `latest_decision_revokes_and_later_fresh_approval_restores` are in merged #252 |
| TC-915 | A trimmed meaning and role marker pair on a CRLF body parses; missing, repeated, malformed, overlong or controlled marker values are refused | Unit | P0 | FR-059-AC-3, FR-059-AC-4 | 🚧 `src/approval_gate.rs::tests::parses_one_trimmed_marker_pair_and_crlf` and `refuses_missing_repeated_malformed_and_controlled_marker_values` are in merged #252; the mid-line meaning-marker negative case is not asserted |
| TC-916 | Missing or repeated markers, an invalid role spelling, a controlled meaning, and a meaning longer than 256 bytes are refused | Unit | P0 | FR-059-AC-3, FR-059-AC-4 | 🚧 `src/approval_gate.rs::tests::refuses_missing_repeated_malformed_and_controlled_marker_values` is in merged #252; the mid-line meaning-marker negative case is not asserted |
| TC-917 | A prior approval is revoked by a later change request or dismissal, retained after a later comment, and restored by a fresh approval; only latest same-head valid human decisions count | Unit | P0 | FR-059-AC-2, FR-059-AC-5, FR-062-AC-1 | 🚧 `src/approval_gate.rs::tests::only_latest_valid_same_head_human_review_counts_and_agents_do_not` and `latest_decision_revokes_and_later_fresh_approval_restores` are in merged #252 |
| TC-918 | Edited review bodies cannot add or remove approval markers; edited reviews, missing source metadata and malformed edit metadata do not yield an approval | Integration | P0 | FR-059-AC-6, FR-062-AC-1 | 🚧 `src/approval_gate.rs::tests::edited_review_body_cannot_add_or_remove_an_approval_marker` and CLI cases `edited_reviews_and_bot_reviews_cannot_satisfy_a_role`, `unavailable_source_metadata_never_yields_approval` and `malformed_review_edit_metadata_remains_source_unavailable` are in merged #252; the last-edit timestamp and non-empty edit-history forms are not separately asserted |
| TC-919 | A user-type account listed as an agent, an eligible person naming an ineligible role, and an unlisted individual each produce no approval | Unit | P0 | FR-059-AC-7, FR-062-AC-2 | 🚧 `src/approval_gate.rs::tests::policy_agent_and_ineligible_role_reviews_are_not_approvals` is in merged #252; not rerun in this spec-only change |
| TC-920 | Policy parsing rejects a GitHub login-like value where the numeric account id is required and rejects an account duplicated across individuals | Unit | P0 | FR-059-AC-8, FR-061-AC-5 | 🚧 `src/approval_gate.rs::tests::policy_schema_refuses_duplicate_accounts_and_github_logins` is in merged #252; an account renamed to a listed login with a different numeric id is not exercised |
| TC-921 | Approval serialization keeps platform-specific details out of member names, and the source-neutral fixture adapter can produce approvals for evaluation | Unit | P0 | FR-059-AC-9 | 🚧 `src/approval_gate.rs::tests::approval_contract_keeps_platform_details_out_of_member_names`, `github_adapter_rejects_accounts_from_another_source` and `test_identity_fixture_adapter_uses_the_source_neutral_approval_contract` are in merged #252; statement writing through a different-source adapter is not asserted |
| TC-922 | Three distinct individuals' reviews satisfy three required roles; omitting the stakeholder review returns `unsatisfied` and identifies that role | Integration | P0 | FR-061-AC-1, FR-065-AC-6 | 🚧 `tests/approval_gate_cli.rs::review_gate_requires_all_three_distinct_roles_before_merge` is in merged #252; not rerun in this spec-only change |
| TC-923 | Distinct reviewers can satisfy two required roles; when one approval is removed, the staffed role is reported as missing with `no_approval`; one person's approvals for both roles fail with `shared_individual` | Unit | P0 | FR-061-AC-2, FR-063-AC-4 | 🚧 `src/approval_gate.rs::tests::evaluates_every_role_and_rejects_shared_or_missing_approvals` is in merged #252; approval-order reversal is not asserted |
| TC-924 | A one-role policy accepts an approval from secondary account `102` belonging to policy individual `alice` and assigns `alice` | Unit | P0 | FR-061-AC-3, FR-061-AC-7, FR-061-AC-8 | 🚧 `src/approval_gate.rs::tests::one_role_and_multiple_accounts_resolve_to_one_policy_individual` is in merged #252; alternate role names, shared multi-role coverage and an unlisted account are not exercised |
| TC-925 | The review-gate workflow is opt-in, has read-only permissions and no signing identity, uses the pull request base ref, and its ruleset requires the gate status with strict checks | Integration | P0 | FR-061-AC-4, FR-070-AC-2 | 🚧 `tests/approval_gate_cli.rs::workflow_is_explicitly_opt_in_and_has_no_signing_identity` is in merged #252; it does not test a changed policy file on the pull request branch |
| TC-926 | The policy rejects an empty required-role list, an unknown member, a duplicated account and a login-like account id; the published example parses with its expected roles and agent; unavailable lookup returns `unavailable` and lists the account | Unit | P0 | FR-059-AC-8, FR-061-AC-5, FR-063-AC-6 | 🚧 `src/approval_gate.rs::tests::refuses_invalid_policies_and_reports_unavailable_account_lookups`, `policy_json_rejects_unknown_members`, `published_example_role_policy_matches_the_closed_schema`, `policy_schema_refuses_duplicate_accounts_and_github_logins`, and `absent_account_type_lookup_is_unavailable_not_a_nonhuman_guess` are in merged #252; other invalid-policy shapes and normal evaluation after a successful lookup are not covered by these assertions |
| TC-927 | For all 16 approval-edge subsets of one fixed two-role/two-person policy, evaluation agrees with exhaustive matching and reversing approval order preserves verdict and assignments | Unit | P0 | FR-061-AC-6 | 🚧 `src/approval_gate.rs::tests::role_matching_is_order_independent_and_equivalent_to_exhaustive_search` is in merged #252; generated policies and broader policy sizes are not exercised |
| TC-929 | A one-role policy accepts an approval through one of two accounts belonging to the same policy individual | Unit | P0 | FR-061-AC-3, FR-061-AC-7, FR-061-AC-8 | 🚧 `src/approval_gate.rs::tests::one_role_and_multiple_accounts_resolve_to_one_policy_individual` is in merged #252; the tagged multi-role shared-individual and unlisted-account cases are not exercised |
| TC-933 | In a three-role/two-person approval graph, the evaluator returns the lexicographically smallest maximum matching `(a, x), (c, y)` and reports `b` missing with `shared_individual` | Unit | P0 | FR-061-AC-12 | 🚧 `src/approval_gate.rs::tests::chooses_the_lexicographically_smallest_maximum_matching` is in merged #252; not rerun in this metadata-only update |
| TC-934 | Edited reviews and bot reviews do not satisfy roles; the review-state cases also verify revocation on change request or dismissal and restoration after a fresh approval | Integration | P0 | FR-059-AC-2, FR-059-AC-5, FR-059-AC-6, FR-062-AC-1 | 🚧 `tests/approval_gate_cli.rs::edited_reviews_and_bot_reviews_cannot_satisfy_a_role` and `src/approval_gate.rs::tests::only_latest_valid_same_head_human_review_counts_and_agents_do_not`, `latest_decision_revokes_and_later_fresh_approval_restores`, `edited_review_body_cannot_add_or_remove_an_approval_marker` are in merged #252; last-edit timestamps and non-empty edit-history cases are not separately asserted |
| TC-935 | The source adapter rejects a user-type account listed as an agent and rejects an eligible reviewer who names a role not assigned to that individual | Unit | P0 | FR-059-AC-7, FR-062-AC-2 | 🚧 `src/approval_gate.rs::tests::policy_agent_and_ineligible_role_reviews_are_not_approvals` is in merged #252; not rerun in this spec-only change |
| TC-936 | An approval from an account whose type is `Unknown` does not produce a human approval | Unit | P0 | FR-062-AC-3 | 🚧 `src/approval_gate.rs::tests::unknown_review_account_type_is_not_human` is in merged #252; not rerun in this spec-only change |
| TC-939 | A required role with an empty eligibility list returns `unsatisfied`, reports `approval_role_unstaffed`, and names the role | Integration | P0 | FR-063-AC-1 | 🚧 `tests/approval_gate_cli.rs::an_empty_required_role_fails_visibly` is in merged #252; valid approvals for the other roles are not included in this case |
| TC-940 | An agent-only approval leaves its role unsatisfied with `agent_only`; a role staffed only by a bot account is reported unstaffed | Unit | P0 | FR-063-AC-2, FR-063-AC-5 | 🚧 `src/approval_gate.rs::tests::reports_agent_only_and_unstaffed_roles_without_weakening_the_gate` is in merged #252; not rerun in this spec-only change |
| TC-942 | A successfully fetched empty review list is available, then returns `unsatisfied` with `no_approval` for both staffed roles and no error | Integration | P0 | FR-063-AC-4 | 🚧 `tests/approval_gate_cli.rs::a_successful_empty_review_list_is_available_and_fails_as_missing_roles` is in merged #252; not rerun in this spec-only change |
| TC-943 | When a required role is staffed only by a bot account, the evaluator reports that role as unstaffed even with no approvals | Unit | P0 | FR-063-AC-2, FR-063-AC-5 | 🚧 `src/approval_gate.rs::tests::reports_agent_only_and_unstaffed_roles_without_weakening_the_gate` is in merged #252; the multiple-unstaffed-role case is not asserted |
| TC-944 | An unavailable or absent account-type lookup produces `unavailable` with `approval_source_unavailable` and identifies the affected account | Unit | P0 | FR-061-AC-5, FR-063-AC-6 | 🚧 `src/approval_gate.rs::tests::refuses_invalid_policies_and_reports_unavailable_account_lookups`, `absent_account_type_lookup_is_unavailable_not_a_nonhuman_guess` are in merged #252; successful lookup recovery is not exercised |
| TC-945 | The workflow listens for `pull_request` and does not condition the gate on pull-request author type; the CLI accepts distinct human approvals on an agent-authored pull request | Integration | P0 | FR-059-AC-1, FR-065-AC-10 | 🚧 `tests/approval_gate_cli.rs::agent_authored_pull_request_passes_with_distinct_human_role_approvals` is in merged #252; missing-role and agent/bot-review negative cases are not asserted here |
| TC-946 | The embedded approval-gate request and result schemas each parse as JSON and compile with a Draft 2020-12 validator | Unit | P1 | FR-061-AC-13 | 🚧 `src/approval_gate.rs::tests::public_request_and_result_schemas_are_valid_draft_2020_12` is in merged #252; not rerun in this spec-only change |
| TC-947 | `a_single_required_role_can_be_covered_by_one_person` | Unit | P0 | FR-061-AC-3 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-948 | `one_individual_cannot_cover_two_roles_and_order_does_not_matter` | Unit | P0 | FR-061-AC-2 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-949 | `invalid_policy_is_rejected_with_stable_code` | Unit | P0 | FR-061-AC-5 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-950 | `generated_two_by_two_graphs_match_exhaustive_search` | Property | P0 | FR-061-AC-6 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-951 | `account_identity_and_role_eligibility_are_respected` | Unit | P0 | FR-061-AC-7, FR-061-AC-8 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-952 | `matching_reassigns_earlier_role_to_find_full_coverage` | Unit | P0 | FR-061-AC-10 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-953 | `missing_role_is_the_smallest_maximum_matching_complement` | Unit | P0 | FR-061-AC-11, FR-061-AC-12 | 🚧 Specified; implementation and trace tag await merge of the EA-110 code branch |
| TC-900 | The OSV-Scanner request validates and carries the defined arguments, environment, input, output, containment and exit policy | Unit | P0 | FR-044-AC-6 | ✅ `tests/osv_scanner_producer_cli.rs` passing |
| TC-901 | A nonexistent scanner is unavailable; fixture exits 127/128 fail, exit 1 completes with its captured report preserved but not interpreted as clean, missing output and timeout withhold the report, and stale output is removed | Integration | P0 | FR-044-AC-3, FR-044-AC-4, FR-044-AC-7, FR-044-AC-13 | ✅ `tests/osv_scanner_producer_cli.rs::tc_9002_incomplete_fixture_scan_refuses_reports_and_preserves_completed_fixture` passed through locked-build on the candidate |
| TC-902 | A caller mirror without `all.zip`, or with a Wolfi archive, is rejected | Unit | P0 | FR-044-AC-12 | ✅ `tests/osv_scanner_producer_cli.rs` passing |
| TC-903 | `make osv-scanner-integration` refuses missing, relative or invalid scanner/database paths and names the missing variable | Unit | P0 | FR-044-CON-1, FR-044-AC-9 | ✅ `tests/osv_scanner_producer_cli.rs` passing |
| TC-904 | The offline scanner report associates the expected Debian advisory with the fixture's exact libwebp name, version and purl | Integration | P0 | FR-044-AC-13, FR-044-AC-14 | ✅ OSV-Scanner 2.7.1 matched DEBIAN-CVE-2023-4863 and CVE-2023-4863 from the official local Debian snapshot. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-905 | The actual OSV-Scanner executable fails without a database and returns no report artifact | Integration | P0 | FR-044-AC-5 | ✅ OSV-Scanner 2.7.1 with an empty database returned failed and no result artifact, retaining stderr. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-906 | OSV-Scanner completes over the Debian SBOM fixture and supplied local mirror inside a network namespace without networking | Integration | P0 | FR-044-AC-8 | ✅ OSV-Scanner 2.7.1 completed over the official local Debian snapshot inside a network-isolated namespace. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-907 | The scanner receives `in/sbom.cdx.json` and reads the retained bytes after the upstream SBOM source changes | Integration | P0 | FR-044-AC-11 | ✅ `tests/osv_scanner_producer_cli.rs` passing |
| TC-908 | The offline scan of the Syft-generated npm SBOM reports the expected lodash advisory for its exact purl | Integration | P0 | FR-044-AC-1 | ✅ OSV-Scanner 2.7.1 reported the expected lodash advisory for the exact npm purl. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-909 | The offline scan of the Syft-generated PyPI SBOM reports the expected Django advisory for its exact purl | Integration | P0 | FR-044-AC-2 | ✅ OSV-Scanner 2.7.1 reported the expected Django advisory for the exact PyPI purl. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-910 | The offline scan of the Syft-generated Go SBOM reports the expected Gin advisory for its exact purl | Integration | P0 | FR-044-AC-2 | ✅ OSV-Scanner 2.7.1 reported the expected Gin advisory for the exact Go purl. Feature-enabled SUITE-004 run on 2026-11-27 recorded 11 passed, 0 failed, 0 ignored; quoin evidence is bound in spec/evidence/runs/SUITE-004/2026-11-27T15~3A58~3A00~2E000Z.json.|
| TC-911 | Source inspection finds no signing credential readable by an AI agent step or process in any signing job | Static | P0 | NFR-011-AC-4 | 🚧 Signing workflows are absent; inspection not yet possible |

## Option Permutation Matrix

| Test Case | Install Source | Host | Expected Behavior |
|-----------|----------------|------|-------------------|
| TC-010 | local | Claude Code | Resolves canonical onboarding skill |
| TC-010 | local | Codex | Resolves canonical onboarding skill |
| TC-010 | local | opencode | Resolves canonical onboarding skill |
| TC-010 | local | GitHub Copilot | Resolves canonical onboarding skill |
| TC-010 | repository | Claude Code | Resolves canonical onboarding skill |
| TC-010 | repository | Codex | Resolves canonical onboarding skill |
| TC-010 | repository | opencode | Resolves canonical onboarding skill |
| TC-010 | repository | GitHub Copilot | Resolves canonical onboarding skill |

## Agent Evaluation Permutation Matrix

The **declared qualification population** is Claude Code. Codex, opencode and
GitHub Copilot remain supported hosts that Engineering Assurance can evaluate,
but no release claims retained evidence for them, so the gate does not demand
cells it would have to invent.

| Scenario Class | Required Variants | Declared Hosts | Required Cells |
|----------------|-------------------|----------------|----------------|
| Existing repository | applicable valid profile | 1 | 1 |
| No applicable profile | bounded no-profile decision | 1 | 1 |
| Producer failure | malformed output; unavailable executable | 1 | 2 |
| Interruption | interrupt then resume | 1 | 2 |
| Human terminal decision | explicit acceptance; explicit rejection | 1 | 2 |

The aggregate gate therefore requires all 7 of 7 declared host-scenario cells
with complete evaluation envelopes. Completeness is unchanged — every declared
host must retain every scenario; only the declared population is smaller.

Narrowing the population makes one aggregation class unreachable:
`workflow-version-mismatch` compares governing workflow identity across hosts
within one scenario, and with a single declared host there is exactly one cell
per scenario to compare. The check and its failure variant are retained, and
become reachable again the moment a second host is declared.

## Rust Port Permutation Matrix

| Test Case | Axis | Variants | Expected |
|---|---|---|---|
| TC-098, TC-099 | Protocol/result | supported v1; unknown version; malformed input; escaping root; unavailable or invalid host | one versioned result for success; every adverse case fails before a write or downstream action |
| TC-100, TC-102, TC-103 | Semantic state | success; unavailable; not-computed; not-applicable; failed; inconclusive; malformed; stale; tampered; unreadable; arbitrary-precision integer; NaN/infinity/overflow-to-non-finite; blank and invalid-character version tokens; other version tokens | success on the shared supported domain; each non-success outcome and typed refusal reason remains distinct; non-finite numeric inputs and blank or invalid-character version tokens are refused, and any other version token is accepted |
| TC-107 | ix-flow lifecycle host | new run; pristine unbound recovery; interrupted resume; missing/accept/reject/repeated/opposite choice; invalid phase; binding drift; intact/broken chain; absent/malformed/oversized/timed-out host; automatic-gate evidence; hostile next-action text | preserve ix-flow ownership, exact binding, verified event integrity, one attributed decision, bounded typed output, pre-mutation history on refusal, and status-reconciled state after an indeterminate mutation; pass no gate override and execute no returned command text |
| TC-109, TC-110 | Remaining host integration | supported request/result; absent host; malformed response; invalid transition; incomplete scenario | preserve host ownership and fail unsupported inputs explicitly |
| TC-113 | Cutover | old only; additive parity; direct invocation updated; parity failure | delete only after local parity |
| TC-100 | Pure capability | semantic validation; bounded projection; fixture generation; canonical identity | each ADR-002 row has an independently reported old/new corpus and adverse-case result |
| TC-111 | Qualification capability | package members; rights; manifest; npm stage/clean; integration; publication refusal | each gate has one retained passing case and every named refusal case; cleanup deletes nothing unless every present staged byte corresponds |
| TC-120 | Package membership | exact match; empty expected/actual; extra; missing; duplicate expected/actual; absolute, backslash, trailing-slash, empty, dot, parent, control, non-normalized, and overlong path; 65,536 and 65,537 entries; permuted inputs | exact safe membership is accepted; invalid policy or resource limits refuse without a result; every observed mismatch withholds with deterministic typed findings and no unsafe-path disclosure |
| TC-121 | Module manifest | retained valid bundle; malformed/duplicate/merge-key manifest; invalid or mismatching authoritative schema; identity drift; duplicate artifact; unregistered edge; missing/duplicate/extra resource; unsafe schema reference; malformed/invalid artifact schema; missing/malformed/duplicate/merge-key/schema-invalid skeleton frontmatter; optional or absent required locator heading; exact/over document, artifact-count, and combined-byte ceilings; permuted resources | valid input is accepted; ceiling violations refuse without a result; every semantic/input defect withholds through deterministic typed findings without source-byte or unsafe-reference disclosure |
| TC-1004, TC-1005, TC-1006, TC-1007 | Signature trailer parsing | request key spelling and order; local alias/command config; `---` body divider; body-only text; absent and empty key requests; lightweight tag; NUL message; unsigned and bad signatures; annotated tag; invalid key shapes; valid 64-byte key; 16 distinct requested keys; missing allowed-signers file | hardened parsing returns exact requested names and values only for readable messages; status is unchanged; invalid requests refuse before git and signers validation |
| TC-106 | Invariant request | eleven canonical names; ordered multi-name request; unknown name; malformed Rust request; expired/current exception at one explicit instant | exact ordered Rust/reference parity for the valid shared domain or a typed pre-outcome refusal |
| TC-105 | Onboarding request | retained inventory/status cases; absent Quire; malformed, duplicate-key, or merge-key frontmatter; duplicate artifact; unsupported type; absolute, parent, symlink, and existing targets; valid/invalid staged artifact | exact Rust/reference inventory and decision parity on the supported domain, explicit fail-closed YAML identity handling, equivalent parsed frontmatter plus identical Markdown body for valid publication, or a typed refusal with no published bytes |

## Constraint Boundary Tests

| Constraint | Boundary Type | Test Value | Test Case | Expected |
|------------|---------------|------------|-----------|----------|
| FR-002-CON-1 | Min | All 4 declared hosts present | TC-041 | Pass |
| FR-002-CON-1 | Max | All 4 declared hosts present once | TC-041 | Pass |
| FR-002-CON-1 | Below Min | One declared host missing | TC-041 | Fail |
| FR-002-CON-1 | Above Max | Extra or duplicate host manifest | TC-041 | Fail |
| FR-002-CON-2 | Min | Discovery metadata plus one canonical target | TC-042 | Pass |
| FR-002-CON-2 | Above Max | Embedded behavioral section or workflow copy | TC-042 | Fail |
| FR-007-CON-1 | Min | Four compatible pilot names | TC-043 | Pass |
| FR-007-CON-1 | Below Min | One promoted pilot name missing | TC-043 | Fail |
| FR-007-CON-1 | Above Max | Undeclared compatibility alias added | TC-043 | Fail |

## State Transition Coverage

| Workflow Condition | Transition or Failure | Test Case | Expected |
|--------------------|-----------------------|-----------|----------|
| Persisted non-terminal run | Interrupted to resumed | TC-026 | Completed phase retained |
| Decision-ready run without choice | Remains decision-ready | TC-029 | Non-terminal |
| Decision-ready run with rejection | Decision-ready to rejection terminal | TC-028 | Rejected exactly once |
| Terminal transition configured automatic | Gate override attempt | TC-030 | Fails closed |
| New ix-flow run interrupted before binding | Pristine unbound to bound resume | TC-107 | Add exactly one matching binding, then resume |
| Decision-ready run interrupted after gate defer or acknowledgement | Retry same explicit choice | TC-107 | Complete exactly one attributed terminal decision |
| Terminal run receives opposite choice | Accepted/rejected conflict | TC-107 | Refuse without changing history |
| Legacy path only | Additive Rust path enabled | TC-113 | Both remain available; no completion claim |
| Old and Rust paths agree | Direct invocation updated | TC-113 | Rust path becomes the repository-owned invocation |
| Direct invocation and parity checks pass | Legacy path removed | TC-113 | Removal allowed once |

## Edge Cases

| ID | Description | Related Req | Test Case | Risk if Untested |
|----|-------------|-------------|-----------|------------------|
| EC-001 | Valid applicable profile already exists | FR-001 | TC-004 | Duplicate or conflicting profile |
| EC-002 | Decision boundary justifies no profile | FR-001 | TC-005 | Generic assurance posture is invented |
| EC-003 | Canonical target is absent or escapes package | FR-002 | TC-013 | Host discovers stale or unsafe content |
| EC-004 | Package has an unexpected or missing member | FR-003 | TC-018 | Rights or install contract silently changes |
| EC-005 | Producer output is malformed | FR-004 | TC-024 | Invalid output counted as evidence |
| EC-006 | Selected producer executable is missing | FR-004 | TC-021 | Tooling failure becomes missing evidence |
| EC-007 | Agent stops after a persisted phase | FR-005 | TC-026 | Repeated work or lost decision context |
| EC-008 | Required evaluation executable is absent | FR-006 | TC-033 | Incomplete evaluation appears passing |
| EC-009 | Existing applicable artifacts conflict or are malformed | FR-001 | TC-044 | Onboarding silently selects or overwrites an artifact |
| EC-010 | Artifact target or manifest reference escapes its selected root | FR-001, FR-003 | TC-018, TC-045 | Installation or onboarding writes/loads unowned content |
| EC-011 | Run id is reused for a different repository or workflow | FR-005 | TC-048 | One run contaminates another decision boundary |
| EC-012 | Valid output lacks a governing version | FR-004 | TC-024 | Unreproducible evidence is admitted as observed |
| EC-014 | ix-flow or cli-agent-evals cannot load a structured external provider | FR-016, FR-017 | TC-109 | JavaScript remains an undeclared permanent dependency |
| EC-018 | A provider response serializes an absent optional field as a null the consuming host refuses | FR-017 | TC-136 | The described catalogue is rejected and no evaluation cell can run |
| EC-015 | A legacy path is deleted before its Rust replacement and direct invocation pass | FR-018 | TC-113 | Qualification or onboarding becomes unavailable |
| EC-016 | Path-qualified ix-trace-rs macro compiles but Quire cannot bind it | NFR-005 | TC-117, TC-118 | Passing Rust tests provide no requirement evidence |
| EC-017 | Content path or protected token attempts to escape or disclose selected bytes | FR-017 | TC-119 | Qualification reads unowned content or leaks the material it is meant to reject |

## Integration Test Matrix

### Cross-Project Integrations

| Integration ID | Purpose | Target Project | Type | Test Cases | Status |
|----------------|---------|----------------|------|------------|--------|
| INT-001 | Validate justified assurance artifacts | quire-rs | service | TC-006, TC-017, TC-045 | ✅ |
| INT-002 | Persist and render evidence without redefining policy | quoin | service | TC-025, TC-046 | ✅ |
| INT-003 | Load workflows, persist runs, resume, and gate decisions | ix-flow | service | TC-026, TC-028, TC-029, TC-030, TC-035, TC-047, TC-048 | ✅ |
| INT-004 | Discover canonical onboarding through supported hosts | agent discovery adapters | service | TC-010, TC-011, TC-038 | ✅ |
| INT-005 | Validate shared semantic references | Quire, Quoin, ix-flow, native producer fixtures | library | TC-052, TC-053, TC-056..TC-063, TC-068 | ✅ |
| INT-008 | Drive the ix-flow run lifecycle through the Rust workflow host | ix-flow | service | TC-107 | ✅ |
| INT-007 | Load Rust-owned scenarios and assertions through a structured host interface | cli-agent-evals | service | TC-109, TC-110 | ✅ |

INT-006 is withdrawn with FR-016-AC-4. Its row is removed and the identifier is not reused.

### Integration Test Details

| Test Case | Integration | Scenario | Input | Expected | Priority |
|-----------|-------------|----------|-------|----------|----------|
| TC-006 | INT-001 | Justified artifact validation | Installed skeleton and fictional bounded inputs | Quire accepts artifact before recommendation | P0 |
| TC-017 | INT-001 | Repository-source module validation | Installed archive and fictional document | Existing module root validates | P0 |
| TC-025 | INT-002 | Evidence delegation | Valid observed producer result | Quoin owns retained record and report | P0 |
| TC-026 | INT-003 | Interrupted workflow resume | Persisted non-terminal run | Next action without repeated phase | P0 |
| TC-028 | INT-003 | Human rejection | Named owner rejection action | Rejection terminal only | P0 |
| TC-029 | INT-003 | Missing terminal choice | Decision-ready run | Remains non-terminal | P0 |
| TC-030 | INT-003 | Invalid gate override | Automatic terminal gate request | Fails closed | P0 |
| TC-035 | INT-003 | Compatibility discovery | Four pilot names | Every pilot loads | P0 |
| TC-045 | INT-001 | Validated publication | Staged valid/invalid artifacts and escaping target | Only valid in-root artifact is atomically published | P0 |
| TC-046 | INT-002 | Evidence-state exclusivity | Generated producer-state combinations | Exactly one catalogued state per producer | P0 |
| TC-047 | INT-003 | Human acceptance | Named owner acceptance action | One attributed acceptance terminal event | P0 |
| TC-048 | INT-003 | Run identity mismatch | Existing id with changed binding | Refused with both runs unchanged | P0 |
| TC-010 | INT-004 | Host discovery permutations | Two sources by four hosts | Same canonical skill | P0 |
| TC-011 | INT-004 | Workflow discovery | Canonical skill | Exactly six workflow definitions | P0 |
| TC-107 | INT-008 | Run lifecycle and human gates | Versioned Rust provider and fictional runs | Existing ix-flow state behavior is preserved | P0 |
| TC-109 | INT-007 | Complete declared-host evaluation | Seven scenarios on every declared host | One valid result cell per declared cell, with explicit decisions | P0 |
| TC-110 | INT-007 | Invalid or incomplete evaluation | Missing and malformed host results | Aggregate gate remains withheld | P0 |

## Engineering Assurance #5 Coverage

| Requirement | Criterion | Test Case | Status |
| --- | --- | --- | --- |
| StR-002 | StR-002-VC-1 | TC-052 | ✅ Passing |
| US-005 | US-005-AC-1 | TC-053 | ✅ Passing |
| FR-008 | FR-008-AC-1 | TC-056 | ✅ Passing |
| FR-008 | FR-008-AC-2 | TC-057 | ✅ Passing |
| FR-008 | FR-008-AC-3 | TC-058 | ✅ Passing |
| FR-008 | FR-008-AC-4 | TC-059 | ✅ Passing |
| FR-009 | FR-009-AC-1 | TC-060 | ✅ Passing |
| FR-009 | FR-009-AC-2 | TC-061 | ✅ Passing |
| FR-009 | FR-009-AC-3 | TC-062 | ✅ Passing |
| FR-009 | FR-009-AC-4 | TC-063 | ✅ Passing |
| FR-013 | FR-013-AC-1 | TC-087 | ✅ Passing |
| FR-013 | FR-013-AC-2 | TC-088 | ✅ Passing |
| FR-013 | FR-013-AC-3 | TC-089 | ✅ Passing |
| FR-013 | FR-013-AC-4 | TC-090 | ✅ Passing |
| FR-013 | FR-013-AC-5 | TC-091 | ✅ Passing |
| FR-013 | FR-013-AC-6 | TC-092 | ✅ Passing |
| FR-013 | FR-013-AC-7 | TC-093 | ✅ Passing |
| FR-013 | FR-013-AC-8 | TC-094 | ✅ Passing |
| NFR-004 | NFR-004-AC-1 | TC-068 | ✅ Passing |
| NFR-004 | NFR-004-AC-2 | TC-059 | ✅ Passing |

## Coverage Gaps

The completed baseline has no open gap: Quire reconciles TC-001..TC-049
to real tracking-tagged symbols, and the retained declared-population aggregate records the
selected host commands, models, governing versions, transcripts, and outcomes.
TC-052, TC-053, TC-056..TC-063 and TC-068 are backed natively by the Rust semantic library, whose
tracking-tagged tests carry every criterion the retired
`tests/test_verification_semantics.py` used to carry. TC-050, TC-051 and TC-069..TC-078 are
withdrawn together with FR-006-AC-6, FR-006-AC-7, FR-011 and FR-015-AC-5; TC-054, TC-055 and TC-064..TC-067 are withdrawn together with FR-010, US-005-AC-2, US-005-AC-3 and FR-015-CON-1; TC-199, TC-204 and
TC-208 are withdrawn together with FR-014-AC-11, FR-024-AC-12 and FR-027-AC-3; EC-013 is
withdrawn; their ids are not reused. TC-087..TC-094
remain in `tests/python_port/migration_contract.rs`, which reads the contract document
directly.

TC-109 depends on a cli-agent-evals interface supported by its owner.

## Test Execution Summary

| Category | Total | Passed | Failed | Blocked | Coverage |
|----------|-------|--------|--------|---------|----------|
| Unit | 12 | 12 | 0 | 0 | 100% |
| Integration | 20 | 20 | 0 | 0 | 100% |
| E2E | 13 | 13 | 0 | 0 | 100% |
| Property | 15 | 15 | 0 | 0 | 100% |
| Static | 8 | 8 | 0 | 0 | 100% |

The table reports only the completed baseline and does not count the 23 staged
Rust-port rows.
