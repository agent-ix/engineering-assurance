// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Offline verification of authenticated GitLab release-job context (FR-104).

use ix_trace_rs::implements;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

/// Receiver-owned policy for admitting a GitLab release job.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitLabRunPolicy {
    /// Exact GitLab issuer, normally the GitLab.com token issuer.
    pub issuer: String,
    /// Exact token audience requested by the release job.
    pub audience: String,
    /// Stable GitLab project id.
    pub project_id: String,
    /// Exact GitLab project path from the ID token.
    pub project_path: String,
    /// Protected release ref, such as `refs/tags/v1.2.3`.
    pub protected_ref: String,
    /// Exact top-level pipeline configuration URI.
    pub config_uri: String,
    /// Exact SHA of the top-level pipeline configuration.
    pub config_sha: String,
    /// Receiver-pinned GitLab JSON Web Key Set. No network lookup is made.
    pub jwks_json: String,
}

/// Non-secret GitLab claims retained in a signed release-run assertion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GitLabRunAssertion {
    /// Authenticated GitLab issuer.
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
    /// Whether GitLab marked the ref protected.
    pub ref_protected: bool,
    /// GitLab pipeline id.
    pub pipeline_id: String,
    /// GitLab job id; retries receive another job id.
    pub job_id: String,
    /// Unique token id used as the signer replay key.
    pub jti: String,
    /// Authenticated top-level CI configuration URI.
    pub config_uri: String,
    /// Authenticated top-level CI configuration commit.
    pub config_sha: String,
    /// JWT issue time in Unix seconds. This is a GitLab assertion, not a trusted signing time.
    pub issued_at: u64,
    /// Signer's claimed admission time, bound by SSHSIG to the statement.
    pub admitted_at: u64,
}

/// Error returned when a GitLab job token or receiver policy is invalid.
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
#[must_use]
#[implements("FR-104-AC-3")]
pub fn verify_gitlab_release_token(
    token: &str,
    policy: &GitLabRunPolicy,
    checkout_commit: &str,
    now_unix_seconds: u64,
) -> Result<GitLabRunAssertion, GitLabIdentityError> {
    if token.is_empty()
        || policy.issuer != concat!("https:", "//gitlab.com")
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

    Ok(GitLabRunAssertion {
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
    /// GitLab job identity authenticated at signer admission.
    pub run: GitLabRunAssertion,
    /// OpenSSH signature over the canonical envelope payload.
    pub signature: String,
}

/// Receiver-owned signing and replay-store paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfflineSignerConfig {
    /// Ed25519 private key used only inside the signer boundary.
    pub private_key_path: PathBuf,
    /// Receiver-owned allowed-signers policy.
    pub allowed_signers_path: PathBuf,
    /// Principal derived from the authenticated GitLab project, pipeline and job.
    pub principal: String,
    /// Durable directory for attempt reservations and results.
    pub replay_directory: PathBuf,
}

/// Complete ordered release-attempt result. It is returned only after all four
/// envelopes are signed, verified and durably committed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedReleaseAttempt {
    /// Provenance, SBOM, Test Result and verification summary envelopes.
    pub envelopes: [OfflineReleaseEnvelope; 4],
}

/// The private release transaction failed or refused its input.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("offline release attestation transaction failed")]
pub struct OfflineReleaseError;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AttemptLedgerEntry {
    input_digest: String,
    assertion: GitLabRunAssertion,
    result: Option<SignedReleaseAttempt>,
}

#[derive(Serialize)]
struct UnsignedEnvelope<'a> {
    protocol: &'static str,
    statement: &'a serde_json::Value,
    run: &'a GitLabRunAssertion,
}

