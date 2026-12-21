// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! CLI adapter for private production control evidence.

use std::path::PathBuf;

use engineering_assurance::production_controls::{
    DeploymentRequest, ReviewInput, assess_deployment, prepare_review, review_signature_matches,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::approval_verify_host;

#[derive(Debug, Error)]
pub(crate) enum ControlsError {
    #[error("invalid controls request")]
    Request,
    #[error(transparent)]
    Control(#[from] engineering_assurance::production_controls::ControlError),
    #[error("access review approval could not be verified: {0}")]
    Approval(#[from] approval_verify_host::ApprovalVerifyError),
    #[error("control evidence encoding failed")]
    Encoding,
}

impl ControlsError {
    pub(crate) const fn code(&self) -> &'static str {
        use engineering_assurance::production_controls::ControlError;
        match self {
            Self::Request => "controls_request_invalid",
            Self::Control(error) => match error {
                ControlError::Governance => "controls_governance_invalid",
                ControlError::Event => "controls_event_invalid",
                ControlError::Release => "controls_release_invalid",
                ControlError::Review => "controls_review_invalid",
                ControlError::Owner => "controls_owner_unauthorized",
                ControlError::Encoding => "controls_encoding_failed",
            },
            Self::Approval(_) => "controls_approval_unavailable",
            Self::Encoding => "controls_encoding_failed",
        }
    }
}

fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, ControlsError> {
    serde_json::from_slice(bytes).map_err(|_| ControlsError::Request)
}

fn line(output: &impl Serialize) -> Result<Vec<u8>, ControlsError> {
    let mut bytes =
        serde_json_canonicalizer::to_vec(output).map_err(|_| ControlsError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[implements("FR-106-AC-1", "FR-106-AC-7")]
pub(crate) fn deploy(bytes: &[u8]) -> Result<Vec<u8>, ControlsError> {
    let request: DeploymentRequest = decode(bytes)?;
    line(&assess_deployment(&request)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewRequest {
    protocol: String,
    input: ReviewInput,
}

#[implements("FR-106-AC-4", "FR-106-AC-7")]
pub(crate) fn review(bytes: &[u8]) -> Result<Vec<u8>, ControlsError> {
    let request: ReviewRequest = decode(bytes)?;
    if request.protocol != "engineering-assurance.controls-access-review-request/v1" {
        return Err(ControlsError::Request);
    }
    line(&prepare_review(&request.input)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyRequest {
    protocol: String,
    input: ReviewInput,
    repository: PathBuf,
    tag: String,
    allowed_signers: String,
    gitsign: Option<Value>,
    identity_registry: Option<String>,
}

#[implements("FR-106-AC-6", "FR-106-AC-7")]
pub(crate) fn verify_review(bytes: &[u8]) -> Result<Vec<u8>, ControlsError> {
    let request: VerifyRequest = decode(bytes)?;
    if request.protocol != "engineering-assurance.controls-access-review-verify-request/v1" {
        return Err(ControlsError::Request);
    }
    let prepared = prepare_review(&request.input)?;
    let approval = approval_verify_host::execute(
        &serde_json::to_vec(&json!({
            "protocol": "engineering-assurance.approval-verify-request/v1",
            "repository": request.repository,
            "tag": request.tag,
            "record_id": prepared.review.id,
            "record_digest": prepared.digest,
            "allowed_signers": request.allowed_signers,
            "gitsign": request.gitsign,
            "identity_registry": request.identity_registry,
        }))
        .map_err(|_| ControlsError::Encoding)?,
    )?;
    let approval: Value = serde_json::from_slice(&approval).map_err(|_| ControlsError::Encoding)?;
    let status = if review_signature_matches(&request.input, &prepared, &approval) {
        "verified"
    } else {
        "unverified"
    };
    line(&json!({
        "protocol": "engineering-assurance.access-review-verification/v1",
        "status": status,
        "review": prepared.review,
        "review_digest": prepared.digest,
        "governance": prepared.governance,
        "previous": prepared.previous,
        "approval": approval,
    }))
}
