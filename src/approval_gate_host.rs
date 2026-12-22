// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Request adapter for the opt-in `review-gate` command (FR-059, FR-065).

use std::collections::BTreeMap;

use engineering_assurance::approval_gate::{
    AccountRef, AccountType, ApprovalSource, GateErrorCode, GateResult, GateStatus,
    GitHubReviewAdapter, POLICY_PROTOCOL, ReviewSnapshot, RolePolicy, evaluate, parse_policy,
};
use engineering_assurance::change_gate::ResultView as ChangeGateResult;
use ix_trace_rs::implements;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::change_gate_host::{self, Source as ChangeGateSource};
use crate::signer_policy_host::{ManagedPolicy, ManagedSource, PolicyError};

const REQUEST_PROTOCOL: &str = "engineering-assurance.review-gate-request/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    current_head: String,
    policy: Value,
    reviews: Vec<ReviewSnapshot>,
    account_types: Vec<AccountClassification>,
    #[serde(default)]
    source_unavailable: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountClassification {
    account: AccountRef,
    account_type: AccountType,
}

/// A malformed or unreadable gate request.
#[derive(Debug, Error)]
pub(crate) enum RequestError {
    /// The request is not readable JSON.
    #[error("review-gate request is not readable JSON")]
    Unreadable,
    /// The request is not an exact request for this protocol.
    #[error("review-gate request is not an exact request")]
    Invalid,
    /// The result could not be encoded.
    #[error("review-gate result cannot be encoded")]
    Encoding,
    /// The managed signer policy gate refused the merge preview.
    #[error(transparent)]
    Managed(#[from] PolicyError),
    /// The protected change-gate source could not produce a complete result.
    #[error("change-gate evidence source failed: {0}")]
    ChangeGateSource(&'static str),
}

impl RequestError {
    /// Stable machine error code.
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "review_gate_request_unreadable",
            Self::Invalid => "review_gate_request_invalid",
            Self::Encoding => "review_gate_result_encoding_failed",
            Self::Managed(error) => error.code(),
            Self::ChangeGateSource(code) => code,
        }
    }
}

/// Evaluate one normalized GitHub review request.
#[implements("FR-109-AC-3")]
pub(crate) fn execute(
    bytes: &[u8],
    managed_source: Option<ManagedSource<'_>>,
    change_gate_source: Option<ChangeGateSource<'_>>,
) -> Result<Vec<u8>, RequestError> {
    let request: Request = serde_json::from_slice(bytes).map_err(|_| RequestError::Unreadable)?;
    if request.protocol != REQUEST_PROTOCOL || request.current_head.is_empty() {
        return Err(RequestError::Invalid);
    }
    if let Some(source) = change_gate_source.as_ref() {
        let expected_pull_request = format!("{}#{}", source.repository, source.pull_request);
        if request.current_head != source.head
            || request
                .reviews
                .iter()
                .any(|review| review.pull_request != expected_pull_request)
        {
            return Err(RequestError::Invalid);
        }
    }
    let change_gate = if let Some(source) = change_gate_source {
        let result = change_gate_host::collect(&source).map_err(RequestError::ChangeGateSource)?;
        if result.subject.head != request.current_head {
            return Err(RequestError::Invalid);
        }
        Some(result)
    } else {
        None
    };
    let managed = managed_source
        .map(|source| ManagedPolicy::capture(source, &request.current_head))
        .transpose()?;
    let policy_bytes = match &managed {
        Some(policy) => policy.review_policy()?.into_bytes(),
        None => serde_json::to_vec(&request.policy).map_err(|_| RequestError::Invalid)?,
    };
    let Ok(policy) = parse_policy(&policy_bytes) else {
        let result = GateResult {
            protocol: engineering_assurance::approval_gate::RESULT_PROTOCOL,
            status: GateStatus::Unsatisfied,
            required_roles: Vec::new(),
            assignments: Vec::new(),
            missing: Vec::new(),
            error: Some(GateErrorCode::ApprovalPolicyInvalid),
            unavailable_accounts: Vec::new(),
        };
        return encode_with_change_gate(&result, change_gate.as_ref());
    };
    if policy.protocol != POLICY_PROTOCOL {
        return Err(RequestError::Invalid);
    }
    if request.source_unavailable {
        let result = GateResult {
            protocol: engineering_assurance::approval_gate::RESULT_PROTOCOL,
            status: GateStatus::Unavailable,
            required_roles: sorted_roles(&policy),
            assignments: Vec::new(),
            missing: Vec::new(),
            error: Some(GateErrorCode::ApprovalSourceUnavailable),
            unavailable_accounts: Vec::new(),
        };
        return encode_with_change_gate(&result, change_gate.as_ref());
    }
    let mut account_types = BTreeMap::new();
    for classification in request.account_types {
        if account_types
            .insert(classification.account, classification.account_type)
            .is_some()
        {
            return Err(RequestError::Invalid);
        }
    }
    let adapter = GitHubReviewAdapter;
    let approvals = adapter.approvals(&policy, &request.reviews, &request.current_head);
    let result = evaluate(&policy, &approvals, &account_types);
    if result.status == GateStatus::Satisfied
        && let Some(managed) = managed
    {
        managed.verify()?;
    }
    encode_with_change_gate(&result, change_gate.as_ref())
}

fn sorted_roles(policy: &RolePolicy) -> Vec<String> {
    let mut roles = policy.required_roles.clone();
    roles.sort();
    roles
}

fn encode(result: &GateResult) -> Result<Vec<u8>, RequestError> {
    let mut bytes = serde_json::to_vec(result).map_err(|_| RequestError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn encode_with_change_gate(
    result: &GateResult,
    change_gate: Option<&ChangeGateResult>,
) -> Result<Vec<u8>, RequestError> {
    let Some(change_gate) = change_gate else {
        return encode(result);
    };
    let mut value = serde_json::to_value(result).map_err(|_| RequestError::Encoding)?;
    if !change_gate.passed && result.status == GateStatus::Satisfied {
        value["status"] = serde_json::json!("unsatisfied");
    }
    value["change_gate"] = serde_json::to_value(change_gate).map_err(|_| RequestError::Encoding)?;
    value["review_summary"] = serde_json::json!({
        "technical_blockers": change_gate.blockers,
        "human_signoffs": result.missing,
    });
    let mut bytes = serde_json::to_vec(&value).map_err(|_| RequestError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}
