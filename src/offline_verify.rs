// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Ordered, domain-preserving request contract for portable evidence checks.
//!
//! Host access and route adapters live in the binary. This module owns only
//! the closed input shape and stable per-check result envelope.

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

/// Request envelope protocol identifier.
pub const REQUEST_PROTOCOL: &str = "portable-evidence-check/v1";
/// Result envelope protocol identifier.
pub const RESULT_PROTOCOL: &str = "portable-evidence-result/v1";
/// Maximum number of ordered checks in one request.
pub const MAX_CHECKS: usize = 32;
const GENERATED_SCHEMAS: [&str; 26] = [
    include_str!("../engineering_assurance/schemas/offline-evidence/ApprovalProofInput.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/BundleTrust.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/CheckId.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/ExpectedSubject.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/FixedSubject.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/DomainOutcome.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/EvidenceCheck.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/EvidenceCheckResult.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/EvidenceRequest.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/EvidenceResult.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/NonBlankText.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/RefusedOutcome.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/ReceiptInput.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/ReceiptSubjectInput.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/RouteKind.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/SignatureTrust.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/SignerSetTrust.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/TargetKind.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/SubjectKind.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/StatementSubject.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/SourceWorkflowInput.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/TransparencyMode.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/VerificationInput.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/VerificationSigner.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/VerificationStatement.json"),
    include_str!("../engineering_assurance/schemas/offline-evidence/WorkflowPolicyInput.json"),
];

fn generated_validator(schema_name: &str) -> Result<jsonschema::Validator, RequestError> {
    let mut registry = jsonschema::Registry::new();
    for text in GENERATED_SCHEMAS {
        let schema: serde_json::Value =
            serde_json::from_str(text).map_err(|_| RequestError::Protocol)?;
        let id = schema
            .get("$id")
            .and_then(serde_json::Value::as_str)
            .ok_or(RequestError::Protocol)?
            .to_owned();
        registry = registry
            .add(id, jsonschema::Resource::from_contents(schema))
            .map_err(|_| RequestError::Protocol)?;
    }
    let registry = registry.prepare().map_err(|_| RequestError::Protocol)?;
    let root = GENERATED_SCHEMAS
        .iter()
        .find(|text| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|schema| {
                    schema
                        .get("$id")
                        .and_then(serde_json::Value::as_str)
                        .map(|id| id.ends_with(&format!("/{schema_name}.json")))
                })
                .unwrap_or(false)
        })
        .ok_or(RequestError::Protocol)?;
    let root: serde_json::Value = serde_json::from_str(root).map_err(|_| RequestError::Protocol)?;
    jsonschema::options()
        .with_registry(&registry)
        .build(&root)
        .map_err(|_| RequestError::Protocol)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Closed request envelope decoded from the TypeSpec-generated schema.
