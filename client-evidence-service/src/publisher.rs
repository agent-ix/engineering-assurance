// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The customer workload's protected configuration and private record publisher.

use engineering_assurance::{
    attestation_signing::{
        BundleVerifier, TransparencyRequirement, WorkflowIdentityDocument, WorkflowIdentityPolicy,
        WorkflowRole,
    },
    record_sink::{
        config::{SelectionSource, SinkKind, SinkSelection, Visibility},
        form::{PrivateRecord, PublicRecord, Record, Reference},
        leak::{LookupFailed, VisibilityLookup},
        sink::{
            CheckedEntry, LogRejected, Ports, PrivateStore, PublicLogClient, RecordSink, Signer,
            SinkLayer, SinkResult,
        },
    },
};
use ix_trace_rs::implements;
use serde::Deserialize;
use serde_json::Value;

use crate::{destination::ClientCloudDestination, private_store::CloudPrivateStore};

const MAX_CONFIG_BYTES: usize = 2 * 1024 * 1024;
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;

/// A protected configuration or private publication request was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum PublishError {
    /// The customer deployment configuration is malformed or untrusted.
    #[error("invalid customer store configuration")]
    InvalidConfig,
    /// The record forms were malformed, mismatched or for another repository.
    #[error("invalid customer evidence record request")]
    InvalidRecord,
    /// The configured private provider was unavailable.
    #[error("customer cloud store unavailable")]
    Unavailable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawStoreConfig {
    protocol: String,
    repository: String,
    destination: String,
    cloud_destination: String,
    workflow_identities: Value,
    publisher_repository: String,
    publisher_workflow_path: String,
    publisher_ref: String,
}

/// Operator-protected customer store configuration. The service accepts one
/// private destination and one exact record-publisher workflow identity.
pub struct StoreConfig {
    pub(crate) repository: String,
    pub(crate) destination: String,
    pub(crate) cloud_destination: String,
    pub(crate) publisher_policy: WorkflowIdentityPolicy,
}

impl StoreConfig {
    /// Parse `engineering-assurance.client-store/v1` from the deployment policy.
    ///
    /// # Errors
    /// Returns an error for malformed or unsupported settings.
    #[implements("FR-107-AC-1")]
    pub fn parse(bytes: &[u8]) -> Result<Self, PublishError> {
        if bytes.len() > MAX_CONFIG_BYTES {
            return Err(PublishError::InvalidConfig);
        }
        let raw: RawStoreConfig =
            serde_json::from_slice(bytes).map_err(|_| PublishError::InvalidConfig)?;
        Self::from_raw(raw)
    }

    pub(crate) fn from_raw(raw: RawStoreConfig) -> Result<Self, PublishError> {
        if raw.protocol != "engineering-assurance.client-store/v1" {
            return Err(PublishError::InvalidConfig);
        }
        Reference::repo(&raw.repository).map_err(|_| PublishError::InvalidConfig)?;
        Reference::repo(&raw.destination).map_err(|_| PublishError::InvalidConfig)?;
        if raw.destination.eq_ignore_ascii_case(&raw.repository) {
            return Err(PublishError::InvalidConfig);
        }
        ClientCloudDestination::parse(&raw.cloud_destination)
            .map_err(|_| PublishError::InvalidConfig)?;
        let publisher_policy = WorkflowIdentityDocument::parse(
            &serde_json::to_vec(&raw.workflow_identities)
                .map_err(|_| PublishError::InvalidConfig)?,
        )
        .map_err(|_| PublishError::InvalidConfig)?
        .signer_policy(
            WorkflowRole::RecordPublisher,
            &raw.publisher_repository,
            &raw.publisher_workflow_path,
            &raw.publisher_ref,
            TransparencyRequirement::TimestampOnly,
        )
        .ok_or(PublishError::InvalidConfig)?;
        Ok(Self {
            repository: raw.repository,
            destination: raw.destination,
            cloud_destination: raw.cloud_destination,
            publisher_policy,
        })
    }

    /// The configured repository identity.
    #[must_use]
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// The logical private-store namespace used by `SinkLayer`.
    #[must_use]
    pub fn destination(&self) -> &str {
        &self.destination
    }

