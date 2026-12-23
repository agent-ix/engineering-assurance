// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-054 retained record semantics over the FR-107 object transport.

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    cloud_objects::{CloudObjects, Creation, EffectiveTarget},
    destination::ClientCloudDestination,
};
use engineering_assurance::{
    attestation_signing::{BundleVerifier, StatementV1, WorkflowIdentityPolicy},
    identifiers::STATEMENT_V1_TYPE,
    producer_execution::private_git_store::{
        ApprovalStatementIdentity, approval_statement_identity, receipt_input_path,
        statement_matches,
    },
    receipt_record::{ReceiptInput, ReceiptInputReadError, ReceiptInputReader, ReceiptInputWriter},
    record_sink::{
        config::SinkKind,
        form::{PrivateRecord, PublicRecord, RecordId, Reference},
        sink::{
            ApprovalStatementLookup, ApprovalStatementPublishOutcome, ApprovalStatementReadError,
            ApprovalStatementReader, PrivateStore, RetainedApprovalStatement, Signer, Status,
            StoreError, StorePreparation,
        },
    },
};

const PROTOCOL: &str = "engineering-assurance.cloud-terminal-outcome/v1";
const ENVELOPE_PROTOCOL: &str = "engineering-assurance.cloud-signed-outcome/v1";

/// The cloud service binds an outcome to its exact location as well as the
/// record. The inner evidence object's canonical bytes are the signed payload.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct OutcomeStatement {
    protocol: String,
    repository: String,
    destination: String,
    cloud_destination: String,
    effective_target: EffectiveTarget,
    record_id: RecordId,
    sink: SinkKind,
    status: Status,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SignedCloudOutcome {
    protocol: String,
    evidence: OutcomeStatement,
    signature_bundle: String,
}

#[derive(Serialize)]
struct RecordClaim {
    private_sha256: String,
    approval_index: Option<String>,
}

/// The retained forms of an authenticated, complete private record.
#[derive(Serialize)]
pub struct RetainedRecord {
    /// Full retained private form.
    pub private: PrivateRecord,
    /// Linked public-form evidence, if present for the terminal outcome.
    pub public: Option<PublicRecord>,
    signed_outcome: SignedCloudOutcome,
}

/// Cloud-backed private-store adapter. It is scoped to one repository and
/// one explicit destination, with the same publisher policy as the Git store.
pub struct CloudPrivateStore<'a> {
    objects: CloudObjects,
    runtime: tokio::runtime::Runtime,
    destination: String,
    cloud_destination: String,
    repository: &'a str,
    signer: Option<&'a dyn Signer>,
    verifier: &'a dyn BundleVerifier,
    publisher_policy: &'a WorkflowIdentityPolicy,
}

impl<'a> CloudPrivateStore<'a> {
    /// Connect to the configured customer destination. A read-only caller
    /// passes no signer. The caller supplies trusted record-publisher policy.
    ///
    /// # Errors
    /// Returns a store error for invalid destinations or unavailable providers.
    #[implements("FR-107-AC-1")]
    pub fn connect(
        destination: &str,
        cloud_destination: &str,
        repository: &'a str,
        signer: Option<&'a dyn Signer>,
        verifier: &'a dyn BundleVerifier,
        publisher_policy: &'a WorkflowIdentityPolicy,
    ) -> Result<Self, StoreError> {
        let target = ClientCloudDestination::parse(cloud_destination).map_err(|_| StoreError)?;
        Self::new(
            CloudObjects::connect(&target).map_err(|_| StoreError)?,
            destination,
            cloud_destination,
            repository,
            signer,
            verifier,
            publisher_policy,
        )
    }

