// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! CLI adapter for private production control evidence.

use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use engineering_assurance_production_controls::controls::{
    ControlError, DeploymentRequest, ReviewInput, assess_deployment, prepare_review,
    review_signature_matches,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

const MAX_VERIFIER_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub(crate) enum ControlsError {
    #[error("invalid controls request")]
    Request,
    #[error(transparent)]
    Control(#[from] ControlError),
    #[error("access review approval verifier unavailable or result invalid")]
    Approval,
    #[error("control evidence encoding failed")]
    Encoding,
}

impl ControlsError {
    pub(crate) const fn code(&self) -> &'static str {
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
            Self::Approval => "controls_approval_unavailable",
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

/// Delegate to the operator's trusted, same-version Engineering Assurance CLI.
/// The request is supplied through an anonymous private file so neither the
/// access review nor its trust configuration appears in the command line.
#[implements("FR-106-AC-8")]
fn run_verifier(executable: &Path, request: &[u8]) -> Result<Value, ControlsError> {
    if !executable.is_absolute()
        || !executable.is_file()
        || !u64::try_from(request.len()).is_ok_and(|len| len <= MAX_VERIFIER_BYTES)
    {
        return Err(ControlsError::Approval);
    }
    let mut input = tempfile::tempfile().map_err(|_| ControlsError::Approval)?;
    input
        .write_all(request)
        .map_err(|_| ControlsError::Approval)?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| ControlsError::Approval)?;
    let mut child = Command::new(executable)
        .args(["approval-verify", "--request", "-"])
        .stdin(Stdio::from(input))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ControlsError::Approval)?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or(ControlsError::Approval)
        .and_then(|stdout| {
            stdout
                .take(MAX_VERIFIER_BYTES + 1)
                .read_to_end(&mut output)
                .map_err(|_| ControlsError::Approval)
        });
    if read.is_err() || !u64::try_from(output.len()).is_ok_and(|len| len <= MAX_VERIFIER_BYTES) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ControlsError::Approval);
    }
    if !child.wait().map_err(|_| ControlsError::Approval)?.success() {
        return Err(ControlsError::Approval);
    }
    let approval: Value = serde_json::from_slice(&output).map_err(|_| ControlsError::Approval)?;
    if approval.get("protocol").and_then(Value::as_str)
        != Some("engineering-assurance.approval-verify-result/v1")
        || approval.get("ea_version").and_then(Value::as_str)
            != Some(engineering_assurance::PACKAGE_VERSION)
        || approval.get("status").and_then(Value::as_str).is_none()
    {
        return Err(ControlsError::Approval);
    }
    Ok(approval)
}

#[implements("FR-106-AC-6", "FR-106-AC-7", "FR-106-AC-8")]
pub(crate) fn verify_review(bytes: &[u8], executable: &Path) -> Result<Vec<u8>, ControlsError> {
    let request: VerifyRequest = decode(bytes)?;
    if request.protocol != "engineering-assurance.controls-access-review-verify-request/v1" {
        return Err(ControlsError::Request);
    }
    let prepared = prepare_review(&request.input)?;
    let approval = run_verifier(
        executable,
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
    if approval.get("record_id").and_then(Value::as_str) != Some(prepared.review.id.as_str())
        || approval.get("record_digest").and_then(Value::as_str) != Some(prepared.digest.as_str())
        || approval.get("tag").and_then(Value::as_str) != Some(request.tag.as_str())
        || !approval.get("signature").is_some_and(Value::is_object)
    {
        return Err(ControlsError::Approval);
    }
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
