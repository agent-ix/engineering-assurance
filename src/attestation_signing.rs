// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Sigstore-backed in-toto statement signing and verification (EA-106,
//! FR-058, FR-064, FR-068, FR-078, NFR-010, NFR-011).
//!
//! Statements are ordinary serde values. All signature operations are
//! delegated to sigstore-rust; this module only canonicalizes, selects the
//! exact workflow identity from trusted policy, and compares string subjects.
//!
//! Sigstore 0.16 verifies the DSSE signature and in-toto payload bytes; it does
//! not interpret Engineering Assurance's `gitCommit`, `gitTree`, or `sha256`
//! subject members. After Sigstore accepts the bundle and certificate chain,
//! this module compares the requested subject member as an exact string. It
//! does not hash a git object or infer one from the statement's repository name.
//! Transparency-log inclusion is required by default policy configuration;
//! timestamp-only verification is selected only for a trusted instance policy
//! whose signing service does not operate a transparency log.

use crate::identifiers::github_url;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(feature = "full")]
use std::{
    collections::btree_map::Entry,
    future::Future,
    sync::{Arc, Mutex},
    thread,
};

#[cfg(feature = "full")]
use base64::{Engine as _, engine::general_purpose::STANDARD};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sigstore_verify::VerificationPolicy;

#[cfg(feature = "full")]
use crate::record_sink::leak::{PublicPathProof, PublicStatementProof};
#[cfg(feature = "full")]
use crate::record_sink::sink::{Signer, SigningFailed as SinkSigningFailed};
#[cfg(feature = "full")]
use sigstore_sign::{SigningContext, SigstoreInstance};

pub use crate::identifiers::STATEMENT_V1_TYPE;

/// A plain serde representation of an in-toto Statement v1.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatementV1 {
    /// The in-toto statement type.
    #[serde(rename = "_type")]
    pub type_: String,
    /// The artifacts or git objects described by the statement.
    pub subject: Vec<SubjectV1>,
    /// The predicate type URI.
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    /// The predicate object.
    pub predicate: BTreeMap<String, Value>,
}

impl StatementV1 {
    /// Serialize this statement using the repository's RFC 8785 canonicalizer.
    ///
    /// # Errors
    ///
    /// Returns an error if the statement cannot be serialized canonically.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, StatementEncodingError> {
        serde_json_canonicalizer::to_vec(self).map_err(|_| StatementEncodingError)
    }
}

/// One in-toto statement subject.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubjectV1 {
    /// The subject's stable name.
    pub name: String,
    /// Digest algorithm names and their string values.
    pub digest: BTreeMap<String, String>,
}

/// A statement subject digest selected for comparison with caller input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubjectKind {
    /// Compare the `gitCommit` string.
    Commit,
    /// Compare the `gitTree` string.
    Tree,
    /// Compare the `sha256` digest string of an artifact.
    Sha256,
}

/// The expected signer identity from protected workflow policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowIdentityPolicy {
    /// The exact GitHub repository in `owner/name` form.
    pub repository: String,
    /// The workflow file path, such as `.github/workflows/receipt.yml`.
    pub workflow_path: String,
    /// Exact signer refs allowed by protected workflow policy.
    pub references: std::collections::BTreeSet<String>,
    /// Literal signer-ref prefixes (each `refs/tags/` followed by a tag
    /// prefix) a signer ref may start with instead of equalling one of
    /// `references`.
    pub reference_prefixes: std::collections::BTreeSet<String>,
    /// The exact OIDC issuer.
    pub issuer: String,
    /// The log evidence this trusted workflow policy requires.
    pub transparency: TransparencyRequirement,
}

impl WorkflowIdentityPolicy {
    fn identity_uri(&self, reference: &str) -> String {
        github_url(format_args!(
            "{}/{}@{}",
            self.repository, self.workflow_path, reference
        ))
    }

    fn matches_identity(&self, identity: &sigstore_verify::SubjectAltName) -> bool {
        let exact = self.references.iter().any(|reference| {
            let expected =
                VerificationPolicy::any_identity().require_identity(self.identity_uri(reference));
            expected
                .identity()
                .is_some_and(|matcher| matcher.matches(identity))
        });
        exact || self.matches_prefix(identity)
    }

    /// Whether the identity is this workflow at a ref that starts with one of
    /// the literal prefixes. The prefix is compared as text, never as a pattern.
    fn matches_prefix(&self, identity: &sigstore_verify::SubjectAltName) -> bool {
        let stem = self.identity_uri("");
        identity
            .as_str()
            .strip_prefix(&stem)
            .is_some_and(|reference| {
                self.reference_prefixes
                    .iter()
                    .any(|prefix| reference.starts_with(prefix.as_str()))
            })
    }
}

/// Trusted policy for how a signature's transparency evidence is checked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransparencyRequirement {
    /// Require Sigstore transparency-log inclusion evidence and a signed
    /// certificate timestamp.
    PublicLog,
    /// Accept timestamp-only bundles from a Sigstore instance that operates
    /// no transparency log, such as GitHub's private-repository instance. Its
    /// certificates carry no signed certificate timestamp, so none is required
    /// of a bundle that verifies against the authorities the trusted root names
    /// `GitHub, Inc.` alone. A certificate under any other authority still needs
    /// one.
    TimestampOnly,
}

/// A trusted workflow role from FR-064's protected policy document.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowRole {
    /// Workflow that writes approval statements in the source repository.
    StatementWriter,
    /// Workflow that publishes records in the source repository.
    RecordPublisher,
    /// Engineering Assurance reusable release workflow.
    ReleaseAttester,
    /// Engineering Assurance reusable receipt workflow.
    ReceiptWriter,
    /// Workflow in the source repository that signs execution observations.
    ExecutionObserver,
}

/// A validated, closed FR-064 workflow identity policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowIdentityDocument {
    identities: Vec<WorkflowIdentityEntry>,
}

/// One exact workflow identity and, for reusable workflows, its caller.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowIdentityEntry {
    role: WorkflowRole,
    issuer: String,
    repository: String,
    workflow_path: String,
    /// Empty only when the entry is an `execution_observer` carrying
    /// `source_ref_prefix` instead.
    #[serde(rename = "ref", default, deserialize_with = "deserialize_non_empty")]
    reference: String,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    source_repository: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    source_workflow_path: Option<String>,
    /// The workflow whose certificate signs the execution provenance of a
    /// release (`release_attester` only).
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    provenance_workflow_path: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    event: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    source_ref: Option<String>,
    #[serde(default, deserialize_with = "deserialize_non_null_option")]
    source_ref_prefix: Option<String>,
}

fn deserialize_non_empty<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    if value.is_empty() {
        return Err(serde::de::Error::custom("empty ref"));
    }
    Ok(value)
}

fn deserialize_non_null_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowIdentityDocumentWire {
    protocol: String,
    identities: Vec<WorkflowIdentityEntry>,
}

/// Failure to parse or validate a protected workflow-identity document.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum WorkflowIdentityPolicyError {
    /// The document is not valid JSON or has an unknown or missing member.
    #[error("workflow-identity policy is not a valid closed document")]
    InvalidDocument,
    /// The protocol identifier does not match FR-064.
    #[error("workflow-identity policy protocol is invalid")]
    InvalidProtocol,
    /// The document has no identities or exceeds the supported bound.
    #[error("workflow-identity policy identity count is invalid")]
    InvalidCount,
    /// An identity does not satisfy the exact FR-064 role schema.
    #[error("workflow-identity policy entry is invalid")]
    InvalidEntry,
}

impl WorkflowIdentityDocument {
    /// Parse and validate one `engineering-assurance.workflow-identities/v1`
    /// document. Callers must obtain the bytes from the protected base branch.
    ///
    /// # Errors
    ///
    /// Returns a typed error for malformed JSON, an invalid protocol, an
    /// invalid identity count, or an entry that violates the closed schema.
    pub fn parse(bytes: &[u8]) -> Result<Self, WorkflowIdentityPolicyError> {
        let wire: WorkflowIdentityDocumentWire = serde_json::from_slice(bytes)
            .map_err(|_| WorkflowIdentityPolicyError::InvalidDocument)?;
        if wire.protocol != "engineering-assurance.workflow-identities/v1" {
            return Err(WorkflowIdentityPolicyError::InvalidProtocol);
        }
        if wire.identities.is_empty() || wire.identities.len() > 256 {
            return Err(WorkflowIdentityPolicyError::InvalidCount);
        }
        let mut unique = BTreeSet::new();
        if wire.identities.iter().any(|entry| {
            !entry.is_valid()
                || !unique.insert((
                    entry.role,
                    entry.repository.as_str(),
                    entry.workflow_path.as_str(),
                    entry.reference.as_str(),
                    entry.source_ref_prefix.as_deref(),
                ))
        }) {
            return Err(WorkflowIdentityPolicyError::InvalidEntry);
        }
        Ok(Self {
            identities: wire.identities,
        })
    }

    /// Every `execution_observer` signer listed for `repository`: those at exactly
    /// `reference`, the repository's protected base-branch ref, and those that
    /// carry a literal `source_ref_prefix` for tag-push observations.
    #[implements("FR-092-AC-2")]
    #[must_use]
    pub fn execution_observers(
        &self,
        repository: &str,
        reference: &str,
        transparency: TransparencyRequirement,
    ) -> Vec<WorkflowIdentityPolicy> {
        self.identities
            .iter()
            .filter(|entry| {
                entry.role == WorkflowRole::ExecutionObserver
                    && entry.repository == repository
                    && (entry.source_ref_prefix.is_some() || entry.reference == reference)
            })
            .map(|entry| WorkflowIdentityPolicy {
                repository: entry.repository.clone(),
                workflow_path: entry.workflow_path.clone(),
                references: if entry.source_ref_prefix.is_some() {
                    BTreeSet::new()
                } else {
                    BTreeSet::from([entry.reference.clone()])
                },
                reference_prefixes: entry.source_ref_prefix.iter().cloned().collect(),
                issuer: entry.issuer.clone(),
                transparency,
            })
            .collect()
    }

    /// Find the entry for `role` that exactly matches a signer workflow ref.
    #[must_use]
    pub fn signer_policy(
        &self,
        role: WorkflowRole,
        repository: &str,
        workflow_path: &str,
        reference: &str,
        transparency: TransparencyRequirement,
    ) -> Option<WorkflowIdentityPolicy> {
        let entry = self.identities.iter().find(|entry| {
            entry.role == role
                && entry.repository == repository
                && entry.workflow_path == workflow_path
                && entry.reference == reference
        })?;
        Some(WorkflowIdentityPolicy {
            repository: entry.repository.clone(),
            workflow_path: entry.workflow_path.clone(),
            references: BTreeSet::from([entry.reference.clone()]),
            reference_prefixes: std::collections::BTreeSet::new(),
            issuer: entry.issuer.clone(),
            transparency,
        })
    }