    #[implements("FR-107-AC-1")]
    pub(crate) fn new(
        objects: CloudObjects,
        destination: &str,
        cloud_destination: &str,
        repository: &'a str,
        signer: Option<&'a dyn Signer>,
        verifier: &'a dyn BundleVerifier,
        publisher_policy: &'a WorkflowIdentityPolicy,
    ) -> Result<Self, StoreError> {
        Reference::repo(repository).map_err(|_| StoreError)?;
        Reference::repo(destination).map_err(|_| StoreError)?;
        if destination.eq_ignore_ascii_case(repository) {
            return Err(StoreError);
        }
        let cloud = ClientCloudDestination::parse(cloud_destination).map_err(|_| StoreError)?;
        if !objects.target().matches(&cloud) {
            return Err(StoreError);
        }
        Ok(Self {
            objects,
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| StoreError)?,
            destination: destination.to_owned(),
            cloud_destination: cloud_destination.to_owned(),
            repository,
            signer,
            verifier,
            publisher_policy,
        })
    }

    fn check_destination(&self, destination: &str) -> Result<(), StoreError> {
        if destination == self.destination {
            Ok(())
        } else {
            Err(StoreError)
        }
    }

    fn check_writer(&self, destination: &str) -> Result<(), StoreError> {
        self.check_destination(destination)?;
        self.signer.map(|_| ()).ok_or(StoreError)
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.runtime
            .block_on(self.objects.read(path))
            .map_err(|_| StoreError)
    }

    fn write_exact(&self, path: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.runtime
            .block_on(self.objects.write_exact(path, bytes))
            .map_err(|_| StoreError)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<Creation, StoreError> {
        self.runtime
            .block_on(self.objects.create(path, bytes))
            .map_err(|_| StoreError)
    }

    #[implements("FR-107-AC-1", "FR-107-AC-3")]
    fn record_path(&self, record_id: &RecordId) -> Result<String, StoreError> {
        Ok(format!(
            "{}{}{}/",
            self.namespace_prefix()?,
            record_prefix(self.repository)?,
            record_id.as_str()
        ))
    }

    #[implements("FR-107-AC-1")]
    fn namespace_prefix(&self) -> Result<String, StoreError> {
        let (owner, name) = self.destination.split_once('/').ok_or(StoreError)?;
        Ok(format!("stores/{}/{}/", hex(owner), hex(name)))
    }

    #[implements("FR-107-AC-3")]
    fn query_prefix(&self, pull_request: &str, merged_commit: &str) -> Result<String, StoreError> {
        let query = canonical(&[self.repository, pull_request, merged_commit])?;
        Ok(format!(
            "{}approval-index/{:x}/",
            self.namespace_prefix()?,
            Sha256::digest(query)
        ))
    }

    #[implements("FR-107-AC-3")]
    fn approval_index_key(&self, private: &PrivateRecord) -> Result<Option<String>, StoreError> {
        let Some((statement, _)) = approval_envelope(private)? else {
            return Ok(None);
        };
        let statement_bytes = statement.canonical_bytes().map_err(|_| StoreError)?;
        let (pull_request, merged_commit, subject_matches) =
            match approval_statement_identity(&statement_bytes, self.repository)? {
                ApprovalStatementIdentity::NotApproval => return Ok(None),
                ApprovalStatementIdentity::MalformedPredicate
                | ApprovalStatementIdentity::Approval {
                    pull_request: None, ..
                }
                | ApprovalStatementIdentity::Approval {
                    merged_commit: None,
                    ..
                } => return Err(StoreError),
                ApprovalStatementIdentity::Approval {
                    pull_request: Some(pull_request),
                    merged_commit: Some(merged_commit),
                    subject_matches,
                } => (pull_request, merged_commit, subject_matches),
            };
        receipt_input_path(self.repository, &pull_request).map_err(|_| StoreError)?;
        if merged_commit.is_empty() || !subject_matches {
            return Err(StoreError);
        }
        Ok(Some(format!(
            "{}{}.json",
            self.query_prefix(&pull_request, &merged_commit)?,
            private.record_id.as_str()
        )))
    }

    #[implements("FR-107-AC-2", "FR-107-AC-3")]
    fn claim_for(&self, private: &PrivateRecord, bytes: &[u8]) -> Result<RecordClaim, StoreError> {
        Ok(RecordClaim {
            private_sha256: format!("{:x}", Sha256::digest(bytes)),
            approval_index: self.approval_index_key(private)?,
        })
    }

    #[implements("FR-107-AC-3")]
    fn validate_binding(
        &self,
        path: &str,
        private: &PrivateRecord,
        claim: &RecordClaim,
    ) -> Result<(), StoreError> {
        if self.read(&format!("{path}claim.json"))?.as_deref() != Some(canonical(claim)?.as_slice())
        {
            return Err(StoreError);
        }
        if let Some(key) = &claim.approval_index
            && self.read(key)?.as_deref() != Some(canonical(&private.record_id)?.as_slice())
        {
            return Err(StoreError);
        }
        Ok(())
    }

    /// Claim the record identifier before creating an index. Competing private
    /// forms for the same identifier cannot claim different approval queries.
    /// Keep the index ahead of private creation so a lost private-create
    /// response leaves a visible incomplete entry for the claimed query.
    #[implements("FR-107-AC-2", "FR-107-AC-3")]
    fn prepare_private(&self, path: &str, private: &PrivateRecord) -> Result<Creation, StoreError> {
        let key = format!("{path}private.json");
        let bytes = canonical(private)?;
        let claim = self.claim_for(private, &bytes)?;
        if let Some(existing) = self.read(&key)? {
            if existing != bytes {
                return Err(StoreError);
            }
            self.validate_binding(path, private, &claim)?;
            return Ok(Creation::Existing);
        }
        self.write_exact(&format!("{path}claim.json"), &canonical(&claim)?)?;
        if let Some(index_key) = &claim.approval_index {
            self.write_exact(index_key, &canonical(&private.record_id)?)?;
        }
        let created = self.create(&key, &bytes)?;
        if created == Creation::Existing && self.read(&key)?.as_deref() != Some(bytes.as_slice()) {
            return Err(StoreError);
        }
        Ok(created)
    }

    #[implements("FR-107-AC-3")]
    fn private_form(&self, path: &str, record_id: &RecordId) -> Result<PrivateRecord, StoreError> {
        let bytes = self
            .read(&format!("{path}private.json"))?
            .ok_or(StoreError)?;
        let record = PrivateRecord::from_json(&bytes).map_err(|_| StoreError)?;
        if record.record_id != *record_id || canonical(&record)? != bytes {
            return Err(StoreError);
        }
        self.validate_binding(path, &record, &self.claim_for(&record, &bytes)?)?;
        Ok(record)
    }

    #[implements("FR-107-AC-3")]
    fn read_outcome(
        &self,
        path: &str,
        record_id: &RecordId,
    ) -> Result<Option<SignedCloudOutcome>, StoreError> {
        let Some(bytes) = self.read(&format!("{path}outcome.json"))? else {
            return Ok(None);
        };
        verified_outcome_bytes(
            &bytes,
            OutcomeBinding {
                record_id,
                repository: self.repository,
                destination: &self.destination,
                cloud_destination: &self.cloud_destination,
                effective_target: self.objects.target(),
            },
            self.verifier,
            self.publisher_policy,
        )
        .map(Some)
    }

    fn read_public(
        &self,
        path: &str,
        outcome: &OutcomeStatement,
    ) -> Result<Option<PublicRecord>, StoreError> {
        validate_public_state(
            self.read(&format!("{path}public.json"))?.as_deref(),
            outcome,
        )
    }

    /// Return only a complete record and its verified terminal outcome.
    ///
    /// # Errors
    /// Returns a store failure for missing, malformed or untrusted retained evidence.
    #[implements("FR-107-AC-3", "FR-107-AC-5")]
    pub fn read_record(&self, record_id: &RecordId) -> Result<RetainedRecord, StoreError> {
        let path = self.record_path(record_id)?;
        let private = self.private_form(&path, record_id)?;
        let signed_outcome = self.read_outcome(&path, record_id)?.ok_or(StoreError)?;
        let public = self.read_public(&path, &signed_outcome.evidence)?;
        Ok(RetainedRecord {
            private,
            public,
            signed_outcome,
        })
    }
}