    /// The actual customer cloud storage location configured for the namespace.
    #[must_use]
    pub fn cloud_destination(&self) -> &str {
        &self.cloud_destination
    }

    /// The trusted workflow authorized to sign terminal outcomes.
    #[must_use]
    pub const fn publisher_policy(&self) -> &WorkflowIdentityPolicy {
        &self.publisher_policy
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishRequest {
    protocol: String,
    public: PublicRecord,
    private: PrivateRecord,
}

fn request_record(config: &StoreConfig, bytes: &[u8]) -> Result<Record, PublishError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(PublishError::InvalidRecord);
    }
    let request: PublishRequest =
        serde_json::from_slice(bytes).map_err(|_| PublishError::InvalidRecord)?;
    if request.protocol != "engineering-assurance.client-evidence-publish/v1"
        || request.public.subject.reference().id() != config.repository
    {
        return Err(PublishError::InvalidRecord);
    }
    Record::new(request.public, request.private).map_err(|_| PublishError::InvalidRecord)
}

struct PrivateOnlyPorts;

impl VisibilityLookup for PrivateOnlyPorts {
    fn repo_visibility(&self, _: &str) -> Result<Visibility, LookupFailed> {
        Err(LookupFailed)
    }
}

impl PublicLogClient for PrivateOnlyPorts {
    fn send(&self, _: &str, _: &CheckedEntry) -> Result<(), LogRejected> {
        Err(LogRejected)
    }
}

#[implements("FR-107-AC-1", "FR-107-AC-2", "FR-107-CON-1")]
fn publish_to_store(
    config: &StoreConfig,
    record: &Record,
    store: &dyn PrivateStore,
    signer: &dyn Signer,
) -> SinkResult {
    let selection = SinkSelection {
        sink: SinkKind::PrivateStore,
        source: SelectionSource::Configured,
        public_log_endpoint: None,
        private_store_destination: Some(config.destination.clone()),
        public_linear_teams: Vec::new(),
    };
    let private_only = PrivateOnlyPorts;
    let ports = Ports {
        store,
        lookup: &private_only,
        signer,
        client: &private_only,
    };
    SinkLayer::new(&selection, &config.repository, ports).publish(record)
}

