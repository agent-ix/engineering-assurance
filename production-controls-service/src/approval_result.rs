// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The controls service's checked consumer boundary for the FR-041 result.
//!
//! Signature decisions remain with the trusted executable. The consumer
//! checks the result's closed envelope, provenance and the consistency of the
//! approved status and trust binding before using that decision.

use engineering_assurance::{
    release_history::is_commit_hash,
    signature_grade::SignatureGrade,
    signature_verify::{TrustSourceAddress, is_ssh_sha256_fingerprint},
};
use ix_trace_rs::implements;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// The exact request fields that FR-041 echoes in the result.
pub struct ApprovalExpectation<'a> {
    /// Bare tag or fully qualified tag ref.
    pub tag: &'a str,
    /// Id of the current review.
    pub record_id: &'a str,
    /// Digest of its canonical bytes.
    pub record_digest: &'a str,
    /// Exact allowed-signers source requested.
    pub allowed_signers: &'a str,
    /// Requested gitsign identity, when supplied.
    pub gitsign: Option<&'a Value>,
    /// Requested identity registry, when supplied.
    pub identity_registry: Option<&'a str>,
}

/// An FR-041 result whose wire shape and request binding have been checked.
/// Its authenticity still depends on the operator's trusted verifier.
#[derive(Serialize)]
#[serde(transparent)]
pub struct ValidatedApproval(Value);

impl ValidatedApproval {
    /// Complete original result for retention, including trust and provenance.
    #[must_use]
    pub const fn as_value(&self) -> &Value {
        &self.0
    }
}

fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

