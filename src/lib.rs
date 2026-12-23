// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Engineering Assurance domain types and deterministic behavior.
//!
//! This crate is the reusable boundary governed by ADR-002 and FR-014. Domain
//! modules are I/O-free. FR-019 admits process, filesystem, and environment
//! access only inside the bounded `producer_execution` capability.
//!
//! # Cargo features
//!
//! **Default features are empty.** Enable the capability you need, for example
//! `features = ["source-audit"]`; the `engineering-assurance` binary needs
//! `full`. A bare dependency on this crate therefore exposes no module and
//! pulls no optional dependency. That is deliberate: Cargo unifies features
//! across the whole build, so a default that reached
//! `serde_json/arbitrary_precision` would silently turn it on for every crate
//! in a consumer's workspace.
//!
//! Every library module has its own capability feature. Enable only what a
//! consumer needs; each feature compiles alone (`make rust-features`). `full`
//! enables every row below plus the `engineering-assurance` binary's own crates
//! (`clap`, `cap-std`, `tar`, `zip`, `flate2`, `tempfile`) and `exact-numbers`.
//!
//! `exact-numbers` turns on `serde_json/arbitrary_precision`. It is workspace-
//! global, and it changes how a `serde_json::Value` bridges to non-JSON
//! serializers: yaml, toml and ciborium re-serialise a number as a private
//! marker map instead of a number. It is the explicit opt-in, and only the
//! features marked "implies `exact-numbers`" below enable it: their
//! refusals (integers beyond `u64`, `1e309`) change without it.
//!
//! | Feature | Module(s) | Other features it enables | Extra dependencies |
//! |---|---|---|---|
//! | `approval-tag` | `approval_tag` | `approval-verify` | |
//! | `approval-trail` | `approval_trail` | `approval-verify` | `serde` |
//! | `approval-verify` | `approval_verify` | `signature-verify` | `serde` |
//! | `approval-gate` | `approval_gate`, `change_gate` | | `ix-trace-rs`, `serde`, `serde_json`, `thiserror`, `jsonschema` |
//! | `atomic-publish` | `atomic_publish` | | `rustix`, `thiserror` |
//! | `claim-strength` | `claim_strength` | | `serde` |
//! | `integrator-package` | `integrator_package`, `integrator_package_store` | `atomic-publish` | `rustix`, `serde`, `serde_json`, `serde_json_canonicalizer`, `thiserror` |
//! | `content-rights` | `content_rights` | | `regex`, `serde`, `serde_json`, `thiserror`, `unicode-casefold` |
//! | `discovery` | `discovery` | `workflow` | `serde`, `serde_json`, `thiserror` |
//! | `evaluation` | `evaluation` | `evidence`, `workflow` (implies `exact-numbers`) | `serde`, `serde_json`, `thiserror`, `time` |
//! | `evaluation-reports` | `evaluation_reports` | `evaluation`, `evidence`, `workflow` (implies `exact-numbers`) | `serde`, `serde_json`, `thiserror` |
//! | `evidence` | `evidence` | `exact-numbers` | `serde`, `serde_json`, `thiserror` |
//! | `manifest` | `manifest` | `structured-yaml` | `jsonschema`, `serde`, `serde_json`, `thiserror` |
//! | `measurement` | `measurement` | | `serde`, `thiserror` |
//! | `onboarding` | `onboarding` | | `serde`, `serde_json`, `thiserror`, `yaml_serde` |
//! | `package-audit` | `package_audit` | | `serde`, `serde_json`, `thiserror` |
//! | `package-lifecycle` | `package_lifecycle` | | `serde`, `serde_json`, `thiserror` |
//! | `package-membership` | `package_membership` | | `serde`, `thiserror` |
//! | `policy-analysis` | `policy_analysis`, `policy_change_impact` | `producer-execution` | `ix-trace-rs`, `jsonschema`, `serde`, `serde_json`, `thiserror` |
//! | `producer-execution` | `producer_execution` | | `rustix`, `serde`, `serde_json`, `serde_json_canonicalizer`, `thiserror` |
//! | `private-git-store` | `producer_execution::private_git_store` | `producer-execution`, `record-sink`, `attestation-verify` | |
//! | `record-sink` | `record_sink`, `release_attestation_record` | | `serde`, `serde_json`, `serde_json_canonicalizer`, `thiserror` |
//! | `release` | `change_report`, `release` | `approval-verify`, `release-history` | `pulldown-cmark`, `serde` |
//! | `release-assurance-contracts` | `release_assurance_contracts` | | `package-membership`, `ix-trace-rs`, `serde`, `serde_json`, `serde_json_canonicalizer`, `sha2`, `time`, `thiserror` |
//! | `release-assurance-package` | `assurance_package` | `package-membership`, `release-assurance-contracts` | `serde_json_canonicalizer`, `sha2`, `thiserror` |
//! | `release-history` | `release_changes`, `release_history` | | `ix-trace-rs`, `serde`, `serde_json` |
//! | `receipt` | `receipt`, `tag_receipt` | `attestation-verify`, `change-record` | `serde`, `serde_json`, `serde_json_canonicalizer`, `time`, `thiserror` |
//! | `scope-footprint` | `scope_footprint` | `content-rights` | `serde`, `thiserror` |
//! | `semantics` | `semantics` | `claim-strength`, `exact-numbers` | `serde`, `serde_json`, `thiserror` |
//! | `signature-verify` | `second_signature`, `signature_grade`, `signature_verify` | | `serde`, `ix-trace-rs`, `ix-signet` (shared OpenSSH observation and enrollment types) |
//! | `attestation-signing` | `attestation_signing`; with `approval-gate`, `approval_statement` | `attestation-verify`, `record-sink` | `serde`, `serde_json`, `serde_json_canonicalizer`, `sigstore-types`, `sigstore-verify`, `thiserror`, `time` |
//! | `attestation-verify` | `attestation_signing`, `attestation_verify`; with `approval-gate`, `approval_statement` | | `serde`, `serde_json`, `serde_json_canonicalizer`, `sigstore-types`, `sigstore-verify`, `thiserror` |
//! | `source-audit` | `source_audit` | | `serde`, `syn`, `thiserror` |
//! | `structured-yaml` | `structured_yaml` | | `serde_json`, `yaml_serde` |
//! | `workflow` | `workflow` | | `serde`, `serde_json`, `thiserror` |
//! | `workflow-invariants` | `workflow_invariants` | | `serde`, `serde_json`, `thiserror`, `time` |
//! | `campaign` | `campaign` (source-tree verification Unix only) | `measurement`, `producer-execution` | the generated campaign crate |
//! | `exact-numbers` | none (opt-in) | | `serde_json/arbitrary_precision` |
//! | `full` | all of the above, plus the binary and Sigstore signing adapter | every feature above | `clap`, `cap-std`, `sigstore-sign`, `tar`, `flate2`, `tempfile`, `tokio`, `zip` |
//! | `guided-approval` | none; the binary with its foreground Signet host | `full` | `ix-signet/cli` |