    /// Every `receipt_writer` entry that signs tag receipts (FR-081), that is
    /// every one carrying `source_ref_prefix`, as its signer and caller policy.
    ///
    /// A tag receipt names no signer, so a verifier tries each pair in turn.
    #[must_use]
    pub fn tag_receipt_signers(
        &self,
        transparency: TransparencyRequirement,
    ) -> Vec<(WorkflowIdentityPolicy, SourceWorkflowPolicy)> {
        self.identities
            .iter()
            .filter(|entry| entry.role == WorkflowRole::ReceiptWriter)
            .filter_map(|entry| {
                let source = SourceWorkflowPolicy {
                    repository: entry.source_repository.clone()?,
                    workflow_path: entry.source_workflow_path.clone()?,
                    event: entry.event.clone()?,
                    source_ref: None,
                    source_ref_prefix: Some(entry.source_ref_prefix.clone()?),
                };
                let signer = WorkflowIdentityPolicy {
                    repository: entry.repository.clone(),
                    workflow_path: entry.workflow_path.clone(),
                    references: BTreeSet::from([entry.reference.clone()]),
                    reference_prefixes: std::collections::BTreeSet::new(),
                    issuer: entry.issuer.clone(),
                    transparency,
                };
                Some((signer, source))
            })
            .collect()
    }

    /// Find the source workflow policy associated with an exact reusable
    /// release or receipt signer entry.
    #[must_use]
    pub fn source_policy(
        &self,
        role: WorkflowRole,
        repository: &str,
        workflow_path: &str,
        reference: &str,
    ) -> Option<SourceWorkflowPolicy> {
        let entry = self.identities.iter().find(|entry| {
            entry.role == role
                && entry.repository == repository
                && entry.workflow_path == workflow_path
                && entry.reference == reference
        })?;
        Some(SourceWorkflowPolicy {
            repository: entry.source_repository.clone()?,
            workflow_path: entry.source_workflow_path.clone()?,
            event: entry.event.clone()?,
            source_ref: entry.source_ref.clone(),
            source_ref_prefix: entry.source_ref_prefix.clone(),
        })
    }

    /// Build the exact signing identity for a reusable workflow's configured
    /// source workflow at one admitted source ref.
    #[implements("FR-064-AC-13")]
    #[must_use]
    pub fn source_signer_policy(
        &self,
        role: WorkflowRole,
        repository: &str,
        workflow_path: &str,
        reference: &str,
        source_reference: &str,
        transparency: TransparencyRequirement,
    ) -> Option<WorkflowIdentityPolicy> {
        if role != WorkflowRole::ReleaseAttester || !valid_ref(source_reference) {
            return None;
        }
        let entry = self.identities.iter().find(|entry| {
            entry.role == role
                && entry.repository == repository
                && entry.workflow_path == workflow_path
                && entry.reference == reference
        })?;
        let source = SourceWorkflowPolicy {
            repository: entry.source_repository.clone()?,
            workflow_path: entry.provenance_workflow_path.clone()?,
            event: entry.event.clone()?,
            source_ref: entry.source_ref.clone(),
            source_ref_prefix: entry.source_ref_prefix.clone(),
        };
        let allowed = source.source_ref.as_deref() == Some(source_reference)
            || source
                .source_ref_prefix
                .as_deref()
                .is_some_and(|prefix| source_reference.starts_with(prefix));
        if !allowed {
            return None;
        }
        Some(WorkflowIdentityPolicy {
            repository: source.repository,
            workflow_path: source.workflow_path,
            references: BTreeSet::from([source_reference.to_owned()]),
            reference_prefixes: std::collections::BTreeSet::new(),
            issuer: entry.issuer.clone(),
            transparency,
        })
    }

    /// Return the sole protected-base signer identity for one non-reusable
    /// workflow role. Ambiguous role entries are refused rather than selecting
    /// an identity by document order.
    #[must_use]
    pub fn sole_signer_identity(&self, role: WorkflowRole) -> Option<(String, String, String)> {
        let mut entries = self.identities.iter().filter(|entry| entry.role == role);
        let entry = entries.next()?;
        if entries.next().is_some()
            || !matches!(
                role,
                WorkflowRole::StatementWriter | WorkflowRole::RecordPublisher
            )
        {
            return None;
        }
        Some((
            entry.repository.clone(),
            entry.workflow_path.clone(),
            entry.reference.clone(),
        ))
    }
}

impl WorkflowIdentityEntry {
    fn is_valid(&self) -> bool {
        if self.issuer.is_empty()
            || (self.role != WorkflowRole::ReleaseAttester
                && self.provenance_workflow_path.is_some())
            || !valid_repository(&self.repository)
            || !valid_workflow_path(&self.workflow_path)
        {
            return false;
        }
        match self.role {
            WorkflowRole::ExecutionObserver if self.source_ref_prefix.is_some() => {
                // A tag-push observation: exactly one of `ref` and `source_ref_prefix`.
                self.reference.is_empty()
                    && self.event.as_deref() == Some("push")
                    && self
                        .source_ref_prefix
                        .as_deref()
                        .is_some_and(|prefix| prefix.starts_with("refs/tags/") && valid_ref(prefix))
                    && self.source_repository.is_none()
                    && self.source_workflow_path.is_none()
                    && self.source_ref.is_none()
            }
            WorkflowRole::StatementWriter
            | WorkflowRole::RecordPublisher
            | WorkflowRole::ExecutionObserver => {
                self.reference.starts_with("refs/heads/")
                    && valid_ref(&self.reference)
                    && self.source_repository.is_none()
                    && self.source_workflow_path.is_none()
                    && self.event.is_none()
                    && self.source_ref.is_none()
                    && self.source_ref_prefix.is_none()
            }
            WorkflowRole::ReleaseAttester => {
                self.reference.starts_with("refs/tags/")
                    && valid_ref(&self.reference)
                    && self
                        .source_repository
                        .as_deref()
                        .is_some_and(valid_repository)
                    && self
                        .source_workflow_path
                        .as_deref()
                        .is_some_and(valid_workflow_path)
                    && self
                        .provenance_workflow_path
                        .as_deref()
                        .is_some_and(valid_workflow_path)
                    && self.event.as_deref() == Some("push")
                    && self.source_ref.is_none()
                    && self
                        .source_ref_prefix
                        .as_deref()
                        .is_some_and(|prefix| prefix.starts_with("refs/tags/") && valid_ref(prefix))
            }
            WorkflowRole::ReceiptWriter => {
                (self.reference.starts_with("refs/heads/")
                    || self.reference.starts_with("refs/tags/"))
                    && valid_ref(&self.reference)
                    && self
                        .source_repository
                        .as_deref()
                        .is_some_and(valid_repository)
                    && self
                        .source_workflow_path
                        .as_deref()
                        .is_some_and(valid_workflow_path)
                    && self.event.as_deref() == Some("push")
                    && match (&self.source_ref, &self.source_ref_prefix) {
                        // A change receipt: one exact branch ref (FR-074).
                        (Some(value), None) => value.starts_with("refs/heads/") && valid_ref(value),
                        // A tag receipt: a literal tag-ref prefix (FR-081).
                        (None, Some(prefix)) => {
                            prefix.starts_with("refs/tags/") && valid_ref(prefix)
                        }
                        _ => false,
                    }
            }
        }
    }
}

fn valid_repository(value: &str) -> bool {
    let mut parts = value.split('/');
    parts.next().is_some_and(valid_ref_component)
        && parts.next().is_some_and(valid_ref_component)
        && parts.next().is_none()
}

fn valid_ref_component(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && value != "."
        && value != ".."
}

fn valid_ref(value: &str) -> bool {
    let mut parts = value.split('/');
    matches!(parts.next(), Some("refs"))
        && parts
            .next()
            .is_some_and(|kind| matches!(kind, "heads" | "tags"))
        && parts.all(valid_ref_component)
        && value.matches('/').count() >= 2
}

fn valid_workflow_path(value: &str) -> bool {
    value.starts_with(".github/workflows/")
        && value.len() > ".github/workflows/".len()
        && !value.contains("..")
        && !value.ends_with('/')
        && !value.bytes().any(|byte| byte.is_ascii_control())
}

/// The caller-provided expected statement subject digest.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExpectedSubject<'a> {
    /// Which digest member to compare.
    pub kind: SubjectKind,
    /// The expected digest string.
    pub value: &'a str,
}

/// The shared verifier seam for production Sigstore verification and test
/// doubles. Implementations must authenticate the bundle and enforce the
/// supplied workflow policy before returning success.
pub trait BundleVerifier {
    /// Verify these exact payload bytes against a Sigstore bundle and policy.
    ///
    /// # Errors
    ///
    /// Returns a typed verification failure for invalid signatures or an
    /// identity that is outside the trusted policy.
    fn verify(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<(), VerificationFailure>;

    /// Verify a bundle and return the authenticated Fulcio CI claims.
    ///
    /// Implementations that cannot expose certificate claims return `None`;
    /// callers that require source-workflow binding must refuse that result.
    ///
    /// # Errors
    ///
    /// Returns the same signature or signer failure as [`Self::verify`].
    fn verify_with_claims(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<Option<AuthenticatedWorkflowClaims>, VerificationFailure> {
        self.verify(payload, bundle_json, policy)?;
        Ok(None)
    }

    /// Verify a bundle and return its certificate's CI claims together with the
    /// commit and run it was signed by.
    ///
    /// Implementations that cannot expose certificate claims return `None`;
    /// callers that bind a run must refuse that result.
    ///
    /// # Errors
    ///
    /// Returns the same signature or signer failure as [`Self::verify`].
    fn verify_with_run_claims(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
        self.verify(payload, bundle_json, policy)?;
        Ok(None)
    }
}

/// Fulcio CI claims authenticated with the certificate chain and signature.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuthenticatedWorkflowClaims {
    /// Source repository URI from the signing certificate.
    pub source_repository_uri: Option<String>,
    /// Source repository ref from the signing certificate.
    pub source_repository_ref: Option<String>,
    /// Workflow configuration URI from the signing certificate.
    pub build_config_uri: Option<String>,
    /// Trigger event from the signing certificate.
    pub build_trigger: Option<String>,
}

/// Fulcio CI claims plus the run that produced the signature.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AuthenticatedRunClaims {
    /// The workflow that ran and what triggered it.
    pub workflow: AuthenticatedWorkflowClaims,
    /// The commit the run was built from.
    pub source_repository_digest: Option<String>,
    /// The run and attempt that produced the signature.
    pub run_invocation_uri: Option<String>,
    /// The server's identifier of the source repository.
    pub source_repository_identifier: Option<String>,
    /// The server's identifier of the source repository's owner.
    pub source_repository_owner_identifier: Option<String>,
    /// `public`, `private` or `internal`, as the repository was when it signed.
    pub source_repository_visibility_at_signing: Option<String>,
}

