// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Receiver-owned in-process Signet re-evaluation adapter.

use std::path::Path;

use ix_signet::{
    Error, ErrorCode, ErrorLayer,
    acceptance::{
        ExpectedContext, ReceiverClock, SelectedPolicy, SignatureInput, SignatureProvider,
        reevaluate_with,
    },
    grading::ProviderObservation,
    identity::LocalPolicy,
    keys::KeyType,
    statement::Response,
};
use ix_trace_rs::implements;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Refusal {
    Input,
    Enrollment,
    Policy,
    Response,
    Evaluation,
}

impl Refusal {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Input => "signet_offline_input_invalid",
            Self::Enrollment => "signet_offline_enrollment_invalid",
            Self::Policy => "signet_offline_policy_invalid",
            Self::Response => "signet_offline_response_invalid",
            Self::Evaluation => "signet_offline_response_refused",
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustInput {
    pub policy_directory: String,
    pub policy: Option<String>,
    pub purpose: String,
    pub audience: String,
    pub subject_digest: String,
    pub principal: String,
    pub evaluation_time: u64,
}

#[derive(Serialize)]
struct Verdict {
    grade: String,
    accepted: bool,
    window_open: bool,
    display_digest_bound: bool,
    signatures: Vec<SignatureObservation>,
}

#[derive(Serialize)]
struct SignatureObservation {
    role: String,
    status: String,
    fingerprint: Option<String>,
}

struct FixedClock(u64);
impl ReceiverClock for FixedClock {
    fn now(&self) -> ix_signet::Result<u64> {
        Ok(self.0)
    }
}

struct NativeSshProvider;
impl SignatureProvider for NativeSshProvider {
    #[implements("FR-102-AC-6")]
    fn supports(&self, key_type: KeyType) -> ix_signet::Result<()> {
        if key_type == KeyType::Ed25519 {
            Ok(())
        } else {
            Err(Error::new(
                ErrorCode::Unavailable,
                ErrorLayer::Tool,
                "offline native verifier does not support this SSH key type",
            ))
        }
    }