#![forbid(unsafe_code)]

#[cfg(feature = "approval-gate")]
pub mod approval_gate;
#[cfg(all(feature = "approval-gate", feature = "attestation-verify"))]
pub mod approval_statement;
#[cfg(all(feature = "approval-gate", feature = "full"))]
pub mod approval_statement_writer;
#[cfg(feature = "approval-tag")]
pub mod approval_tag;
#[cfg(feature = "approval-trail")]
pub mod approval_trail;
#[cfg(feature = "approval-verify")]
pub mod approval_verify;
#[cfg(feature = "release-assurance-package")]
pub mod assurance_package;
#[cfg(feature = "atomic-publish")]
pub mod atomic_publish;
#[cfg(any(feature = "attestation-signing", feature = "attestation-verify"))]
pub mod attestation_signing;
#[cfg(feature = "attestation-verify")]
pub mod attestation_verify;
#[cfg(feature = "campaign")]
pub mod campaign;
#[cfg(feature = "approval-gate")]
pub mod change_gate;
#[cfg(feature = "change-record")]
pub mod change_record;
#[cfg(feature = "release")]
pub mod change_report;
#[cfg(feature = "claim-strength")]
pub mod claim_strength;
#[cfg(feature = "content-rights")]
pub mod content_rights;
#[cfg(feature = "discovery")]
pub mod discovery;
#[cfg(feature = "evaluation")]
pub mod evaluation;
#[cfg(feature = "evaluation-reports")]
pub mod evaluation_reports;
#[cfg(feature = "evidence")]
pub mod evidence;
#[cfg(any(feature = "full", feature = "policy-analysis"))]
mod generated_schema;
/// Third-party identifier URIs.
pub mod identifiers;
#[cfg(feature = "integrator-package")]
pub mod integrator_package;
#[cfg(feature = "integrator-package")]
pub mod integrator_package_store;
#[cfg(feature = "manifest")]
pub mod manifest;
#[cfg(feature = "measurement")]
pub mod measurement;
#[cfg(feature = "full")]
pub mod offline_verify;
#[cfg(feature = "onboarding")]
pub mod onboarding;
#[cfg(feature = "package-audit")]
pub mod package_audit;
#[cfg(feature = "package-lifecycle")]
pub mod package_lifecycle;
#[cfg(feature = "package-membership")]
pub mod package_membership;
#[cfg(feature = "policy-analysis")]
pub mod policy_analysis;
#[cfg(feature = "policy-analysis")]
pub mod policy_change_impact;
#[cfg(feature = "producer-execution")]
pub mod producer_execution;
#[cfg(feature = "receipt")]
pub mod receipt;
#[cfg(feature = "receipt-record")]
pub mod receipt_record;
#[cfg(feature = "record-sink")]
pub mod record_sink;
#[cfg(feature = "release")]
pub mod release;
#[cfg(feature = "release-assurance-contracts")]
pub mod release_assurance_contracts;
#[cfg(feature = "record-sink")]
pub mod release_attestation_record;
#[cfg(feature = "release-history")]
pub mod release_changes;
#[cfg(feature = "release-history")]
pub mod release_history;
#[cfg(feature = "full")]
pub mod release_provenance;
#[cfg(feature = "full")]
pub mod release_tool_registry;
#[cfg(feature = "scope-footprint")]
pub mod scope_footprint;
#[cfg(feature = "signature-verify")]
pub mod second_signature;
#[cfg(feature = "semantics")]
pub mod semantics;
#[cfg(feature = "signature-verify")]
pub mod signature_grade;
#[cfg(feature = "signature-verify")]
pub mod signature_verify;
#[cfg(feature = "source-audit")]
pub mod source_audit;
#[cfg(feature = "structured-yaml")]
pub mod structured_yaml;
#[cfg(feature = "receipt")]
pub mod tag_receipt;
#[cfg(feature = "workflow")]
pub mod workflow;
#[cfg(feature = "workflow-invariants")]
pub mod workflow_invariants;

/// The Cargo package name shared by the library and CLI targets.
pub const PACKAGE_NAME: &str = env!("CARGO_PKG_NAME");

/// The package version embedded in the library at build time.
pub const PACKAGE_VERSION: &str = env!("CARGO_PKG_VERSION");