/// Policy for the caller of a trusted reusable release workflow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceWorkflowPolicy {
    /// Exact source repository in `owner/name` form.
    pub repository: String,
    /// Exact caller workflow path.
    pub workflow_path: String,
    /// Exact expected trigger event.
    pub event: String,
    /// Exact source ref, when the source ref is pinned exactly.
    pub source_ref: Option<String>,
    /// Literal source-ref prefix, used for release tags.
    pub source_ref_prefix: Option<String>,
}

impl SourceWorkflowPolicy {
    /// Whether all caller-workflow claims match this policy.
    #[must_use]
    pub fn matches(&self, claims: &AuthenticatedWorkflowClaims) -> bool {
        let Some(source_ref) = claims.source_repository_ref.as_deref() else {
            return false;
        };
        self.expected_claims(source_ref)
            .is_some_and(|expected| expected == *claims)
    }

    fn expected_claims(&self, source_ref: &str) -> Option<AuthenticatedWorkflowClaims> {
        if !self.is_valid()
            || !(self.source_ref.as_deref() == Some(source_ref)
                || self
                    .source_ref_prefix
                    .as_deref()
                    .is_some_and(|prefix| source_ref.starts_with(prefix)))
        {
            return None;
        }
        Some(AuthenticatedWorkflowClaims {
            source_repository_uri: Some(github_url(format_args!("{}", self.repository))),
            source_repository_ref: Some(source_ref.to_owned()),
            build_config_uri: Some(github_url(format_args!(
                "{}/{}@{}",
                self.repository, self.workflow_path, source_ref
            ))),
            build_trigger: Some(self.event.clone()),
        })
    }

    #[cfg(test)]
    pub(crate) fn expected_claims_for_test(&self) -> AuthenticatedWorkflowClaims {
        let source_ref = self
            .source_ref
            .as_deref()
            .or(self.source_ref_prefix.as_deref())
            .expect("test policy has a source ref");
        self.expected_claims(source_ref)
            .expect("test policy is valid")
    }

    fn is_valid(&self) -> bool {
        let mut repository_parts = self.repository.split('/');
        let repository_valid = repository_parts
            .next()
            .is_some_and(|owner| !owner.is_empty())
            && repository_parts.next().is_some_and(|name| !name.is_empty())
            && repository_parts.next().is_none();
        let workflow_path_valid = self.workflow_path.starts_with(".github/workflows/")
            && !self.workflow_path.contains("..")
            && !self.workflow_path.ends_with('/');
        let ref_policy_valid = match (&self.source_ref, &self.source_ref_prefix) {
            (Some(exact), None) => {
                exact.starts_with("refs/heads/") && exact.len() > "refs/heads/".len()
            }
            (None, Some(prefix)) => {
                prefix.starts_with("refs/tags/") && prefix.len() > "refs/tags/".len()
            }
            _ => false,
        };
        repository_valid && workflow_path_valid && self.event == "push" && ref_policy_valid
    }
}

/// The production verifier backed by sigstore-rust and a caller-selected root.
pub struct SigstoreBundleVerifier {
    /// The whole root.
    verifier: sigstore_verify::Verifier,
    /// Only the root's GitHub-instance authorities, where it names any.
    github_instance: Option<sigstore_verify::Verifier>,
}

impl SigstoreBundleVerifier {
    /// Prepare a verifier from explicit Sigstore trust material.
    ///
    /// # Errors
    ///
    /// Returns an error when the trusted root is malformed.
    pub fn new(
        trusted_root: &sigstore_verify::trust_root::TrustedRoot,
    ) -> Result<Self, VerificationFailure> {
        let prepare = |root: &sigstore_verify::trust_root::TrustedRoot| {
            sigstore_verify::Verifier::new(root).map_err(|_| VerificationFailure::InvalidSignature)
        };
        Ok(Self {
            verifier: prepare(trusted_root)?,
            github_instance: github_instance_root(trusted_root)
                .as_ref()
                .map(prepare)
                .transpose()?,
        })
    }
}

/// The part of `trusted_root` that is GitHub's Sigstore instance: the
/// certificate and timestamp authorities the root names `GitHub, Inc.`, and no
/// logs. `None` when it names no such certificate authority.
#[implements("FR-064-AC-32")]
fn github_instance_root(
    trusted_root: &sigstore_verify::trust_root::TrustedRoot,
) -> Option<sigstore_verify::trust_root::TrustedRoot> {
    const ORGANIZATION: Option<&str> = Some("GitHub, Inc.");
    let mut root = trusted_root.clone();
    root.certificate_authorities
        .retain(|authority| authority.subject.organization.as_deref() == ORGANIZATION);
    root.timestamp_authorities
        .retain(|authority| authority.subject.organization.as_deref() == ORGANIZATION);
    root.ctlogs.clear();
    root.tlogs.clear();
    (!root.certificate_authorities.is_empty()).then_some(root)
}