fn present_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    String::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalWire {
    protocol: String,
    tag: String,
    record_id: String,
    record_digest: String,
    ea_version: String,
    #[serde(deserialize_with = "required_nullable")]
    ea_source_revision: Option<String>,
    generated_at: String,
    generated_at_source: String,
    #[serde(deserialize_with = "required_nullable")]
    tag_object_id: Option<String>,
    status: String,
    reason: Option<String>,
    signature: SignatureWire,
    trust: Option<TrustWire>,
    binding: Option<BindingWire>,
    approver: Option<String>,
    meaning: Option<Vec<String>>,
    signature_kind: Option<String>,
    signed_at: Option<String>,
    signed_at_source: Option<String>,
    signed_at_missing: Option<String>,
    trusted_at: Option<String>,
    trusted_at_source: Option<String>,
    trusted_at_missing: Option<String>,
    time_skew: Option<i64>,
    gesture: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingWire {
    record_id: String,
    record_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignatureWire {
    status: String,
    kind: String,
    #[serde(deserialize_with = "required_nullable")]
    verified_commit_id: Option<String>,
    signature_kind: Option<String>,
    key_fingerprint: Option<String>,
    reason: Option<String>,
    signer: Option<SignerWire>,
    certificate: Option<CertificateWire>,
    mismatch: Option<String>,
    signed_off_meaning: Option<MeaningWire>,
    identity_registry_commit: Option<String>,
    gesture: Option<Value>,
    authenticator: Option<Value>,
    grading: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerWire {
    source: String,
    mapping: String,
    principal: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CertificateWire {
    identity: String,
    oidc_issuer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeaningWire {
    presence: String,
    #[serde(default)]
    values: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustWire {
    allowed_signers: String,
    allowed_signers_sha256: String,
    enrollment_sha256: Option<String>,
    #[serde(default, deserialize_with = "present_string")]
    allowed_signers_commit: Option<String>,
    ea_version: String,
    git_version: Option<String>,
    gitsign: Option<Value>,
    identity_registry: Option<String>,
    identity_registry_commit: Option<String>,
}

fn utc(value: &str) -> Option<OffsetDateTime> {
    (value.len() == 20 && value.ends_with('Z'))
        .then(|| OffsetDateTime::parse(value, &Rfc3339).ok())
        .flatten()
}

fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn text(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}

fn grade(value: &str) -> bool {
    SignatureGrade::ALL
        .iter()
        .any(|grade| grade.as_str() == value)
}

fn approval_status(value: &str) -> bool {
    matches!(
        value,
        "approved"
            | "wrong_record"
            | "untrusted_signer"
            | "meaning_missing"
            | "signed_bad"
            | "unsigned"
            | "unverifiable"
    ) || grade(value)
}

fn signature_status(value: &str) -> bool {
    matches!(
        value,
        "signed_valid" | "signed_untrusted" | "signed_bad" | "unsigned" | "unverifiable"
    ) || grade(value)
}

fn maybe_object(value: Option<&Value>) -> bool {
    value.is_none_or(Value::is_object)
}

fn binding_name(value: &str) -> bool {
    matches!(value, "match" | "mismatch" | "missing" | "repeated")
}

fn accepted_signature(signature: &Value, role: &str, kind: &str) -> bool {
    signature.get("role").and_then(Value::as_str) == Some(role)
        && signature.get("signature_kind").and_then(Value::as_str) == Some(kind)
        && signature.get("valid").and_then(Value::as_bool) == Some(true)
        && signature
            .get("tier")
            .and_then(Value::as_str)
            .is_some_and(text)
        && (kind != "ssh"
            || (signature
                .get("key_type")
                .and_then(Value::as_str)
                .is_some_and(text)
                && signature
                    .get("key_fingerprint")
                    .and_then(Value::as_str)
                    .is_some_and(is_ssh_sha256_fingerprint)
                && signature.get("type_accepted").and_then(Value::as_bool) == Some(true)))
}

fn accepted_signature_set(grading: &Value, kind: &str) -> bool {
    let Some(signatures) = grading.get("signatures").and_then(Value::as_array) else {
        return false;
    };
    match (
        grading.get("second_signature").and_then(Value::as_str),
        signatures.as_slice(),
    ) {
        (Some("absent"), [primary]) => accepted_signature(primary, "primary", kind),
        (Some("verified"), [primary, second]) => {
            accepted_signature(primary, "primary", kind)
                && accepted_signature(second, "second", "ssh")
                && primary.get("key_fingerprint") != second.get("key_fingerprint")
        }
        _ => false,
    }
}

fn accepted_grading(grading: &Value, kind: &str) -> bool {
    grading.get("kind").and_then(Value::as_str) == Some("change_approval")
        && grading
            .get("rule")
            .and_then(Value::as_str)
            .is_some_and(text)
        && matches!(
            grading.get("policy_source").and_then(Value::as_str),
            Some("built_in" | "file")
        )
        && grading
            .get("evaluated_at")
            .and_then(Value::as_str)
            .and_then(utc)
            .is_some()
        && grading
            .get("evaluated_at_source")
            .and_then(Value::as_str)
            .is_some_and(text)
        && grading
            .get("post_quantum_deferred")
            .and_then(Value::as_bool)
            .is_some()
        && grading
            .get("tier")
            .and_then(Value::as_str)
            .is_some_and(text)
        && accepted_signature_set(grading, kind)
}

impl BindingWire {
    fn valid(&self) -> bool {
        binding_name(&self.record_id) && binding_name(&self.record_digest)
    }
    fn both_match(&self) -> bool {
        self.record_id == "match" && self.record_digest == "match"
    }
}

impl SignerWire {
    fn valid(&self) -> bool {
        matches!(self.source.as_str(), "allowed_signers" | "gitsign_registry")
            && match self.mapping.as_str() {
                "mapped" => self.principal.as_deref().is_some_and(text),
                "unmapped" => self.principal.is_none(),
                _ => false,
            }
    }
}

impl MeaningWire {
    fn valid(&self) -> bool {
        match self.presence.as_str() {
            "present" => !self.values.is_empty(),
            "missing" => self.values.is_empty(),
            _ => false,
        }
    }
}

impl SignatureWire {
    fn valid(&self) -> bool {
        self.kind == "tag"
            && signature_status(&self.status)
            && self.verified_commit_id.is_none()
            && self
                .signature_kind
                .as_deref()
                .is_none_or(|kind| matches!(kind, "ssh" | "gitsign"))
            && self.key_fingerprint.is_none()
            && self.reason.as_deref().is_none_or(text)
            && self.signer.as_ref().is_none_or(SignerWire::valid)
            && self.certificate.as_ref().is_none_or(|certificate| {
                text(&certificate.identity) && text(&certificate.oidc_issuer)
            })
            && self.mismatch.as_deref().is_none_or(|mismatch| {
                matches!(mismatch, "identity" | "issuer" | "identity_and_issuer")
            })
            && self
                .signed_off_meaning
                .as_ref()
                .is_none_or(MeaningWire::valid)
            && self
                .identity_registry_commit
                .as_deref()
                .is_none_or(is_commit_hash)
            && maybe_object(self.gesture.as_ref())
            && maybe_object(self.authenticator.as_ref())
            && maybe_object(self.grading.as_ref())
    }

    fn approves(&self, approver: &str, kind: &str, meaning: &[String], trust: &TrustWire) -> bool {
        let Some(signer) = self.signer.as_ref() else {
            return false;
        };
        let source = match kind {
            "ssh" => "allowed_signers",
            "gitsign" => "gitsign_registry",
            _ => return false,
        };
        self.status == "signed_valid"
            && self.reason.is_none()
            && self.signature_kind.as_deref() == Some(kind)
            && signer.source == source
            && signer.mapping == "mapped"
            && signer.principal.as_deref() == Some(approver)
            && self
                .signed_off_meaning
                .as_ref()
                .is_some_and(|value| value.presence == "present" && value.values == meaning)
            && self
                .grading
                .as_ref()
                .is_some_and(|value| accepted_grading(value, kind))
            && self.mismatch.is_none()
            && match kind {
                "ssh" => self.certificate.is_none(),
                "gitsign" => self
                    .certificate
                    .as_ref()
                    .zip(trust.gitsign.as_ref())
                    .is_some_and(|(certificate, requested)| {
                        requested
                            .get("certificate_identity")
                            .and_then(Value::as_str)
                            == Some(certificate.identity.as_str())
                            && requested
                                .get("certificate_oidc_issuer")
                                .and_then(Value::as_str)
                                == Some(certificate.oidc_issuer.as_str())
                            && self.identity_registry_commit.is_some()
                            && self.identity_registry_commit == trust.identity_registry_commit
                    }),
                _ => false,
            }
    }
}

impl TrustWire {
    fn allowed_signers_source_matches(&self) -> bool {
        if self.allowed_signers.starts_with('/') {
            self.allowed_signers_commit.is_none()
        } else {
            TrustSourceAddress::parse(&self.allowed_signers).is_some()
                && self
                    .allowed_signers_commit
                    .as_deref()
                    .is_some_and(is_commit_hash)
        }
    }

    fn matches(&self, expected: &ApprovalExpectation<'_>) -> bool {
        self.allowed_signers == expected.allowed_signers
            && digest(&self.allowed_signers_sha256)
            && self.ea_version == engineering_assurance::PACKAGE_VERSION
            && self.enrollment_sha256.as_deref().is_none_or(digest)
            && self.allowed_signers_source_matches()
            && self
                .identity_registry_commit
                .as_deref()
                .is_none_or(is_commit_hash)
            && self.git_version.as_deref().is_none_or(text)
            && self.gitsign.as_ref() == expected.gitsign
            && self.identity_registry.as_deref() == expected.identity_registry
    }
}

impl ApprovalWire {
    fn signing_time_valid(&self) -> bool {
        match (
            &self.signed_at,
            self.signed_at_source.as_deref(),
            self.signed_at_missing.as_deref(),
        ) {
            (Some(at), Some("tagger_date"), None) => utc(at).is_some(),
            (None, None, Some("tagger_date_unreadable")) => true,
            _ => false,
        }
    }

    fn trusted_time_valid(&self, kind: &str) -> bool {
        match (
            &self.trusted_at,
            self.trusted_at_source.as_deref(),
            self.trusted_at_missing.as_deref(),
        ) {
            (Some(at), Some("transparency_log"), None) if kind == "gitsign" => {
                let Some(trusted) = utc(at) else {
                    return false;
                };
                let skew = self
                    .signed_at
                    .as_deref()
                    .and_then(utc)
                    .map(|signed| (signed - trusted).whole_seconds())
                    .filter(|skew| *skew != 0);
                self.time_skew == skew
            }
            (None, None, Some("ssh_signature")) if kind == "ssh" => self.time_skew.is_none(),
            (None, None, Some("no_log_entry" | "log_entry_unverified")) if kind == "gitsign" => {
                self.time_skew.is_none()
            }
            _ => false,
        }
    }

    fn approved_valid(&self) -> bool {
        let (Some(approver), Some(meaning), Some(kind), Some(trust)) = (
            self.approver.as_deref(),
            self.meaning.as_deref(),
            self.signature_kind.as_deref(),
            self.trust.as_ref(),
        ) else {
            return false;
        };
        text(approver)
            && !meaning.is_empty()
            && meaning.iter().all(|value| !value.trim().is_empty())
            && self.tag_object_id.as_deref().is_some_and(is_commit_hash)
            && self.binding.as_ref().is_some_and(BindingWire::both_match)
            && self.reason.is_none()
            && self.signature.approves(approver, kind, meaning, trust)
            && self.signing_time_valid()
            && self.trusted_time_valid(kind)
            && maybe_object(self.gesture.as_ref())
    }

    fn nonapproved_valid(&self) -> bool {
        self.approver.is_none()
            && self.meaning.is_none()
            && self.signature_kind.is_none()
            && self.signed_at.is_none()
            && self.signed_at_source.is_none()
            && self.signed_at_missing.is_none()
            && self.trusted_at.is_none()
            && self.trusted_at_source.is_none()
            && self.trusted_at_missing.is_none()
            && self.time_skew.is_none()
            && self.gesture.is_none()
            && match self.status.as_str() {
                "unverifiable" => matches!(
                    self.signature.status.as_str(),
                    "unverifiable" | "signed_valid"
                ),
                "wrong_record" => {
                    self.signature.status == "signed_valid"
                        && self
                            .binding
                            .as_ref()
                            .is_some_and(|binding| !binding.both_match())
                }
                "meaning_missing" => self.signature.status == "signed_valid",
                "untrusted_signer" => matches!(
                    self.signature.status.as_str(),
                    "signed_untrusted" | "signed_valid"
                ),
                status => self.signature.status == status,
            }
            && if self.status == "unverifiable" {
                self.reason.as_deref().is_some_and(text)
            } else {
                self.reason.is_none() && self.trust.is_some()
            }
    }

    fn valid(&self, expected: &ApprovalExpectation<'_>) -> bool {
        let tag = expected
            .tag
            .strip_prefix("refs/tags/")
            .unwrap_or(expected.tag);
        self.protocol == "engineering-assurance.approval-verify-result/v1"
            && self.ea_version == engineering_assurance::PACKAGE_VERSION
            && self
                .ea_source_revision
                .as_deref()
                .is_none_or(is_commit_hash)
            && utc(&self.generated_at).is_some()
            && self.generated_at_source == "host_clock"
            && self.tag == tag
            && self.record_id == expected.record_id
            && self.record_digest == expected.record_digest
            && self.tag_object_id.as_deref().is_none_or(is_commit_hash)
            && approval_status(&self.status)
            && self.signature.valid()
            && self.binding.as_ref().is_none_or(BindingWire::valid)
            && self
                .trust
                .as_ref()
                .is_none_or(|trust| trust.matches(expected))
            && if self.status == "approved" {
                self.approved_valid()
            } else {
                self.nonapproved_valid()
            }
    }
}

/// Decode the exact JSON result and check the request binding, required producer
/// provenance and the approved status's signature, time and trust evidence.
/// Returns `None` when the result is malformed or differs from the request.
#[must_use]
#[implements("FR-106-AC-6", "FR-106-AC-8")]
pub fn validate_approval_result(
    bytes: &[u8],
    expected: &ApprovalExpectation<'_>,
) -> Option<ValidatedApproval> {
    let wire: ApprovalWire = serde_json::from_slice(bytes).ok()?;
    if !wire.valid(expected) {
        return None;
    }
    serde_json::from_slice(bytes).ok().map(ValidatedApproval)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_trace_rs::trace;
    use serde_json::json;

    const REVIEW: &str = "review-1";
    const OWNER: &str = "ix://example-org/governance/person-owner";
    const SIGNERS: &str = "/example/allowed-signers";
    const DIGEST: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn expectation(tag: &str) -> ApprovalExpectation<'_> {
        ApprovalExpectation {
            tag,
            record_id: REVIEW,
            record_digest: DIGEST,
            allowed_signers: SIGNERS,
            gitsign: None,
            identity_registry: None,
        }
    }

    fn approved() -> Value {
        json!({
            "protocol": "engineering-assurance.approval-verify-result/v1", "tag": "valid", "record_id": REVIEW, "record_digest": DIGEST,
            "ea_version": engineering_assurance::PACKAGE_VERSION, "ea_source_revision": null, "generated_at": "2026-01-01T00:00:00Z", "generated_at_source": "host_clock",
            "trust": {"allowed_signers": SIGNERS, "allowed_signers_sha256": DIGEST, "ea_version": engineering_assurance::PACKAGE_VERSION, "git_version": "git version 2.51.0"},
            "tag_object_id": "b".repeat(40), "status": "approved", "signature": {
                "status": "signed_valid", "kind": "tag", "verified_commit_id": null, "signature_kind": "ssh",
                "signer": {"source": "allowed_signers", "mapping": "mapped", "principal": OWNER},
                "signed_off_meaning": {"presence": "present", "values": ["Access review confirmed"]},
                "gesture": {"evidenced": "none"}, "grading": {
                    "kind": "change_approval", "rule": "built_in_default", "policy_source": "built_in", "evaluated_at": "2026-01-01T00:00:00Z", "evaluated_at_source": "host_clock",
                    "post_quantum_deferred": false, "tier": "classical_256", "second_signature": "absent", "signatures": [{"role": "primary", "signature_kind": "ssh", "valid": true, "key_type": "ed25519", "key_fingerprint": format!("SHA256:{}", "A".repeat(43)), "tier": "classical_256", "type_accepted": true}]
                }
            },
            "approver": OWNER, "meaning": ["Access review confirmed"], "signature_kind": "ssh", "signed_at": "2026-01-01T00:00:00Z", "signed_at_source": "tagger_date", "trusted_at_missing": "ssh_signature", "binding": {"record_id": "match", "record_digest": "match"}, "gesture": {"declared": "none"}
        })
    }

    fn accepts(value: &Value) -> bool {
        validate_approval_result(&serde_json::to_vec(value).unwrap(), &expectation("valid"))
            .is_some()
    }

    #[test]
    #[trace("FR-106-AC-6", "FR-106-AC-8")]
    fn approved_result_preserves_provenance_and_normalizes_only_the_tag_prefix() {
        let value = approved();
        let bytes = serde_json::to_vec(&value).unwrap();
        for name in ["valid", "refs/tags/valid"] {
            let retained =
                validate_approval_result(&bytes, &expectation(name)).expect("valid result");
            assert_eq!(retained.as_value(), &value);
        }
        assert!(validate_approval_result(&bytes, &expectation("refs/tags/different")).is_none());
    }

    #[test]
    #[trace("FR-106-AC-6", "FR-106-AC-8")]
    fn rejects_missing_provenance_trust_or_signature_and_malformed_statuses() {
        let base = approved();
        assert!(accepts(&base));
        for field in [
            "ea_source_revision",
            "generated_at",
            "generated_at_source",
            "trust",
            "signature",
            "binding",
            "tag_object_id",
            "signed_at_source",
            "trusted_at_missing",
        ] {
            let mut missing = base.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(!accepts(&missing), "missing {field}");
        }
        for (path, value) in [
            ("/status", json!("success")),
            ("/signature", json!({})),
            ("/signature/status", json!("signed_bad")),
            ("/signature/signer/principal", json!("someone-else")),
            ("/signature/grading/signatures", json!([null])),
            ("/signature/grading/signatures/0/valid", json!(false)),
            ("/binding/record_digest", json!("mismatch")),
            ("/trust/allowed_signers", json!("different-source")),
            ("/trust/allowed_signers_sha256", json!("sha256:wrong")),
            ("/trust/ea_version", json!("0.0.0")),
            ("/ea_version", json!("0.0.0")),
            ("/generated_at", json!("2026-02-30T00:00:00Z")),
            ("/generated_at_source", json!("attacker")),
            ("/ea_source_revision", json!("not-a-commit")),
            ("/tag_object_id", json!(null)),
            ("/signed_at_source", json!("host_clock")),
        ] {
            let mut malformed = base.clone();
            *malformed.pointer_mut(path).unwrap() = value;
            assert!(!accepts(&malformed), "malformed {path}");
        }
        let duplicate = format!("{{\"status\":\"approved\",{}", &base.to_string()[1..]);
        assert!(validate_approval_result(duplicate.as_bytes(), &expectation("valid")).is_none());
    }

    #[test]
    #[trace("FR-106-AC-6", "FR-106-AC-8")]
    fn closed_nonapproval_is_retained_but_unknown_status_is_refused() {
        let mut unsigned = approved();
        for field in [
            "approver",
            "meaning",
            "signature_kind",
            "signed_at",
            "signed_at_source",
            "trusted_at_missing",
            "binding",
            "gesture",
        ] {
            unsigned.as_object_mut().unwrap().remove(field);
        }
        unsigned["status"] = json!("unsigned");
        unsigned["signature"] =
            json!({"status": "unsigned", "kind": "tag", "verified_commit_id": null});
        assert!(accepts(&unsigned));
        unsigned["status"] = json!("unknown");
        assert!(!accepts(&unsigned));
    }

    #[test]
    #[trace("FR-106-AC-8")]
    fn committed_allowed_signers_requires_its_resolved_commit_and_file_forbids_one() {
        let mut committed = approved();
        let commit = "c".repeat(40);
        let mut expected = expectation("valid");
        expected.allowed_signers = "HEAD:trust/allowed-signers";
        committed["trust"]["allowed_signers"] = json!(expected.allowed_signers);
        committed["trust"]["allowed_signers_commit"] = json!(commit);
        assert!(
            validate_approval_result(&serde_json::to_vec(&committed).unwrap(), &expected).is_some()
        );

        committed["trust"]
            .as_object_mut()
            .unwrap()
            .remove("allowed_signers_commit");
        assert!(
            validate_approval_result(&serde_json::to_vec(&committed).unwrap(), &expected).is_none()
        );
        committed["trust"]["allowed_signers_commit"] = Value::Null;
        assert!(
            validate_approval_result(&serde_json::to_vec(&committed).unwrap(), &expected).is_none()
        );

        let mut file = approved();
        assert!(accepts(&file));
        file["trust"]["allowed_signers_commit"] = json!(commit);
        assert!(!accepts(&file));
        file["trust"]["allowed_signers_commit"] = Value::Null;
        assert!(!accepts(&file));
    }

    #[test]
    #[trace("FR-106-AC-8")]
    fn verified_second_signature_requires_distinct_valid_second_entry() {
        let mut result = approved();
        assert!(accepts(&result));
        let grading = &mut result["signature"]["grading"];
        grading["second_signature"] = json!("verified");
        assert!(!accepts(&result)); // FR-097 requires the second entry.

        result["signature"]["grading"]["signatures"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "role": "second", "signature_kind": "ssh", "valid": true,
                "key_type": "ed25519", "key_fingerprint": format!("SHA256:{}A", "B".repeat(42)),
                "tier": "classical_256", "type_accepted": true,
            }));
        assert!(accepts(&result));
        let mut invalid = result.clone();
        invalid["signature"]["grading"]["signatures"][1]["valid"] = json!(false);
        assert!(!accepts(&invalid));
        let mut same_key = result.clone();
        same_key["signature"]["grading"]["signatures"][1]["key_fingerprint"] =
            result["signature"]["grading"]["signatures"][0]["key_fingerprint"].clone();
        assert!(!accepts(&same_key));
        result["signature"]["grading"]["second_signature"] = json!("absent");
        assert!(!accepts(&result));
    }

    #[test]
    #[trace("FR-106-AC-8")]
    fn wrong_record_requires_a_present_nonmatching_binding() {
        let mut wrong = approved();
        for field in [
            "approver",
            "meaning",
            "signature_kind",
            "signed_at",
            "signed_at_source",
            "trusted_at_missing",
            "gesture",
        ] {
            wrong.as_object_mut().unwrap().remove(field);
        }
        wrong["status"] = json!("wrong_record");
        wrong["binding"]["record_digest"] = json!("mismatch");
        assert!(accepts(&wrong));
        wrong["binding"]["record_digest"] = json!("match");
        assert!(!accepts(&wrong));
        wrong.as_object_mut().unwrap().remove("binding");
        assert!(!accepts(&wrong));
    }
}
