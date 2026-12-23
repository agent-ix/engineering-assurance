// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Authenticated GitLab run assertions and offline release records (FR-111).

use std::{collections::BTreeMap, path::PathBuf};

use ix_trace_rs::implements;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::{Deserialize, Serialize};

use crate::release::ApprovingMeanings;

/// The only issuer whose release job tokens are admitted.
pub const GITLAB_ISSUER: &str = concat!("https:", "//gitlab.com");

/// Receiver-owned policy for admitting a release job from a configured provider.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRunPolicy {
    /// Exact token issuer.
    pub issuer: String,
    /// Exact token audience requested by the release job.
    pub audience: String,
    /// Stable project identifier.
    pub project_id: String,
    /// Exact project path from the provider token.
    pub project_path: String,
    /// Protected release ref, such as `refs/tags/v1.2.3`.
    pub protected_ref: String,
    /// Exact top-level pipeline configuration URI.
    pub config_uri: String,
    /// Exact SHA of the top-level pipeline configuration.
    pub config_sha: String,
    /// Receiver-pinned JSON Web Key Set. No network lookup is made.
    pub jwks_json: String,
}

/// Non-secret provider claims retained in a signed release-run assertion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderRunAssertion {
    /// Authenticated provider issuer.
    pub issuer: String,
    /// Authenticated token audience.
    pub audience: String,
    /// Stable project identifier.
    pub project_id: String,
    /// Project path at job execution time.
    pub project_path: String,
    /// Exact release source commit.
    pub commit_sha: String,
    /// Fully qualified Git ref.
    pub ref_path: String,
    /// Whether the provider marked the ref protected.
    pub ref_protected: bool,
    /// Provider pipeline identifier.
    pub pipeline_id: String,
    /// Provider job identifier; retries receive another job id.
    pub job_id: String,
    /// Unique token id used as the signer replay key.
    pub jti: String,
    /// Authenticated top-level CI configuration URI.
    pub config_uri: String,
    /// Authenticated top-level CI configuration commit.
    pub config_sha: String,
    /// Token issue time in Unix seconds. This is a provider assertion, not a trusted signing time.
    pub issued_at: u64,
    /// Signer's claimed admission time, bound by SSHSIG to the statement.
    pub admitted_at: u64,
}

/// Error returned when a provider job token or receiver policy is invalid.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("GitLab release-job identity is invalid")]
pub struct GitLabIdentityError;

#[derive(Debug, Deserialize)]
struct GitLabClaims {
    iss: String,
    aud: Audience,
    exp: u64,
    nbf: u64,
    iat: u64,
    jti: String,
    project_id: String,
    project_path: String,
    sha: String,
    ref_path: String,
    ref_protected: String,
    pipeline_id: String,
    job_id: String,
    ci_config_ref_uri: Option<String>,
    ci_config_sha: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn contains(&self, expected: &str) -> bool {
        match self {
            Self::One(value) => value == expected,
            Self::Many(values) => values.iter().any(|value| value == expected),
        }
    }
}