impl BundleVerifier for SigstoreBundleVerifier {
    fn verify(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<(), VerificationFailure> {
        self.verify_authenticated(payload, bundle_json, policy)
            .map(|_| ())
    }

    fn verify_with_claims(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<Option<AuthenticatedWorkflowClaims>, VerificationFailure> {
        let result = self.verify_authenticated(payload, bundle_json, policy)?;
        let claims = result.certificate().map(|certificate| {
            let claims = &certificate.ci_claims;
            AuthenticatedWorkflowClaims {
                source_repository_uri: claims.source_repository_uri.clone(),
                source_repository_ref: claims.source_repository_ref.clone(),
                build_config_uri: claims.build_config_uri.clone(),
                build_trigger: claims.build_trigger.clone(),
            }
        });
        Ok(claims)
    }

    fn verify_with_run_claims(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
        let result = self.verify_authenticated(payload, bundle_json, policy)?;
        Ok(result.certificate().map(|certificate| {
            let claims = &certificate.ci_claims;
            AuthenticatedRunClaims {
                workflow: AuthenticatedWorkflowClaims {
                    source_repository_uri: claims.source_repository_uri.clone(),
                    source_repository_ref: claims.source_repository_ref.clone(),
                    build_config_uri: claims.build_config_uri.clone(),
                    build_trigger: claims.build_trigger.clone(),
                },
                source_repository_digest: claims.source_repository_digest.clone(),
                run_invocation_uri: claims.run_invocation_uri.clone(),
                source_repository_identifier: claims.source_repository_identifier.clone(),
                source_repository_owner_identifier: claims
                    .source_repository_owner_identifier
                    .clone(),
                source_repository_visibility_at_signing: claims
                    .source_repository_visibility_at_signing
                    .clone(),
            }
        }))
    }
}

impl SigstoreBundleVerifier {
    #[implements("FR-064-AC-32", "FR-064-AC-33")]
    fn verify_authenticated(
        &self,
        payload: &[u8],
        bundle_json: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<sigstore_verify::VerificationResult, VerificationFailure> {
        let bundle = sigstore_types::Bundle::from_json(bundle_json)
            .map_err(|_| VerificationFailure::InvalidSignature)?;

        // Verify cryptography and Sigstore transparency material before
        // classifying identity. This keeps a bad signature distinct from a
        // valid signature by an unlisted workflow.
        let result = self.verify_cryptography(payload, &bundle, policy.transparency)?;
        let identity_matches = result
            .identity()
            .is_some_and(|identity| policy.matches_identity(identity));
        if !identity_matches || result.issuer() != Some(policy.issuer.as_str()) {
            return Err(VerificationFailure::UntrustedSigner);
        }
        Ok(result)
    }

    /// Check the chain, signed time, signature and the transparency material
    /// that `transparency` asks of the bundle's instance.
    #[implements("FR-064-AC-32", "FR-064-AC-33")]
    fn verify_cryptography(
        &self,
        payload: &[u8],
        bundle: &sigstore_types::Bundle,
        transparency: TransparencyRequirement,
    ) -> Result<sigstore_verify::VerificationResult, VerificationFailure> {
        let attempt = |verifier: &sigstore_verify::Verifier, policy: &VerificationPolicy| {
            verifier
                .verify(signed_artifact(payload, bundle)?, bundle, policy)
                .map_err(|_| VerificationFailure::InvalidSignature)
        };
        let every_instance = match transparency {
            TransparencyRequirement::PublicLog => VerificationPolicy::any_identity(),
            TransparencyRequirement::TimestampOnly => {
                let timestamp_only = VerificationPolicy::any_identity().skip_tlog_unsafe();
                // GitHub's instance runs no certificate-transparency log. The
                // excuse is granted only to a path that ends at its authorities,
                // which a verifier holding nothing else decides: a certificate
                // the bundle carries can help build that path, never end it.
                if let Some(github) = &self.github_instance
                    && let Ok(result) = attempt(github, &timestamp_only.clone().skip_sct())
                {
                    return Ok(result);
                }
                timestamp_only
            }
        };
        attempt(&self.verifier, &every_instance)
    }
}

/// What the delegated verifier binds the bundle's signature to.
///
/// A message signature covers the payload bytes themselves. A DSSE envelope
/// carries its own payload, so the caller's bytes must be that payload. The
/// delegated verifier then asks for a subject digest of that same statement,
/// which binds nothing outside it: checking that the subjects are the ones
/// expected is the caller's job.
#[implements("FR-064-AC-1")]
fn signed_artifact<'a>(
    payload: &'a [u8],
    bundle: &sigstore_types::Bundle,
) -> Result<sigstore_types::Artifact<'a>, VerificationFailure> {
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = &bundle.content else {
        return Ok(payload.into());
    };
    if envelope.payload.as_ref() != payload {
        return Err(VerificationFailure::InvalidSignature);
    }
    let statement: Value =
        serde_json::from_slice(payload).map_err(|_| VerificationFailure::InvalidStatement)?;
    let digests = statement["subject"]
        .as_array()
        .ok_or(VerificationFailure::InvalidStatement)?
        .iter()
        .map(|subject| &subject["digest"]);
    for digest in digests {
        if let Some(sha256) = digest["sha256"].as_str() {
            return sigstore_types::Sha256Hash::from_hex(sha256)
                .map(Into::into)
                .map_err(|_| VerificationFailure::InvalidStatement);
        }
        if let Some(sha512) = digest["sha512"].as_str() {
            return sigstore_types::Sha512Hash::from_hex(sha512)
                .and_then(|hash| {
                    sigstore_types::ArtifactDigest::new(
                        sigstore_types::HashAlgorithm::Sha2512,
                        hash,
                    )
                })
                .map(Into::into)
                .map_err(|_| VerificationFailure::InvalidStatement);
        }
    }
    Err(VerificationFailure::InvalidStatement)
}

/// The SHA-256 of a raw Git object body, the bytes `git cat-file <type> <id>`
/// prints. Statements carry it beside the Git object id, so that the
/// delegated verifier has a subject digest it can bind.
#[must_use]
pub fn git_object_sha256(content: &[u8]) -> String {
    sigstore_verify::crypto::sha256(content).to_hex()
}

/// Verify a signed statement and then compare one string-valued subject digest.
///
/// # Errors
///
/// Returns `signature_invalid` when delegated Sigstore verification rejects the
/// bundle, `UntrustedSigner` when its authenticated workflow identity does not
/// match policy, or `wrong_subject` when the requested string subject differs.
pub fn verify_statement(
    verifier: &dyn BundleVerifier,
    payload: &[u8],
    bundle_json: &str,
    policy: &WorkflowIdentityPolicy,
    subject: ExpectedSubject<'_>,
) -> Result<VerificationStatus, VerificationFailure> {
    verify_statement_with_source(verifier, payload, bundle_json, policy, None, subject)
}

/// Verify a statement and, when supplied, require authenticated reusable-workflow caller claims.
///
/// # Errors
///
/// Returns the delegated verifier's failure, `untrusted_signer` when the
/// authenticated caller claims do not match the source policy, or
/// `invalid_statement` and `wrong_subject` for malformed or mismatched
/// statement subjects.
pub fn verify_statement_with_source(
    verifier: &dyn BundleVerifier,
    payload: &[u8],
    bundle_json: &str,
    policy: &WorkflowIdentityPolicy,
    source_policy: Option<&SourceWorkflowPolicy>,
    subject: ExpectedSubject<'_>,
) -> Result<VerificationStatus, VerificationFailure> {
    let claims = verifier.verify_with_claims(payload, bundle_json, policy)?;
    if let Some(source_policy) = source_policy
        && !claims.is_some_and(|claims| source_policy.matches(&claims))
    {
        return Err(VerificationFailure::UntrustedSigner);
    }
    let statement: StatementV1 =
        serde_json::from_slice(payload).map_err(|_| VerificationFailure::InvalidStatement)?;
    if statement.type_ != STATEMENT_V1_TYPE {
        return Err(VerificationFailure::InvalidStatement);
    }
    let digest_name = match subject.kind {
        SubjectKind::Commit => "gitCommit",
        SubjectKind::Tree => "gitTree",
        SubjectKind::Sha256 => "sha256",
    };
    let matches = statement.subject.iter().any(|candidate| {
        candidate
            .digest
            .get(digest_name)
            .is_some_and(|actual| actual == subject.value)
    });
    if !matches {
        return Err(VerificationFailure::WrongSubject);
    }
    Ok(VerificationStatus::Verified)
}

#[cfg(feature = "full")]
async fn sign_after_ambient_oidc<T, Detect, Start, Sign>(
    detect: Detect,
    start_signing: Start,
) -> Result<T, SigningFailure>
where
    Detect: Future<Output = Result<Option<sigstore_sign::oidc::IdentityToken>, SigningFailure>>,
    Start: FnOnce(sigstore_sign::oidc::IdentityToken) -> Sign,
    Sign: Future<Output = Result<T, SigningFailure>>,
{
    let token = detect
        .await?
        .ok_or(SigningFailure::AmbientOidcUnavailable)?;
    start_signing(token).await
}

#[cfg(feature = "full")]
async fn detect_ambient_oidc() -> Result<Option<sigstore_sign::oidc::IdentityToken>, SigningFailure>
{
    sigstore_sign::oidc::IdentityToken::detect_ambient()
        .await
        .map_err(|_| SigningFailure::AmbientOidcUnavailable)
}

/// Sign a statement in a Sigstore instance without a public transparency log.
///
/// OIDC discovery happens before constructing any network client or contacting
/// Sigstore services. The statement bytes must already be canonical and use
/// the in-toto Statement v1 shape.
///
/// # Errors
///
/// Returns `AmbientOidcUnavailable` if no ambient token is available, or
/// `SigningFailed` when the delegated Sigstore signer fails.
#[cfg(feature = "full")]
pub async fn sign_statement_without_public_log(
    canonical_statement: &[u8],
) -> Result<String, SigningFailure> {
    sign_statement_without_public_log_with(canonical_statement, detect_ambient_oidc()).await
}

/// Sign canonical in-toto statement bytes using ambient workflow OIDC.
///
/// This synchronous boundary runs the asynchronous Sigstore exchange on the
/// dedicated signing thread used by this module.
///
/// # Errors
///
/// Returns [`SigningFailure::AmbientOidcUnavailable`] when the workflow has no
/// ambient identity, or [`SigningFailure::SigningFailed`] when Sigstore fails.
#[cfg(feature = "full")]
pub fn sign_statement_bytes(canonical_statement: &[u8]) -> Result<String, SigningFailure> {
    let payload = canonical_statement.to_vec();
    run_signing_thread(move || async move { sign_statement_without_public_log(&payload).await })
}
#[cfg(feature = "full")]
async fn sign_statement_without_public_log_with<Detect>(
    canonical_statement: &[u8],
    detect: Detect,
) -> Result<String, SigningFailure>
where
    Detect: Future<Output = Result<Option<sigstore_sign::oidc::IdentityToken>, SigningFailure>>,
{
    sign_after_ambient_oidc(detect, |identity_token| async move {
        let context = SigningContext::for_instance(SigstoreInstance::GitHub)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        let bundle = context
            .signer(identity_token)
            .sign_raw_statement(canonical_statement)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        bundle.to_json().map_err(|_| SigningFailure::SigningFailed)
    })
    .await
}

/// Sign canonical in-toto statement bytes with the public-good instance, whose
/// transparency log makes them public. Only a public repository's workflow may
/// call this.
///
/// # Errors
///
/// Returns [`SigningFailure::AmbientOidcUnavailable`] when the workflow has no
/// ambient identity, or [`SigningFailure::SigningFailed`] when Sigstore fails.
#[cfg(feature = "full")]
pub fn sign_statement_bytes_with_public_log(
    canonical_statement: &[u8],
) -> Result<String, SigningFailure> {
    let payload = canonical_statement.to_vec();
    run_signing_thread(move || async move { sign_public_statement(&payload).await })
}

#[cfg(feature = "full")]
async fn sign_public_statement(statement: &[u8]) -> Result<String, SigningFailure> {
    sign_after_ambient_oidc(detect_ambient_oidc(), |identity_token| async move {
        let context = SigningContext::for_instance(SigstoreInstance::PublicGood)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        let bundle = context
            .signer(identity_token)
            .sign_raw_statement(statement)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        bundle.to_json().map_err(|_| SigningFailure::SigningFailed)
    })
    .await
}

/// Sign the bytes protected by the public-path proof.
///
/// The proof can only be created by `record_sink::leak_check`, after the
/// fail-closed public visibility check.
///
/// # Errors
///
/// Returns `AmbientOidcUnavailable` if no ambient token is available, or
/// `SigningFailed` when the delegated Sigstore signer fails.
#[cfg(feature = "full")]
async fn sign_public_payload(payload: &[u8]) -> Result<String, SigningFailure> {
    sign_public_payload_with(payload, detect_ambient_oidc()).await
}

#[cfg(feature = "full")]
async fn sign_public_payload_with<Detect>(
    payload: &[u8],
    detect: Detect,
) -> Result<String, SigningFailure>
where
    Detect: Future<Output = Result<Option<sigstore_sign::oidc::IdentityToken>, SigningFailure>>,
{
    sign_after_ambient_oidc(detect, |identity_token| async move {
        let context = SigningContext::for_instance(SigstoreInstance::PublicGood)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        let bundle = context
            .signer(identity_token)
            .sign(payload)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        bundle.to_json().map_err(|_| SigningFailure::SigningFailed)
    })
    .await
}

#[cfg(feature = "full")]
async fn sign_private_payload(payload: &[u8]) -> Result<String, SigningFailure> {
    sign_private_payload_with(payload, detect_ambient_oidc()).await
}

#[cfg(feature = "full")]
async fn sign_private_payload_with<Detect>(
    payload: &[u8],
    detect: Detect,
) -> Result<String, SigningFailure>
where
    Detect: Future<Output = Result<Option<sigstore_sign::oidc::IdentityToken>, SigningFailure>>,
{
    sign_after_ambient_oidc(detect, |identity_token| async move {
        let context = SigningContext::for_instance(SigstoreInstance::GitHub)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        let bundle = context
            .signer(identity_token)
            .sign(payload)
            .await
            .map_err(|_| SigningFailure::SigningFailed)?;
        bundle.to_json().map_err(|_| SigningFailure::SigningFailed)
    })
    .await
}

/// The EA-105 Sigstore signer used by `PublicLogSink`.
///
/// `signed_payload` returns only payloads signed by this instance and keeps a
/// bounded, one-shot cache so blob bundles need not duplicate artifact bytes.
#[cfg(feature = "full")]
pub struct SigstoreSigner {
    pending_payloads: Mutex<BTreeMap<String, Vec<u8>>>,
    backend: Arc<dyn SigningBackend>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg(feature = "full")]
enum SigningPath {
    /// A signature over bytes, recorded in the public log.
    PublicLog,
    /// A signature over bytes, in no public log.
    NoPublicLog,
    /// A DSSE envelope over an in-toto statement, recorded in the public log.
    PublicLogStatement,
    /// A DSSE envelope over an in-toto statement, in no public log.
    NoPublicLogStatement,
}

#[cfg(feature = "full")]
trait SigningBackend: Send + Sync {
    fn sign(&self, payload: &[u8], signing_path: SigningPath) -> Result<String, SigningFailure>;
}

#[cfg(feature = "full")]
struct SigstoreSigningBackend;

#[cfg(feature = "full")]
impl SigningBackend for SigstoreSigningBackend {
    fn sign(&self, payload: &[u8], signing_path: SigningPath) -> Result<String, SigningFailure> {
        let payload = payload.to_vec();
        run_signing_thread(move || async move {
            match signing_path {
                SigningPath::PublicLog => sign_public_payload(&payload).await,
                SigningPath::NoPublicLog => sign_private_payload(&payload).await,
                SigningPath::PublicLogStatement => sign_public_statement(&payload).await,
                SigningPath::NoPublicLogStatement => {
                    sign_statement_without_public_log(&payload).await
                }
            }
        })
    }
}

#[cfg(feature = "full")]
impl SigstoreSigner {
    /// Construct a signer whose operations use ambient keyless OIDC.
    #[must_use]
    pub fn new() -> Self {
        Self::with_backend(Arc::new(SigstoreSigningBackend))
    }