pub struct Request {
    /// Required request protocol identifier.
    pub protocol: String,
    /// Receiver-selected ordered evidence checks.
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// One locally supplied artifact and its receiver-selected trust input.
pub struct Check {
    /// Unique identifier echoed in the result slot.
    pub id: String,
    /// Evidence route selected by the receiver.
    pub route: Route,
    /// Absolute local artifact path.
    pub artifact: String,
    /// Route-specific trust input validated by the generated schema.
    pub trust: serde_json::Value,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// Supported offline evidence routes.
pub enum Route {
    /// Locally stored approval tag.
    #[serde(rename = "approval-tag")]
    ApprovalTag,
    /// Signet Response v2.
    #[serde(rename = "signed-response")]
    SignetResponse,
    /// Receipt note and its local proof inputs.
    Receipt,
    /// Signed release-attestation set.
    #[serde(rename = "release-attestation")]
    AttestationSet,
    /// Sealed assurance package.
    #[serde(rename = "signed-package")]
    SealedPackage,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Ordered result envelope preserving one slot for every admitted check.
pub struct ResultDocument {
    /// Result protocol identifier.
    pub protocol: &'static str,
    /// Per-check outcomes in request order.
    pub checks: Vec<CheckResult>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// One route result associated with its request identifier and route.
pub struct CheckResult {
    /// Request check identifier.
    pub id: String,
    /// Evaluated route.
    pub route: Route,
    /// Domain result or route-local refusal.
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// Outcome for a single admitted evidence check.
pub enum Outcome {
    /// Existing typed domain result represented as JSON.
    Domain {
        /// Serialized domain result.
        result: serde_json::Value,
    },
    /// Stable route-local refusal code.
    Refused {
        /// Machine-readable refusal code.
        code: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Failure to admit or encode an offline request/result envelope.
pub enum RequestError {
    /// JSON or generated schema is invalid.
    Protocol,
    /// Check list is empty or exceeds the per-request limit.
    CheckCount,
    /// Check id is malformed or duplicated.
    CheckId,
}

impl Request {
    /// Decode and validate a bounded request against its generated schema.
    ///
    /// # Errors
    ///
    /// Returns an error when the JSON, schema, protocol, count or ids are invalid.
    #[implements("FR-102-AC-1")]
    pub fn decode(bytes: &[u8]) -> Result<Self, RequestError> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| RequestError::Protocol)?;
        let count = value
            .get("checks")
            .and_then(serde_json::Value::as_array)
            .map(Vec::len)
            .ok_or(RequestError::Protocol)?;
        if !(1..=MAX_CHECKS).contains(&count) {
            return Err(RequestError::CheckCount);
        }
        let validator = generated_validator("EvidenceRequest")?;
        if !validator.is_valid(&value) {
            return Err(RequestError::Protocol);
        }
        let request: Self = serde_json::from_value(value).map_err(|_| RequestError::Protocol)?;
        if request.protocol != REQUEST_PROTOCOL {
            return Err(RequestError::Protocol);
        }
        if !(1..=MAX_CHECKS).contains(&request.checks.len()) {
            return Err(RequestError::CheckCount);
        }
        for (index, check) in request.checks.iter().enumerate() {
            if check.id.is_empty()
                || check.id.len() > 128
                || !check
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
                || request.checks[..index]
                    .iter()
                    .any(|previous| previous.id == check.id)
            {
                return Err(RequestError::CheckId);
            }
            if check.artifact.is_empty()
                || check.artifact.len() > 4096
                || check.artifact.contains('\0')
                || check.artifact.contains("://")
                || !check.trust.is_object()
            {
                return Err(RequestError::Protocol);
            }
        }
        Ok(request)
    }
}

impl ResultDocument {
    /// Construct a result envelope from ordered check results.
    #[must_use]
    pub fn new(checks: Vec<CheckResult>) -> Self {
        Self {
            protocol: RESULT_PROTOCOL,
            checks,
        }
    }

    /// Render a plain-text account of each domain status or refusal.
    #[must_use]
    #[implements("FR-102-AC-3", "FR-102-AC-11")]
    pub fn plain_report(&self) -> String {
        let mut report = String::from("Offline verification\n");
        for check in &self.checks {
            let route = serde_json::to_value(check.route)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_else(|| "unknown".into());
            match &check.outcome {
                Outcome::Refused { code } => {
                    report.push_str(&format!("{} [{}] refused: {}\n", check.id, route, code));
                }
                Outcome::Domain { result } => {
                    let status = result
                        .get("status")
                        .or_else(|| result.get("grade"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("domain_result");
                    report.push_str(&format!("{} [{}] {}\n", check.id, route, status));
                    if let Some(reasons) =
                        result.get("reasons").and_then(serde_json::Value::as_array)
                    {
                        for reason in reasons.iter().filter_map(serde_json::Value::as_str) {
                            report.push_str(&format!("  reason: {reason}\n"));
                        }
                    }
                    if let Some(reason) = result.get("reason").and_then(serde_json::Value::as_str) {
                        report.push_str(&format!("  reason: {reason}\n"));
                    }
                }
            }
        }
        report
    }

    /// Encode the result after validating it against the generated schema.
    ///
    /// # Errors
    ///
    /// Returns an error if serialization or generated-schema validation fails.
    #[implements("FR-102-AC-3")]
    pub fn encode(&self) -> Result<Vec<u8>, RequestError> {
        let value = serde_json::to_value(self).map_err(|_| RequestError::Protocol)?;
        let validator = generated_validator("EvidenceResult")?;
        if !validator.is_valid(&value) {
            return Err(RequestError::Protocol);
        }
        serde_json::to_vec(&value).map_err(|_| RequestError::Protocol)
    }
}
