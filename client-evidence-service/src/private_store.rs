// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-054 retained record semantics over the FR-107 object transport.

use std::{cell::RefCell, collections::BTreeMap};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    cloud_objects::{CloudError, CloudObjects, Creation, EffectiveTarget},
    destination::ClientCloudDestination,
};
use engineering_assurance::{
    attestation_signing::{
        BundleVerifier, StatementV1, WorkflowIdentityPolicy, record_signature_bundle,
    },
    producer_execution::private_git_store::{
        ApprovalStatementIdentity, RecordForms, approval_statement_identity, receipt_input_path,
        require_matching_forms, statement_matches,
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

const ENVELOPE_PROTOCOL: &str = "engineering-assurance.cloud-signed-outcome/v1";

/// The version of a signed outcome statement.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum OutcomeProtocol {
    /// Names no record form. Only read, never written.
    #[serde(rename = "engineering-assurance.cloud-terminal-outcome/v1")]
    V1,
    /// Names the digests of the retained record forms.
    #[serde(rename = "engineering-assurance.cloud-terminal-outcome/v2")]
    V2,
}

/// The cloud service binds an outcome to its exact location as well as the
/// record. The inner evidence object's canonical bytes are the signed payload.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct OutcomeStatement {
    protocol: OutcomeProtocol,
    repository: String,
    destination: String,
    cloud_destination: String,
    effective_target: EffectiveTarget,
    record_id: RecordId,
    sink: SinkKind,
    status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forms: Option<RecordForms>,
}

impl OutcomeStatement {
    /// A retained outcome with the same result as `current`, which was built
    /// from the retained forms. A v1 statement can only agree on the status.
    fn agrees_with(&self, current: &Self) -> bool {
        self.sink == current.sink
            && self.status == current.status
            && (self.forms.is_none() || self.forms == current.forms)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SignedCloudOutcome {
    protocol: String,
    evidence: OutcomeStatement,
    signature_bundle: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RecordClaim {
    private_sha256: String,
    approval_index: Option<String>,
}

/// Why retained evidence could not be returned.
///
/// An object is named by its key within the logical namespace. The text never
/// holds retained content, but it is for the operator and not for a requester.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RetainedEvidenceError {
    /// Other retained evidence proves that this object existed.
    #[error("retained evidence is lost: {object}")]
    Lost {
        /// Key of the lost object within the namespace.
        object: String,
    },
    /// The record was never completed, or this object was removed.
    #[error("retained record is not complete, object missing: {object}")]
    Incomplete {
        /// Key of the missing object within the namespace.
        object: String,
    },
    /// The object is malformed or does not match the evidence that binds it.
    #[error("retained evidence is inconsistent: {object}")]
    Inconsistent {
        /// Key of the inconsistent object within the namespace.
        object: String,
    },
    /// The store could not be read, or the request is outside its scope.
    #[error("retained evidence store unavailable or request out of scope")]
    Unavailable,
}

impl From<StoreError> for RetainedEvidenceError {
    fn from(_: StoreError) -> Self {
        Self::Unavailable
    }
}

impl From<RetainedEvidenceError> for StoreError {
    fn from(_: RetainedEvidenceError) -> Self {
        Self
    }
}

/// Whether the retained forms are proven to be the ones that were published.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityState {
    /// The signed outcome names the digests of the retained forms.
    Verified,
    /// The signed outcome proves the publication result, but not the forms.
    NotProvable,
}

/// The integrity of a returned record, for a program and for a person.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RecordIntegrity {
    /// The state a program decides on.
    pub state: IntegrityState,
    /// What the state means for the reader of the evidence.
    pub explanation: &'static str,
}

impl RecordIntegrity {
    #[implements("FR-107-AC-8", "FR-107-AC-9")]
    const fn of(outcome: &OutcomeStatement) -> Self {
        if outcome.forms.is_some() {
            Self {
                state: IntegrityState::Verified,
                explanation: "The signed outcome names the digests of this private and public form, and they match.",
            }
        } else {
            Self {
                state: IntegrityState::NotProvable,
                explanation: "This record was signed without digests of its forms. The signature proves the publication result, but it cannot be proven that this evidence is the evidence that was published. Compare it with the original or with the storage audit log.",
            }
        }
    }
}

/// The objects a listing shows for one record.
#[derive(Default)]
struct ListedRecord {
    claim_bytes: Option<u64>,
    private: bool,
    finished: bool,
}

/// The retained forms of an authenticated, complete private record.
#[derive(Serialize)]
pub struct RetainedRecord {
    /// Whether the forms are proven to be the published ones.
    pub integrity: RecordIntegrity,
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
    /// Digest of each private form this instance prepared, by record
    /// identifier. An outcome is signed for these bytes only.
    prepared: RefCell<BTreeMap<String, String>>,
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
            prepared: RefCell::default(),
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

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, RetainedEvidenceError> {
        self.runtime
            .block_on(self.objects.read(path))
            .map_err(|error| match error {
                CloudError::InvalidObject => self.inconsistent(path),
                CloudError::Unavailable | CloudError::Conflict | CloudError::EndpointOverride => {
                    RetainedEvidenceError::Unavailable
                }
            })
    }

    fn visit(
        &self,
        prefix: &str,
        visitor: impl FnMut(&str, u64),
    ) -> Result<(), RetainedEvidenceError> {
        self.runtime
            .block_on(self.objects.visit(prefix, visitor))
            .map_err(|_| RetainedEvidenceError::Unavailable)
    }

