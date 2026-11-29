// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The third-party identifier URIs this crate writes and compares, each defined
//! once (FR-079). They are identities, not documents anything fetches, and the
//! content-rights scan admits them by their exact value.

use std::fmt::Display;

/// The GitHub origin: repository, workflow and tree URIs start with it.
pub const GITHUB_ORIGIN: &str = "https://github.com";
/// The issuer of GitHub Actions identity tokens.
pub const GITHUB_ACTIONS_ISSUER: &str = "https://token.actions.githubusercontent.com";
/// The in-toto Statement v1 type.
pub const STATEMENT_V1_TYPE: &str = "https://in-toto.io/Statement/v1";
/// The in-toto Test Result predicate type.
pub const TEST_RESULT_PREDICATE: &str = "https://in-toto.io/attestation/test-result/v0.1";
/// The SLSA provenance v1 predicate type.
pub const PROVENANCE_PREDICATE: &str = "https://slsa.dev/provenance/v1";
/// The SLSA verification summary v1 predicate type.
pub const VERIFICATION_SUMMARY_PREDICATE: &str = "https://slsa.dev/verification_summary/v1";
/// The `CycloneDX` SBOM predicate type.
pub const CYCLONEDX_PREDICATE: &str = "https://cyclonedx.org/bom";

/// The GitHub URI of `tail`, for example `owner/name/tree/v1`.
#[must_use]
pub fn github_url(tail: impl Display) -> String {
    format!("{GITHUB_ORIGIN}/{tail}")
}
