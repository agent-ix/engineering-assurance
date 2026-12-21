// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-054 retained record semantics over the FR-107 object transport.

use ix_trace_rs::implements;
use serde::Serialize;

use crate::{
    attestation_signing::{BundleVerifier, WorkflowIdentityPolicy},
    producer_execution::{
        client_cloud_objects::{CloudObjects, Creation},
        private_git_store::{
            ApprovalEnvelope, ENVELOPE_PROTOCOL, GitPrivateStore, OutcomeStatement, PROTOCOL,
            PublishOutcome, SignedOutcome, statement_matches,
        },
    },
    record_sink::{
        cloud_destination::ClientCloudDestination,
        config::{SinkKind, valid_repository},
        form::{PrivateRecord, PublicRecord, RecordId},
        sink::{
            ApprovalStatementLookup, ApprovalStatementPublishOutcome, ApprovalStatementReadError,
            ApprovalStatementReader, PrivateStore, RetainedApprovalStatement, Signer, StoreError,
            StorePreparation,
        },
    },
};

#[cfg(feature = "receipt-record")]
use crate::{
    producer_execution::private_git_store::receipt_input_path,
    receipt_record::{ReceiptInput, ReceiptInputReadError, ReceiptInputReader, ReceiptInputWriter},
};

/// The retained forms of an authenticated, complete private record.
#[derive(Serialize)]
pub(crate) struct RetainedRecord {
    pub(crate) private: PrivateRecord,
    pub(crate) public: Option<PublicRecord>,
    pub(crate) signed_outcome: SignedOutcome,
}

/// Cloud-backed private-store adapter. It is scoped to one repository and
/// one explicit destination, with the same publisher policy as the Git store.
pub(crate) struct CloudPrivateStore<'a> {
    objects: CloudObjects,
    runtime: tokio::runtime::Runtime,
    destination: String,
    repository: &'a str,
    signer: Option<&'a dyn Signer>,
    verifier: &'a dyn BundleVerifier,
    publisher_policy: &'a WorkflowIdentityPolicy,
}

impl<'a> CloudPrivateStore<'a> {
    #[implements("FR-107-AC-1")]
    pub(crate) fn connect(
        destination: &str,
        repository: &'a str,
        signer: Option<&'a dyn Signer>,
        verifier: &'a dyn BundleVerifier,
        publisher_policy: &'a WorkflowIdentityPolicy,
    ) -> Result<Self, StoreError> {
        let target = ClientCloudDestination::parse(destination).map_err(|_| StoreError)?;
        Self::new(
            CloudObjects::connect(&target).map_err(|_| StoreError)?,
            destination,
            repository,
            signer,
            verifier,
            publisher_policy,
        )
    }

