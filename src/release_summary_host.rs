// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Build and sign the release verification summary in the signing job (FR-068).
//!
//! The attestation action cannot sign a `gitCommit` subject, so the one
//! statement that must carry it is signed here with the delegated signer under
//! the same workflow identity.

use engineering_assurance::identifiers::{GITHUB_ACTIONS_ISSUER, github_url};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    attestation_signing::{
        BundleVerifier, SigningFailure, TransparencyRequirement, WorkflowIdentityPolicy,
        sign_statement_bytes, sign_statement_bytes_with_public_log,
    },
    attestation_verify::{
        ApprovalSource, ReleaseInputs, ReleaseVerdicts, SignedStatement, SummaryFacts,
        build_verification_summary, policy_uri, verifier_id,
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::{
    attestation_verify_host::sha256_canonical_bytes, github_trust_root_host::TrustRootError,
    receipt_host,
};

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-summary-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-summary-result/v1";
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    protocol: String,
    github_repository: String,
    base_branch: String,
    tag: String,
    commit: String,
    signer_repository: String,
    signer_workflow_path: String,
    signer_ref: String,
    transparency: Transparency,
    release_status: String,
    role_status: String,
    provenance_bundle: PathBuf,
    sbom_bundle: PathBuf,
    test_result_bundle: PathBuf,
    output_bundle: PathBuf,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Transparency {
    PublicLog,
    TimestampOnly,
}

#[derive(Serialize)]
struct ResultLine {
    protocol: &'static str,
    status: &'static str,
    verification_result: String,
}

#[derive(Debug, Error)]
pub(crate) enum ReleaseSummaryError {
    #[error("release summary request is invalid")]
    Request,
    #[error("an input attestation is unreadable or does not verify")]
    Input,
    #[error("the release summary could not be signed")]
    Signing,
    #[error("the signed release summary could not be written")]
    Output,
    #[error(transparent)]
    TrustRoot(TrustRootError),
}

impl ReleaseSummaryError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "release_summary_request_invalid",
            Self::Input => "release_summary_input_unverified",
            Self::Signing => "release_summary_signing_failed",
            Self::Output => "release_summary_output_failed",
            Self::TrustRoot(error) => error.code(),
        }
    }
}

pub(crate) type Sign<'a> = dyn Fn(&[u8]) -> Result<String, SigningFailure> + 'a;

pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ReleaseSummaryError> {
    let request = parse(bytes)?;
    let (transparency, sign): (_, &Sign<'_>) = match request.transparency {
        Transparency::PublicLog => (
            TransparencyRequirement::PublicLog,
            &sign_statement_bytes_with_public_log,
        ),
        Transparency::TimestampOnly => (
            TransparencyRequirement::TimestampOnly,
            &sign_statement_bytes,
        ),
    };
    let verifier =
        receipt_host::sigstore_verifier(transparency).map_err(ReleaseSummaryError::TrustRoot)?;
    summarize(&request, transparency, &verifier, sign)
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Request, ReleaseSummaryError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(ReleaseSummaryError::Request);
    }
    let request: Request =
        serde_json::from_slice(bytes).map_err(|_| ReleaseSummaryError::Request)?;
    if request.protocol != REQUEST_PROTOCOL
        || !receipt_host::valid_github_repository(&request.github_repository)
        || !receipt_host::valid_github_repository(&request.signer_repository)
        || !receipt_host::valid_branch(&request.base_branch)
        || !receipt_host::valid_branch(&request.tag)
        || !receipt_host::is_full_object_id(&request.commit)
        || !request.signer_ref.starts_with("refs/")
        || !request.output_bundle.is_absolute()
    {
        return Err(ReleaseSummaryError::Request);
    }
    Ok(request)
}

