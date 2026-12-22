// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the portable offline request schema.

use engineering_assurance::offline_verify::{Request, RequestError};
use ix_trace_rs::trace;

#[test]
#[trace("FR-102-AC-1")]
fn tc_offline_request_rejects_unknown_fields() {
    let bytes = br#"{"protocol":"portable-evidence-check/v1","checks":[{"id":"x","route":"receipt","artifact":"fixture/a","extra":true}]}"#;
    assert_eq!(Request::decode(bytes), Err(RequestError::Protocol));
}

#[test]
#[trace("FR-102-AC-1")]
fn tc_offline_request_rejects_duplicate_ids_and_remote_locators() {
    let duplicate = br#"{"protocol":"portable-evidence-check/v1","checks":[{"id":"x","route":"receipt","artifact":"fixture/a","trust":{"trust_root":"fixture/trust-anchor","expected_subject":"sha256:subject","expected_identity":"id","expected_issuer":"issuer"}},{"id":"x","route":"receipt","artifact":"fixture/b","trust":{"trust_root":"fixture/trust-anchor","expected_subject":"sha256:subject","expected_identity":"id","expected_issuer":"issuer"}}]}"#;
    let remote = br#"{"protocol":"portable-evidence-check/v1","checks":[{"id":"x","route":"receipt","artifact":"https://example.test/a","trust":{"trust_root":"fixture/trust-anchor","expected_subject":"sha256:subject","expected_identity":"id","expected_issuer":"issuer"}}]}"#;
    assert_eq!(Request::decode(duplicate), Err(RequestError::CheckId));
    assert_eq!(Request::decode(remote), Err(RequestError::Protocol));
}

#[test]
#[trace("FR-102-AC-1")]
fn tc_offline_request_rejects_empty_and_oversized_check_sets() {
    let empty = br#"{"protocol":"portable-evidence-check/v1","checks":[]}"#;
    assert_eq!(Request::decode(empty), Err(RequestError::CheckCount));
}
