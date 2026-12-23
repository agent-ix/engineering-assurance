// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Re-evaluates one Signet response in process, for `offline-verify` (FR-114).
//! Signet owns admission and grading; this adapter supplies the receiver's
//! trust inputs and the signature observations.

use std::path::Path;

use engineering_assurance::offline_verify::{Fact, SignedResponseTrust};
use ix_signet::{
    Error, ErrorCode, ErrorLayer,
    acceptance::{
        ExpectedContext, ReceiverClock, SelectedPolicy, SignatureInput, SignatureProvider,
        reevaluate_with,
    },
    grading::{Grade, ProviderObservation, PurposeKind, VerifierPolicy},
    identity::LocalPolicy,
    keys::KeyType,
    openssh::Flags,
    statement::{Response, StatementFields},
};
use ix_trace_rs::implements;
use serde_json::Value;

use crate::attestation_verify_host::read_bounded;
use crate::offline_ssh::check_signature;

const MAX_POLICY_BYTES: u64 = 64 * 1024;
const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

/// The instant the receiver evaluates the request window at.
struct FixedClock(u64);

impl ReceiverClock for FixedClock {
    fn now(&self) -> ix_signet::Result<u64> {
        Ok(self.0)
    }
}

/// Observes OpenSSH signatures without `ssh-keygen`.
struct NativeSshProvider {
    unix_seconds: i64,
}

impl SignatureProvider for NativeSshProvider {
    fn supports(&self, key_type: KeyType) -> ix_signet::Result<()> {
        match key_type {
            KeyType::Ed25519 | KeyType::Ecdsa | KeyType::EcdsaSk | KeyType::Ed25519Sk => Ok(()),
            KeyType::Rsa
            | KeyType::Dsa
            | KeyType::Ecdsa384Sk
            | KeyType::Mldsa44Ed25519
            | KeyType::Mldsa87P384 => Err(Error::new(
                ErrorCode::Unavailable,
                ErrorLayer::Tool,
                "the offline verifier does not check this SSH key type",
            )),
        }
    }

    /// The key is reported only for a signature it made, and its flags only
    /// when the receiver's entry trusts it, as Signet's own provider does.
    #[implements("FR-114-AC-5")]
    fn observe(&self, input: SignatureInput<'_>) -> ix_signet::Result<ProviderObservation> {
        let Some(signature) = check_signature(input.signature, input.namespace, input.payload)
            .filter(|signature| signature.valid)
        else {
            return Ok(ProviderObservation {
                signature_valid: false,
                principal_trusted: false,
                observed_key_type: None,
                fingerprint: None,
                flags: Flags::default(),
            });
        };
        let principal_trusted = std::str::from_utf8(input.allowed_signers)
            .ok()
            .and_then(|allowed| {
                signature
                    .principal(
                        allowed,
                        input.namespace,
                        self.unix_seconds,
                        Some(input.principal),
                    )
                    .ok()
                    .flatten()
            })
            .is_some();
        Ok(ProviderObservation {
            signature_valid: true,
            principal_trusted,
            observed_key_type: Some(signature.key_type),
            fingerprint: Some(signature.fingerprint),
            flags: if principal_trusted {
                signature.flags
            } else {
                Flags::default()
            },
        })
    }
}

/// What an approved response signed, for the report.
#[implements("FR-114-AC-20")]
fn signed(fields: &StatementFields) -> Result<Vec<Fact>, &'static str> {
    let purpose = serde_json::to_value(&fields.purpose).map_err(|_| "result_encoding_failed")?;
    let members = purpose.as_object().ok_or("result_encoding_failed")?;
    let mut lines = vec![Fact::new(
        "signing time",
        "none; the response states none, and its window is judged at the evaluation time \
         the request supplies",
    )];
    let text = |value: &Value| {
        value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned)
    };
    lines.extend(
        members
            .iter()
            .map(|(name, value)| Fact::new("signed", format!("{name}: {}", text(value)))),
    );
    lines.push(Fact::new(
        "signed",
        format!("issued_at: {}", fields.issued_at),
    ));
    lines.extend(
        fields
            .expires_at
            .map(|at| Fact::new("signed", format!("expires_at: {at}"))),
    );
    lines.push(Fact::new(
        "revocation",
        "not checked; a signed response takes no revoked-keys file",
    ));
    Ok(lines)
}

/// Evaluates the response file at `path`, or says why it cannot be evaluated.
#[implements("FR-114-AC-5")]
pub(crate) fn verify(
    path: &Path,
    trust: &SignedResponseTrust,
    basis: &mut Vec<Fact>,
) -> Result<Value, &'static str> {
    let directory = Path::new(&trust.policy_directory);
    let purpose: PurposeKind = serde_json::from_value(Value::String(trust.purpose.clone()))
        .map_err(|_| "signet_expected_context_invalid")?;
    let unix_seconds =
        i64::try_from(trust.evaluation_time).map_err(|_| "signet_expected_context_invalid")?;
    let enrollment = directory
        .is_absolute()
        .then(|| LocalPolicy::new(directory))
        .and_then(|policy| policy.receiver().ok())
        .filter(|enrollment| enrollment.principal() == trust.principal)
        .ok_or("signet_enrollment_invalid")?;
    let policy = match &trust.policy_path {
        Some(path) => read_bounded(Path::new(path), MAX_POLICY_BYTES)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<VerifierPolicy>(&bytes).ok())
            .and_then(|policy| SelectedPolicy::library(policy).ok()),
        None => SelectedPolicy::built_in().ok(),
    }
    .ok_or("signet_policy_invalid")?;
    let response = read_bounded(path, MAX_RESPONSE_BYTES)
        .map_err(|()| "signet_response_unavailable")
        .and_then(|bytes| Response::decode(&bytes).map_err(|_| "signet_response_invalid"))?;
    let verdict = reevaluate_with(
        &response,
        &enrollment,
        &policy,
        ExpectedContext {
            purpose,
            audience: &trust.audience,
            subject_digest: &trust.subject_digest,
        },
        &FixedClock(trust.evaluation_time),
        &NativeSshProvider { unix_seconds },
    )
    .map_err(|_| "signet_response_refused")?;
    if verdict.grade() == Grade::Approved {
        basis.extend(signed(response.request().statement().fields())?);
    }
    serde_json::to_value(verdict).map_err(|_| "result_encoding_failed")
}