impl PrivateStore for CloudPrivateStore<'_> {
    #[implements("FR-107-AC-2", "FR-107-AC-3")]
    fn write_private(&self, destination: &str, private: &PrivateRecord) -> Result<(), StoreError> {
        self.check_writer(destination)?;
        let path = self.record_path(&private.record_id)?;
        self.prepare_private(&path, private).map(|_| ())
    }

    #[implements("FR-107-AC-2", "FR-107-AC-3")]
    fn prepare_record(
        &self,
        destination: &str,
        private: &PrivateRecord,
        public: &PublicRecord,
        sink: SinkKind,
    ) -> Result<StorePreparation, StoreError> {
        self.check_writer(destination)?;
        if sink != SinkKind::PrivateStore
            || private.record_id != public.record_id
            || public.subject.reference().id() != self.repository
        {
            return Err(StoreError);
        }
        let path = self.record_path(&private.record_id)?;
        match self.prepare_private(&path, private)? {
            Creation::Created => {
                if self.read(&format!("{path}public.json"))?.is_some()
                    || self.read(&format!("{path}outcome.json"))?.is_some()
                {
                    return Ok(StorePreparation::OutcomeIncomplete);
                }
                Ok(StorePreparation::NewRecord)
            }
            Creation::Existing => {
                let Ok(Some(outcome)) = self.read_outcome(&path, &private.record_id) else {
                    return Ok(StorePreparation::OutcomeIncomplete);
                };
                if self.read_public(&path, &outcome.evidence).is_err() {
                    return Ok(StorePreparation::OutcomeIncomplete);
                }
                if outcome.evidence.sink != sink {
                    return Err(StoreError);
                }
                Ok(match outcome.evidence.status {
                    Status::Published => StorePreparation::AlreadyPublished,
                    Status::Refused => StorePreparation::AlreadyRefused,
                    Status::Discarded => return Err(StoreError),
                })
            }
        }
    }

    #[implements("FR-107-AC-3", "FR-107-CON-1")]
    fn write_public(&self, destination: &str, public: &PublicRecord) -> Result<(), StoreError> {
        self.check_writer(destination)?;
        if public.subject.reference().id() != self.repository || public.signature.is_none() {
            return Err(StoreError);
        }
        let path = self.record_path(&public.record_id)?;
        self.private_form(&path, &public.record_id)?;
        let key = format!("{path}public.json");
        let bytes = public.entry_bytes().map_err(|_| StoreError)?;
        if let Some(terminal) = self.read_outcome(&path, &public.record_id)? {
            self.read_public(&path, &terminal.evidence)?;
            return if self.read(&key)?.as_deref() == Some(bytes.as_slice()) {
                Ok(())
            } else {
                Err(StoreError)
            };
        }
        self.write_exact(&key, &bytes)
    }

    #[implements("FR-107-AC-3", "FR-107-CON-1")]
    fn write_publish_outcome(
        &self,
        destination: &str,
        record_id: &RecordId,
        sink: SinkKind,
        outcome: ApprovalStatementPublishOutcome,
    ) -> Result<(), StoreError> {
        self.check_writer(destination)?;
        let path = self.record_path(record_id)?;
        self.private_form(&path, record_id)?;
        if sink != SinkKind::PrivateStore {
            return Err(StoreError);
        }
        let expected = OutcomeStatement {
            protocol: PROTOCOL.to_owned(),
            repository: self.repository.to_owned(),
            destination: self.destination.clone(),
            cloud_destination: self.cloud_destination.clone(),
            effective_target: self.objects.target().clone(),
            record_id: record_id.clone(),
            sink,
            status: match outcome {
                ApprovalStatementPublishOutcome::Published => Status::Published,
                ApprovalStatementPublishOutcome::Refused => Status::Refused,
            },
        };
        self.read_public(&path, &expected)?;
        if let Some(stored) = self.read_outcome(&path, record_id)? {
            return if stored.evidence == expected {
                Ok(())
            } else {
                Err(StoreError)
            };
        }
        let signer = self.signer.ok_or(StoreError)?;
        let envelope =
            signed_outcome_bytes(&expected, signer, self.verifier, self.publisher_policy)?;
        match self.create(&format!("{path}outcome.json"), &envelope)? {
            Creation::Created => Ok(()),
            Creation::Existing => {
                let stored = self.read_outcome(&path, record_id)?.ok_or(StoreError)?;
                if stored.evidence != expected {
                    return Err(StoreError);
                }
                self.read_public(&path, &stored.evidence)?;
                Ok(())
            }
        }
    }
}

