// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Request, result and report of the `offline-verify` command (FR-114).
//!
//! The wire shapes are generated from `typespec/offline-evidence.tsp`. This
//! module owns the closed request, the ordered result, the exit status and the
//! plain report; the binary reads the evidence.

use std::fmt::Write as _;
use std::path::Path;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::assurance_package::request::{SignerPolicy, VerifyPayload};
use crate::attestation_signing::SourceWorkflowPolicy;

/// Request envelope protocol identifier.
pub const REQUEST_PROTOCOL: &str = "portable-evidence-check/v1";
/// Result envelope protocol identifier.
pub const RESULT_PROTOCOL: &str = "portable-evidence-result/v1";

/// Label of an allowed-signers file in [`Check::files`].
pub const ALLOWED_SIGNERS: &str = "allowed signers";

macro_rules! schemas {
    ($($name:literal),+ $(,)?) => {
        [$((
            $name,
            include_str!(concat!(
                "../engineering_assurance/schemas/offline-evidence/",
                $name,
                ".json"
            )),
        )),+]
    };
}

/// The generated schemas, by name.
const SCHEMAS: [(&str, &str); 32] = schemas![
    "ApprovalTagCheck",
    "ApprovalTagTrust",
    "CheckId",
    "DomainOutcome",
    "EvidenceCheck",
    "EvidenceCheckResult",
    "EvidenceRequest",
    "EvidenceResult",
    "FixedSubjectKind",
    "GitsignInput",
    "NonBlankText",
    "PackageFixedStatementSubject",
    "PackageFixedSubject",
    "PackageSoftwareStatementSubject",
    "PackageSoftwareSubject",
    "PackageStatement",
    "ReceiptCheck",
    "ReceiptTrust",
    "RefusedOutcome",
    "ReleaseArtifactInput",
    "ReleaseAttestationCheck",
    "ReleaseAttestationTrust",
    "ReleaseStatementsInput",
    "RouteKind",
    "SignedPackageCheck",
    "SignedPackageTrust",
    "SignedResponseCheck",
    "SignedResponseTrust",
    "SignerIdentityInput",
    "SourceWorkflowInput",
    "StatementFilesInput",
    "TransparencyMode",
];

/// Whether `value` satisfies the generated schema `name`.
fn satisfies(name: &str, value: &Value) -> bool {
    let validator = || {
        let mut registry = jsonschema::Registry::new();
        let mut root = None;
        for (schema_name, text) in SCHEMAS {
            let schema: Value = serde_json::from_str(text).ok()?;
            let id = schema.get("$id")?.as_str()?.to_owned();
            if schema_name == name {
                root = Some(schema.clone());
            }
            registry = registry
                .add(id, jsonschema::Resource::from_contents(schema))
                .ok()?;
        }
        let registry = registry.prepare().ok()?;
        jsonschema::options()
            .with_registry(&registry)
            .build(&root?)
            .ok()
    };
    validator().is_some_and(|validator| validator.is_valid(value))
}

/// A decoded request.
#[derive(Clone, Debug, Deserialize)]
pub struct Request {
    /// Checks in the order the receiver asked for them.
    pub checks: Vec<Check>,
}

/// One piece of evidence and the trust inputs to check it with.
#[derive(Clone, Debug, Deserialize)]
pub struct Check {
    /// Identifier of the result slot.
    pub id: String,
    /// Absolute local path of the evidence.
    pub artifact: String,
    /// The route and its trust inputs.
    #[serde(flatten)]
    pub input: RouteInput,
}

/// A route with the trust inputs the receiver supplies for it.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "route", content = "trust", rename_all = "kebab-case")]
pub enum RouteInput {
    /// An approval tag of a local Git repository.
    ApprovalTag(ApprovalTagTrust),
    /// A Signet response file.
    SignedResponse(SignedResponseTrust),
    /// The receipt note of a commit in a local Git repository.
    Receipt(Box<ReceiptTrust>),
    /// The signed statements of a release in a local Git repository.
    ReleaseAttestation(Box<ReleaseAttestationTrust>),
    /// A sealed assurance package directory.
    SignedPackage(Box<VerifyPayload>),
}