    #[implements("FR-102-AC-6")]
    fn observe(&self, input: SignatureInput<'_>) -> ix_signet::Result<ProviderObservation> {
        self.supports(input.key_type)?;
        let signature = ssh_key::SshSig::from_pem(input.signature).map_err(|_| {
            Error::new(
                ErrorCode::Invalid,
                ErrorLayer::Request,
                "OpenSSH signature envelope is invalid",
            )
        })?;
        let key = ssh_key::PublicKey::from(signature.public_key().clone());
        let signature_valid = signature.namespace() == input.namespace
            && key
                .verify(input.namespace, input.payload, &signature)
                .is_ok();
        let fingerprint = key.fingerprint(ssh_key::HashAlg::Sha256).to_string();
        let public_line = key.to_openssh().map_err(|_| {
            Error::new(
                ErrorCode::Invalid,
                ErrorLayer::Identity,
                "OpenSSH public key cannot be rendered",
            )
        })?;
        let key_fields: Vec<&str> = public_line.split_ascii_whitespace().take(2).collect();
        let allowed_signers = std::str::from_utf8(input.allowed_signers).map_err(|_| {
            Error::new(
                ErrorCode::Invalid,
                ErrorLayer::Identity,
                "allowed-signers snapshot is not UTF-8",
            )
        })?;
        let principal_trusted = signature_valid
            && fingerprint == input.fingerprint
            && allowed_signers.lines().any(|line| {
                let fields: Vec<&str> = line.split_ascii_whitespace().collect();
                fields.first() == Some(&input.principal)
                    && fields.len() >= 4
                    && fields[fields.len() - 2..] == key_fields
            });
        Ok(ProviderObservation {
            signature_valid,
            principal_trusted,
            observed_key_type: Some(KeyType::Ed25519),
            fingerprint: Some(fingerprint),
            flags: ix_signet::openssh::Flags { raw: Some(0) },
        })
    }
}

#[implements("FR-102-AC-6")]
pub(crate) fn verify_path(path: &str, trust: TrustInput) -> Result<serde_json::Value, Refusal> {
    let policy_directory = Path::new(&trust.policy_directory);
    if !policy_directory.is_absolute()
        || trust.purpose.is_empty()
        || trust.audience.is_empty()
        || trust.subject_digest.is_empty()
        || trust.principal.is_empty()
        || trust
            .policy
            .as_ref()
            .is_some_and(|path| !Path::new(path).is_absolute())
        || !Path::new(path).is_absolute()
    {
        return Err(Refusal::Enrollment);
    }
    let expected_purpose: ix_signet::grading::PurposeKind =
        serde_json::from_value(serde_json::Value::String(trust.purpose.clone()))
            .map_err(|_| Refusal::Input)?;
    let enrollment = LocalPolicy::new(policy_directory)
        .receiver()
        .map_err(|_| Refusal::Enrollment)?;
    if enrollment.principal() != trust.principal {
        return Err(Refusal::Enrollment);
    }
    let policy = match trust.policy {
        Some(path) => {
            let bytes = read_local(&path, 65_536).map_err(|_| Refusal::Policy)?;
            let policy: ix_signet::grading::VerifierPolicy =
                serde_json::from_slice(&bytes).map_err(|_| Refusal::Policy)?;
            SelectedPolicy::library(policy).map_err(|_| Refusal::Policy)?
        }
        None => SelectedPolicy::built_in().map_err(|_| Refusal::Policy)?,
    };
    let bytes = read_local(path, 32 * 1024 * 1024).map_err(|_| Refusal::Response)?;
    let response = Response::decode(&bytes).map_err(|_| Refusal::Response)?;
    let fields = response.request().statement().fields();
    if fields.purpose.kind() != expected_purpose
        || fields.audience != trust.audience
        || fields.subject_digest != trust.subject_digest
        || fields.principal != trust.principal
    {
        return Err(Refusal::Input);
    }
    let expected = ExpectedContext {
        purpose: expected_purpose,
        audience: &trust.audience,
        subject_digest: &trust.subject_digest,
    };
    let verdict = reevaluate_with(
        &response,
        &enrollment,
        &policy,
        expected,
        &FixedClock(trust.evaluation_time),
        &NativeSshProvider,
    )
    .map_err(|_| Refusal::Evaluation)?;
    let output = Verdict {
        grade: serde_json::to_value(verdict.grade())
            .map_err(|_| Refusal::Evaluation)?
            .as_str()
            .ok_or(Refusal::Evaluation)?
            .to_owned(),
        accepted: verdict.accepted(),
        window_open: verdict.window_open(),
        display_digest_bound: verdict.display_digest_bound(),
        signatures: verdict
            .signatures()
            .iter()
            .map(|signature| {
                let role = serde_json::to_value(signature.role)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .ok_or(Refusal::Evaluation)?;
                Ok(SignatureObservation {
                    role,
                    status: if !signature.present {
                        "missing".into()
                    } else if !signature.signature_valid {
                        "invalid_signature".into()
                    } else if !signature.principal_trusted {
                        "untrusted".into()
                    } else {
                        "observed".into()
                    },
                    fingerprint: signature.fingerprint.clone(),
                })
            })
            .collect::<Result<Vec<_>, Refusal>>()?,
    };
    serde_json::to_value(output).map_err(|_| Refusal::Evaluation)
}

fn read_local(path: &str, limit: u64) -> Result<Vec<u8>, ()> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|_| ())?;
    if !file.metadata().map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if u64::try_from(bytes.len()).map_err(|_| ())? > limit {
        return Err(());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{NativeSshProvider, Refusal, TrustInput, verify_path};
    use ed25519_dalek::{Signer, SigningKey};
    use ix_signet::{
        acceptance::{SignatureInput, SignatureProvider},
        keys::{KeyRole, KeyType},
    };
    use ix_trace_rs::trace;

    fn trust() -> TrustInput {
        TrustInput {
            policy_directory: "/absent/receiver-policy".into(),
            policy: None,
            purpose: "ea_approval".into(),
            audience: "ea".into(),
            subject_digest: "sha256:expected".into(),
            principal: "reviewer@example.invalid".into(),
            evaluation_time: 1_800_000_000,
        }
    }

    #[test]
    #[trace("FR-102-AC-6")]
    fn tc_offline_signet_requires_receiver_policy_before_response_processing() {
        assert_eq!(
            verify_path("/absent/response", trust()),
            Err(Refusal::Enrollment)
        );
    }

    #[test]
    #[trace("FR-102-AC-6")]
    fn tc_offline_signet_provider_refuses_unsupported_key_type_in_process() {
        let refusal = NativeSshProvider
            .supports(KeyType::Rsa)
            .expect_err("RSA is outside the portable provider's proven set");
        assert_eq!(refusal.code, ix_signet::ErrorCode::Unavailable);
    }

    #[test]
    #[trace("FR-102-AC-6")]
    fn tc_offline_signet_provider_verifies_exact_ed25519_payload_and_receiver_key() {
        let signer = SigningKey::from_bytes(&[7; 32]);
        let public_bytes = signer.verifying_key().to_bytes();
        let public_key =
            ssh_key::public::KeyData::Ed25519(ssh_key::public::Ed25519PublicKey(public_bytes));
        let public = ssh_key::PublicKey::from(public_key.clone());
        let namespace = "signet.ea-approval.v2";
        let payload = b"exact request bytes";
        let signed_data =
            ssh_key::SshSig::signed_data(namespace, ssh_key::HashAlg::Sha512, payload)
                .expect("OpenSSH signed-data encoding");
        let signed = signer.sign(&signed_data);
        let signature =
            ssh_key::Signature::new(ssh_key::Algorithm::Ed25519, signed.to_bytes().to_vec())
                .expect("OpenSSH signature encoding");
        let text = ssh_key::SshSig::new(public_key, namespace, ssh_key::HashAlg::Sha512, signature)
            .expect("SSHSIG value")
            .to_pem(ssh_key::LineEnding::LF)
            .expect("SSHSIG PEM");
        let principal = "receiver@example.invalid";
        let public_line = public.to_openssh().expect("OpenSSH public key");
        let allowed = format!("{principal} namespaces=\"{namespace}\" {public_line}\n");
        let fingerprint = public.fingerprint(ssh_key::HashAlg::Sha256).to_string();
        let observation = NativeSshProvider
            .observe(SignatureInput {
                payload,
                signature: text.as_bytes(),
                namespace,
                principal,
                role: KeyRole::Primary,
                key_type: KeyType::Ed25519,
                fingerprint: &fingerprint,
                allowed_signers: allowed.as_bytes(),
            })
            .expect("native signature provider");
        assert!(observation.signature_valid);
        assert!(observation.principal_trusted);
        assert_eq!(
            observation.fingerprint.as_deref(),
            Some(fingerprint.as_str())
        );
        assert_eq!(observation.flags.raw, Some(0));
    }
}