    fn with_backend(backend: Arc<dyn SigningBackend>) -> Self {
        Self {
            pending_payloads: Mutex::new(BTreeMap::new()),
            backend,
        }
    }

    fn sign_and_remember(
        &self,
        payload: &[u8],
        signing_path: SigningPath,
    ) -> Result<String, SinkSigningFailed> {
        const MAX_PENDING_BUNDLES: usize = 16;
        let mut pending = self
            .pending_payloads
            .lock()
            .map_err(|_| SinkSigningFailed)?;
        if pending.len() >= MAX_PENDING_BUNDLES {
            return Err(SinkSigningFailed);
        }
        let payload = payload.to_vec();
        let bundle = self
            .backend
            .sign(&payload, signing_path)
            .map_err(|_| SinkSigningFailed)?;
        match pending.entry(bundle.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(payload);
                Ok(bundle)
            }
            Entry::Occupied(_) => Err(SinkSigningFailed),
        }
    }

    fn sign_record_and_remember(
        &self,
        payload: &[u8],
        signing_path: SigningPath,
    ) -> Result<String, SinkSigningFailed> {
        const MAX_PENDING_BUNDLES: usize = 16;
        let mut pending = self
            .pending_payloads
            .lock()
            .map_err(|_| SinkSigningFailed)?;
        if pending.len() >= MAX_PENDING_BUNDLES {
            return Err(SinkSigningFailed);
        }
        let payload = payload.to_vec();
        let bundle_json = self
            .backend
            .sign(&payload, signing_path)
            .map_err(|_| SinkSigningFailed)?;
        let bundle = STANDARD.encode(bundle_json.as_bytes());
        match pending.entry(bundle.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(payload);
                Ok(bundle)
            }
            Entry::Occupied(_) => Err(SinkSigningFailed),
        }
    }
}

#[cfg(feature = "full")]
impl Default for SigstoreSigner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "full")]
impl Signer for SigstoreSigner {
    fn sign_for_public_log(
        &self,
        proof: &PublicPathProof<'_>,
    ) -> Result<String, SinkSigningFailed> {
        self.sign_record_and_remember(proof.signed_bytes(), SigningPath::PublicLog)
    }

    fn sign_statement_for_public_log(
        &self,
        proof: &PublicStatementProof<'_>,
    ) -> Result<String, SinkSigningFailed> {
        self.sign_and_remember(proof.statement_bytes(), SigningPath::PublicLogStatement)
    }

    fn sign_statement_without_public_log(
        &self,
        statement: &[u8],
    ) -> Result<String, SinkSigningFailed> {
        self.sign_and_remember(statement, SigningPath::NoPublicLogStatement)
    }

    fn sign_without_public_log(&self, canonical: &[u8]) -> Result<String, SinkSigningFailed> {
        self.sign_and_remember(canonical, SigningPath::NoPublicLog)
    }

    fn sign_record_without_public_log(
        &self,
        canonical: &[u8],
    ) -> Result<String, SinkSigningFailed> {
        self.sign_record_and_remember(canonical, SigningPath::NoPublicLog)
    }

    fn signed_payload(&self, bundle: &str) -> Result<Vec<u8>, SinkSigningFailed> {
        self.pending_payloads
            .lock()
            .map_err(|_| SinkSigningFailed)?
            .remove(bundle)
            .ok_or(SinkSigningFailed)
    }

    fn verification_bundle(&self, bundle: &str) -> Result<String, SinkSigningFailed> {
        record_signature_bundle(bundle)
    }
}

/// The Sigstore bundle JSON held by the `signature` member of a public record
/// form. The member is the padded base64 of that JSON. The signer that writes
/// it and every reader that verifies it use this one decoder.
///
/// # Errors
///
/// Returns a signing failure when the member is not base64 of UTF-8 text.
#[cfg(feature = "full")]
#[implements("FR-107-AC-8")]
pub fn record_signature_bundle(signature: &str) -> Result<String, SinkSigningFailed> {
    let decoded = STANDARD.decode(signature).map_err(|_| SinkSigningFailed)?;
    String::from_utf8(decoded).map_err(|_| SinkSigningFailed)
}

#[cfg(feature = "full")]
fn run_signing_thread<T, Build, Work>(build: Build) -> Result<T, SigningFailure>
where
    T: Send + 'static,
    Build: FnOnce() -> Work + Send + 'static,
    Work: Future<Output = Result<T, SigningFailure>> + Send + 'static,
{
    thread::Builder::new()
        .name("sigstore-signing".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| SigningFailure::SigningFailed)?;
            runtime.block_on(build())
        })
        .map_err(|_| SigningFailure::SigningFailed)?
        .join()
        .map_err(|_| SigningFailure::SigningFailed)?
}

/// A statement could not be represented as canonical JSON.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("statement cannot be encoded as canonical JSON")]
pub struct StatementEncodingError;

/// The outcome for a successfully verified statement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationStatus {
    /// The signature, signer identity, and expected subject all matched.
    Verified,
}

/// A verification failure with stable machine-readable distinctions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum VerificationFailure {
    /// The Sigstore bundle or signature is invalid.
    #[error("signature_invalid")]
    InvalidSignature,
    /// The authenticated workflow identity is not listed by policy.
    #[error("untrusted_signer")]
    UntrustedSigner,
    /// The verified statement does not name the caller's git subject.
    #[error("wrong_subject")]
    WrongSubject,
    /// The signed bytes are not an in-toto Statement v1.
    #[error("statement_invalid")]
    InvalidStatement,
}

/// Signing failed with a stable reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[cfg(feature = "full")]
pub enum SigningFailure {
    /// No ambient OIDC identity token is available.
    #[error("ambient_oidc_unavailable")]
    AmbientOidcUnavailable,
    /// The Sigstore signing stack failed.
    #[error("signing_failed")]
    SigningFailed,
}

impl VerificationFailure {
    /// The stable machine-readable code for this failure.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidSignature => "signature_invalid",
            Self::UntrustedSigner => "untrusted_signer",
            Self::WrongSubject => "wrong_subject",
            Self::InvalidStatement => "statement_invalid",
        }
    }

    /// Every failure code this module emits.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[
            Self::InvalidSignature,
            Self::UntrustedSigner,
            Self::WrongSubject,
            Self::InvalidStatement,
        ]
    }

    /// Resolve a stable code to its typed variant.
    #[must_use]
    pub const fn from_code(code: &str) -> Option<Self> {
        match code.as_bytes() {
            b"signature_invalid" => Some(Self::InvalidSignature),
            b"untrusted_signer" => Some(Self::UntrustedSigner),
            b"wrong_subject" => Some(Self::WrongSubject),
            b"statement_invalid" => Some(Self::InvalidStatement),
            _ => None,
        }
    }
}

#[cfg(feature = "full")]
impl SigningFailure {
    /// The stable machine-readable code for this failure.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AmbientOidcUnavailable => "ambient_oidc_unavailable",
            Self::SigningFailed => "signing_failed",
        }
    }

    /// Every signing failure code this module emits.
    #[must_use]
    pub const fn all() -> &'static [Self] {
        &[Self::AmbientOidcUnavailable, Self::SigningFailed]
    }

    /// Resolve a stable code to its typed variant.
    #[must_use]
    pub const fn from_code(code: &str) -> Option<Self> {
        match code.as_bytes() {
            b"ambient_oidc_unavailable" => Some(Self::AmbientOidcUnavailable),
            b"signing_failed" => Some(Self::SigningFailed),
            _ => None,
        }
    }
}

impl VerificationStatus {
    /// The stable result spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
        }
    }
}

impl StatementEncodingError {
    /// The stable machine-readable code for canonicalization failure.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        "statement_encoding_failed"
    }
}

#[cfg(all(test, feature = "full"))]
mod tests {
    use super::*;
    use crate::identifiers::GITHUB_ACTIONS_ISSUER;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use std::collections::BTreeSet;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::record_sink::{
        config::Visibility,
        form::PublicRecord,
        leak::{LookupFailed, VisibilityLookup, leak_check},
    };
    use ix_trace_rs::trace;

    const PAYLOAD: &[u8] = r#"{"_type":"https://in-toto.io/Statement/v1","predicate":{"approver":"github:12345","approver_name":"fixture-reviewer","head_commit":"fedcba","meaning":"approved","merged_commit":"abc123","pull_request":"fictional/project#12","role":"reviewer","signed_at":"2026-11-13T10:00:00Z","source":"github"},"predicateType":"https://schemas.agent-ix.ai/attestation/approval/v1","subject":[{"digest":{"gitCommit":"abc123","gitTree":"def456","sha256":"0000000000000000000000000000000000000000000000000000000000000000"},"name":"fictional/project"}]}"#
    .as_bytes();
    const NO_SHA256_PAYLOAD: &[u8] = r#"{"_type":"https://in-toto.io/Statement/v1","predicate":{"approver":"github:12345","approver_name":"fixture-reviewer","head_commit":"fedcba","meaning":"approved","merged_commit":"abc123","pull_request":"fictional/project#12","role":"reviewer","signed_at":"2026-11-13T10:00:00Z","source":"github"},"predicateType":"https://schemas.agent-ix.ai/attestation/approval/v1","subject":[{"digest":{"gitCommit":"abc123","gitTree":"def456"},"name":"fictional/project"}]}"#
    .as_bytes();
    const BUNDLE: &str = "fixture-bundle";

    const TEST_OIDC_ISSUER: &str = crate::identifiers::GITHUB_ACTIONS_ISSUER;