impl ApprovalStatementReader for CloudPrivateStore<'_> {
    #[implements("FR-107-AC-3")]
    fn lookup_approval_statements(
        &self,
        destination: &str,
        lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        self.check_destination(destination)
            .map_err(|_| ApprovalStatementReadError)?;
        if lookup.repository != self.repository {
            return Err(ApprovalStatementReadError);
        }
        let prefix = self
            .query_prefix(lookup.merged_pull_request, lookup.merged_commit)
            .map_err(|_| ApprovalStatementReadError)?;
        let keys = self
            .runtime
            .block_on(self.objects.list(&prefix))
            .map_err(|_| ApprovalStatementReadError)?;
        let mut statements = Vec::new();
        for key in keys {
            let id = key
                .strip_prefix(&prefix)
                .and_then(|tail| tail.strip_suffix(".json"))
                .ok_or(ApprovalStatementReadError)?;
            let record_id =
                RecordId::try_from(id.to_owned()).map_err(|_| ApprovalStatementReadError)?;
            if self
                .read(&key)
                .map_err(|_| ApprovalStatementReadError)?
                .as_deref()
                != Some(
                    canonical(&record_id)
                        .map_err(|_| ApprovalStatementReadError)?
                        .as_slice(),
                )
            {
                return Err(ApprovalStatementReadError);
            }
            let record = self
                .read_record(&record_id)
                .map_err(|_| ApprovalStatementReadError)?;
            let (statement, signature_bundle) = approval_envelope(&record.private)
                .map_err(|_| ApprovalStatementReadError)?
                .ok_or(ApprovalStatementReadError)?;
            let statement_bytes = statement
                .canonical_bytes()
                .map_err(|_| ApprovalStatementReadError)?;
            if !statement_matches(
                &statement_bytes,
                lookup.repository,
                lookup.merged_pull_request,
                lookup.merged_commit,
            )
            .map_err(|_| ApprovalStatementReadError)?
            {
                return Err(ApprovalStatementReadError);
            }
            statements.push(RetainedApprovalStatement {
                statement_bytes,
                signature_bundle: signature_bundle.to_owned(),
                publish_outcome: match record.signed_outcome.evidence.status {
                    Status::Published => ApprovalStatementPublishOutcome::Published,
                    Status::Refused => ApprovalStatementPublishOutcome::Refused,
                    Status::Discarded => return Err(ApprovalStatementReadError),
                },
            });
        }
        Ok(statements)
    }
}

impl ReceiptInputReader for CloudPrivateStore<'_> {
    #[implements("FR-107-AC-3")]
    fn read_receipt_input(
        &self,
        destination: &str,
        repository: &str,
        merged_pull_request: &str,
    ) -> Result<Option<Vec<u8>>, ReceiptInputReadError> {
        self.check_destination(destination)
            .map_err(|_| ReceiptInputReadError)?;
        if repository != self.repository {
            return Err(ReceiptInputReadError);
        }
        let key = format!(
            "{}{}",
            self.namespace_prefix().map_err(|_| ReceiptInputReadError)?,
            receipt_input_path(repository, merged_pull_request)?
        );
        let Some(bytes) = self.read(&key).map_err(|_| ReceiptInputReadError)? else {
            return Ok(None);
        };
        let input =
            ReceiptInput::parse(&bytes, merged_pull_request).map_err(|_| ReceiptInputReadError)?;
        if canonical(&input).map_err(|_| ReceiptInputReadError)? != bytes {
            return Err(ReceiptInputReadError);
        }
        Ok(Some(bytes))
    }
}

impl ReceiptInputWriter for CloudPrivateStore<'_> {
    #[implements("FR-107-AC-3")]
    fn write_receipt_input(
        &self,
        destination: &str,
        repository: &str,
        merged_pull_request: &str,
        input: &ReceiptInput,
    ) -> Result<(), ReceiptInputReadError> {
        self.check_writer(destination)
            .map_err(|_| ReceiptInputReadError)?;
        if repository != self.repository {
            return Err(ReceiptInputReadError);
        }
        let bytes = canonical(input).map_err(|_| ReceiptInputReadError)?;
        ReceiptInput::parse(&bytes, merged_pull_request).map_err(|_| ReceiptInputReadError)?;
        let key = format!(
            "{}{}",
            self.namespace_prefix().map_err(|_| ReceiptInputReadError)?,
            receipt_input_path(repository, merged_pull_request)?
        );
        self.write_exact(&key, &bytes)
            .map_err(|_| ReceiptInputReadError)
    }
}

fn canonical(value: &impl Serialize) -> Result<Vec<u8>, StoreError> {
    serde_json_canonicalizer::to_vec(value).map_err(|_| StoreError)
}

#[implements("FR-107-AC-3")]
fn approval_envelope(private: &PrivateRecord) -> Result<Option<(StatementV1, &str)>, StoreError> {
    let Some(value) = private.statement.as_ref() else {
        return Ok(None);
    };
    let envelope = value
        .as_object()
        .filter(|object| object.len() == 2)
        .ok_or(StoreError)?;
    let statement = serde_json::from_value(envelope.get("statement").cloned().ok_or(StoreError)?)
        .map_err(|_| StoreError)?;
    let signature_bundle = envelope
        .get("signature_bundle")
        .and_then(serde_json::Value::as_str)
        .ok_or(StoreError)?;
    Ok(Some((statement, signature_bundle)))
}

/// Verify the cloud service's terminal outcome and its location binding.
#[derive(Clone, Copy)]
struct OutcomeBinding<'a> {
    record_id: &'a RecordId,
    repository: &'a str,
    destination: &'a str,
    cloud_destination: &'a str,
    effective_target: &'a EffectiveTarget,
}

#[implements("FR-107-AC-3")]
fn verified_outcome_bytes(
    bytes: &[u8],
    binding: OutcomeBinding<'_>,
    verifier: &dyn BundleVerifier,
    publisher_policy: &WorkflowIdentityPolicy,
) -> Result<SignedCloudOutcome, StoreError> {
    let envelope: SignedCloudOutcome = serde_json::from_slice(bytes).map_err(|_| StoreError)?;
    if envelope.protocol != ENVELOPE_PROTOCOL || canonical(&envelope)? != bytes {
        return Err(StoreError);
    }
    let statement = &envelope.evidence;
    if statement.protocol != PROTOCOL
        || statement.record_id != *binding.record_id
        || statement.repository != binding.repository
        || statement.destination != binding.destination
        || statement.cloud_destination != binding.cloud_destination
        || statement.effective_target != *binding.effective_target
        || statement.sink != SinkKind::PrivateStore
        || statement.status == Status::Discarded
    {
        return Err(StoreError);
    }
    verifier
        .verify(
            &canonical(statement)?,
            &envelope.signature_bundle,
            publisher_policy,
        )
        .map_err(|_| StoreError)?;
    Ok(envelope)
}