/// Verify a GitLab ID token using only receiver-pinned JWK bytes and produce a
/// credential-free assertion suitable for inclusion in a signed offline record.
///
/// The token is not returned or retained. The caller must keep it inside the
/// signing admission boundary and must bind this assertion to the signed
/// statement and a replay-protected release attempt.
///
/// # Errors
///
/// Returns [`GitLabIdentityError`] for malformed policy, missing keys, an
/// invalid signature, a time-invalid token, or any project/ref/config mismatch.
#[implements("FR-111-AC-3")]
pub fn verify_gitlab_release_token(
    token: &str,
    policy: &ProviderRunPolicy,
    checkout_commit: &str,
    now_unix_seconds: u64,
) -> Result<ProviderRunAssertion, GitLabIdentityError> {
    if token.is_empty()
        || policy.issuer != GITLAB_ISSUER
        || policy.audience.is_empty()
        || policy.project_id.is_empty()
        || policy.project_path.is_empty()
        || !policy.protected_ref.starts_with("refs/tags/")
        || policy.config_uri.is_empty()
        || policy.config_sha.is_empty()
    {
        return Err(GitLabIdentityError);
    }
    let header = decode_header(token).map_err(|_| GitLabIdentityError)?;
    if header.alg != Algorithm::RS256 {
        return Err(GitLabIdentityError);
    }
    let kid = header.kid.as_deref().ok_or(GitLabIdentityError)?;
    let jwks: JwkSet = serde_json::from_str(&policy.jwks_json).map_err(|_| GitLabIdentityError)?;
    let jwk = jwks.find(kid).ok_or(GitLabIdentityError)?;
    let key = DecodingKey::from_jwk(jwk).map_err(|_| GitLabIdentityError)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[policy.issuer.as_str()]);
    validation.set_audience(&[policy.audience.as_str()]);
    validation.set_required_spec_claims(&["iss", "aud", "exp", "nbf", "iat"]);
    // Signing admission supplies its trusted clock explicitly below. Disable
    // the library's wall clock so fixtures and clock policy use one value.
    validation.validate_exp = false;
    validation.validate_nbf = false;
    let claims = decode::<GitLabClaims>(token, &key, &validation)
        .map_err(|_| GitLabIdentityError)?
        .claims;

    if claims.iss != policy.issuer
        || !claims.aud.contains(&policy.audience)
        || claims.exp <= now_unix_seconds
        || claims.nbf > now_unix_seconds
        || claims.iat > now_unix_seconds
        || claims.jti.is_empty()
        || claims.project_id != policy.project_id
        || claims.project_path != policy.project_path
        || claims.ref_path != policy.protected_ref
        || claims.ref_protected != "true"
        || claims.sha != checkout_commit
        || claims.pipeline_id.is_empty()
        || claims.job_id.is_empty()
        || claims.ci_config_ref_uri.as_deref() != Some(policy.config_uri.as_str())
        || claims.ci_config_sha.as_deref() != Some(policy.config_sha.as_str())
    {
        return Err(GitLabIdentityError);
    }

    Ok(ProviderRunAssertion {
        issuer: claims.iss,
        audience: policy.audience.clone(),
        project_id: claims.project_id,
        project_path: claims.project_path,
        commit_sha: claims.sha,
        ref_path: claims.ref_path,
        ref_protected: true,
        pipeline_id: claims.pipeline_id,
        job_id: claims.job_id,
        jti: claims.jti,
        config_uri: policy.config_uri.clone(),
        config_sha: policy.config_sha.clone(),
        issued_at: claims.iat,
        admitted_at: now_unix_seconds,
    })
}

/// Assertion-carrying, credential-free envelope used by the private signer.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseEnvelope {
    /// Closed wire protocol identifier.
    pub protocol: String,
    /// Canonical in-toto Statement v1 bytes encoded as JSON.
    pub statement: serde_json::Value,
    /// Provider job identity authenticated at signer admission.
    pub run: ProviderRunAssertion,
    /// OpenSSH signature over the canonical envelope payload.
    pub signature: String,
}

/// Receiver-owned signing and replay-store paths.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineSignerConfig {
    /// Ed25519 private key used only inside the signer boundary.
    pub private_key_path: PathBuf,
    /// Receiver-owned allowed-signers policy.
    pub allowed_signers_path: PathBuf,
    /// Principal derived from the authenticated project, pipeline and job.
    pub principal: String,
    /// Durable directory for attempt reservations and results.
    pub replay_directory: PathBuf,
}

/// Inputs accepted by the provider release-signing boundary.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseProductionRequest {
    /// Closed request protocol.
    pub protocol: String,
    /// GitLab job ID token; consumed in memory and never persisted.
    pub token: String,
    /// Checkout root used by release and retained evidence gates.
    pub repository: PathBuf,
    /// Exact release artifacts hashed by the signer boundary.
    pub artifact_paths: Vec<PathBuf>,
    /// `CycloneDX` artifact generated by the supported runner's pinned tool.
    pub sbom_path: PathBuf,
    /// Retained Test Result statement generated by the protected job.
    pub test_result_path: PathBuf,
    /// Canonical role-evidence records signed by receiver-authorized humans.
    pub role_evidence_path: PathBuf,
}