/// Admit and sign one complete four-statement release attempt. The transaction
/// signs and verifies the three source statements before calling the existing
/// summary builder, then signs and verifies the summary before storing any
/// successful result. The bearer token is never written to the replay store.
///
/// # Errors
///
/// Returns an error for invalid token or release gates, a changed replay,
/// signing or verification failure, or an unavailable durable store.
#[implements("FR-104-AC-4", "FR-104-AC-5")]
pub fn sign_offline_release_attempt(
    token: &str,
    run_policy: &GitLabRunPolicy,
    checkout_commit: &str,
    signer: &OfflineSignerConfig,
    facts: &crate::attestation_verify::SummaryFacts,
    source_statements: [crate::attestation_signing::StatementV1; 3],
    digest_canonical_bytes: impl Fn(&[u8]) -> Result<String, ()>,
) -> Result<SignedReleaseAttempt, OfflineReleaseError> {
    use crate::attestation_verify::{
        ReleaseInputs, SignedStatement, build_verification_summary_with,
    };

    if !facts.verdicts.release_verified || !facts.verdicts.roles_satisfied {
        return Err(OfflineReleaseError);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OfflineReleaseError)?
        .as_secs();
    let admitted = verify_gitlab_release_token(token, run_policy, checkout_commit, now)
        .map_err(|_| OfflineReleaseError)?;
    if facts.repository != admitted.project_path
        || facts.tag
            != admitted
                .ref_path
                .strip_prefix("refs/tags/")
                .unwrap_or_default()
        || facts.commit != admitted.commit_sha
        || facts.commit != checkout_commit
    {
        return Err(OfflineReleaseError);
    }
    if signer.principal != derive_principal(&admitted) {
        return Err(OfflineReleaseError);
    }
    ensure_ed25519_private_key(&signer.private_key_path)?;
    let input_digest = attempt_input_digest(&admitted, facts, &source_statements)?;
    fs::create_dir_all(&signer.replay_directory).map_err(|_| OfflineReleaseError)?;
    let ledger_path = ledger_path(&signer.replay_directory, &admitted.jti);
    let mut ledger = match read_ledger(&ledger_path)? {
        Some(entry) if entry.input_digest != input_digest => return Err(OfflineReleaseError),
        Some(entry) => entry,
        None => {
            let entry = AttemptLedgerEntry {
                input_digest: input_digest.clone(),
                assertion: admitted.clone(),
                result: None,
            };
            write_new_ledger(&ledger_path, &entry)?;
            read_ledger(&ledger_path)?.ok_or(OfflineReleaseError)?
        }
    };
    if let Some(result) = ledger.result {
        return Ok(result);
    }
    let run = ledger.assertion.clone();
    let mut envelopes = Vec::with_capacity(3);
    let mut payloads = Vec::with_capacity(3);
    for statement in source_statements {
        let payload = statement
            .canonical_bytes()
            .map_err(|_| OfflineReleaseError)?;
        let envelope = sign_envelope(&statement, &run, signer)?;
        verify_envelope(&payload, &envelope, signer)?;
        payloads.push(payload);
        envelopes.push(envelope);
    }
    let encoded = envelopes
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| OfflineReleaseError)?;
    let inputs = ReleaseInputs {
        provenance: SignedStatement {
            payload: &payloads[0],
            bundle_json: &encoded[0],
        },
        sbom: SignedStatement {
            payload: &payloads[1],
            bundle_json: &encoded[1],
        },
        test_result: SignedStatement {
            payload: &payloads[2],
            bundle_json: &encoded[2],
        },
    };
    let private_facts = crate::attestation_verify::SummaryFacts {
        repository: facts.repository.clone(),
        tag: facts.tag.clone(),
        commit: facts.commit.clone(),
        policy_uri: facts.policy_uri.clone(),
        verifier_id: format!("opensshssig:gitlab:{}", run.project_id),
        resource_uri: Some(format!(
            concat!("https:", "//gitlab.com/{}/-/tree/{}"),
            run.project_path, facts.tag
        )),
        time_verified: facts.time_verified.clone(),
        verdicts: facts.verdicts.clone(),
    };
    let summary = build_verification_summary_with(
        &private_facts,
        inputs,
        digest_canonical_bytes,
        |document, predicate_type| {
            let envelope: OfflineReleaseEnvelope = serde_json::from_str(document.bundle_json)
                .map_err(|_| {
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
            let statement: crate::attestation_signing::StatementV1 =
                serde_json::from_slice(document.payload).map_err(|_| {
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid
                })?;
            if statement.predicate_type != predicate_type || envelope.run != run {
                return Err(
                    crate::attestation_verify::AttestationVerificationError::PredicateInvalid,
                );
            }
            verify_envelope(document.payload, &envelope, signer).map_err(|_| {
                crate::attestation_verify::AttestationVerificationError::PredicateInvalid
            })?;
            Ok(statement)
        },
    )
    .map_err(|_| OfflineReleaseError)?;
    let summary_payload = summary.canonical_bytes().map_err(|_| OfflineReleaseError)?;
    let summary_envelope = sign_envelope(&summary, &run, signer)?;
    verify_envelope(&summary_payload, &summary_envelope, signer)?;
    let result = SignedReleaseAttempt {
        envelopes: [
            envelopes.remove(0),
            envelopes.remove(0),
            envelopes.remove(0),
            summary_envelope,
        ],
    };
    verify_offline_release_attempt(
        &result,
        run_policy,
        &signer.allowed_signers_path,
        &signer.principal,
    )?;
    ledger.result = Some(result.clone());
    write_ledger(&ledger_path, &ledger)?;
    Ok(result)
}

/// Verify an archived private release attempt without the original token or ledger.
#[implements("FR-104-AC-4", "FR-104-AC-5")]
pub fn verify_offline_release_attempt(
    result: &SignedReleaseAttempt,
    run_policy: &GitLabRunPolicy,
    allowed_signers_path: &Path,
    expected_principal: &str,
) -> Result<(), OfflineReleaseError> {
    let run = &result.envelopes[0].run;
    if run.issuer != run_policy.issuer
        || run.audience != run_policy.audience
        || run.project_id != run_policy.project_id
        || run.project_path != run_policy.project_path
        || run.ref_path != run_policy.protected_ref
        || !run.ref_protected
        || run.config_uri != run_policy.config_uri
        || run.config_sha != run_policy.config_sha
        || derive_principal(run) != expected_principal
    {
        return Err(OfflineReleaseError);
    }
    for envelope in &result.envelopes {
        if &envelope.run != run {
            return Err(OfflineReleaseError);
        }
        verify_envelope_with_policy(envelope, allowed_signers_path, expected_principal)?;
    }
    validate_release_content(&result.envelopes, run)?;
    Ok(())
}

fn validate_release_content(
    envelopes: &[OfflineReleaseEnvelope; 4],
    run: &GitLabRunAssertion,
) -> Result<(), OfflineReleaseError> {
    use crate::attestation_verify::{
        CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE,
    };
    let statements = envelopes
        .iter()
        .map(|envelope| {
            serde_json::from_value::<crate::attestation_signing::StatementV1>(
                envelope.statement.clone(),
            )
            .map_err(|_| OfflineReleaseError)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let predicates = [
        PROVENANCE_PREDICATE,
        CYCLONEDX_PREDICATE,
        TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE,
    ];
    for (statement, predicate) in statements.iter().zip(predicates) {
        if statement.type_ != crate::attestation_signing::STATEMENT_V1_TYPE
            || statement.predicate_type != predicate
        {
            return Err(OfflineReleaseError);
        }
    }
    let expected_artifacts = &statements[0].subject;
    if expected_artifacts.is_empty()
        || statements[1].subject != *expected_artifacts
        || statements[2].subject != *expected_artifacts
    {
        return Err(OfflineReleaseError);
    }
    let summary = &statements[3];
    let mut expected_summary_subjects = expected_artifacts.clone();
    expected_summary_subjects.push(crate::attestation_signing::SubjectV1 {
        name: "git-commit".to_owned(),
        digest: [("gitCommit".to_owned(), run.commit_sha.clone())].into(),
    });
    if summary.subject != expected_summary_subjects
        || summary
            .predicate
            .get("verificationResult")
            .and_then(serde_json::Value::as_str)
            != Some("PASSED")
    {
        return Err(OfflineReleaseError);
    }
    let resource_uri = summary
        .predicate
        .get("resourceUri")
        .and_then(serde_json::Value::as_str)
        .ok_or(OfflineReleaseError)?;
    let release_tag = run.ref_path.strip_prefix("refs/tags/").unwrap_or_default();
    if resource_uri
        != format!(
            concat!("https:", "//gitlab.com/{}/-/tree/{}"),
            run.project_path, release_tag
        )
    {
        return Err(OfflineReleaseError);
    }
    let input_attestations = summary
        .predicate
        .get("inputAttestations")
        .and_then(serde_json::Value::as_array)
        .ok_or(OfflineReleaseError)?;
    if input_attestations.len() != 3 {
        return Err(OfflineReleaseError);
    }
    for (index, statement) in statements[..3].iter().enumerate() {
        let bytes = statement
            .canonical_bytes()
            .map_err(|_| OfflineReleaseError)?;
        let digest = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let expected_uri = predicates[index];
        if input_attestations[index]
            .get("uri")
            .and_then(serde_json::Value::as_str)
            != Some(expected_uri)
            || input_attestations[index]
                .get("digest")
                .and_then(|value| value.get("sha256"))
                .and_then(serde_json::Value::as_str)
                != Some(digest.as_str())
        {
            return Err(OfflineReleaseError);
        }
    }
    Ok(())
}

fn derive_principal(run: &GitLabRunAssertion) -> String {
    format!(
        "gitlab:{}:{}:{}",
        run.project_id, run.pipeline_id, run.job_id
    )
}

fn attempt_input_digest(
    run: &GitLabRunAssertion,
    facts: &crate::attestation_verify::SummaryFacts,
    statements: &[crate::attestation_signing::StatementV1; 3],
) -> Result<String, OfflineReleaseError> {
    let mut stable_run = run.clone();
    // The admission clock is generated on first use and retained in the
    // ledger. It is not an input supplied by a retrying caller.
    stable_run.admitted_at = 0;
    let bytes = serde_json_canonicalizer::to_vec(&serde_json::json!({
        "run": stable_run,
        "facts": {
            "repository": facts.repository,
            "tag": facts.tag,
            "commit": facts.commit,
            "policy_uri": facts.policy_uri,
            "verifier_id": facts.verifier_id,
            "resource_uri": facts.resource_uri,
            "time_verified": facts.time_verified,
            "release_verified": facts.verdicts.release_verified,
            "roles_satisfied": facts.verdicts.roles_satisfied,
            "approval_source": facts.verdicts.approval_source.as_str(),
        },
        "statements": statements,
    }))
    .map_err(|_| OfflineReleaseError)?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn ledger_path(directory: &Path, jti: &str) -> PathBuf {
    let digest = Sha256::digest(jti.as_bytes());
    let id = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    directory.join(format!("{id}.json"))
}

fn read_ledger(path: &Path) -> Result<Option<AttemptLedgerEntry>, OfflineReleaseError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => return Err(OfflineReleaseError),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(OfflineReleaseError),
    }
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| OfflineReleaseError),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(OfflineReleaseError),
    }
}