    /// The key within the logical namespace. The namespace itself is private
    /// configuration, so it stays out of error texts.
    fn object_name(&self, key: &str) -> String {
        self.namespace_prefix()
            .ok()
            .and_then(|prefix| key.strip_prefix(&prefix))
            .unwrap_or("object outside the configured namespace")
            .to_owned()
    }

    fn lost(&self, key: &str) -> RetainedEvidenceError {
        RetainedEvidenceError::Lost {
            object: self.object_name(key),
        }
    }

    fn incomplete(&self, key: &str) -> RetainedEvidenceError {
        RetainedEvidenceError::Incomplete {
            object: self.object_name(key),
        }
    }

    fn inconsistent(&self, key: &str) -> RetainedEvidenceError {
        RetainedEvidenceError::Inconsistent {
            object: self.object_name(key),
        }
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
            private_sha256: sha256_hex(bytes),
            approval_index: self.approval_index_key(private)?,
        })
    }

    #[implements("FR-107-AC-3")]
    fn validate_binding(
        &self,
        path: &str,
        private: &PrivateRecord,
        claim: &RecordClaim,
    ) -> Result<(), RetainedEvidenceError> {
        self.validate_bound(&format!("{path}claim.json"), &canonical(claim)?)?;
        if let Some(key) = &claim.approval_index {
            self.validate_bound(key, &canonical(&private.record_id)?)?;
        }
        Ok(())
    }

    /// Require an object whose exact bytes follow from the private form. The
    /// publisher creates it before that form, so its absence is a loss.
    #[implements("FR-107-AC-3", "FR-107-AC-10")]
    fn validate_bound(&self, key: &str, expected: &[u8]) -> Result<(), RetainedEvidenceError> {
        match self.read(key)? {
            None => Err(self.lost(key)),
            Some(bytes) if bytes != expected => Err(self.inconsistent(key)),
            Some(_) => Ok(()),
        }
    }

    /// Claim the record identifier before creating an index. Competing private
    /// forms for the same identifier cannot claim different approval queries.
    /// Keep the index ahead of private creation so a lost private-create
    /// response leaves a visible incomplete entry for the claimed query.
    ///
    /// Returns the creation verdict and the digest of the private form.
    #[implements("FR-107-AC-2", "FR-107-AC-3", "FR-107-AC-11")]
    fn prepare_private(
        &self,
        path: &str,
        private: &PrivateRecord,
    ) -> Result<(Creation, String), StoreError> {
        let key = format!("{path}private.json");
        let bytes = canonical(private)?;
        let claim = self.claim_for(private, &bytes)?;
        let creation = if let Some(existing) = self.read(&key)? {
            if existing != bytes {
                return Err(StoreError);
            }
            self.validate_binding(path, private, &claim)?;
            Creation::Existing
        } else {
            self.write_exact(&format!("{path}claim.json"), &canonical(&claim)?)?;
            if let Some(index_key) = &claim.approval_index {
                self.write_exact(index_key, &canonical(&private.record_id)?)?;
            }
            let created = self.create(&key, &bytes)?;
            if created == Creation::Existing
                && self.read(&key)?.as_deref() != Some(bytes.as_slice())
            {
                return Err(StoreError);
            }
            created
        };
        self.prepared.borrow_mut().insert(
            private.record_id.as_str().to_owned(),
            claim.private_sha256.clone(),
        );
        Ok((creation, claim.private_sha256))
    }

    /// The retained private form and its digest.
    #[implements("FR-107-AC-3")]
    fn private_form(
        &self,
        path: &str,
        record_id: &RecordId,
    ) -> Result<(PrivateRecord, String), RetainedEvidenceError> {
        let key = format!("{path}private.json");
        let bytes = self.read(&key)?.ok_or_else(|| self.incomplete(&key))?;
        let record = PrivateRecord::from_json(&bytes).map_err(|_| self.inconsistent(&key))?;
        if record.record_id != *record_id || canonical(&record)? != bytes {
            return Err(self.inconsistent(&key));
        }
        let claim = self
            .claim_for(&record, &bytes)
            .map_err(|_| self.inconsistent(&key))?;
        self.validate_binding(path, &record, &claim)?;
        Ok((record, claim.private_sha256))
    }

    /// The verified outcome of the record whose retained private form has the
    /// digest `private_sha256`.
    #[implements("FR-107-AC-3", "FR-107-AC-8")]
    fn read_outcome(
        &self,
        path: &str,
        record_id: &RecordId,
        private_sha256: &str,
    ) -> Result<Option<SignedCloudOutcome>, RetainedEvidenceError> {
        let key = format!("{path}outcome.json");
        let Some(bytes) = self.read(&key)? else {
            return Ok(None);
        };
        let outcome = verified_outcome_bytes(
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
        .map_err(|_| self.inconsistent(&key))?;
        if outcome
            .evidence
            .forms
            .as_ref()
            .is_some_and(|forms| forms.private_sha256 != private_sha256)
        {
            return Err(self.inconsistent(&format!("{path}private.json")));
        }
        Ok(Some(outcome))
    }

    /// The verified public form of a record. Its signature also proves which
    /// approval statement the private form has to hold, so a mismatch is an
    /// inconsistent private form.
    #[implements("FR-107-AC-3", "FR-107-AC-8", "FR-107-AC-12")]
    fn read_public(
        &self,
        path: &str,
        outcome: &OutcomeStatement,
        private: &PrivateRecord,
    ) -> Result<Option<PublicRecord>, RetainedEvidenceError> {
        let key = format!("{path}public.json");
        let bytes = self.read(&key)?;
        let public = validate_public_state(
            bytes.as_deref(),
            outcome,
            self.verifier,
            self.publisher_policy,
        )
        .map_err(|_| match bytes {
            None => self.lost(&key),
            Some(_) => self.inconsistent(&key),
        })?;
        if let Some(public) = &public {
            require_matching_forms(private, public)
                .map_err(|_| self.inconsistent(&format!("{path}private.json")))?;
        }
        Ok(public)
    }

    /// Return only a complete record and its verified terminal outcome.
    ///
    /// # Errors
    /// Names the missing, malformed or untrusted retained object.
    #[implements("FR-107-AC-3", "FR-107-AC-5", "FR-107-AC-8", "FR-107-AC-9")]
    pub fn read_record(
        &self,
        record_id: &RecordId,
    ) -> Result<RetainedRecord, RetainedEvidenceError> {
        let path = self.record_path(record_id)?;
        let (private, private_sha256) = self.private_form(&path, record_id)?;
        let signed_outcome = self
            .read_outcome(&path, record_id, &private_sha256)?
            .ok_or_else(|| self.incomplete(&format!("{path}outcome.json")))?;
        let public = self.read_public(&path, &signed_outcome.evidence, &private)?;
        Ok(RetainedRecord {
            integrity: RecordIntegrity::of(&signed_outcome.evidence),
            private,
            public,
            signed_outcome,
        })
    }

    /// Fail when a retained record names an index entry below `query_prefix`
    /// that does not exist, or when nothing tells which query a record without
    /// an index entry belongs to.
    ///
    /// A listing of the index cannot show what is missing from it, so this
    /// compares it with the listing of the records. Records are listed first:
    /// the publisher creates the index before the private form, so a running
    /// publication never looks like a loss. Only records without any index
    /// entry are read. An entry below `approval-index/reviewed/` counts as an
    /// index entry too: the operator creates it for a record that was
    /// investigated and that retention forbids to delete.
    #[implements("FR-107-AC-10", "FR-107-AC-13", "FR-107-AC-14")]
    fn refuse_lost_index(&self, query_prefix: &str) -> Result<(), RetainedEvidenceError> {
        let namespace = self.namespace_prefix()?;
        let records = format!("{namespace}{}", record_prefix(self.repository)?);
        let mut unindexed = BTreeMap::<String, ListedRecord>::new();
        self.visit(&records, |key, size| {
            let Some((id, name)) = key
                .strip_prefix(&records)
                .and_then(|tail| tail.split_once('/'))
                .filter(|(id, _)| RecordId::try_from(*id).is_ok())
            else {
                return;
            };
            let listed = unindexed.entry(id.to_owned()).or_default();
            match name {
                "claim.json" => listed.claim_bytes = Some(size),
                "private.json" => listed.private = true,
                "public.json" | "outcome.json" => listed.finished = true,
                _ => {}
            }
        })?;
        // Every claim that names no index has this one length.
        let no_index = canonical(&RecordClaim {
            private_sha256: sha256_hex(b""),
            approval_index: None,
        })?
        .len();
        unindexed.retain(|_, listed| match listed.claim_bytes {
            Some(size) => {
                (listed.private || listed.finished) && usize::try_from(size) != Ok(no_index)
            }
            None => listed.private || listed.finished,
        });
        self.visit(&format!("{namespace}approval-index/"), |key, _| {
            if let Some((_, name)) = key.rsplit_once('/')
                && let Some(id) = name.strip_suffix(".json")
            {
                unindexed.remove(id);
            }
        })?;
        for (id, listed) in &unindexed {
            let path = format!("{records}{id}/");
            // The publisher writes the claim and the private form first, so
            // the listing alone proves this loss.
            if listed.claim_bytes.is_none() && !listed.private {
                return Err(self.lost(&format!("{path}private.json")));
            }
            if let Some(index) = self.claimed_index(&path)?
                && index.starts_with(query_prefix)
            {
                return Err(self.lost(&index));
            }
        }
        Ok(())
    }

    /// The approval index key a record names: from its claim, or from its
    /// private form when the claim is lost or unreadable.
    #[implements("FR-107-AC-10", "FR-107-AC-14")]
    fn claimed_index(&self, path: &str) -> Result<Option<String>, RetainedEvidenceError> {
        let claim_key = format!("{path}claim.json");
        if let Some(bytes) = self.read(&claim_key)?
            && let Ok(claim) = serde_json::from_slice::<RecordClaim>(&bytes)
        {
            return Ok(claim.approval_index);
        }
        let key = format!("{path}private.json");
        let bytes = self
            .read(&key)?
            .ok_or_else(|| self.inconsistent(&claim_key))?;
        PrivateRecord::from_json(&bytes)
            .map_err(|_| StoreError)
            .and_then(|private| self.approval_index_key(&private))
            .map_err(|_| self.inconsistent(&key))
    }

    /// Every retained approval statement of one exact query, as
    /// [`ApprovalStatementReader::lookup_approval_statements`] returns it.
    ///
    /// Each statement carries its own signature, which the caller verifies. The
    /// signed forms prove that the publish result belongs to it, also for a
    /// record whose integrity is not provable: its signed public form names the
    /// statement, and a record without a public form is always `refused`.
    ///
    /// # Errors
    /// Names the lost, incomplete or inconsistent retained object.
    #[implements("FR-107-AC-3", "FR-107-AC-9", "FR-107-AC-10", "FR-107-AC-12")]
    pub fn approval_statements(
        &self,
        destination: &str,
        lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, RetainedEvidenceError> {
        self.check_destination(destination)?;
        if lookup.repository != self.repository {
            return Err(RetainedEvidenceError::Unavailable);
        }
        let prefix = self.query_prefix(lookup.merged_pull_request, lookup.merged_commit)?;
        self.refuse_lost_index(&prefix)?;
        let keys = self
            .runtime
            .block_on(self.objects.list(&prefix))
            .map_err(|_| RetainedEvidenceError::Unavailable)?;
        let mut statements = Vec::new();
        for key in keys {
            let record_id = key
                .strip_prefix(&prefix)
                .and_then(|tail| tail.strip_suffix(".json"))
                .and_then(|id| RecordId::try_from(id.to_owned()).ok())
                .ok_or_else(|| self.inconsistent(&key))?;
            self.validate_bound(&key, &canonical(&record_id)?)?;
            let record = self.read_record(&record_id)?;
            let (statement, signature_bundle) = approval_envelope(&record.private)
                .ok()
                .flatten()
                .ok_or_else(|| self.inconsistent(&key))?;
            let statement_bytes = statement.canonical_bytes().map_err(|_| StoreError)?;
            if !statement_matches(
                &statement_bytes,
                lookup.repository,
                lookup.merged_pull_request,
                lookup.merged_commit,
            )
            .is_ok_and(|matches| matches)
            {
                return Err(self.inconsistent(&key));
            }
            statements.push(RetainedApprovalStatement {
                statement_bytes,
                signature_bundle: signature_bundle.to_owned(),
                publish_outcome: match record.signed_outcome.evidence.status {
                    Status::Published => ApprovalStatementPublishOutcome::Published,
                    Status::Refused => ApprovalStatementPublishOutcome::Refused,
                    Status::Discarded => return Err(self.inconsistent(&key)),
                },
            });
        }
        Ok(statements)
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
        require_matching_forms(private, public)?;
        let path = self.record_path(&private.record_id)?;
        let (creation, private_sha256) = self.prepare_private(&path, private)?;
        match creation {
            Creation::Created => {
                if self.read(&format!("{path}public.json"))?.is_some()
                    || self.read(&format!("{path}outcome.json"))?.is_some()
                {
                    return Ok(StorePreparation::OutcomeIncomplete);
                }
                Ok(StorePreparation::NewRecord)
            }
            Creation::Existing => {
                let Ok(Some(outcome)) =
                    self.read_outcome(&path, &private.record_id, &private_sha256)
                else {
                    return Ok(StorePreparation::OutcomeIncomplete);
                };
                if self.read_public(&path, &outcome.evidence, private).is_err() {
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

    #[implements("FR-107-AC-3", "FR-107-AC-11", "FR-107-CON-1")]
    fn write_public(&self, destination: &str, public: &PublicRecord) -> Result<(), StoreError> {
        self.check_writer(destination)?;
        if public.subject.reference().id() != self.repository {
            return Err(StoreError);
        }
        verify_public_signature(public, self.verifier, self.publisher_policy)?;
        let path = self.record_path(&public.record_id)?;
        let (private, private_sha256) = self.private_form(&path, &public.record_id)?;
        require_matching_forms(&private, public)?;
        let key = format!("{path}public.json");
        let bytes = public.entry_bytes().map_err(|_| StoreError)?;
        if let Some(terminal) = self.read_outcome(&path, &public.record_id, &private_sha256)? {
            self.read_public(&path, &terminal.evidence, &private)?;
            return if self.read(&key)?.as_deref() == Some(bytes.as_slice()) {
                Ok(())
            } else {
                Err(StoreError)
            };
        }
        self.write_exact(&key, &bytes)
    }

    #[implements("FR-107-AC-3", "FR-107-AC-8", "FR-107-AC-11", "FR-107-CON-1")]
    fn write_publish_outcome(
        &self,
        destination: &str,
        record_id: &RecordId,
        sink: SinkKind,
        outcome: ApprovalStatementPublishOutcome,
    ) -> Result<(), StoreError> {
        self.check_writer(destination)?;
        let path = self.record_path(record_id)?;
        let (private, private_sha256) = self.private_form(&path, record_id)?;
        if sink != SinkKind::PrivateStore {
            return Err(StoreError);
        }
        let expected = OutcomeStatement {
            protocol: OutcomeProtocol::V2,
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
            forms: Some(RecordForms {
                private_sha256: private_sha256.clone(),
                public_sha256: self
                    .read(&format!("{path}public.json"))?
                    .as_deref()
                    .map(sha256_hex),
            }),
        };
        self.read_public(&path, &expected, &private)?;
        if let Some(stored) = self.read_outcome(&path, record_id, &private_sha256)? {
            return if stored.evidence.agrees_with(&expected) {
                Ok(())
            } else {
                Err(StoreError)
            };
        }
        // The digest above is of the retained bytes. Sign it only when they
        // are the bytes this publisher was given.
        if self.prepared.borrow().get(record_id.as_str()) != Some(&private_sha256) {
            return Err(StoreError);
        }
        let signer = self.signer.ok_or(StoreError)?;
        let envelope =
            signed_outcome_bytes(&expected, signer, self.verifier, self.publisher_policy)?;
        match self.create(&format!("{path}outcome.json"), &envelope)? {
            Creation::Created => Ok(()),
            Creation::Existing => {
                let stored = self
                    .read_outcome(&path, record_id, &private_sha256)?
                    .ok_or(StoreError)?;
                if !stored.evidence.agrees_with(&expected) {
                    return Err(StoreError);
                }
                self.read_public(&path, &stored.evidence, &private)?;
                Ok(())
            }
        }
    }
}

impl ApprovalStatementReader for CloudPrivateStore<'_> {
    /// The shared error has no member for the object, so the name of a lost or
    /// inconsistent object goes to the operator's standard error here.
    #[implements("FR-107-AC-3", "FR-107-AC-10")]
    fn lookup_approval_statements(
        &self,
        destination: &str,
        lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        self.approval_statements(destination, lookup)
            .map_err(|error| {
                eprintln!("approval lookup refused: {error}");
                ApprovalStatementReadError
            })
    }
}

impl ReceiptInputReader for CloudPrivateStore<'_> {
    /// Receipt inputs carry no signature and belong to no record. The input is
    /// checked for its form and its pull request, and is returned as **not
    /// proven**: somebody who can overwrite objects can change it, and a
    /// deleted input reads as `None`.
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

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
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

#[implements("FR-107-AC-3", "FR-107-AC-9")]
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
    let names_forms = match statement.protocol {
        OutcomeProtocol::V1 => false,
        OutcomeProtocol::V2 => true,
    };
    if statement.forms.is_some() != names_forms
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

/// Verify the signature of a public form over its canonical bytes without the
/// `signature` member. The private-store sink signs it in the same publisher
/// workload as the outcome, so the same identity is required.
#[implements("FR-107-AC-8")]
fn verify_public_signature(
    public: &PublicRecord,
    verifier: &dyn BundleVerifier,
    publisher_policy: &WorkflowIdentityPolicy,
) -> Result<(), StoreError> {
    let signature = public.signature.as_ref().ok_or(StoreError)?;
    let bundle = record_signature_bundle(signature.as_str()).map_err(|_| StoreError)?;
    let payload = public.signed_bytes().map_err(|_| StoreError)?;
    verifier
        .verify(&payload, &bundle, publisher_policy)
        .map_err(|_| StoreError)
}

/// Validate the shared public-form state against a verified terminal outcome.
#[implements("FR-107-AC-3", "FR-107-AC-8")]
fn validate_public_state(
    bytes: Option<&[u8]>,
    outcome: &OutcomeStatement,
    verifier: &dyn BundleVerifier,
    publisher_policy: &WorkflowIdentityPolicy,
) -> Result<Option<PublicRecord>, StoreError> {
    if let Some(forms) = &outcome.forms
        && forms.public_sha256 != bytes.map(sha256_hex)
    {
        return Err(StoreError);
    }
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
            {
                return Err(StoreError);
            }
            verify_public_signature(&public, verifier, publisher_policy)?;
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
        identifiers::STATEMENT_V1_TYPE,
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
        approval_record_saying(record_id, pull_request, "approve release")
    }

    fn approval_record_saying(record_id: &str, pull_request: &str, meaning: &str) -> Record {
        let statement = json!({
            "_type": STATEMENT_V1_TYPE,
            "subject": [{"name": REPOSITORY, "digest": {"gitCommit": MERGED_COMMIT}}],
            "predicateType": "https://schemas.agent-ix.ai/attestation/approval/v1",
            "predicate": {
                "meaning": meaning, "pull_request": pull_request, "merged_commit": MERGED_COMMIT
            }
        });
        let digest = format!("sha256:{}", sha256_hex(&canonical(&statement).unwrap()));
        let public = PublicRecord::from_json(
            &serde_json::to_vec(&json!({
                "protocol":"engineering-assurance.record-public/v1",
                "record_id":record_id,
                "kind":"approval",
                "subject":{"kind":"repo","id":REPOSITORY},
                "references":[],
                "hashes":{"statement":digest},
                "verdicts":{"approval":"satisfied"},
                "timestamps":{"created":"2026-12-01T10:00:00Z"}
            }))
            .unwrap(),
        )
        .unwrap();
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
            store.write_private(DESTINATION, winner.private()).unwrap();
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
    #[trace("FR-107-AC-3", "FR-107-AC-10")]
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
        // Complete records without an approval. Their forms do not parse, so
        // a lookup that read one of them would fail.
        let claim = canonical(&RecordClaim {
            private_sha256: sha256_hex(b"history"),
            approval_index: None,
        })
        .unwrap();
        let history: [(&str, object_store::PutPayload); 4] = [
            ("claim.json", claim.into()),
            ("private.json", b"history".as_slice().into()),
            ("public.json", b"history".as_slice().into()),
            ("outcome.json", b"history".as_slice().into()),
        ];
        store.runtime.block_on(async {
            for i in 0..100_001 {
                for (name, bytes) in &history {
                    let key =
                        Path::parse(format!("{prefix}00000000-0000-4000-8000-{i:012x}/{name}"))
                            .unwrap();
                    provider.put(&key, bytes.clone()).await.unwrap();
                }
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
        let index = store.approval_index_key(record.private()).unwrap().unwrap();
        delete(&store, &provider, &index);
        assert_eq!(
            store.approval_statements(DESTINATION, lookup(PULL_REQUEST)),
            Err(store.lost(&index))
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

    fn record_without_approval(record_id: &str) -> Record {
        let approval = approval_record_with_id(record_id, PULL_REQUEST);
        let mut private = approval.private().clone();
        private.statement = None;
        Record::new(change_record_form(&approval), private).unwrap()
    }

    /// The public form of `record` as a change record, which names no statement.
    fn change_record_form(record: &Record) -> PublicRecord {
        let mut public = serde_json::to_value(record.public()).unwrap();
        public["kind"] = json!("change_record");
        public["hashes"] = json!({});
        public["verdicts"] = json!({});
        PublicRecord::from_json(&canonical(&public).unwrap()).unwrap()
    }

    /// Replace the outcome by the one an earlier version signed.
    fn sign_as_v1(store: &CloudPrivateStore<'_>, provider: &InMemory, outcome_key: &str) {
        overwrite(store, provider, outcome_key, |envelope| {
            let statement = &mut envelope["evidence"];
            statement["protocol"] = json!("engineering-assurance.cloud-terminal-outcome/v1");
            statement.as_object_mut().unwrap().remove("forms");
            let signed = canonical(statement).unwrap();
            envelope["signature_bundle"] =
                json!(FixtureSignatures.sign_without_public_log(&signed).unwrap());
        });
    }

    /// Put an object into the store with the provider's own means.
    fn plant(store: &CloudPrivateStore<'_>, provider: &InMemory, key: &str, bytes: &[u8]) {
        use object_store::{ObjectStoreExt, path::Path};
        store
            .runtime
            .block_on(provider.put(&Path::parse(key).unwrap(), bytes.to_vec().into()))
            .unwrap();
    }

    fn overwrite(
        store: &CloudPrivateStore<'_>,
        provider: &InMemory,
        key: &str,
        change: impl FnOnce(&mut serde_json::Value),
    ) {
        let mut document = serde_json::from_slice(&store.read(key).unwrap().unwrap()).unwrap();
        change(&mut document);
        plant(store, provider, key, &canonical(&document).unwrap());
    }

    #[test]
    #[trace("FR-107-AC-3", "FR-107-AC-10")]
    fn deleted_approval_index_is_reported_by_name_and_not_as_no_approvals() {
        const OTHER_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35";
        const PLAIN_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e36";
        const UNFINISHED_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e37";
        const NEVER_APPROVED: &str = "fictional/ledger#43";
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        let query = |pull_request| {
            store
                .approval_statements(DESTINATION, lookup(pull_request))
                .map(|found| found.len())
        };
        let record = approval_record();
        let other = approval_record_with_id(OTHER_ID, PULL_REQUEST);
        publish(&store, &record);
        publish(&store, &other);
        publish(&store, &record_without_approval(PLAIN_ID));
        // An interrupted publication: a claim that names an index of the same
        // query, and nothing else.
        let unfinished = approval_record_with_id(UNFINISHED_ID, PULL_REQUEST);
        let claim = store
            .claim_for(
                unfinished.private(),
                &canonical(unfinished.private()).unwrap(),
            )
            .unwrap();
        store
            .write_exact(
                &format!("{}claim.json", store.record_path(unfinished.id()).unwrap()),
                &canonical(&claim).unwrap(),
            )
            .unwrap();
        assert_eq!(query(PULL_REQUEST), Ok(2));
        assert_eq!(query(NEVER_APPROVED), Ok(0));

        // One of two approvals: the remaining one must not hide the loss.
        let index = store.approval_index_key(record.private()).unwrap().unwrap();
        delete(&store, &provider, &index);
        let lost = query(PULL_REQUEST).unwrap_err();
        let name = index
            .strip_prefix(&store.namespace_prefix().unwrap())
            .unwrap();
        assert_eq!(
            lost,
            RetainedEvidenceError::Lost {
                object: name.to_owned()
            }
        );
        assert_eq!(
            lost.to_string(),
            format!("retained evidence is lost: {name}")
        );
        assert!(
            store
                .lookup_approval_statements(DESTINATION, lookup(PULL_REQUEST))
                .is_err()
        );
        assert_eq!(store.read_record(record.id()).err(), Some(lost.clone()));
        assert_eq!(query(NEVER_APPROVED), Ok(0));

        // The other index as well, and then the claim that named the first.
        let other_index = store.approval_index_key(other.private()).unwrap().unwrap();
        delete(&store, &provider, &other_index);
        assert!(query(PULL_REQUEST).is_err());
        let claim_key = format!("{}claim.json", store.record_path(record.id()).unwrap());
        delete(&store, &provider, &claim_key);
        assert_eq!(query(PULL_REQUEST), Err(lost));
        assert_eq!(query(NEVER_APPROVED), Ok(0));
    }

    /// A finished approval whose stored objects are then changed, and the
    /// answer of its query.
    fn query_after(
        record: &Record,
        change: impl FnOnce(&CloudPrivateStore<'_>, &InMemory, &str, &str),
    ) -> Result<usize, RetainedEvidenceError> {
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        publish(&store, record);
        let path = store.record_path(record.id()).unwrap();
        let index = store.approval_index_key(record.private()).unwrap().unwrap();
        change(&store, &provider, &path, &index);
        store
            .approval_statements(DESTINATION, lookup(PULL_REQUEST))
            .map(|found| found.len())
    }

    #[test]
    #[trace("FR-107-AC-10", "FR-107-AC-13")]
    fn a_partly_deleted_approval_is_named_and_never_reads_as_no_approvals() {
        let record = approval_record();
        let name = |file: &str| {
            format!(
                "{}{}/{file}",
                record_prefix(REPOSITORY).unwrap(),
                record.id().as_str()
            )
        };
        // The claim still names the index entry.
        for with_outcome in [true, false] {
            let mut lost = String::new();
            let answer = query_after(&record, |store, provider, path, index| {
                delete(store, provider, index);
                delete(store, provider, &format!("{path}private.json"));
                if !with_outcome {
                    delete(store, provider, &format!("{path}outcome.json"));
                }
                lost = store.object_name(index);
            });
            assert_eq!(answer, Err(RetainedEvidenceError::Lost { object: lost }));
        }
        // Nothing names the query any more, but the loss is still visible.
        for remaining in ["outcome.json", "public.json"] {
            let answer = query_after(&record, |store, provider, path, index| {
                delete(store, provider, index);
                for file in ["claim.json", "private.json", "public.json", "outcome.json"] {
                    if file != remaining {
                        delete(store, provider, &format!("{path}{file}"));
                    }
                }
            });
            assert_eq!(
                answer,
                Err(RetainedEvidenceError::Lost {
                    object: name("private.json")
                }),
                "{remaining}"
            );
        }
    }

    #[test]
    #[trace("FR-107-AC-14")]
    fn a_record_of_unknown_query_stops_lookups_until_the_operator_reviewed_it() {
        const PLANTED_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e38";
        let record = approval_record();
        let claim = |path: &str| format!("{path}claim.json");
        let private = |path: &str| format!("{path}private.json");

        // The private form still tells the query of an unreadable claim.
        let mut lost = String::new();
        let answer = query_after(&record, |store, provider, path, index| {
            delete(store, provider, index);
            plant(store, provider, &claim(path), b"{}");
            lost = store.object_name(index);
        });
        assert_eq!(answer, Err(RetainedEvidenceError::Lost { object: lost }));

        // Nothing tells the query: the unreadable object is named.
        for private_remains in [true, false] {
            let mut unreadable = String::new();
            let answer = query_after(&record, |store, provider, path, index| {
                delete(store, provider, index);
                plant(store, provider, &claim(path), b"{}");
                unreadable = if private_remains {
                    plant(store, provider, &private(path), b"{}");
                    store.object_name(&private(path))
                } else {
                    delete(store, provider, &private(path));
                    store.object_name(&claim(path))
                };
            });
            assert_eq!(
                answer,
                Err(RetainedEvidenceError::Inconsistent { object: unreadable })
            );
        }

        // Create permission is enough to add such a record.
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        publish(&store, &record);
        let planted = RecordId::try_from(PLANTED_ID.to_owned()).unwrap();
        let query = |pull_request| {
            store
                .approval_statements(DESTINATION, lookup(pull_request))
                .map(|found| found.len())
        };
        let namespace = store.namespace_prefix().unwrap();
        let records = format!("{namespace}{}", record_prefix(REPOSITORY).unwrap());
        for file in ["private.json", "outcome.json"] {
            plant(&store, &provider, &format!("{records}notes/{file}"), b"{}");
        }
        assert_eq!(query(PULL_REQUEST), Ok(1), "not a record folder");
        let planted_key = private(&store.record_path(&planted).unwrap());
        plant(&store, &provider, &planted_key, b"{}");
        for pull_request in [PULL_REQUEST, "fictional/ledger#43"] {
            assert_eq!(
                query(pull_request),
                Err(store.inconsistent(&planted_key)),
                "{pull_request}"
            );
        }
        let reviewed = format!("{namespace}approval-index/reviewed/{PLANTED_ID}.json");
        plant(&store, &provider, &reviewed, b"{}");
        assert_eq!(query(PULL_REQUEST), Ok(1));
        assert_eq!(query("fictional/ledger#43"), Ok(0));
        assert!(store.read_record(&planted).is_err());
    }

    #[test]
    #[trace("FR-107-AC-12")]
    fn an_approval_is_never_paired_with_the_result_of_another_statement() {
        const REFUSED_ID: &str = "0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35";
        let published = approval_record();
        let refused = approval_record_saying(REFUSED_ID, PULL_REQUEST, "reject release");
        let mut moved = published.private().clone();
        moved.statement.clone_from(&refused.private().statement);
        let mut emptied = published.private().clone();
        emptied.statement = None;
        for old in [false, true] {
            for altered in [&moved, &emptied] {
                let provider = Arc::new(InMemory::new());
                let policy = publisher_policy();
                let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
                publish(&store, &published);
                let path = store.record_path(published.id()).unwrap();
                if old {
                    sign_as_v1(&store, &provider, &format!("{path}outcome.json"));
                }
                assert!(store.read_record(published.id()).is_ok());
                let bytes = canonical(altered).unwrap();
                let claim = store.claim_for(altered, &bytes).unwrap();
                let private_key = format!("{path}private.json");
                plant(&store, &provider, &private_key, &bytes);
                plant(
                    &store,
                    &provider,
                    &format!("{path}claim.json"),
                    &canonical(&claim).unwrap(),
                );
                let inconsistent = store.inconsistent(&private_key);
                assert_eq!(
                    store.read_record(published.id()).err(),
                    Some(inconsistent.clone()),
                    "old: {old}"
                );
                assert!(
                    store
                        .approval_statements(DESTINATION, lookup(PULL_REQUEST))
                        .is_err(),
                    "old: {old}"
                );
                for public in [published.public(), &change_record_form(&published)] {
                    let replay =
                        store.prepare_record(DESTINATION, altered, public, SinkKind::PrivateStore);
                    assert!(
                        !matches!(
                            replay,
                            Ok(StorePreparation::AlreadyPublished
                                | StorePreparation::AlreadyRefused)
                        ),
                        "old: {old}: {replay:?}"
                    );
                }
            }
        }

        // The publisher stores nothing of such a pair.
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider), &policy);
        for (private, public) in [
            (&moved, published.public()),
            (&emptied, published.public()),
            (published.private(), &change_record_form(&published)),
        ] {
            assert_eq!(
                store.prepare_record(DESTINATION, private, public, SinkKind::PrivateStore),
                Err(StoreError)
            );
        }
        let mut stored = 0;
        store
            .visit(&store.namespace_prefix().unwrap(), |_, _| stored += 1)
            .unwrap();
        assert_eq!(stored, 0);
        store
            .write_private(DESTINATION, published.private())
            .unwrap();
        let other = approval_record_saying(RECORD_ID, PULL_REQUEST, "reject release");
        assert_eq!(
            store.write_public(DESTINATION, &signed_public(&other)),
            Err(StoreError)
        );
        store
            .write_public(DESTINATION, &signed_public(&published))
            .unwrap();
    }

    #[test]
    #[trace("FR-107-AC-8")]
    fn signed_outcome_names_the_exact_retained_forms() {
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider), &policy);
        let published = approval_record();
        publish(&store, &published);
        let refused = approval_record_with_id("0b9d6a3e-4f1c-4a52-9d0e-6c1f7a2b8e35", PULL_REQUEST);
        store.write_private(DESTINATION, refused.private()).unwrap();
        store
            .write_publish_outcome(
                DESTINATION,
                refused.id(),
                SinkKind::PrivateStore,
                ApprovalStatementPublishOutcome::Refused,
            )
            .unwrap();
        for (record, has_public) in [(&published, true), (&refused, false)] {
            let path = store.record_path(record.id()).unwrap();
            let digest = |name: &str| {
                store
                    .read(&format!("{path}{name}"))
                    .unwrap()
                    .map(|bytes| sha256_hex(&bytes))
            };
            let outcome: serde_json::Value = serde_json::from_slice(
                &store.read(&format!("{path}outcome.json")).unwrap().unwrap(),
            )
            .unwrap();
            let statement = &outcome["evidence"];
            assert_eq!(
                statement["protocol"],
                "engineering-assurance.cloud-terminal-outcome/v2"
            );
            assert_eq!(
                statement["forms"],
                json!({"private_sha256": digest("private.json"), "public_sha256": digest("public.json")})
            );
            assert_eq!(statement["forms"]["public_sha256"].is_string(), has_public);
        }
    }

    #[test]
    #[trace("FR-107-AC-9")]
    fn an_old_record_keeps_its_approvals_and_its_replay_without_a_new_signature() {
        let provider = Arc::new(InMemory::new());
        let policy = publisher_policy();
        let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
        let record = approval_record();
        publish(&store, &record);
        let path = store.record_path(record.id()).unwrap();
        let outcome_key = format!("{path}outcome.json");
        sign_as_v1(&store, &provider, &outcome_key);
        let old_outcome = store.read(&outcome_key).unwrap();
        assert_eq!(
            store.read_record(record.id()).unwrap().integrity.state,
            IntegrityState::NotProvable
        );
        assert_eq!(
            store
                .approval_statements(DESTINATION, lookup(PULL_REQUEST))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore
                )
                .unwrap(),
            StorePreparation::AlreadyPublished
        );
        finish(&store, &record);
        assert_eq!(store.read(&outcome_key).unwrap(), old_outcome);
        assert!(
            store
                .write_publish_outcome(
                    DESTINATION,
                    record.id(),
                    SinkKind::PrivateStore,
                    ApprovalStatementPublishOutcome::Refused
                )
                .is_err()
        );
    }

    #[test]
    #[trace("FR-107-AC-11")]
    fn the_publisher_signs_only_the_forms_it_was_given() {
        let policy = publisher_policy();
        let record = approval_record();
        for altered in [false, true] {
            let provider = Arc::new(InMemory::new());
            let store = memory_store(CloudObjects::from_provider(provider.clone()), &policy);
            store
                .prepare_record(
                    DESTINATION,
                    record.private(),
                    record.public(),
                    SinkKind::PrivateStore,
                )
                .unwrap();
            let mut forged = signed_public(&record);
            forged.signature = Some(Signature::try_from("Zm9yZ2Vk").unwrap());
            assert!(store.write_public(DESTINATION, &forged).is_err());
            store
                .write_public(DESTINATION, &signed_public(&record))
                .unwrap();
            let path = store.record_path(record.id()).unwrap();
            if altered {
                let key = format!("{path}private.json");
                overwrite(&store, &provider, &key, |private| {
                    private["ticket_text"] = json!("ALTERED BY STORAGE WRITER");
                });
                let digest = sha256_hex(&store.read(&key).unwrap().unwrap());
                overwrite(&store, &provider, &format!("{path}claim.json"), |claim| {
                    claim["private_sha256"] = json!(digest);
                });
            }
            let signed = store.write_publish_outcome(
                DESTINATION,
                record.id(),
                SinkKind::PrivateStore,
                ApprovalStatementPublishOutcome::Published,
            );
            assert_eq!(signed.is_ok(), !altered);
            let outcome = store.read(&format!("{path}outcome.json")).unwrap();
            assert_eq!(outcome.is_some(), !altered);
        }
    }
}