/// Build a signed outcome using the existing delegated record-publisher role.
#[implements("FR-107-AC-3")]
fn signed_outcome_bytes(
    statement: &OutcomeStatement,
    signer: &dyn Signer,
    verifier: &dyn BundleVerifier,
    publisher_policy: &WorkflowIdentityPolicy,
) -> Result<Vec<u8>, StoreError> {
    let statement_bytes = canonical(statement)?;
    let signature_bundle = signer
        .sign_without_public_log(&statement_bytes)
        .map_err(|_| StoreError)?;
    if signer
        .signed_payload(&signature_bundle)
        .map_err(|_| StoreError)?
        != statement_bytes
    {
        return Err(StoreError);
    }
    verifier
        .verify(&statement_bytes, &signature_bundle, publisher_policy)
        .map_err(|_| StoreError)?;
    canonical(&SignedCloudOutcome {
        protocol: ENVELOPE_PROTOCOL.to_owned(),
        evidence: statement.clone(),
        signature_bundle,
    })
}

/// Validate the shared public-form state against a verified terminal outcome.
#[implements("FR-107-AC-3")]
fn validate_public_state(
    bytes: Option<&[u8]>,
    outcome: &OutcomeStatement,
) -> Result<Option<PublicRecord>, StoreError> {
    match (outcome.sink, outcome.status, bytes) {
        (SinkKind::PrivateStore, Status::Refused, None) => Ok(None),
        (SinkKind::PublicLog | SinkKind::None, _, _)
        | (_, Status::Discarded, _)
        | (SinkKind::PrivateStore, Status::Published, None) => Err(StoreError),
        (SinkKind::PrivateStore, _, Some(bytes)) => {
            let public = PublicRecord::from_json(bytes).map_err(|_| StoreError)?;
            if public.entry_bytes().map_err(|_| StoreError)? != bytes
                || public.record_id != outcome.record_id
                || public.subject.reference().id() != outcome.repository
                || public.signature.is_none()
            {
                return Err(StoreError);
            }
            Ok(Some(public))
        }
    }
}