/// The meanings that approve for a receiver, in the receiver's own wording.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseApprovingMeanings {
    /// The meanings of a release tag that approve its release.
    pub release_tag: ApprovingMeanings,
    /// For each role, the meanings of an approval that approve.
    pub roles: BTreeMap<String, ApprovingMeanings>,
}

/// Receiver-owned provider release policy and private signing configuration.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineReleaseReceiverConfig {
    /// Pinned ID-token and pipeline admission policy.
    pub run_policy: ProviderRunPolicy,
    /// Receiver-owned source-neutral role policy for local signed approvals.
    pub role_policy: crate::approval_gate::RolePolicy,
    /// The meanings that approve. Without them nothing is signed.
    pub approving_meanings: Option<ReleaseApprovingMeanings>,
    /// Principal allowed to sign retained same-job test evidence.
    pub test_evidence_principal: String,
    /// Protected default branch for the receiver-owned role policy record.
    pub base_branch: String,
    /// Release record path read by the existing release gate.
    pub record_path: String,
    /// Allowed-signers path used by the existing signed-tag gate.
    pub allowed_signers_path: PathBuf,
    /// Optional existing identity registry for configured signature adapters.
    pub identity_registry: Option<PathBuf>,
    /// Receiver-owned SSH signing key and replay-store configuration.
    pub signer: OfflineSignerConfig,
}

/// Complete ordered release-attempt result. It is returned only after all four
/// envelopes are signed, verified and durably committed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReleaseAttempt {
    /// Provenance, SBOM, Test Result and verification summary envelopes.
    pub envelopes: [OfflineReleaseEnvelope; 4],
}

/// One locally signed, token-bound human role approval.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedRoleApproval {
    /// SSH allowed-signers principal identifying the approving human.
    pub principal: String,
    /// Required role named by the approval.
    pub role: String,
    /// Approval meaning retained for audit.
    pub meaning: String,
    /// RFC3339 signing time supplied inside the signed bytes.
    pub timestamp: String,
    /// Change reference covered by the approval.
    pub change_reference: String,
    /// OpenSSH SSHSIG detached signature, armored text.
    pub signature: String,
}

/// Canonical binding covered by each role approval signature.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleEvidenceRecord {
    /// Closed evidence protocol.
    pub protocol: String,
    /// Authenticated token project id.
    pub project_id: String,
    /// Authenticated token project path.
    pub project_path: String,
    /// Authenticated token source commit.
    pub commit_sha: String,
    /// Authenticated token pipeline id.
    pub pipeline_id: String,
    /// Authenticated token job id.
    pub job_id: String,
    /// Authenticated token id.
    pub jti: String,
    /// Independently signed approvals.
    pub approvals: Vec<SignedRoleApproval>,
}

/// Complete retained Test Result statement signed by the protected CI job.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedTestResultEvidence {
    /// Closed evidence protocol.
    pub protocol: String,
    /// Claims copied from the authenticated provider token.
    pub project_id: String,
    /// Claims copied from the authenticated provider token.
    pub project_path: String,
    /// Claims copied from the authenticated provider token.
    pub commit_sha: String,
    /// Claims copied from the authenticated provider token.
    pub pipeline_id: String,
    /// Claims copied from the authenticated provider token.
    pub job_id: String,
    /// Claims copied from the authenticated provider token.
    pub jti: String,
    /// Full in-toto Test Result statement, including subjects.
    pub statement: serde_json::Value,
    /// Receiver-pinned CI evidence principal.
    pub principal: String,
    /// OpenSSH SSHSIG over all fields except this signature.
    pub signature: String,
}