    fn release_identity_document() -> String {
        serde_json::json!({
            "protocol": "engineering-assurance.workflow-identities/v1",
            "identities": [{
                "role": "release_attester",
                "issuer": TEST_OIDC_ISSUER,
                "repository": "agent-ix/engineering-assurance",
                "workflow_path": ".github/workflows/release-attestation.yml",
                "ref": "refs/tags/v1.2.3",
                "source_repository": "fictional/product",
                "source_workflow_path": ".github/workflows/release.yml",
                "provenance_workflow_path": ".github/workflows/native-release-build.yml",
                "event": "push",
                "source_ref_prefix": "refs/tags/v"
            }]
        })
        .to_string()
    }

    #[trace("FR-064-AC-13", "FR-064-AC-15", "FR-064-AC-31", "FR-068-AC-3")]
    #[test]
    fn workflow_identity_document_produces_exact_release_and_caller_policies() {
        let policy = release_identity_document();
        let document =
            WorkflowIdentityDocument::parse(policy.as_bytes()).expect("fixture policy is valid");
        let signer = document
            .signer_policy(
                WorkflowRole::ReleaseAttester,
                "agent-ix/engineering-assurance",
                ".github/workflows/release-attestation.yml",
                "refs/tags/v1.2.3",
                TransparencyRequirement::PublicLog,
            )
            .expect("exact signer entry exists");
        assert_eq!(
            signer.references,
            BTreeSet::from(["refs/tags/v1.2.3".to_owned()])
        );
        assert_eq!(signer.issuer, TEST_OIDC_ISSUER);
        let caller = document
            .source_policy(
                WorkflowRole::ReleaseAttester,
                "agent-ix/engineering-assurance",
                ".github/workflows/release-attestation.yml",
                "refs/tags/v1.2.3",
            )
            .expect("matching caller policy exists");
        let source_repository_uri = github_url("fictional/product");
        let build_config =
            github_url("fictional/product/.github/workflows/release.yml@refs/tags/v2.0.0");
        assert!(caller.matches(&AuthenticatedWorkflowClaims {
            source_repository_uri: Some(source_repository_uri.clone()),
            source_repository_ref: Some("refs/tags/v2.0.0".into()),
            build_config_uri: Some(build_config.clone()),
            build_trigger: Some("push".into()),
        }));
        assert!(!caller.matches(&AuthenticatedWorkflowClaims {
            source_repository_uri: Some(source_repository_uri),
            source_repository_ref: Some("refs/pull/9/merge".into()),
            build_config_uri: Some(build_config.replace("refs/tags/v2.0.0", "refs/pull/9/merge")),
            build_trigger: Some("push".into()),
        }));
        let source_signer = document
            .source_signer_policy(
                WorkflowRole::ReleaseAttester,
                "agent-ix/engineering-assurance",
                ".github/workflows/release-attestation.yml",
                "refs/tags/v1.2.3",
                "refs/tags/v2.0.0",
                TransparencyRequirement::PublicLog,
            )
            .expect("source workflow signer is derived from the protected caller policy");
        assert_eq!(source_signer.repository, "fictional/product");
        assert_eq!(
            source_signer.workflow_path,
            ".github/workflows/native-release-build.yml"
        );
        assert_eq!(
            source_signer.references,
            BTreeSet::from(["refs/tags/v2.0.0".to_owned()])
        );
        assert!(
            document
                .source_signer_policy(
                    WorkflowRole::ReleaseAttester,
                    "agent-ix/engineering-assurance",
                    ".github/workflows/release-attestation.yml",
                    "refs/tags/v1.2.3",
                    "refs/pull/9/merge",
                    TransparencyRequirement::PublicLog,
                )
                .is_none()
        );
    }

    #[trace("FR-064-AC-1", "FR-064-AC-9")]
    #[test]
    fn local_workflow_identity_requires_one_exact_protected_branch_ref() {
        let bytes = serde_json::json!({
            "protocol": "engineering-assurance.workflow-identities/v1",
            "identities": [{
                "role": "statement_writer",
                "issuer": TEST_OIDC_ISSUER,
                "repository": "fictional/product",
                "workflow_path": ".github/workflows/approval.yml",
                "ref": "refs/heads/main"
            }]
        })
        .to_string();
        let document =
            WorkflowIdentityDocument::parse(bytes.as_bytes()).expect("valid local identity");
        assert!(
            document
                .signer_policy(
                    WorkflowRole::StatementWriter,
                    "fictional/product",
                    ".github/workflows/approval.yml",
                    "refs/heads/main",
                    TransparencyRequirement::PublicLog,
                )
                .is_some()
        );
        assert!(
            document
                .signer_policy(
                    WorkflowRole::StatementWriter,
                    "fictional/product",
                    ".github/workflows/approval.yml",
                    "refs/pull/7/merge",
                    TransparencyRequirement::PublicLog,
                )
                .is_none()
        );
    }

    struct FixtureVerifier {
        payload: Vec<u8>,
        identity: String,
        issuer: String,
    }

    impl BundleVerifier for FixtureVerifier {
        fn verify(
            &self,
            payload: &[u8],
            bundle_json: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if bundle_json != BUNDLE || payload != self.payload {
                return Err(VerificationFailure::InvalidSignature);
            }
            let accepted = policy.references.iter().any(|reference| {
                github_url(format_args!(
                    "{}/{}@{}",
                    policy.repository, policy.workflow_path, reference
                )) == self.identity
            });
            if !accepted || policy.issuer != self.issuer {
                return Err(VerificationFailure::UntrustedSigner);
            }
            Ok(())
        }
    }