    pub(crate) fn new(
        objects: CloudObjects,
        destination: &str,
        repository: &'a str,
        signer: Option<&'a dyn Signer>,
        verifier: &'a dyn BundleVerifier,
        publisher_policy: &'a WorkflowIdentityPolicy,
    ) -> Result<Self, StoreError> {
        if !valid_repository(repository) {
            return Err(StoreError);
        }
        Ok(Self {
            objects,
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| StoreError)?,
            destination: destination.to_owned(),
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

    fn record_path(&self, record_id: &RecordId) -> Result<String, StoreError> {
        GitPrivateStore::record_path(record_id, self.repository)
    }

    fn private_form(&self, path: &str, record_id: &RecordId) -> Result<PrivateRecord, StoreError> {
        let bytes = self
            .read(&format!("{path}private.json"))?
            .ok_or(StoreError)?;
        let record = PrivateRecord::from_json(&bytes).map_err(|_| StoreError)?;
        if record.record_id != *record_id || canonical(&record)? != bytes {
            return Err(StoreError);
        }
        Ok(record)
    }

    fn read_outcome(
        &self,
        path: &str,
        record_id: &RecordId,
    ) -> Result<Option<(OutcomeStatement, SignedOutcome)>, StoreError> {
        let Some(bytes) = self.read(&format!("{path}outcome.json"))? else {
            return Ok(None);
        };
        verified_outcome_bytes(&bytes, record_id, self.verifier, self.publisher_policy).map(Some)
    }

    fn read_public(
        &self,
        path: &str,
        outcome: &OutcomeStatement,
    ) -> Result<Option<PublicRecord>, StoreError> {
        validate_public_state(
            self.read(&format!("{path}public.json"))?.as_deref(),
            outcome,
            self.repository,
        )
    }

    /// Return only a complete record and its verified terminal outcome.
    #[implements("FR-107-AC-3", "FR-107-AC-5")]
    pub(crate) fn read_record(&self, record_id: &RecordId) -> Result<RetainedRecord, StoreError> {
        let path = self.record_path(record_id)?;
        let private = self.private_form(&path, record_id)?;
        let (outcome, signed_outcome) = self.read_outcome(&path, record_id)?.ok_or(StoreError)?;
        let public = self.read_public(&path, &outcome)?;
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
        self.check_destination(destination)?;
        let path = self.record_path(&private.record_id)?;
        self.write_exact(&format!("{path}private.json"), &canonical(private)?)
    }

    #[implements("FR-107-AC-2", "FR-107-AC-3")]
    fn prepare_record(
        &self,
        destination: &str,
        private: &PrivateRecord,
        public: &PublicRecord,
        sink: SinkKind,
    ) -> Result<StorePreparation, StoreError> {
        self.check_destination(destination)?;
        if sink == SinkKind::None
            || private.record_id != public.record_id
            || public.subject.reference().id() != self.repository
        {
            return Err(StoreError);
        }
        let path = self.record_path(&private.record_id)?;
        let key = format!("{path}private.json");
        let bytes = canonical(private)?;
        match self.create(&key, &bytes)? {
            Creation::Created => {
                if self.read(&format!("{path}public.json"))?.is_some()
                    || self.read(&format!("{path}outcome.json"))?.is_some()
                {
                    return Ok(StorePreparation::OutcomeIncomplete);
                }
                Ok(StorePreparation::NewRecord)
            }
            Creation::Existing => {
                if self.read(&key)?.as_deref() != Some(bytes.as_slice()) {
                    return Err(StoreError);
                }
                let Ok(Some((outcome, _))) = self.read_outcome(&path, &private.record_id) else {
                    return Ok(StorePreparation::OutcomeIncomplete);
                };
                if self.read_public(&path, &outcome).is_err() {
                    return Ok(StorePreparation::OutcomeIncomplete);
                }
                if outcome.sink != sink {
                    return Err(StoreError);
                }
                Ok(match outcome.outcome {
                    PublishOutcome::Published => StorePreparation::AlreadyPublished,
                    PublishOutcome::Refused => StorePreparation::AlreadyRefused,
                })
            }
        }
    }

    #[implements("FR-107-AC-3", "FR-107-CON-1")]
    fn write_public(&self, destination: &str, public: &PublicRecord) -> Result<(), StoreError> {
        self.check_destination(destination)?;
        if public.subject.reference().id() != self.repository {
            return Err(StoreError);
        }
        let path = self.record_path(&public.record_id)?;
        self.private_form(&path, &public.record_id)?;
        let key = format!("{path}public.json");
        let bytes = public.entry_bytes().map_err(|_| StoreError)?;
        if let Some((terminal, _)) = self.read_outcome(&path, &public.record_id)? {
            self.read_public(&path, &terminal)?;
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
        self.check_destination(destination)?;
        let path = self.record_path(record_id)?;
        self.private_form(&path, record_id)?;
        if sink == SinkKind::None {
            return Err(StoreError);
        }
        let expected = OutcomeStatement {
            protocol: PROTOCOL.to_owned(),
            record_id: record_id.as_str().to_owned(),
            sink,
            outcome: match outcome {
                ApprovalStatementPublishOutcome::Published => PublishOutcome::Published,
                ApprovalStatementPublishOutcome::Refused => PublishOutcome::Refused,
            },
        };
        self.read_public(&path, &expected)?;
        if let Some((stored, _)) = self.read_outcome(&path, record_id)? {
            return if stored == expected {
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
                let (stored, _) = self.read_outcome(&path, record_id)?.ok_or(StoreError)?;
                if stored != expected {
                    return Err(StoreError);
                }
                self.read_public(&path, &stored)?;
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
        let prefix = GitPrivateStore::record_path_for_repository(lookup.repository)
            .map_err(|_| ApprovalStatementReadError)?;
        let keys = self
            .runtime
            .block_on(self.objects.list(&prefix))
            .map_err(|_| ApprovalStatementReadError)?;
        let mut statements = Vec::new();
        for key in keys {
            let Some(id) = key
                .strip_prefix(&prefix)
                .and_then(|tail| tail.strip_suffix("/private.json"))
            else {
                continue;
            };
            let record_id =
                RecordId::try_from(id.to_owned()).map_err(|_| ApprovalStatementReadError)?;
            let record = self
                .read_record(&record_id)
                .map_err(|_| ApprovalStatementReadError)?;
            let Some(envelope) = record.private.statement.as_ref() else {
                continue;
            };
            let envelope: ApprovalEnvelope =
                serde_json::from_value(envelope.clone()).map_err(|_| ApprovalStatementReadError)?;
            let statement_bytes =
                canonical(&envelope.statement).map_err(|_| ApprovalStatementReadError)?;
            if statement_matches(
                &statement_bytes,
                lookup.repository,
                lookup.merged_pull_request,
                lookup.merged_commit,
            )
            .map_err(|_| ApprovalStatementReadError)?
            {
                let statement: OutcomeStatement =
                    serde_json::from_str(&record.signed_outcome.statement)
                        .map_err(|_| ApprovalStatementReadError)?;
                statements.push(RetainedApprovalStatement {
                    statement_bytes,
                    signature_bundle: envelope.signature_bundle,
                    publish_outcome: match statement.outcome {
                        PublishOutcome::Published => ApprovalStatementPublishOutcome::Published,
                        PublishOutcome::Refused => ApprovalStatementPublishOutcome::Refused,
                    },
                });
            }
        }
        Ok(statements)
    }
}

#[cfg(feature = "receipt-record")]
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
        let key = receipt_input_path(repository, merged_pull_request)?;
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

#[cfg(feature = "receipt-record")]
impl ReceiptInputWriter for CloudPrivateStore<'_> {
    #[implements("FR-107-AC-3")]
    fn write_receipt_input(
        &self,
        destination: &str,
        repository: &str,
        merged_pull_request: &str,
        input: &ReceiptInput,
    ) -> Result<(), ReceiptInputReadError> {
        self.check_destination(destination)
            .map_err(|_| ReceiptInputReadError)?;
        if repository != self.repository {
            return Err(ReceiptInputReadError);
        }
        let bytes = canonical(input).map_err(|_| ReceiptInputReadError)?;
        ReceiptInput::parse(&bytes, merged_pull_request).map_err(|_| ReceiptInputReadError)?;
        let key = receipt_input_path(repository, merged_pull_request)?;
        self.write_exact(&key, &bytes)
            .map_err(|_| ReceiptInputReadError)
    }
}

fn canonical(value: &impl Serialize) -> Result<Vec<u8>, StoreError> {
    serde_json_canonicalizer::to_vec(value).map_err(|_| StoreError)
}

/// Verify the exact shared FR-054 signed outcome wire format. Both retained
/// storage adapters use the same validation, independent of transport.
#[implements("FR-107-AC-3")]
pub(crate) fn verified_outcome_bytes(
    bytes: &[u8],
    record_id: &RecordId,
    verifier: &dyn BundleVerifier,
    publisher_policy: &WorkflowIdentityPolicy,
) -> Result<(OutcomeStatement, SignedOutcome), StoreError> {
    let envelope: SignedOutcome = serde_json::from_slice(bytes).map_err(|_| StoreError)?;
    if envelope.protocol != ENVELOPE_PROTOCOL || canonical(&envelope)? != bytes {
        return Err(StoreError);
    }
    let payload = envelope.statement.as_bytes();
    let statement: OutcomeStatement = serde_json::from_slice(payload).map_err(|_| StoreError)?;
    if statement.protocol != PROTOCOL
        || statement.record_id != record_id.as_str()
        || statement.sink == SinkKind::None
        || canonical(&statement)? != payload
    {
        return Err(StoreError);
    }
    verifier
        .verify(payload, &envelope.signature_bundle, publisher_policy)
        .map_err(|_| StoreError)?;
    Ok((statement, envelope))
}

/// Build a signed outcome using the existing delegated record-publisher role.
#[implements("FR-107-AC-3")]
pub(crate) fn signed_outcome_bytes(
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
    canonical(&SignedOutcome {
        protocol: ENVELOPE_PROTOCOL.to_owned(),
        statement: String::from_utf8(statement_bytes).map_err(|_| StoreError)?,
        signature_bundle,
    })
}

/// Validate the shared public-form state against a verified terminal outcome.
#[implements("FR-107-AC-3")]
pub(crate) fn validate_public_state(
    bytes: Option<&[u8]>,
    outcome: &OutcomeStatement,
    repository: &str,
) -> Result<Option<PublicRecord>, StoreError> {
    match (outcome.sink, outcome.outcome, bytes) {
        (SinkKind::PublicLog, _, None)
        | (SinkKind::PrivateStore, PublishOutcome::Refused, None) => Ok(None),
        (SinkKind::PublicLog | SinkKind::None, _, _)
        | (SinkKind::PrivateStore, PublishOutcome::Published, None) => Err(StoreError),
        (SinkKind::PrivateStore, _, Some(bytes)) => {
            let public = PublicRecord::from_json(bytes).map_err(|_| StoreError)?;
            if public.entry_bytes().map_err(|_| StoreError)? != bytes
                || public.record_id.as_str() != outcome.record_id
                || public.subject.reference().id() != repository
            {
                return Err(StoreError);
            }
            Ok(Some(public))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        attestation_signing::{TransparencyRequirement, VerificationFailure},
        record_sink::{
            form::{Record, Signature},
            leak::PublicPathProof,
            sink::SigningFailed,
        },
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;
    use serde_json::json;
    use std::{collections::BTreeSet, sync::Arc};

    pub(crate) const DESTINATION: &str = "s3://fictional-client-records";
    pub(crate) const REPOSITORY: &str = "fictional/ledger";
    pub(crate) const RECORD_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e34";
    const MERGED_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const PULL_REQUEST: &str = "fictional/ledger#42";

    pub(crate) struct FixtureSignatures;

    impl Signer for FixtureSignatures {
        fn sign_for_public_log(&self, _: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
            Err(SigningFailed)
        }
        fn sign_without_public_log(&self, canonical: &[u8]) -> Result<String, SigningFailed> {
            Ok(STANDARD.encode(canonical))
        }
        fn signed_payload(&self, bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            STANDARD.decode(bundle).map_err(|_| SigningFailed)
        }
    }

    impl BundleVerifier for FixtureSignatures {
        fn verify(
            &self,
            payload: &[u8],
            bundle: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if policy.repository == REPOSITORY && STANDARD.encode(payload) == bundle {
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
        let statement = json!({
            "_type": crate::identifiers::STATEMENT_V1_TYPE,
            "subject": [{"name": REPOSITORY, "digest": {"gitCommit": MERGED_COMMIT}}],
            "predicateType": "https://schemas.agent-ix.ai/attestation/approval/v1",
            "predicate": {"pull_request": PULL_REQUEST, "merged_commit": MERGED_COMMIT}
        });
        let public = PublicRecord::from_json(&serde_json::to_vec(&json!({
            "protocol":"engineering-assurance.record-public/v1",
            "record_id":RECORD_ID,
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

    pub(crate) fn finish(store: &CloudPrivateStore<'_>, record: &Record) {
        let mut public = record.public().clone();
        public.signature =
            Some(Signature::try_from(STANDARD.encode(public.signed_bytes().unwrap())).unwrap());
        store.write_public(DESTINATION, &public).unwrap();
        store
            .write_publish_outcome(
                DESTINATION,
                record.id(),
                SinkKind::PrivateStore,
                ApprovalStatementPublishOutcome::Published,
            )
            .unwrap();
    }

    pub(crate) fn memory_store(
        objects: CloudObjects,
        policy: &WorkflowIdentityPolicy,
    ) -> CloudPrivateStore<'_> {
        CloudPrivateStore::new(
            objects,
            DESTINATION,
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
                    "s3://unconfigured",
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
        let mut untrusted = publisher_policy();
        untrusted.repository = "fictional/other".into();
        let untrusted_store = memory_store(other.objects.clone(), &untrusted);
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
    #[cfg(feature = "receipt-record")]
    fn receipt_inputs_are_immutable_and_scoped_to_the_exact_pr() {
        let policy = publisher_policy();
        let store = memory_store(
            CloudObjects::from_provider(Arc::new(InMemory::new())),
            &policy,
        );
        let input = ReceiptInput {
            protocol: crate::receipt_record::RECEIPT_INPUT_PROTOCOL.into(),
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
}