fn write_new_ledger(path: &Path, entry: &AttemptLedgerEntry) -> Result<(), OfflineReleaseError> {
    let directory = path.parent().ok_or(OfflineReleaseError)?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| OfflineReleaseError)?;
    serde_json::to_writer(&mut temporary, entry).map_err(|_| OfflineReleaseError)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| OfflineReleaseError)?;
    match temporary.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) => Err(OfflineReleaseError),
    }
}

fn write_ledger(path: &Path, entry: &AttemptLedgerEntry) -> Result<(), OfflineReleaseError> {
    let directory = path.parent().ok_or(OfflineReleaseError)?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|_| OfflineReleaseError)?;
    serde_json::to_writer(&mut temporary, entry).map_err(|_| OfflineReleaseError)?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| OfflineReleaseError)?;
    temporary.persist(path).map_err(|_| OfflineReleaseError)?;
    fs::File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| OfflineReleaseError)?;
    Ok(())
}

fn ensure_ed25519_private_key(path: &Path) -> Result<(), OfflineReleaseError> {
    let output = Command::new("ssh-keygen")
        .args(["-y", "-f"])
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| OfflineReleaseError)?;
    if !output.status.success() || !output.stdout.starts_with(b"ssh-ed25519 ") {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

fn sign_envelope(
    statement: &crate::attestation_signing::StatementV1,
    run: &GitLabRunAssertion,
    signer: &OfflineSignerConfig,
) -> Result<OfflineReleaseEnvelope, OfflineReleaseError> {
    let statement_value = serde_json::to_value(statement).map_err(|_| OfflineReleaseError)?;
    let unsigned = UnsignedEnvelope {
        protocol: "engineering-assurance.offline-release-envelope/v1",
        statement: &statement_value,
        run,
    };
    let payload = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let path = directory.path().join("statement.json");
    fs::write(&path, payload).map_err(|_| OfflineReleaseError)?;
    let status = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-q", "-f"])
        .arg(&signer.private_key_path)
        .args(["-n", "ea-release-attestation-v1"])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| OfflineReleaseError)?;
    if !status.success() {
        return Err(OfflineReleaseError);
    }
    let signature =
        fs::read_to_string(path.with_extension("json.sig")).map_err(|_| OfflineReleaseError)?;
    Ok(OfflineReleaseEnvelope {
        protocol: "engineering-assurance.offline-release-envelope/v1".to_owned(),
        statement: statement_value,
        run: run.clone(),
        signature,
    })
}