impl RouteInput {
    /// The route these inputs belong to.
    #[must_use]
    pub const fn route(&self) -> Route {
        match self {
            Self::ApprovalTag(_) => Route::ApprovalTag,
            Self::SignedResponse(_) => Route::SignedResponse,
            Self::Receipt(_) => Route::Receipt,
            Self::ReleaseAttestation(_) => Route::ReleaseAttestation,
            Self::SignedPackage(_) => Route::SignedPackage,
        }
    }
}

/// Trust inputs for one approval tag.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalTagTrust {
    /// Tag name without `refs/tags/`.
    pub tag: String,
    /// Record the tag must approve.
    pub record_id: String,
    /// Digest of that record, as the tag states it.
    pub record_digest: String,
    /// Allowed-signers file.
    pub allowed_signers_path: String,
    /// Inputs for a tag signed with gitsign.
    pub gitsign: Option<GitsignInput>,
}

/// Trust inputs for a gitsign signature.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitsignInput {
    /// Certificate identity the signature must carry.
    pub certificate_identity: String,
    /// OIDC issuer the certificate must name.
    pub certificate_oidc_issuer: String,
    /// Identity registry file that names the person behind the identity.
    pub identity_registry_path: String,
    /// Sigstore trusted root file.
    pub trusted_root_path: String,
}

/// Trust inputs for one Signet response.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedResponseTrust {
    /// Signet verifier policy directory.
    pub policy_directory: String,
    /// Verifier policy file; the built-in policy when absent.
    pub policy_path: Option<String>,
    /// Purpose the response must be for.
    pub purpose: String,
    /// Audience the response must be for.
    pub audience: String,
    /// Subject digest the response must sign.
    pub subject_digest: String,
    /// Principal that must have signed.
    pub principal: String,
    /// Unix time the request window is evaluated at.
    pub evaluation_time: u64,
}

/// A signed statement and its Sigstore bundle.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatementFiles {
    /// Statement file.
    pub payload_path: String,
    /// Sigstore bundle file.
    pub bundle_path: String,
}

/// The workflow run a signing certificate must claim.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceWorkflowInput {
    /// Source repository as `owner/name`.
    pub repository: String,
    /// Caller workflow file.
    pub workflow_path: String,
    /// Trigger event.
    pub event: String,
    /// Exact source ref.
    pub source_ref: Option<String>,
    /// Source ref prefix.
    pub source_ref_prefix: Option<String>,
}

impl From<&SourceWorkflowInput> for SourceWorkflowPolicy {
    fn from(input: &SourceWorkflowInput) -> Self {
        Self {
            repository: input.repository.clone(),
            workflow_path: input.workflow_path.clone(),
            event: input.event.clone(),
            source_ref: input.source_ref.clone(),
            source_ref_prefix: input.source_ref_prefix.clone(),
        }
    }
}

/// Trust inputs for one receipt.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiptTrust {
    /// Repository as `owner/name`.
    pub repository: String,
    /// Commit the receipt must describe.
    pub commit: String,
    /// Merged pull request as `owner/name#number`.
    pub merged_pull_request: String,
    /// Sigstore trusted root file.
    pub trusted_root_path: String,
    /// Identity that signs receipts.
    pub receipt_signer: SignerPolicy,
    /// Workflow run that must have produced the receipt.
    pub receipt_source: SourceWorkflowInput,
    /// Identity that signs approval statements.
    pub approval_signer: SignerPolicy,
    /// Approval role policy file.
    pub role_policy_path: String,
    /// The approval statements the receipt refers to.
    pub approval_statements: Vec<StatementFiles>,
}

/// One released artifact.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseArtifact {
    /// Name the statements give the artifact.
    pub name: String,
    /// Artifact file.
    pub path: String,
}

/// The four signed statements of a release.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseStatements {
    /// Build provenance.
    pub provenance: StatementFiles,
    /// Software bill of materials.
    pub sbom: StatementFiles,
    /// Test result.
    pub test_result: StatementFiles,
    /// Verification summary.
    pub summary: StatementFiles,
}