fn hex(value: &str) -> String {
    use std::fmt::Write as _;
    let mut output = String::with_capacity(value.len().saturating_mul(2));
    for byte in value.bytes() {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn record_prefix(repository: &str) -> Result<String, StoreError> {
    Reference::repo(repository).map_err(|_| StoreError)?;
    let (owner, name) = repository.split_once('/').ok_or(StoreError)?;
    Ok(format!("records/{}/{}/", hex(owner), hex(name)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use engineering_assurance::{
        attestation_signing::{TransparencyRequirement, VerificationFailure},
        record_sink::{
            form::{Record, Signature},
            leak::PublicPathProof,
            sink::SigningFailed,
        },
    };
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;
    use serde_json::json;
    use std::{collections::BTreeSet, sync::Arc};

    pub(crate) const DESTINATION: &str = "fictional/evidence";
    pub(crate) const CLOUD_DESTINATION: &str = "s3://fictional-client-records";
    pub(crate) const REPOSITORY: &str = "fictional/ledger";
    pub(crate) const RECORD_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e34";
    const MERGED_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    pub(crate) const PULL_REQUEST: &str = "fictional/ledger#42";

    pub(crate) struct FixtureSignatures;

    impl Signer for FixtureSignatures {
        fn sign_for_public_log(&self, _: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }
        fn sign_without_public_log(&self, canonical: &[u8]) -> Result<String, SigningFailed> {
            Ok(fixture_bundle(canonical))
        }
        fn sign_record_without_public_log(&self, bytes: &[u8]) -> Result<String, SigningFailed> {
            Ok(STANDARD.encode(fixture_bundle(bytes)))
        }
        fn signed_payload(&self, bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            let json = if bundle.starts_with('{') {
                bundle.to_owned()
            } else {
                self.verification_bundle(bundle)?
            };
            let bundle: serde_json::Value =
                serde_json::from_str(&json).map_err(|_| SigningFailed)?;
            STANDARD
                .decode(bundle["payload"].as_str().ok_or(SigningFailed)?)
                .map_err(|_| SigningFailed)
        }
        fn verification_bundle(&self, bundle: &str) -> Result<String, SigningFailed> {
            let decoded = STANDARD.decode(bundle).map_err(|_| SigningFailed)?;
            String::from_utf8(decoded).map_err(|_| SigningFailed)
        }
    }

    /// Bundle JSON in the shape boundaries of the real signer: statements keep
    /// it as is, and a public form keeps its base64.
    fn fixture_bundle(payload: &[u8]) -> String {
        json!({"payload": STANDARD.encode(payload)}).to_string()
    }

    impl BundleVerifier for FixtureSignatures {
        fn verify(
            &self,
            payload: &[u8],
            bundle: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if policy.repository == REPOSITORY && fixture_bundle(payload) == bundle {
                Ok(())
            } else {
                Err(VerificationFailure::InvalidSignature)
            }
        }
    }

    pub(crate) fn publisher_policy() -> WorkflowIdentityPolicy {
        WorkflowIdentityPolicy {
            repository: REPOSITORY.into(),
            workflow_path: ".github/workflows/publish.yml".into(),
            references: BTreeSet::from(["refs/heads/main".into()]),
            reference_prefixes: BTreeSet::new(),
            issuer: "https://token.actions.githubusercontent.com".into(),
            transparency: TransparencyRequirement::TimestampOnly,
        }
    }

    pub(crate) fn approval_record() -> Record {
        approval_record_for(PULL_REQUEST)
    }

    pub(crate) fn approval_record_for(pull_request: &str) -> Record {
        approval_record_with_id(RECORD_ID, pull_request)
    }

    fn approval_record_with_id(record_id: &str, pull_request: &str) -> Record {
        let statement = json!({
            "_type": STATEMENT_V1_TYPE,
            "subject": [{"name": REPOSITORY, "digest": {"gitCommit": MERGED_COMMIT}}],
            "predicateType": "https://schemas.agent-ix.ai/attestation/approval/v1",
            "predicate": {"pull_request": pull_request, "merged_commit": MERGED_COMMIT}
        });
        let public = PublicRecord::from_json(&serde_json::to_vec(&json!({
            "protocol":"engineering-assurance.record-public/v1",
            "record_id":record_id,
            "kind":"approval",
            "subject":{"kind":"repo","id":REPOSITORY},
            "references":[],
            "hashes":{"statement":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"},
            "verdicts":{"approval":"satisfied"},
            "timestamps":{"created":"2026-12-01T10:00:00Z"}
        })).unwrap()).unwrap();
        let mut private = PrivateRecord::new(public.record_id.clone());
        private.ticket_text = Some("Fictional private change evidence".into());
        private.statement = Some(
            json!({"statement": statement, "signature_bundle": STANDARD.encode(canonical(&statement).unwrap())}),
        );
        Record::new(public, private).unwrap()
    }

    fn signed_public(record: &Record) -> PublicRecord {
        let mut public = record.public().clone();
        let signature = FixtureSignatures
            .sign_record_without_public_log(&public.signed_bytes().unwrap())
            .unwrap();
        public.signature = Some(Signature::try_from(signature).unwrap());
        public
    }

    pub(crate) fn finish(store: &CloudPrivateStore<'_>, record: &Record) {
        finish_as(store, record, ApprovalStatementPublishOutcome::Published);
    }

    pub(crate) fn finish_as(
        store: &CloudPrivateStore<'_>,
        record: &Record,
        outcome: ApprovalStatementPublishOutcome,
    ) {
        store
            .write_public(DESTINATION, &signed_public(record))
            .unwrap();
        store
            .write_publish_outcome(DESTINATION, record.id(), SinkKind::PrivateStore, outcome)
            .unwrap();
    }

    pub(crate) fn memory_store(
        objects: CloudObjects,
        policy: &WorkflowIdentityPolicy,
    ) -> CloudPrivateStore<'_> {
        CloudPrivateStore::new(
            objects,
            DESTINATION,
            CLOUD_DESTINATION,
            REPOSITORY,
            Some(&FixtureSignatures),
            &FixtureSignatures,
            policy,
        )
        .unwrap()
    }

    #[test]
    #[trace("FR-107-AC-2")]
    fn two_cloud_preparations_never_both_authorize_a_sink_call() {
        let objects = CloudObjects::from_provider(Arc::new(InMemory::new()));
        let barrier = std::sync::Barrier::new(2);
        let prepare = |objects: CloudObjects| {
            let policy = publisher_policy();
            let store = memory_store(objects, &policy);
            let record = approval_record();
            barrier.wait();
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore,
                )
                .unwrap()
        };
        let outcomes = std::thread::scope(|scope| {
            let first = scope.spawn(|| prepare(objects.clone()));
            let second = scope.spawn(|| prepare(objects.clone()));
            (first.join().unwrap(), second.join().unwrap())
        });
        assert!(matches!(
            outcomes,
            (
                StorePreparation::NewRecord,
                StorePreparation::OutcomeIncomplete
            ) | (
                StorePreparation::OutcomeIncomplete,
                StorePreparation::NewRecord
            )
        ));
    }

    #[test]
    #[trace("FR-107-AC-2", "FR-107-AC-3")]
    fn concurrent_conflicting_queries_for_one_record_id_leave_only_the_winning_index() {
        use crate::cloud_objects::tests::FaultStore;

        let other_query = "fictional/ledger#43";
        let first = approval_record_for(PULL_REQUEST);
        let second = approval_record_for(other_query);
        for direct_write in [false, true] {
            let provider = Arc::new(FaultStore::race_private_reads());
            let objects = CloudObjects::from_provider(provider.clone());
            let policy = publisher_policy();
            let prepare = |record: &Record, direct: bool| {
                let store = memory_store(objects.clone(), &policy);
                if direct {
                    store.write_private(DESTINATION, record.private())
                } else {
                    let preparation = store.prepare_record(
                        DESTINATION,
                        record.private(),
                        record.public(),
                        SinkKind::PrivateStore,
                    )?;
                    assert_eq!(preparation, StorePreparation::NewRecord);
                    Ok(())
                }
            };
            let (winner, winner_query, loser, loser_query) = std::thread::scope(|scope| {
                let first_result = scope.spawn(|| prepare(&first, false));
                let second_result = scope.spawn(|| prepare(&second, direct_write));
                match (first_result.join().unwrap(), second_result.join().unwrap()) {
                    (Ok(()), Err(_)) => (&first, PULL_REQUEST, &second, other_query),
                    (Err(_), Ok(())) => (&second, other_query, &first, PULL_REQUEST),
                    results => panic!("one claimed record must win: {results:?}"),
                }
            });
            assert_eq!(provider.private_creates(), 1);
            let store = memory_store(objects, &policy);
            let loser_key = store.approval_index_key(loser.private()).unwrap().unwrap();
            assert_eq!(store.read(&loser_key).unwrap(), None);
            assert_eq!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(loser_query))
                    .unwrap(),
                []
            );
            assert!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(winner_query))
                    .is_err()
            );
            finish(&store, winner);
            assert_eq!(
                &store.read_record(winner.id()).unwrap().private,
                winner.private()
            );
            let found = store
                .lookup_approval_statements(DESTINATION, lookup(winner_query))
                .unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(
                found[0].publish_outcome,
                ApprovalStatementPublishOutcome::Published
            );
            assert_eq!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(loser_query))
                    .unwrap(),
                []
            );
        }
    }

    #[test]
    #[trace("FR-107-AC-2", "FR-107-AC-3")]
    fn missing_or_mismatched_record_claim_fails_closed() {
        use object_store::{ObjectStoreExt, path::Path};
        let record = approval_record();
        let policy = publisher_policy();
        for replace in [false, true] {
            let provider = Arc::new(InMemory::new());
            let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
            assert_eq!(
                store
                    .prepare_record(
                        DESTINATION,
                        record.private(),
                        record.public(),
                        SinkKind::PrivateStore
                    )
                    .unwrap(),
                StorePreparation::NewRecord
            );
            finish(&store, &record);
            let claim_path = Path::parse(format!(
                "{}claim.json",
                store.record_path(record.id()).unwrap()
            ))
            .unwrap();
            store.runtime.block_on(async {
                if replace {
                    provider
                        .put(&claim_path, b"{}".to_vec().into())
                        .await
                        .unwrap();
                } else {
                    provider.delete(&claim_path).await.unwrap();
                }
            });
            assert!(store.read_record(record.id()).is_err());
            assert!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
                    .is_err()
            );
            assert!(
                store
                    .prepare_record(
                        DESTINATION,
                        record.private(),
                        record.public(),
                        SinkKind::PrivateStore
                    )
                    .is_err()
            );
            assert!(store.write_private(DESTINATION, record.private()).is_err());
        }
    }

    #[test]
    #[trace("FR-107-AC-2", "FR-107-AC-3", "FR-107-CON-1")]
    fn cloud_prepare_replay_and_approval_lookup_preserve_exact_forms() {
        let objects = CloudObjects::from_provider(Arc::new(InMemory::new()));
        let policy = publisher_policy();
        let store = memory_store(objects.clone(), &policy);
        let record = approval_record();
        let other = memory_store(objects, &policy);
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        assert_eq!(
            other
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::OutcomeIncomplete
        );
        assert!(store.read_record(record.id()).is_err());
        finish(&store, &record);
        let snapshot = store.read_record(record.id()).unwrap();
        assert_eq!(&snapshot.private, record.private());
        assert!(snapshot.public.is_some());
        assert_eq!(
            other
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::AlreadyPublished
        );
        finish(&other, &record);
        assert_eq!(
            canonical(&snapshot).unwrap(),
            canonical(&other.read_record(record.id()).unwrap()).unwrap()
        );
        let mut conflicting = record.private().clone();
        conflicting.ticket_text = Some("Conflicting data".into());
        assert!(
            other
                .prepare_record(
                    DESTINATION,
                    &conflicting,
                    record.public(),
                    SinkKind::PrivateStore
                )
                .is_err()
        );
        assert!(
            other
                .write_publish_outcome(
                    DESTINATION,
                    record.id(),
                    SinkKind::PrivateStore,
                    ApprovalStatementPublishOutcome::Refused
                )
                .is_err()
        );
        assert!(
            other
                .prepare_record(
                    "fictional/unconfigured",
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .is_err()
        );
        let found = other
            .lookup_approval_statements(
                DESTINATION,
                ApprovalStatementLookup {
                    repository: REPOSITORY,
                    merged_pull_request: PULL_REQUEST,
                    merged_commit: MERGED_COMMIT,
                    merged_commit_sha256: "unused-by-retention-query",
                },
            )
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].publish_outcome,
            ApprovalStatementPublishOutcome::Published
        );
        assert_eq!(
            found[0].statement_bytes,
            canonical(&record.private().statement.as_ref().unwrap()["statement"]).unwrap()
        );
    }

    #[test]
    #[trace("FR-107-AC-3")]
    fn outcome_requires_the_trusted_repository_namespace_and_cloud_destination() {
        let objects = CloudObjects::from_provider(Arc::new(InMemory::new()));
        let policy = publisher_policy();
        let store = memory_store(objects.clone(), &policy);
        let record = approval_record();
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        finish(&store, &record);
        let snapshot = store.read_record(record.id()).unwrap();
        let other_destination = CloudPrivateStore::new(
            objects.clone(),
            DESTINATION,
            "s3://different-client",
            REPOSITORY,
            Some(&FixtureSignatures),
            &FixtureSignatures,
            &policy,
        );
        assert!(other_destination.is_err());
        let other_namespace = CloudPrivateStore::new(
            objects.clone(),
            "fictional/other-evidence",
            CLOUD_DESTINATION,
            REPOSITORY,
            Some(&FixtureSignatures),
            &FixtureSignatures,
            &policy,
        )
        .unwrap();
        assert!(other_namespace.read_record(record.id()).is_err());
        assert_eq!(
            other_namespace
                .prepare_record(
                    "fictional/other-evidence",
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        let proof = canonical(&snapshot.signed_outcome).unwrap();
        let binding = OutcomeBinding {
            record_id: record.id(),
            repository: REPOSITORY,
            destination: DESTINATION,
            cloud_destination: CLOUD_DESTINATION,
            effective_target: objects.target(),
        };
        let wrong_target = EffectiveTarget {
            host: "other.invalid".into(),
            ..objects.target().clone()
        };
        for wrong in [
            OutcomeBinding {
                repository: "fictional/different",
                ..binding
            },
            OutcomeBinding {
                destination: "fictional/other-evidence",
                ..binding
            },
            OutcomeBinding {
                effective_target: &wrong_target,
                ..binding
            },
        ] {
            assert!(verified_outcome_bytes(&proof, wrong, &FixtureSignatures, &policy).is_err());
        }
    }

    #[test]
    #[trace("FR-107-AC-3", "FR-107-AC-5")]
    fn read_only_store_cannot_write_and_untrusted_signer_cannot_prove_outcome() {
        let objects = CloudObjects::from_provider(Arc::new(InMemory::new()));
        let policy = publisher_policy();
        let store = memory_store(objects.clone(), &policy);
        let record = approval_record();
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        finish(&store, &record);
        let reader = CloudPrivateStore::new(
            objects.clone(),
            DESTINATION,
            CLOUD_DESTINATION,
            REPOSITORY,
            None,
            &FixtureSignatures,
            &policy,
        )
        .unwrap();
        assert!(reader.read_record(record.id()).is_ok());
        assert!(
            reader
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .is_err()
        );
        let mut untrusted = publisher_policy();
        untrusted.repository = "fictional/other".into();
        let untrusted_store = memory_store(objects, &untrusted);
        assert!(untrusted_store.read_record(record.id()).is_err());
        assert_eq!(
            untrusted_store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::OutcomeIncomplete
        );
    }

    #[test]
    #[trace("FR-107-AC-3")]
    fn receipt_inputs_are_immutable_and_scoped_to_the_exact_pr() {
        let policy = publisher_policy();
        let store = memory_store(
            CloudObjects::from_provider(Arc::new(InMemory::new())),
            &policy,
        );
        let input = ReceiptInput {
            protocol: engineering_assurance::receipt_record::RECEIPT_INPUT_PROTOCOL.into(),
            pull_request: PULL_REQUEST.into(),
            ticket: None,
            ticket_text: Some("Fictional receipt input".into()),
            criteria: vec![],
            spec_criteria: vec![],
            reviews: vec![],
            session: None,
        };
        assert_eq!(
            store
                .read_receipt_input(DESTINATION, REPOSITORY, PULL_REQUEST)
                .unwrap(),
            None
        );
        store
            .write_receipt_input(DESTINATION, REPOSITORY, PULL_REQUEST, &input)
            .unwrap();
        store
            .write_receipt_input(DESTINATION, REPOSITORY, PULL_REQUEST, &input)
            .unwrap();
        let bytes = store
            .read_receipt_input(DESTINATION, REPOSITORY, PULL_REQUEST)
            .unwrap()
            .unwrap();
        assert_eq!(ReceiptInput::parse(&bytes, PULL_REQUEST).unwrap(), input);
        assert_eq!(
            store
                .read_receipt_input(DESTINATION, REPOSITORY, "fictional/ledger#43")
                .unwrap(),
            None
        );
        let mut conflict = input;
        conflict.ticket_text = Some("Changed".into());
        assert!(
            store
                .write_receipt_input(DESTINATION, REPOSITORY, PULL_REQUEST, &conflict)
                .is_err()
        );
    }

    pub(crate) fn lookup(pull_request: &str) -> ApprovalStatementLookup<'_> {
        ApprovalStatementLookup {
            repository: REPOSITORY,
            merged_pull_request: pull_request,
            merged_commit: MERGED_COMMIT,
            merged_commit_sha256: "retention-query-fixture",
        }
    }

    #[test]
    #[trace("FR-107-AC-3")]
    fn exact_approval_lookup_scales_past_the_old_repository_object_ceiling() {
        use object_store::{ObjectStoreExt, path::Path};
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        let record = approval_record();
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        finish(&store, &record);
        let prefix = format!(
            "{}{}",
            store.namespace_prefix().unwrap(),
            record_prefix(REPOSITORY).unwrap()
        );
        store.runtime.block_on(async {
            for i in 0..100_001 {
                let key = Path::parse(format!(
                    "{prefix}00000000-0000-4000-8000-{i:012x}/public.json"
                ))
                .unwrap();
                provider
                    .put(&key, b"history".as_slice().to_vec().into())
                    .await
                    .unwrap();
            }
        });
        let found = store
            .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].publish_outcome,
            ApprovalStatementPublishOutcome::Published
        );
        assert_eq!(
            store
                .lookup_approval_statements(DESTINATION, lookup("fictional/ledger#43"))
                .unwrap(),
            []
        );
    }

    #[test]
    #[trace("FR-107-AC-3")]
    fn dangling_or_mismatched_query_index_fails_closed() {
        let policy = publisher_policy();
        let store = memory_store(
            CloudObjects::from_provider(Arc::new(InMemory::new())),
            &policy,
        );
        let record = approval_record();
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::NewRecord
        );
        finish(&store, &record);
        let unrelated = "fictional/ledger#43";
        let key = format!(
            "{}{}.json",
            store.query_prefix(unrelated, MERGED_COMMIT).unwrap(),
            record.id().as_str()
        );
        // Even a real, verified record cannot establish an unrelated query.
        store
            .write_exact(&key, &canonical(record.id()).unwrap())
            .unwrap();
        assert!(
            store
                .lookup_approval_statements(DESTINATION, lookup(unrelated))
                .is_err()
        );
        let missing =
            RecordId::try_from("0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35".to_owned()).unwrap();
        let key = format!(
            "{}{}.json",
            store.query_prefix(PULL_REQUEST, MERGED_COMMIT).unwrap(),
            missing.as_str()
        );
        store
            .write_exact(&key, &canonical(&missing).unwrap())
            .unwrap();
        assert!(
            store
                .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
                .is_err()
        );
    }

    fn publish(store: &CloudPrivateStore<'_>, record: &Record) {
        let preparation = store.prepare_record(
            DESTINATION,
            record.private(),
            record.public(),
            SinkKind::PrivateStore,
        );
        assert_eq!(preparation.unwrap(), StorePreparation::NewRecord);
        finish(store, record);
    }

    fn delete(store: &CloudPrivateStore<'_>, provider: &InMemory, key: &str) {
        use object_store::{ObjectStoreExt, path::Path};
        assert!(store.read(key).unwrap().is_some(), "{key} was stored");
        store
            .runtime
            .block_on(provider.delete(&Path::parse(key).unwrap()))
            .unwrap();
    }

    #[test]
    #[trace("FR-107-AC-3", "FR-107-AC-10")]
    fn deleted_approval_index_is_not_an_empty_list_of_approvals() {
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        let record = approval_record();
        publish(&store, &record);
        let count = |pull_request| {
            store
                .lookup_approval_statements(DESTINATION, lookup(pull_request))
                .map(|found| found.len())
        };
        assert_eq!(count(PULL_REQUEST), Ok(1));
        assert_eq!(count("fictional/ledger#43"), Ok(0));
        let index = store.approval_index_key(record.private()).unwrap().unwrap();
        delete(&store, &provider, &index);
        assert!(count(PULL_REQUEST).is_err(), "the claim names a lost index");
        assert_eq!(count("fictional/ledger#43"), Ok(0));
    }
}