/// Publish one pair of canonical record forms through the existing private
/// sink layer. The signer runs as the customer's authorized publisher workload.
///
/// # Errors
/// Returns a typed error for invalid request data or unavailable storage.
/// Publication refusals are returned in the existing [`SinkResult`] protocol.
#[implements("FR-107-AC-1", "FR-107-AC-2", "FR-107-AC-3", "FR-107-CON-1")]
pub fn publish_record(
    config: &StoreConfig,
    bytes: &[u8],
    signer: &dyn Signer,
    verifier: &dyn BundleVerifier,
) -> Result<SinkResult, PublishError> {
    let record = request_record(config, bytes)?;
    let store = CloudPrivateStore::connect(
        &config.destination,
        &config.cloud_destination,
        &config.repository,
        Some(signer),
        verifier,
        &config.publisher_policy,
    )
    .map_err(|_| PublishError::Unavailable)?;
    Ok(publish_to_store(config, &record, &store, signer))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::cloud_objects::tests::{CreateFault, CreateStage, FaultStore};
    use crate::{
        cloud_objects::CloudObjects,
        private_store::tests::{
            CLOUD_DESTINATION, DESTINATION, FixtureSignatures, PULL_REQUEST, REPOSITORY,
            approval_record, approval_record_for, lookup, memory_store, publisher_policy,
        },
    };
    use engineering_assurance::record_sink::sink::Status;
    use engineering_assurance::record_sink::{
        config::ErrorCode,
        leak::PublicPathProof,
        sink::{ApprovalStatementReader, SigningFailed},
    };
    use ix_trace_rs::trace;
    use object_store::memory::InMemory;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct ObservedPorts {
        public_calls: AtomicUsize,
        private_signatures: AtomicUsize,
    }

    impl VisibilityLookup for ObservedPorts {
        fn repo_visibility(&self, _: &str) -> Result<Visibility, LookupFailed> {
            self.public_calls.fetch_add(1, Ordering::SeqCst);
            Ok(Visibility::Public)
        }
    }
    impl PublicLogClient for ObservedPorts {
        fn send(&self, _: &str, _: &CheckedEntry) -> Result<(), LogRejected> {
            self.public_calls.fetch_add(1, Ordering::SeqCst);
            Err(LogRejected)
        }
    }
    impl Signer for ObservedPorts {
        fn sign_for_public_log(&self, _: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
            self.public_calls.fetch_add(1, Ordering::SeqCst);
            Err(SigningFailed)
        }
        fn sign_without_public_log(&self, bytes: &[u8]) -> Result<String, SigningFailed> {
            self.private_signatures.fetch_add(1, Ordering::SeqCst);
            FixtureSignatures.sign_without_public_log(bytes)
        }
        fn sign_record_without_public_log(&self, bytes: &[u8]) -> Result<String, SigningFailed> {
            self.private_signatures.fetch_add(1, Ordering::SeqCst);
            FixtureSignatures.sign_record_without_public_log(bytes)
        }
        fn signed_payload(&self, bundle: &str) -> Result<Vec<u8>, SigningFailed> {
            FixtureSignatures.signed_payload(bundle)
        }
    }

    #[test]
    #[trace("FR-107-AC-2", "FR-107-AC-3", "FR-107-CON-1")]
    fn transport_failures_at_each_preparation_stage_never_fallback_or_repeat_the_sink() {
        for (stage, mode) in [
            (CreateStage::Claim, CreateFault::Before),
            (CreateStage::Claim, CreateFault::After),
            (CreateStage::Index, CreateFault::Before),
            (CreateStage::Index, CreateFault::After),
            (CreateStage::Private, CreateFault::Before),
            (CreateStage::Private, CreateFault::After),
        ] {
            assert_preparation_fault(stage, mode);
        }
    }

    fn assert_preparation_fault(stage: CreateStage, mode: CreateFault) {
        let record = approval_record();
        let other_query = "fictional/ledger#43";
        let conflicting = approval_record_for(other_query);
        let policy = publisher_policy();
        let fault = Arc::new(FaultStore::new(stage, mode));
        let ports = ObservedPorts::default();
        let store = CloudPrivateStore::new(
            CloudObjects::from_provider(fault.clone()),
            DESTINATION,
            CLOUD_DESTINATION,
            REPOSITORY,
            Some(&ports),
            &FixtureSignatures,
            &policy,
        )
        .unwrap();
        let selection = SinkSelection {
            sink: SinkKind::PrivateStore,
            source: SelectionSource::Configured,
            private_store_destination: Some(DESTINATION.into()),
            public_log_endpoint: None,
            public_linear_teams: vec![],
        };
        let layer = SinkLayer::new(
            &selection,
            REPOSITORY,
            Ports {
                store: &store,
                lookup: &ports,
                signer: &ports,
                client: &ports,
            },
        );
        let failure = layer.publish(&record);
        assert_eq!(failure.status, Status::Refused);
        assert_eq!(failure.error, Some(ErrorCode::PrivateStoreWriteFailed));
        assert_eq!(ports.private_signatures.load(Ordering::SeqCst), 0);
        assert!(store.read_record(record.id()).is_err());
        let indexed = store.lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST));
        if matches!(
            (stage, mode),
            (CreateStage::Index, CreateFault::After) | (CreateStage::Private, _)
        ) {
            assert!(indexed.is_err(), "{stage:?} {mode:?}");
        } else {
            assert_eq!(indexed.unwrap(), [], "{stage:?} {mode:?}");
        }
        if !matches!((stage, mode), (CreateStage::Claim, CreateFault::Before)) {
            assert!(
                store
                    .prepare_record(
                        DESTINATION,
                        conflicting.private(),
                        conflicting.public(),
                        SinkKind::PrivateStore
                    )
                    .is_err()
            );
            assert_eq!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(other_query))
                    .unwrap(),
                []
            );
        }
        let retried = layer.publish(&record);
        if matches!((stage, mode), (CreateStage::Private, CreateFault::After)) {
            assert_eq!(retried.status, Status::Refused);
            assert_eq!(
                retried.error,
                Some(ErrorCode::PrivateStoreOutcomeIncomplete)
            );
            assert_eq!(ports.private_signatures.load(Ordering::SeqCst), 0);
            assert!(store.read_record(record.id()).is_err());
            assert!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
                    .is_err()
            );
        } else {
            assert_eq!(retried.status, Status::Published);
            assert_eq!(ports.private_signatures.load(Ordering::SeqCst), 2);
            assert!(store.read_record(record.id()).is_ok());
            assert_eq!(
                store
                    .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(layer.publish(&record).status, Status::Published);
            assert_eq!(ports.private_signatures.load(Ordering::SeqCst), 2);
        }
        assert_eq!(fault.private_creates(), 1);
        assert_eq!(ports.public_calls.load(Ordering::SeqCst), 0);
    }

    pub(crate) fn store_config_document() -> Value {
        json!({"protocol":"engineering-assurance.client-store/v1", "repository": REPOSITORY,
            "destination": DESTINATION,
            "cloud_destination": CLOUD_DESTINATION,
            "workflow_identities": {"protocol":"engineering-assurance.workflow-identities/v1", "identities":[{
                "role":"record_publisher", "issuer":engineering_assurance::identifiers::GITHUB_ACTIONS_ISSUER,
                "repository":REPOSITORY, "workflow_path":".github/workflows/publish.yml", "ref":"refs/heads/main"
            }]},
            "publisher_repository": REPOSITORY, "publisher_workflow_path":".github/workflows/publish.yml", "publisher_ref":"refs/heads/main"})
    }

    #[test]
    #[trace("FR-107-AC-1")]
    fn service_config_selects_only_the_protected_destination_and_publisher() {
        let document = store_config_document();
        let config = StoreConfig::parse(&serde_json::to_vec(&document).unwrap()).unwrap();
        assert_eq!(config.destination(), DESTINATION);
        assert_eq!(config.cloud_destination(), CLOUD_DESTINATION);
        assert_eq!(config.repository(), REPOSITORY);
        assert_eq!(config.publisher_policy(), &publisher_policy());
        for (field, bad) in [
            ("destination", json!("gs://cloud-uri")),
            ("destination", json!(REPOSITORY)),
            ("cloud_destination", json!("fictional/git")),
            ("publisher_repository", json!("fictional/other")),
            ("repository", json!("invalid")),
        ] {
            let mut invalid = document.clone();
            invalid[field] = bad;
            assert!(StoreConfig::parse(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
    }

    #[test]
    #[trace("FR-107-AC-1", "FR-107-AC-2", "FR-107-AC-3", "FR-107-CON-1")]
    fn installed_service_publishes_via_shared_private_sink_and_replays_exact_record() {
        let policy = publisher_policy();
        let config = StoreConfig {
            repository: REPOSITORY.into(),
            destination: DESTINATION.into(),
            cloud_destination: CLOUD_DESTINATION.into(),
            publisher_policy: policy.clone(),
        };
        let store = memory_store(
            CloudObjects::from_provider(Arc::new(InMemory::new())),
            &policy,
        );
        let fixture = approval_record();
        let request = serde_json::to_vec(&json!({"protocol":"engineering-assurance.client-evidence-publish/v1", "public": fixture.public(), "private": fixture.private()})).unwrap();
        let record = request_record(&config, &request).unwrap();
        let outcome = publish_to_store(&config, &record, &store, &FixtureSignatures);
        assert_eq!(outcome.status, Status::Published);
        let first = serde_json::to_vec(&store.read_record(record.id()).unwrap()).unwrap();
        let outcome = publish_to_store(&config, &record, &store, &FixtureSignatures);
        assert_eq!(outcome.status, Status::Published);
        assert_eq!(
            serde_json::to_vec(&store.read_record(record.id()).unwrap()).unwrap(),
            first
        );
        let other = StoreConfig {
            destination: "fictional/another-client".into(),
            ..config
        };
        assert_eq!(
            publish_to_store(&other, &record, &store, &FixtureSignatures).status,
            Status::Refused
        );
        assert_eq!(
            serde_json::to_vec(&store.read_record(record.id()).unwrap()).unwrap(),
            first
        );
    }
}