    #[trace("FR-064-AC-30")]
    #[test]
    fn an_execution_observer_prefix_entry_matches_only_literal_tag_prefixes() {
        let entry = |extra: &str| {
            format!(
                r#"{{"protocol":"engineering-assurance.workflow-identities/v1","identities":[{{"role":"execution_observer","issuer":"i","repository":"fictional/project","workflow_path":".github/workflows/o.yml","event":"push",{extra}}}]}}"#
            )
        };
        let document = WorkflowIdentityDocument::parse(
            entry(r#""source_ref_prefix":"refs/tags/v""#).as_bytes(),
        )
        .expect("prefix form parses");
        let policies = document.execution_observers(
            "fictional/project",
            "refs/heads/main",
            TransparencyRequirement::PublicLog,
        );
        let [policy] = policies.as_slice() else {
            panic!("one policy");
        };
        let identity =
            |reference: &str| sigstore_verify::SubjectAltName::Uri(policy.identity_uri(reference));
        assert!(policy.matches_identity(&identity("refs/tags/v1.0.0")));
        for reference in ["refs/tags/x1", "refs/heads/main", "refs/pull/3/merge"] {
            assert!(!policy.matches_identity(&identity(reference)));
        }
        let both = entry(r#""ref":"refs/heads/main","source_ref_prefix":"refs/tags/v""#);
        assert_eq!(
            WorkflowIdentityDocument::parse(both.as_bytes()).err(),
            Some(WorkflowIdentityPolicyError::InvalidEntry)
        );
        let neither = entry(r#""source_repository":null"#);
        assert!(WorkflowIdentityDocument::parse(neither.as_bytes()).is_err());
    }

    fn policy() -> WorkflowIdentityPolicy {
        WorkflowIdentityPolicy {
            repository: "fictional/project".to_owned(),
            workflow_path: ".github/workflows/attest.yml".to_owned(),
            references: ["refs/heads/main".to_owned()].into(),
            reference_prefixes: std::collections::BTreeSet::new(),
            issuer: GITHUB_ACTIONS_ISSUER.to_owned(),
            transparency: TransparencyRequirement::PublicLog,
        }
    }

    fn verifier() -> FixtureVerifier {
        let policy = policy();
        FixtureVerifier {
            payload: PAYLOAD.to_vec(),
            identity: policy.identity_uri("refs/heads/main"),
            issuer: policy.issuer,
        }
    }

    fn verifier_for(payload: &[u8], reference: &str) -> FixtureVerifier {
        let policy = policy();
        FixtureVerifier {
            payload: payload.to_vec(),
            identity: policy.identity_uri(reference),
            issuer: policy.issuer,
        }
    }

    struct ClaimsFixtureVerifier(AuthenticatedWorkflowClaims);

    impl BundleVerifier for ClaimsFixtureVerifier {
        fn verify(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Ok(())
        }

        fn verify_with_claims(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedWorkflowClaims>, VerificationFailure> {
            Ok(Some(self.0.clone()))
        }
    }

    fn release_source_claims() -> AuthenticatedWorkflowClaims {
        AuthenticatedWorkflowClaims {
            source_repository_uri: Some("https://github.com/agent-ix/quoin".to_owned()),
            source_repository_ref: Some("refs/tags/v1.2.3".to_owned()),
            build_config_uri: Some(
                "https://github.com/agent-ix/quoin/.github/workflows/release.yml@refs/tags/v1.2.3"
                    .to_owned(),
            ),
            build_trigger: Some("push".to_owned()),
        }
    }

    fn release_source_policy() -> SourceWorkflowPolicy {
        SourceWorkflowPolicy {
            repository: "agent-ix/quoin".to_owned(),
            workflow_path: ".github/workflows/release.yml".to_owned(),
            event: "push".to_owned(),
            source_ref: None,
            source_ref_prefix: Some("refs/tags/v".to_owned()),
        }
    }

    #[trace("FR-064-AC-13", "FR-064-AC-15", "FR-064-AC-31", "FR-068-AC-3")]
    #[test]
    #[trace("NFR-011-M-3")]
    fn reusable_workflow_claims_bind_source_repository_workflow_event_and_tag_ref() {
        let verifier = ClaimsFixtureVerifier(release_source_claims());
        let source_policy = release_source_policy();
        let subject = ExpectedSubject {
            kind: SubjectKind::Commit,
            value: "abc123",
        };
        assert_eq!(
            verify_statement_with_source(
                &verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                Some(&source_policy),
                subject,
            ),
            Ok(VerificationStatus::Verified)
        );

        let mut other_source = release_source_claims();
        other_source.source_repository_uri = Some("https://github.com/fictional/other".to_owned());
        let verifier = ClaimsFixtureVerifier(other_source);
        assert_eq!(
            verify_statement_with_source(
                &verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                Some(&source_policy),
                subject,
            ),
            Err(VerificationFailure::UntrustedSigner)
        );

        for (field, value) in [
            (
                "caller workflow",
                "https://github.com/agent-ix/quoin/.github/workflows/other.yml@refs/tags/v1.2.3",
            ),
            ("event", "schedule"),
            ("branch", "refs/heads/main"),
        ] {
            let mut claims = release_source_claims();
            match field {
                "caller workflow" => claims.build_config_uri = Some(value.to_owned()),
                "event" => claims.build_trigger = Some(value.to_owned()),
                _ => {
                    claims.source_repository_ref = Some(value.to_owned());
                    claims.build_config_uri = Some(format!(
                        "https://github.com/agent-ix/quoin/.github/workflows/release.yml@{value}",
                    ));
                }
            }
            let verifier = ClaimsFixtureVerifier(claims);
            assert_eq!(
                verify_statement_with_source(
                    &verifier,
                    PAYLOAD,
                    BUNDLE,
                    &policy(),
                    Some(&source_policy),
                    subject,
                ),
                Err(VerificationFailure::UntrustedSigner),
                "{field} must be rejected"
            );
        }
    }

    #[trace(
        "FR-064-AC-2",
        "FR-064-AC-3",
        "FR-064-AC-4",
        "FR-066-AC-8",
        "FR-068-AC-3"
    )]
    #[test]
    fn verifies_policy_and_git_subjects_and_rejects_mismatches() {
        let verifier = verifier();
        verifies_supported_subjects(&verifier);
        verifies_allowed_branch();
        rejects_untrusted_identities(&verifier);
        rejects_invalid_signatures_and_subjects(&verifier);
    }

    fn verifies_supported_subjects(verifier: &FixtureVerifier) {
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Commit,
                    value: "abc123",
                },
            ),
            Ok(VerificationStatus::Verified)
        );
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Sha256,
                    value: "1111111111111111111111111111111111111111111111111111111111111111",
                },
            ),
            Err(VerificationFailure::WrongSubject)
        );
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Tree,
                    value: "def456",
                },
            ),
            Ok(VerificationStatus::Verified)
        );
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Sha256,
                    value: "0000000000000000000000000000000000000000000000000000000000000000",
                },
            ),
            Ok(VerificationStatus::Verified)
        );
    }

    fn verifies_allowed_branch() {
        let allowed_refs = WorkflowIdentityPolicy {
            references: [
                "refs/heads/main".to_owned(),
                "refs/heads/release".to_owned(),
            ]
            .into(),
            ..policy()
        };
        let release_verifier = verifier_for(PAYLOAD, "refs/heads/release");
        assert_eq!(
            verify_statement(
                &release_verifier,
                PAYLOAD,
                BUNDLE,
                &allowed_refs,
                ExpectedSubject {
                    kind: SubjectKind::Commit,
                    value: "abc123",
                },
            ),
            Ok(VerificationStatus::Verified)
        );
    }

    fn rejects_untrusted_identities(verifier: &FixtureVerifier) {
        for changed in [
            WorkflowIdentityPolicy {
                workflow_path: ".github/workflows/other.yml".to_owned(),
                ..policy()
            },
            WorkflowIdentityPolicy {
                references: ["refs/heads/review".to_owned()].into(),
                reference_prefixes: std::collections::BTreeSet::new(),
                ..policy()
            },
            WorkflowIdentityPolicy {
                repository: "fictional/other".to_owned(),
                ..policy()
            },
        ] {
            assert_eq!(
                verify_statement(
                    verifier,
                    PAYLOAD,
                    BUNDLE,
                    &changed,
                    ExpectedSubject {
                        kind: SubjectKind::Commit,
                        value: "abc123",
                    },
                ),
                Err(VerificationFailure::UntrustedSigner)
            );
        }
    }

    fn rejects_invalid_signatures_and_subjects(verifier: &FixtureVerifier) {
        let mut changed_payload = PAYLOAD.to_vec();
        let changed_index = PAYLOAD
            .windows(b"abc123".len())
            .position(|window| window == b"abc123")
            .expect("fixture contains the git commit subject");
        changed_payload[changed_index] = b'z';
        assert_eq!(
            verify_statement(
                verifier,
                &changed_payload,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Commit,
                    value: "abc123",
                },
            ),
            Err(VerificationFailure::InvalidSignature)
        );
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Commit,
                    value: "different",
                },
            ),
            Err(VerificationFailure::WrongSubject)
        );
        assert_eq!(
            verify_statement(
                verifier,
                PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Tree,
                    value: "different-tree",
                },
            ),
            Err(VerificationFailure::WrongSubject)
        );
        let no_sha_verifier = verifier_for(NO_SHA256_PAYLOAD, "refs/heads/main");
        assert_eq!(
            verify_statement(
                &no_sha_verifier,
                NO_SHA256_PAYLOAD,
                BUNDLE,
                &policy(),
                ExpectedSubject {
                    kind: SubjectKind::Sha256,
                    value: "0000000000000000000000000000000000000000000000000000000000000000",
                },
            ),
            Err(VerificationFailure::WrongSubject)
        );
    }

    struct RejectingVerifier;

    impl BundleVerifier for RejectingVerifier {
        fn verify(
            &self,
            _payload: &[u8],
            _bundle_json: &str,
            _policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Err(VerificationFailure::InvalidSignature)
        }
    }

    #[derive(Default)]
    struct MissingOidcBackend {
        sign_calls: AtomicUsize,
        paths: Mutex<Vec<SigningPath>>,
        service_start_calls: Arc<AtomicUsize>,
        failures: Mutex<Vec<SigningFailure>>,
    }

    impl SigningBackend for MissingOidcBackend {
        fn sign(
            &self,
            _payload: &[u8],
            signing_path: SigningPath,
        ) -> Result<String, SigningFailure> {
            self.sign_calls.fetch_add(1, Ordering::Relaxed);
            self.paths
                .lock()
                .map_err(|_| SigningFailure::SigningFailed)?
                .push(signing_path);

            let service_start_calls = Arc::clone(&self.service_start_calls);
            let result = run_signing_thread(move || async move {
                sign_after_ambient_oidc(async { Ok(None) }, |_| {
                    service_start_calls.fetch_add(1, Ordering::Relaxed);
                    async { Ok::<String, SigningFailure>("fixture-bundle".to_owned()) }
                })
                .await
            });
            if let Err(failure) = &result {
                self.failures
                    .lock()
                    .map_err(|_| SigningFailure::SigningFailed)?
                    .push(*failure);
            }
            result
        }
    }

    struct PublicRepositoryLookup;

    impl VisibilityLookup for PublicRepositoryLookup {
        fn repo_visibility(&self, _repo: &str) -> Result<Visibility, LookupFailed> {
            Ok(Visibility::Public)
        }
    }

    fn public_path_proof(record: &PublicRecord) -> PublicPathProof<'_> {
        leak_check("fictional/publisher", record, &[], &PublicRepositoryLookup)
            .expect("fictional public repositories pass the leak check")
    }

    #[trace("FR-064-AC-3", "NFR-010-M-3")]
    #[test]
    fn rejecting_sigstore_verifier_rejects_policy_payload_and_subject_cases() {
        let verifier = RejectingVerifier;
        let mut tampered_payload = PAYLOAD.to_vec();
        let commit_offset = PAYLOAD
            .windows(b"abc123".len())
            .position(|window| window == b"abc123")
            .expect("fixture contains the git commit subject");
        tampered_payload[commit_offset] = b'z';
        let wrong_policy = WorkflowIdentityPolicy {
            repository: "fictional/untrusted".to_owned(),
            ..policy()
        };
        let wrong_workflow_policy = WorkflowIdentityPolicy {
            workflow_path: ".github/workflows/other.yml".to_owned(),
            ..policy()
        };
        let outside_ref_policy = WorkflowIdentityPolicy {
            references: ["refs/heads/release".to_owned()].into(),
            reference_prefixes: std::collections::BTreeSet::new(),
            ..policy()
        };
        let trusted_policy = policy();
        let cases = [
            (
                "valid commit subject",
                PAYLOAD,
                &trusted_policy,
                SubjectKind::Commit,
                "abc123",
            ),
            (
                "repository identity mismatch",
                PAYLOAD,
                &wrong_policy,
                SubjectKind::Commit,
                "abc123",
            ),
            (
                "workflow identity mismatch",
                PAYLOAD,
                &wrong_workflow_policy,
                SubjectKind::Commit,
                "abc123",
            ),
            (
                "signer reference outside policy",
                PAYLOAD,
                &outside_ref_policy,
                SubjectKind::Commit,
                "abc123",
            ),
            (
                "changed payload byte",
                tampered_payload.as_slice(),
                &trusted_policy,
                SubjectKind::Commit,
                "abc123",
            ),
            (
                "mismatching gitTree subject",
                PAYLOAD,
                &trusted_policy,
                SubjectKind::Tree,
                "different-tree",
            ),
            (
                "matching gitTree subject",
                PAYLOAD,
                &trusted_policy,
                SubjectKind::Tree,
                "def456",
            ),
            (
                "mismatching expected gitCommit",
                PAYLOAD,
                &trusted_policy,
                SubjectKind::Commit,
                "different-commit",
            ),
        ];
        for (case, payload, case_policy, kind, subject) in cases {
            assert_eq!(
                verify_statement(
                    &verifier,
                    payload,
                    BUNDLE,
                    case_policy,
                    ExpectedSubject {
                        kind,
                        value: subject,
                    },
                ),
                Err(VerificationFailure::InvalidSignature),
                "rejecting verifier must reject the {case} case before policy or subject comparison"
            );
        }
    }

    #[trace("FR-058-AC-1")]
    #[test]
    fn statement_serializes_as_plain_in_toto_v1_and_canonicalizes() {
        let statement: StatementV1 = serde_json::from_slice(PAYLOAD).expect("fixture parses");
        assert_eq!(statement.type_, STATEMENT_V1_TYPE);
        assert_eq!(
            statement.predicate_type,
            "https://schemas.agent-ix.ai/attestation/approval/v1"
        );
        assert_eq!(
            statement
                .predicate
                .keys()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
            [
                "approver",
                "approver_name",
                "head_commit",
                "merged_commit",
                "meaning",
                "pull_request",
                "role",
                "signed_at",
                "source",
            ]
            .into()
        );
        assert_eq!(statement.subject.len(), 1);
        assert_eq!(statement.subject[0].name, "fictional/project");
        assert_eq!(
            statement.subject[0]
                .digest
                .get("gitCommit")
                .map(String::as_str),
            Some("abc123")
        );
        assert_eq!(
            statement.canonical_bytes().expect("canonical bytes"),
            PAYLOAD
        );
    }

    #[trace("FR-058-AC-7")]
    #[test]
    fn ea105_signer_methods_fail_without_oidc_before_service_start() {
        let public_record = PublicRecord::from_json(
            r#"{"protocol":"engineering-assurance.record-public/v1","record_id":"11111111-1111-4111-8111-111111111111","kind":"change_record","subject":{"kind":"repo","id":"fictional/source"},"references":[],"hashes":{"private_form":"sha256:0000000000000000000000000000000000000000000000000000000000000000","subject_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},"verdicts":{"change_record":"recorded"},"timestamps":{"created":"2026-11-13T10:00:00Z"}}"#
            .as_bytes(),
        )
        .expect("fictional public form is valid");
        let proof = public_path_proof(&public_record);
        let backend = Arc::new(MissingOidcBackend::default());
        let signer = SigstoreSigner::with_backend(backend.clone());

        assert_eq!(
            Signer::sign_without_public_log(&signer, b"fictional canonical payload"),
            Err(SinkSigningFailed)
        );
        assert_eq!(
            Signer::sign_for_public_log(&signer, &proof),
            Err(SinkSigningFailed)
        );
        assert_eq!(backend.sign_calls.load(Ordering::Relaxed), 2);
        assert_eq!(
            *backend
                .paths
                .lock()
                .expect("signing paths remain available"),
            [SigningPath::NoPublicLog, SigningPath::PublicLog]
        );
        assert_eq!(backend.service_start_calls.load(Ordering::Relaxed), 0);
        assert_eq!(
            *backend
                .failures
                .lock()
                .expect("failure codes remain available"),
            [
                SigningFailure::AmbientOidcUnavailable,
                SigningFailure::AmbientOidcUnavailable,
            ]
        );
    }

    fn unsigned_bundle(content: (&str, Value)) -> sigstore_types::Bundle {
        let mut bundle = serde_json::json!({
            "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
            "verificationMaterial": {"certificate": {"rawBytes": "AA=="}, "tlogEntries": []},
        });
        bundle[content.0] = content.1;
        sigstore_types::Bundle::from_json(&bundle.to_string()).expect("bundle parses")
    }

    fn envelope_over(payload: &[u8]) -> sigstore_types::Bundle {
        unsigned_bundle((
            "dsseEnvelope",
            serde_json::json!({
                "payloadType": "application/vnd.in-toto+json",
                "payload": STANDARD.encode(payload),
                "signatures": [{"sig": "AA=="}],
            }),
        ))
    }

    #[trace("FR-064-AC-1")]
    #[test]
    fn a_dsse_bundle_is_bound_through_its_payload_and_a_subject_digest() {
        let with_digest = br#"{"subject":[{"digest":{"gitCommit":"abc","sha256":"0000000000000000000000000000000000000000000000000000000000000000"}}]}"#;
        let bundle = envelope_over(with_digest);
        assert!(signed_artifact(with_digest, &bundle).is_ok());
        assert_eq!(
            signed_artifact(b"other bytes", &bundle).err(),
            Some(VerificationFailure::InvalidSignature)
        );

        let commit_only = br#"{"subject":[{"digest":{"gitCommit":"abc"}}]}"#;
        assert_eq!(
            signed_artifact(commit_only, &envelope_over(commit_only)).err(),
            Some(VerificationFailure::InvalidStatement)
        );
    }

    #[trace("FR-064-AC-1")]
    #[test]
    fn a_message_signature_bundle_is_bound_to_the_payload_bytes() {
        let bundle = unsigned_bundle((
            "messageSignature",
            serde_json::json!({
                "messageDigest": {"algorithm": "SHA2_256", "digest": STANDARD.encode([0_u8; 32])},
                "signature": "AA==",
            }),
        ));
        let artifact = signed_artifact(b"signed bytes", &bundle).expect("artifact");
        assert!(
            matches!(artifact, sigstore_types::Artifact::Blob(bytes) if bytes == b"signed bytes")
        );
    }

    const FIXTURE_STATEMENT: &[u8] = br#"{"_type":"https://in-toto.io/Statement/v1","predicate":{},"predicateType":"fictional-predicate","subject":[{"digest":{"sha256":"0000000000000000000000000000000000000000000000000000000000000000"},"name":"fictional-subject"}]}"#;

    /// The child half of the test below: one private signing path, run with the
    /// parent's proxy in its environment.
    fn sign_privately_as_child(path: &str) {
        let part = |json: &str| URL_SAFE_NO_PAD.encode(json);
        let token = sigstore_sign::oidc::IdentityToken::from_jwt(&format!(
            "{}.{}.fixture",
            part(r#"{"alg":"none"}"#),
            part(r#"{"iss":"fictional-issuer","sub":"fictional-subject","exp":9999999999}"#),
        ))
        .expect("fixture token");
        let detect = async move { Ok(Some(token)) };
        let statement_path = path == "statement";
        let result = run_signing_thread(move || async move {
            if statement_path {
                sign_statement_without_public_log_with(FIXTURE_STATEMENT, detect).await
            } else {
                sign_private_payload_with(b"fictional payload", detect).await
            }
        });
        assert_eq!(result, Err(SigningFailure::SigningFailed));
    }

    /// Every outbound request of the child goes to a local proxy, which records
    /// the host asked for and refuses it.
    #[trace("FR-111-AC-7")]
    #[test]
    fn private_signing_contacts_only_the_github_instance() {
        const CHILD: &str = "EA_TEST_PRIVATE_SIGNING_PATH";
        if let Ok(path) = std::env::var(CHILD) {
            sign_privately_as_child(&path);
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").expect("local proxy");
        let proxy = listener.local_addr().expect("proxy address").to_string();
        let (contacted, contacts) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.expect("proxy connection");
                let mut reader = BufReader::new(connection.try_clone().expect("proxy reader"));
                let mut request = String::new();
                reader.read_line(&mut request).expect("request line");
                let mut header = String::new();
                while reader.read_line(&mut header).expect("request header") > 2 {
                    header.clear();
                }
                contacted.send(request).expect("test is listening");
                connection
                    .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                    .expect("refusal");
            }
        });
        for path in ["payload", "statement"] {
            let status = Command::new(std::env::current_exe().expect("test binary"))
                .arg("private_signing_contacts_only_the_github_instance")
                .env(CHILD, path)
                .env("HTTPS_PROXY", &proxy)
                .env("HTTP_PROXY", &proxy)
                .env("ALL_PROXY", &proxy)
                .env_remove("NO_PROXY")
                .env_remove("no_proxy")
                .env_remove("https_proxy")
                .env_remove("http_proxy")
                .env_remove("all_proxy")
                .status()
                .expect("child test run");
            assert!(status.success(), "{path}");
            let requests = contacts.try_iter().collect::<Vec<_>>();
            assert_eq!(
                requests,
                ["CONNECT fulcio.githubapp.com:443 HTTP/1.1\r\n"],
                "{path}"
            );
        }
        // Signing stops at the refused certificate, so the services it would
        // go on to are read from the instance's signing configuration.
        let services = sigstore_sign::SigningServices::from_embedded(SigstoreInstance::GitHub)
            .expect("signing configuration");
        let host = |url: &str| url.split('/').nth(2).map(str::to_owned);
        assert_eq!(
            services.tsa_url().and_then(host).as_deref(),
            Some("timestamp.githubapp.com")
        );
        assert_eq!(services.rekor_url(), None);
    }

    #[trace("FR-064-AC-1")]
    #[test]
    fn statements_are_signed_as_statements_and_bytes_as_bytes() {
        let backend = Arc::new(MissingOidcBackend::default());
        let signer = SigstoreSigner::with_backend(backend.clone());
        let _ = Signer::sign_statement_without_public_log(&signer, b"{}");
        let _ = Signer::sign_without_public_log(&signer, b"bytes");
        assert_eq!(
            *backend
                .paths
                .lock()
                .expect("signing paths remain available"),
            [SigningPath::NoPublicLogStatement, SigningPath::NoPublicLog]
        );
    }

    struct JsonBundleBackend;

    impl SigningBackend for JsonBundleBackend {
        fn sign(
            &self,
            payload: &[u8],
            _signing_path: SigningPath,
        ) -> Result<String, SigningFailure> {
            Ok(serde_json::json!({
                "kind": "fictional-sigstore-bundle",
                "payload": STANDARD.encode(payload),
            })
            .to_string())
        }
    }

    #[trace("FR-056-AC-4")]
    #[test]
    fn record_signing_encodes_the_json_bundle_as_base64_and_keeps_statement_bundles_json() {
        let record = PublicRecord::from_json(
            r#"{"protocol":"engineering-assurance.record-public/v1","record_id":"11111111-1111-4111-8111-111111111111","kind":"change_record","subject":{"kind":"repo","id":"fictional/source"},"references":[],"hashes":{"private_form":"sha256:0000000000000000000000000000000000000000000000000000000000000000","subject_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},"verdicts":{"change_record":"recorded"},"timestamps":{"created":"2026-11-13T10:00:00Z"}}"#
                .as_bytes(),
        )
        .expect("fictional public record is valid");
        let proof = public_path_proof(&record);
        let signer = SigstoreSigner::with_backend(Arc::new(JsonBundleBackend));
        let record_bundle = Signer::sign_for_public_log(&signer, &proof)
            .expect("record bundle is represented as padded base64");
        assert!(crate::record_sink::form::Signature::try_from(record_bundle.clone()).is_ok());
        assert_eq!(
            Signer::signed_payload(&signer, &record_bundle).expect("cached signed bytes"),
            proof.signed_bytes()
        );

        let statement_bytes = b"fictional canonical receipt statement";
        let statement_bundle = Signer::sign_statement_without_public_log(&signer, statement_bytes)
            .expect("statement bundle stays in Sigstore JSON form");
        assert!(statement_bundle.starts_with('{'));
        assert_eq!(
            Signer::signed_payload(&signer, &statement_bundle).expect("cached statement bytes"),
            statement_bytes
        );
    }

    #[trace("FR-064-AC-2", "FR-064-AC-3", "FR-064-AC-4")]
    #[test]
    fn verification_failure_codes_round_trip() {
        for (failure, expected_code) in [
            (VerificationFailure::InvalidSignature, "signature_invalid"),
            (VerificationFailure::UntrustedSigner, "untrusted_signer"),
            (VerificationFailure::WrongSubject, "wrong_subject"),
        ] {
            assert_eq!(failure.as_str(), expected_code);
            assert_eq!(VerificationFailure::from_code(expected_code), Some(failure));
        }
        for failure in SigningFailure::all() {
            assert_eq!(SigningFailure::from_code(failure.as_str()), Some(*failure));
        }
        assert_eq!(VerificationFailure::from_code("unknown"), None);
        assert_eq!(SigningFailure::from_code("unknown"), None);
    }
}