/// Trust inputs for one release attestation set.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseAttestationTrust {
    /// Repository as `owner/name`.
    pub repository: String,
    /// Protected branch whose policy the release was made under.
    pub base_branch: String,
    /// Release tag name without `refs/tags/`.
    pub tag: String,
    /// Repository path of the release record.
    pub record_path: String,
    /// Allowed-signers file for the release tag.
    pub allowed_signers_path: String,
    /// Inputs for a release tag signed with gitsign.
    pub gitsign: Option<GitsignInput>,
    /// Sigstore trusted root file.
    pub trusted_root_path: String,
    /// Identity that signs the statements.
    pub signer: SignerPolicy,
    /// Workflow run that must have produced the statements.
    pub source: SourceWorkflowInput,
    /// Record sink configuration of the repository.
    pub sink_config_path: String,
    /// The released artifacts.
    pub artifacts: Vec<ReleaseArtifact>,
    /// The signed statements.
    pub statements: ReleaseStatements,
    /// Receipt of the release commit, when approvals are retained.
    pub receipt: Option<ReceiptTrust>,
}

/// Supported evidence routes.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Route {
    /// Approval tag.
    ApprovalTag,
    /// Signet response.
    SignedResponse,
    /// Receipt note.
    Receipt,
    /// Release attestation set.
    ReleaseAttestation,
    /// Sealed assurance package.
    SignedPackage,
}

impl Route {
    /// The route as the request and the report write it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApprovalTag => "approval-tag",
            Self::SignedResponse => "signed-response",
            Self::Receipt => "receipt",
            Self::ReleaseAttestation => "release-attestation",
            Self::SignedPackage => "signed-package",
        }
    }

    /// The member of the domain result that holds its status, and the one
    /// positive value of that member.
    const fn status(self) -> (&'static str, &'static str) {
        match self {
            Self::ApprovalTag => ("status", "approved"),
            Self::SignedResponse => ("grade", "approved"),
            Self::Receipt | Self::ReleaseAttestation => ("status", "verified"),
            Self::SignedPackage => ("current", "satisfied"),
        }
    }
}

/// One thing a check was given or read, as the report states it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fact {
    label: &'static str,
    value: String,
}

impl Fact {
    /// States `value` under a label of the report.
    #[must_use]
    pub fn new(label: &'static str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
        }
    }
}

impl Check {
    /// What the receiver asked for: the artifact and the expected values of the
    /// route.
    #[must_use]
    #[implements("FR-114-AC-16")]
    pub fn facts(&self) -> Vec<Fact> {
        let expected: Vec<(&'static str, String)> = match &self.input {
            RouteInput::ApprovalTag(trust) => vec![
                ("tag", trust.tag.clone()),
                ("record id", trust.record_id.clone()),
                ("record digest", trust.record_digest.clone()),
            ],
            RouteInput::SignedResponse(trust) => vec![
                ("purpose", trust.purpose.clone()),
                ("audience", trust.audience.clone()),
                ("subject digest", trust.subject_digest.clone()),
                ("principal", trust.principal.clone()),
                ("evaluation time", trust.evaluation_time.to_string()),
            ],
            RouteInput::Receipt(trust) => vec![
                ("repository", trust.repository.clone()),
                ("commit", trust.commit.clone()),
                ("merged pull request", trust.merged_pull_request.clone()),
            ],
            RouteInput::ReleaseAttestation(trust) => vec![
                ("repository", trust.repository.clone()),
                ("tag", trust.tag.clone()),
                ("record path", trust.record_path.clone()),
            ],
            RouteInput::SignedPackage(trust) => vec![
                ("package id", trust.expected_package_id.clone()),
                ("manifest sha256", trust.expected_manifest_sha256.clone()),
                (
                    "evidence set sha256",
                    trust.expected_evidence_set_sha256.clone(),
                ),
            ],
        };
        std::iter::once(("artifact", self.artifact.clone()))
            .chain(expected)
            .map(|(label, value)| Fact::new(label, value))
            .collect()
    }