#[implements("FR-068-AC-2")]
pub(crate) fn summarize(
    request: &Request,
    transparency: TransparencyRequirement,
    verifier: &dyn BundleVerifier,
    sign: &Sign<'_>,
) -> Result<Vec<u8>, ReleaseSummaryError> {
    let provenance = read_bundle(&request.provenance_bundle)?;
    let sbom = read_bundle(&request.sbom_bundle)?;
    let test_result = read_bundle(&request.test_result_bundle)?;
    let signer = WorkflowIdentityPolicy {
        repository: request.signer_repository.clone(),
        workflow_path: request.signer_workflow_path.clone(),
        references: [request.signer_ref.clone()].into(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: GITHUB_ACTIONS_ISSUER.to_owned(),
        transparency,
    };
    let facts = SummaryFacts {
        repository: request.github_repository.clone(),
        tag: request.tag.clone(),
        commit: request.commit.clone(),
        policy_uri: policy_uri(&request.github_repository, &request.base_branch),
        verifier_id: verifier_id(
            &request.signer_repository,
            &request.signer_workflow_path,
            &request.signer_ref,
        ),
        resource_uri: None,
        time_verified: OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map_err(|_| ReleaseSummaryError::Signing)?,
        verdicts: ReleaseVerdicts {
            release_verified: request.release_status == "released",
            roles_satisfied: matches!(request.role_status.as_str(), "satisfied" | "not_retained"),
            approval_source: if request.role_status == "not_retained" {
                ApprovalSource::SignedTag
            } else {
                ApprovalSource::PerPrStatements
            },
        },
    };
    // The three inputs must come from this repository at this tag, not only
    // from the trusted workflow, so a bundle of another run is refused.
    let source_uri = github_url(&request.github_repository);
    let source_ref = format!("refs/tags/{}", request.tag);
    for input in [&provenance, &sbom, &test_result] {
        let claims = verifier
            .verify_with_claims(&input.payload, &input.bundle, &signer)
            .map_err(|_| ReleaseSummaryError::Input)?
            .ok_or(ReleaseSummaryError::Input)?;
        if claims.source_repository_uri.as_deref() != Some(source_uri.as_str())
            || claims.source_repository_ref.as_deref() != Some(source_ref.as_str())
        {
            return Err(ReleaseSummaryError::Input);
        }
    }
    let statement = build_verification_summary(
        verifier,
        &signer,
        &facts,
        ReleaseInputs {
            provenance: provenance.statement(),
            sbom: sbom.statement(),
            test_result: test_result.statement(),
        },
        sha256_canonical_bytes,
    )
    .map_err(|_| ReleaseSummaryError::Input)?;
    let canonical = statement
        .canonical_bytes()
        .map_err(|_| ReleaseSummaryError::Signing)?;
    let bundle = sign(&canonical).map_err(|_| ReleaseSummaryError::Signing)?;
    fs::write(&request.output_bundle, bundle).map_err(|_| ReleaseSummaryError::Output)?;
    let verification_result = statement
        .predicate
        .get("verificationResult")
        .and_then(Value::as_str)
        .unwrap_or("FAILED")
        .to_owned();
    let mut line = serde_json::to_vec(&ResultLine {
        protocol: RESULT_PROTOCOL,
        status: "signed",
        verification_result,
    })
    .map_err(|_| ReleaseSummaryError::Output)?;
    line.push(b'\n');
    Ok(line)
}

struct Input {
    payload: Vec<u8>,
    bundle: String,
}

impl Input {
    fn statement(&self) -> SignedStatement<'_> {
        SignedStatement {
            payload: &self.payload,
            bundle_json: &self.bundle,
        }
    }
}

/// The statement is the bundle's own DSSE payload; nothing else is read.
fn read_bundle(path: &Path) -> Result<Input, ReleaseSummaryError> {
    let mut bundle = String::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_BUNDLE_BYTES).read_to_string(&mut bundle))
        .map_err(|_| ReleaseSummaryError::Input)?;
    let parsed =
        sigstore_types::Bundle::from_json(&bundle).map_err(|_| ReleaseSummaryError::Input)?;
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = parsed.content else {
        return Err(ReleaseSummaryError::Input);
    };
    Ok(Input {
        payload: envelope.payload.as_ref().to_vec(),
        bundle,
    })
}