fn verify_envelope(
    payload: &[u8],
    envelope: &OfflineReleaseEnvelope,
    signer: &OfflineSignerConfig,
) -> Result<(), OfflineReleaseError> {
    let statement: crate::attestation_signing::StatementV1 =
        serde_json::from_value(envelope.statement.clone()).map_err(|_| OfflineReleaseError)?;
    if statement
        .canonical_bytes()
        .map_err(|_| OfflineReleaseError)?
        != payload
    {
        return Err(OfflineReleaseError);
    }
    verify_envelope_with_policy(envelope, &signer.allowed_signers_path, &signer.principal)
}

fn verify_envelope_with_policy(
    envelope: &OfflineReleaseEnvelope,
    allowed_signers_path: &Path,
    principal: &str,
) -> Result<(), OfflineReleaseError> {
    if envelope.protocol != "engineering-assurance.offline-release-envelope/v1" {
        return Err(OfflineReleaseError);
    }
    let unsigned = UnsignedEnvelope {
        protocol: "engineering-assurance.offline-release-envelope/v1",
        statement: &envelope.statement,
        run: &envelope.run,
    };
    let payload = serde_json_canonicalizer::to_vec(&unsigned).map_err(|_| OfflineReleaseError)?;
    let directory = tempfile::tempdir().map_err(|_| OfflineReleaseError)?;
    let path = directory.path().join("statement.json");
    let signature_path = directory.path().join("statement.sig");
    fs::write(&path, payload.clone()).map_err(|_| OfflineReleaseError)?;
    fs::write(&signature_path, &envelope.signature).map_err(|_| OfflineReleaseError)?;
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-f"])
        .arg(allowed_signers_path)
        .args(["-I", principal, "-n", "ea-release-attestation-v1", "-s"])
        .arg(signature_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| OfflineReleaseError)?;
    child
        .stdin
        .take()
        .ok_or(OfflineReleaseError)?
        .write_all(&payload)
        .map_err(|_| OfflineReleaseError)?;
    if !child.wait().map_err(|_| OfflineReleaseError)?.success() {
        return Err(OfflineReleaseError);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use jsonwebtoken::{EncodingKey, Header, encode};
    use serde_json::json;
    use std::{
        fs,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };
    use tempfile::TempDir;

    const CONFIG_URI: &str = concat!(
        "https:",
        "//gitlab.com/agent-ix/demo//.gitlab-ci.yml@refs/heads/main"
    );
    const CONFIG_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    #[trace("FR-104-AC-3")]
    fn gitlab_token_is_authenticated_and_reduced_to_non_secret_run_claims() {
        let fixture = Fixture::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(json!({
            "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
            "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-fixture",
            "project_id":"42", "project_path":"agent-ix/demo", "sha":CONFIG_SHA,
            "ref_path":"refs/tags/v1.2.3", "ref_protected":"true",
            "pipeline_id":"501", "job_id":"7001",
            "ci_config_ref_uri":CONFIG_URI, "ci_config_sha":CONFIG_SHA
        }));

        let assertion = verify_gitlab_release_token(&token, &fixture.policy(), CONFIG_SHA, now)
            .expect("valid token is admitted");
        assert_eq!(assertion.project_id, "42");
        assert_eq!(assertion.pipeline_id, "501");
        assert_eq!(assertion.job_id, "7001");
        let archived = serde_json::to_string(&assertion).expect("assertion JSON");
        assert!(
            !archived.contains(&token),
            "bearer token must not leave admission"
        );
    }

    #[test]
    #[trace("FR-104-AC-3")]
    fn gitlab_token_refuses_wrong_project_checkout_run_and_pipeline_config() {
        let fixture = Fixture::new();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let cases = [
            ("43", "refs/tags/v1.2.3", CONFIG_SHA, CONFIG_URI, CONFIG_SHA),
            (
                "42",
                "refs/tags/v1.2.3",
                "fedcba9876543210fedcba9876543210fedcba98",
                CONFIG_URI,
                CONFIG_SHA,
            ),
            ("42", "refs/tags/v1.2.4", CONFIG_SHA, CONFIG_URI, CONFIG_SHA),
            (
                "42",
                "refs/tags/v1.2.3",
                CONFIG_SHA,
                concat!("https:", "//gitlab.com/agent-ix/demo/.gitlab-ci.yml"),
                CONFIG_SHA,
            ),
            (
                "42",
                "refs/tags/v1.2.3",
                CONFIG_SHA,
                CONFIG_URI,
                "fedcba9876543210fedcba9876543210fedcba98",
            ),
        ];
        for (project_id, ref_path, sha, config_uri, config_sha) in cases {
            let token = fixture.token(json!({
                "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
                "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-fixture",
                "project_id":project_id, "project_path":"agent-ix/demo", "sha":sha,
                "ref_path":ref_path, "ref_protected":"true", "pipeline_id":"501", "job_id":"7001",
                "ci_config_ref_uri":config_uri, "ci_config_sha":config_sha
            }));
            assert!(
                verify_gitlab_release_token(&token, &fixture.policy(), CONFIG_SHA, now).is_err()
            );
        }
    }

    #[test]
    #[trace("FR-104-AC-4", "FR-104-AC-5")]
    fn offline_signing_is_one_atomic_four_statement_replay_unit() {
        let fixture = Fixture::new();
        let (signer, _ssh_dir) = ssh_signer();
        let policy = fixture.policy();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_secs();
        let token = fixture.token(token_claims(now));
        let facts = summary_facts();
        let statements = release_statements();
        let first = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &facts,
            statements.clone(),
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
        )
        .expect("complete offline release attempt");
        assert_eq!(first.envelopes.len(), 4);
        verify_offline_release_attempt(
            &first,
            &policy,
            &signer.allowed_signers_path,
            &signer.principal,
        )
        .expect("archived set verifies without the token");
        let retry = sign_offline_release_attempt(
            &token,
            &policy,
            CONFIG_SHA,
            &signer,
            &facts,
            statements.clone(),
            |bytes| {
                Ok(Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect())
            },
        )
        .expect("identical replay returns complete set");
        assert_eq!(retry, first);

        let mut changed = statements;
        changed[1]
            .predicate
            .insert("unexpected".to_owned(), json!(true));
        assert!(
            sign_offline_release_attempt(
                &token,
                &policy,
                CONFIG_SHA,
                &signer,
                &facts,
                changed,
                |bytes| {
                    Ok(Sha256::digest(bytes)
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect())
                },
            )
            .is_err(),
            "changed input under the same jti must be refused"
        );
    }

    fn token_claims(now: u64) -> serde_json::Value {
        json!({
            "iss":concat!("https:", "//gitlab.com"), "aud":"urn:agent-ix:ea-release",
            "exp":now + 300, "nbf":now - 1, "iat":now - 1, "jti":"gitlab-jti-transaction",
            "project_id":"42", "project_path":"agent-ix/demo", "sha":CONFIG_SHA,
            "ref_path":"refs/tags/v1.2.3", "ref_protected":"true",
            "pipeline_id":"501", "job_id":"7001",
            "ci_config_ref_uri":CONFIG_URI, "ci_config_sha":CONFIG_SHA
        })
    }

    fn summary_facts() -> crate::attestation_verify::SummaryFacts {
        use crate::attestation_verify::{ApprovalSource, ReleaseVerdicts};
        crate::attestation_verify::SummaryFacts {
            repository: "agent-ix/demo".to_owned(),
            tag: "v1.2.3".to_owned(),
            commit: CONFIG_SHA.to_owned(),
            policy_uri: concat!("https:", "//agent-ix.test/policy/release").to_owned(),
            verifier_id: "test".to_owned(),
            resource_uri: Some(
                concat!("https:", "//gitlab.com/agent-ix/demo/-/tree/v1.2.3").to_owned(),
            ),
            time_verified: "2026-12-21T20:00:00Z".to_owned(),
            verdicts: ReleaseVerdicts {
                release_verified: true,
                roles_satisfied: true,
                approval_source: ApprovalSource::SignedTag,
            },
        }
    }

    fn release_statements() -> [crate::attestation_signing::StatementV1; 3] {
        use crate::{
            attestation_signing::{STATEMENT_V1_TYPE, StatementV1, SubjectV1},
            attestation_verify::{
                CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE, TEST_RESULT_PREDICATE,
            },
        };
        let subject = || SubjectV1 {
            name: "release.zip".to_owned(),
            digest: [("sha256".to_owned(), "a".repeat(64))].into(),
        };
        let statement = |predicate_type: &str, predicate| StatementV1 {
            type_: STATEMENT_V1_TYPE.to_owned(),
            subject: vec![subject()],
            predicate_type: predicate_type.to_owned(),
            predicate: serde_json::from_value(predicate).expect("fixture predicate"),
        };
        [
            statement(
                PROVENANCE_PREDICATE,
                json!({"buildType":concat!("https:", "//slsa.dev/buildType/test")}),
            ),
            statement(
                CYCLONEDX_PREDICATE,
                json!({"bomFormat":"CycloneDX","specVersion":"1.6"}),
            ),
            statement(TEST_RESULT_PREDICATE, json!({"result":"PASSED"})),
        ]
    }

    fn ssh_signer() -> (OfflineSignerConfig, TempDir) {
        let directory = tempfile::tempdir().expect("SSH fixture directory");
        let key_path = directory.path().join("release-key");
        let generated = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key_path)
            .output()
            .expect("SSH fixture key generation");
        assert!(generated.status.success(), "SSH fixture key generated");
        let public = Command::new("ssh-keygen")
            .args(["-y", "-f"])
            .arg(&key_path)
            .output()
            .expect("SSH public key");
        assert!(public.status.success(), "SSH public key derived");
        let principal = "gitlab:42:501:7001";
        let allowed_signers_path = directory.path().join("allowed_signers");
        let public = String::from_utf8(public.stdout).expect("public key UTF-8");
        fs::write(&allowed_signers_path, format!("{principal} {public}"))
            .expect("allowed signer policy");
        (
            OfflineSignerConfig {
                private_key_path: key_path,
                allowed_signers_path,
                principal: principal.to_owned(),
                replay_directory: directory.path().join("replay"),
            },
            directory,
        )
    }

    struct Fixture {
        _directory: TempDir,
        signing_key: EncodingKey,
        jwks_json: String,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("fixture directory");
            let key_path = directory.path().join("test-rsa.pem");
            let generated = Command::new("openssl")
                .args([
                    "genpkey",
                    "-algorithm",
                    "RSA",
                    "-pkeyopt",
                    "rsa_keygen_bits:2048",
                    "-out",
                ])
                .arg(&key_path)
                .output()
                .expect("OpenSSL fixture key generation");
            assert!(generated.status.success(), "OpenSSL generated fixture key");
            let modulus = Command::new("openssl")
                .args(["rsa", "-in"])
                .arg(&key_path)
                .args(["-noout", "-modulus"])
                .output()
                .expect("OpenSSL fixture public modulus");
            assert!(modulus.status.success(), "OpenSSL derived fixture modulus");
            let modulus = String::from_utf8(modulus.stdout).expect("fixture modulus UTF-8");
            let modulus_hex = modulus
                .trim()
                .strip_prefix("Modulus=")
                .expect("OpenSSL modulus output");
            let modulus_bytes = modulus_hex
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| {
                    u8::from_str_radix(std::str::from_utf8(pair).expect("hex modulus byte"), 16)
                        .expect("valid hex modulus byte")
                })
                .collect::<Vec<_>>();
            use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
            let modulus = URL_SAFE_NO_PAD.encode(modulus_bytes);
            let exponent = URL_SAFE_NO_PAD.encode([1_u8, 0, 1]);
            let der_path = directory.path().join("test-rsa.der");
            let converted = Command::new("openssl")
                .args(["rsa", "-traditional", "-in"])
                .arg(&key_path)
                .args(["-outform", "DER", "-out"])
                .arg(&der_path)
                .output()
                .expect("OpenSSL fixture DER conversion");
            assert!(converted.status.success(), "OpenSSL converted fixture key");
            let key_bytes = fs::read(&der_path).expect("fixture DER key bytes");
            let signing_key = EncodingKey::from_rsa_der(&key_bytes);
            Self {
                _directory: directory,
                signing_key,
                jwks_json: serde_json::json!({"keys":[{
                    "kty":"RSA", "n":modulus, "e":exponent,
                    "alg":"RS256", "kid":"gitlab-fixture-key"
                }]})
                .to_string(),
            }
        }

        fn policy(&self) -> GitLabRunPolicy {
            GitLabRunPolicy {
                issuer: concat!("https:", "//gitlab.com").to_owned(),
                audience: "urn:agent-ix:ea-release".to_owned(),
                project_id: "42".to_owned(),
                project_path: "agent-ix/demo".to_owned(),
                protected_ref: "refs/tags/v1.2.3".to_owned(),
                config_uri: CONFIG_URI.to_owned(),
                config_sha: CONFIG_SHA.to_owned(),
                jwks_json: self.jwks_json.clone(),
            }
        }

        fn token(&self, claims: serde_json::Value) -> String {
            let mut header = Header::new(Algorithm::RS256);
            header.kid = Some("gitlab-fixture-key".to_owned());
            encode(&header, &claims, &self.signing_key).expect("signed fixture token")
        }
    }
}