    /// The label and path of every file the `trust` inputs name.
    #[must_use]
    #[implements("FR-114-AC-16")]
    pub fn files(&self) -> Vec<(&'static str, String)> {
        let mut files = Vec::new();
        match &self.input {
            RouteInput::ApprovalTag(trust) => {
                files.push((ALLOWED_SIGNERS, trust.allowed_signers_path.clone()));
                gitsign_files(trust.gitsign.as_ref(), &mut files);
            }
            RouteInput::SignedResponse(trust) => {
                let directory = Path::new(&trust.policy_directory);
                for (label, name) in [
                    ("policy allowed signers", "allowed-signers"),
                    ("policy signer record", "trusted-signer.json"),
                ] {
                    files.push((label, directory.join(name).to_string_lossy().into_owned()));
                }
                files.extend(trust.policy_path.clone().map(|path| ("policy", path)));
            }
            RouteInput::Receipt(trust) => receipt_files(trust, &mut files),
            RouteInput::ReleaseAttestation(trust) => {
                files.push((ALLOWED_SIGNERS, trust.allowed_signers_path.clone()));
                gitsign_files(trust.gitsign.as_ref(), &mut files);
                files.push(("trusted root", trust.trusted_root_path.clone()));
                files.push(("sink configuration", trust.sink_config_path.clone()));
                for artifact in &trust.artifacts {
                    files.push(("released artifact", artifact.path.clone()));
                }
                for (labels, statement) in [
                    (
                        ["provenance", "provenance bundle"],
                        &trust.statements.provenance,
                    ),
                    (["sbom", "sbom bundle"], &trust.statements.sbom),
                    (
                        ["test result", "test result bundle"],
                        &trust.statements.test_result,
                    ),
                    (["summary", "summary bundle"], &trust.statements.summary),
                ] {
                    statement_files(labels, statement, &mut files);
                }
                if let Some(receipt) = &trust.receipt {
                    receipt_files(receipt, &mut files);
                }
            }
            RouteInput::SignedPackage(trust) => files.push((
                "trusted root",
                trust.trusted_root_path.to_string_lossy().into_owned(),
            )),
        }
        files
    }
}

type Files = Vec<(&'static str, String)>;

fn statement_files(
    [payload, bundle]: [&'static str; 2],
    statement: &StatementFiles,
    files: &mut Files,
) {
    files.push((payload, statement.payload_path.clone()));
    files.push((bundle, statement.bundle_path.clone()));
}

fn gitsign_files(gitsign: Option<&GitsignInput>, files: &mut Files) {
    if let Some(input) = gitsign {
        files.push(("identity registry", input.identity_registry_path.clone()));
        files.push(("gitsign trusted root", input.trusted_root_path.clone()));
    }
}

fn receipt_files(trust: &ReceiptTrust, files: &mut Files) {
    files.push(("receipt trusted root", trust.trusted_root_path.clone()));
    files.push(("role policy", trust.role_policy_path.clone()));
    for statement in &trust.approval_statements {
        statement_files(
            ["approval statement", "approval statement bundle"],
            statement,
            files,
        );
    }
}

/// The ordered results of one request.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ResultDocument {
    /// Result protocol identifier.
    pub protocol: &'static str,
    /// One result per check, in request order.
    pub checks: Vec<CheckResult>,
    /// UTC time of the checks, for the report.
    #[serde(skip)]
    checked_at: String,
}

/// The result of one check.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckResult {
    /// Identifier from the request.
    pub id: String,
    /// Route that was checked.
    pub route: Route,
    /// What the route reported.
    pub outcome: Outcome,
    /// What was checked, for the report.
    #[serde(skip)]
    pub facts: Vec<Fact>,
}

/// What a route reported.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// The domain result of the route.
    Domain {
        /// The result exactly as the domain states it.
        result: Value,
    },
    /// The route could not reach a domain result.
    Refused {
        /// Why, as a stable code.
        code: &'static str,
    },
}

/// The request or the result does not satisfy the contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ContractError {
    /// The request is not a valid request document.
    #[error("offline-verify request does not satisfy its schema")]
    Request,
    /// Two checks have the same id.
    #[error("offline-verify request repeats a check id")]
    DuplicateId,
    /// The result cannot be encoded.
    #[error("offline-verify result cannot be encoded")]
    Result,
}

impl Request {
    /// Decodes a request that satisfies the generated schema and names every
    /// check once.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when the request is refused.
    #[implements("FR-114-AC-1")]
    pub fn decode(bytes: &[u8]) -> Result<Self, ContractError> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| ContractError::Request)?;
        if !satisfies("EvidenceRequest", &value) {
            return Err(ContractError::Request);
        }
        let request: Self = serde_json::from_value(value).map_err(|_| ContractError::Request)?;
        let mut ids = std::collections::BTreeSet::new();
        if request.checks.iter().all(|check| ids.insert(&check.id)) {
            Ok(request)
        } else {
            Err(ContractError::DuplicateId)
        }
    }
}

impl CheckResult {
    /// Whether the check completed with the positive status of its route.
    #[implements("FR-114-AC-10")]
    fn is_positive(&self) -> bool {
        let Outcome::Domain { result } = &self.outcome else {
            return false;
        };
        let (member, positive) = self.route.status();
        text(result, member) == Some(positive)
            && (self.route != Route::SignedResponse
                || result.get("window_open") == Some(&Value::Bool(true)))
    }

    /// The report lines of this check. Every value goes through [`one_line`].
    #[implements("FR-114-AC-16")]
    fn write_report(&self, report: &mut String) -> std::fmt::Result {
        write!(report, "{} [{}] ", one_line(&self.id), self.route.as_str())?;
        match &self.outcome {
            Outcome::Refused { code } => writeln!(report, "refused: {code}")?,
            Outcome::Domain { result } => self.write_domain(result, report)?,
        }
        for Fact { label, value } in &self.facts {
            writeln!(report, "  {label}: {}", one_line(value))?;
        }
        Ok(())
    }

    fn write_domain(&self, result: &Value, report: &mut String) -> std::fmt::Result {
        let (member, _) = self.route.status();
        let status = text(result, member).unwrap_or("no status");
        writeln!(report, "{}", one_line(status))?;
        let reasons = result.get("reasons").and_then(Value::as_array);
        for reason in text(result, "reason")
            .into_iter()
            .chain(reasons.into_iter().flatten().filter_map(Value::as_str))
        {
            writeln!(report, "  reason: {}", one_line(reason))?;
        }
        if result.get("window_open") == Some(&Value::Bool(false)) {
            writeln!(report, "  reason: request window closed")?;
        }
        let checks = result.get("checks").and_then(Value::as_array);
        for check in checks.into_iter().flatten() {
            if let (Some(id), Some(state)) = (text(check, "checkId"), text(check, "state"))
                && state != "satisfied"
            {
                let code = text(check, "code").unwrap_or("no code");
                let [id, state, code] = [id, state, code].map(one_line);
                writeln!(report, "  {id}: {state} ({code})")?;
            }
        }
        Ok(())
    }
}

/// A value on one line of the report: a control character, a line or paragraph
/// separator, a mark that changes the text direction and a backslash are
/// written as escapes.
#[implements("FR-114-AC-16")]
fn one_line(value: &str) -> String {
    let mut line = String::with_capacity(value.len());
    for character in value.chars() {
        let hidden = character.is_control()
            || matches!(
                character,
                '\u{61c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            );
        if hidden {
            line.extend(character.escape_unicode());
        } else if character == '\\' {
            line.push_str("\\\\");
        } else {
            line.push(character);
        }
    }
    line
}

fn text<'a>(value: &'a Value, member: &str) -> Option<&'a str> {
    value.get(member).and_then(Value::as_str)
}

impl ResultDocument {
    /// The result of checks given in request order and made at `checked_at`.
    #[must_use]
    pub const fn new(checks: Vec<CheckResult>, checked_at: String) -> Self {
        Self {
            protocol: RESULT_PROTOCOL,
            checks,
            checked_at,
        }
    }

    /// Whether every check completed with the positive status of its route.
    #[implements("FR-114-AC-10")]
    #[must_use]
    pub fn all_positive(&self) -> bool {
        self.checks.iter().all(CheckResult::is_positive)
    }

    /// The plain-text report.
    #[must_use]
    #[implements("FR-114-AC-9", "FR-114-AC-16")]
    pub fn plain_report(&self) -> String {
        let mut report = format!(
            "Offline verification report\n\
             This report records verification results. It makes no decision.\n\
             Tool: engineering-assurance {}\n\
             Checked at: {}\n\
             Each file digest was taken just before its check began.\n\n",
            env!("CARGO_PKG_VERSION"),
            one_line(&self.checked_at),
        );
        for check in &self.checks {
            // Writing to a string does not fail.
            let _ = check.write_report(&mut report);
        }
        report
    }

    /// The result as one JSON line that satisfies the generated schema.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError::Result`] when it cannot be encoded.
    #[implements("FR-114-AC-9")]
    pub fn encode(&self) -> Result<Vec<u8>, ContractError> {
        let value = serde_json::to_value(self).map_err(|_| ContractError::Result)?;
        if !satisfies("EvidenceResult", &value) {
            return Err(ContractError::Result);
        }
        let mut line = serde_json::to_vec(&value).map_err(|_| ContractError::Result)?;
        line.push(b'\n');
        Ok(line)
    }
}
