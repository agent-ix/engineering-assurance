// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Verifies one release attestation set in process, for `offline-verify`
//! (FR-114). The release verdict and the approval source come from the tag, the
//! record, the commit and the receiver's inputs, never from the statements.

use std::collections::BTreeSet;
use std::path::Path;

use engineering_assurance::assurance_package::request::Transparency;
use engineering_assurance::attestation_signing::{SourceWorkflowPolicy, VerificationFailure};
use engineering_assurance::attestation_verify::{
    ApprovalSource, ArtifactSubject, AttestationVerificationError, ExpectedRelease, ReleaseInputs,
    ReleaseVerdicts, SignedStatement, canonical_digest, check_test_result, policy_uri, verifier_id,
    verify_release_attestation_set,
};
use engineering_assurance::offline_verify::{
    Fact, ReleaseArtifact, ReleaseAttestationTrust, StatementFiles,
};
use engineering_assurance::receipt::ReceiptStatus;
use engineering_assurance::record_sink::config::{
    SinkConfig, SinkKind, Visibility, resolve_sink_for_repository,
};
use engineering_assurance::release::{
    Changes, Check, Facts, MAX_SBOM_BYTES, RELEASE_RECORD_DIGEST_PREFIX, Reason, SBOM_MEDIA_TYPE,
    is_repository_path, reasons,
};
use engineering_assurance::signature_grade::ApprovalKind;
use ix_trace_rs::implements;
use serde_json::{Value, json};

use crate::approval_verify_host::Assessment;
use crate::attestation_verify_host::{
    MAX_ARTIFACT_BYTES, MAX_ARTIFACTS, MAX_DOCUMENT_BYTES, absolute_file, read_bounded,
    sha256_canonical_bytes, sha256_file,
};
use crate::offline_git::{Commit, LocalGitError, LocalRepository, TagTarget, TreeEntry};
use crate::offline_verify_host::{
    MAX_TRUST_BYTES, Refusal, TagSigners, bundle_verifier, encode, receipt, signer, tag_approval,
};
use crate::receipt_host::{valid_branch, valid_github_repository};
use crate::release_host::{RELEASE_SCHEMA, ReleaseDocument, document};
use crate::release_report_host::{PreviousCommit, ReportSource, report_outcome};

/// Largest release record read.
const MAX_RECORD_BYTES: u64 = 16 * 1024 * 1024;
/// Largest change report read.
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;

/// Verifies the attestation set of the release a tag names. A tag that is not a
/// release is reported with the FR-047 reasons.
#[implements("FR-114-AC-7", "FR-114-AC-21")]
pub(crate) fn verify(
    repository: &LocalRepository,
    trust: &ReleaseAttestationTrust,
    host_seconds: u64,
    facts: &mut Vec<Fact>,
    basis: &mut Vec<Fact>,
) -> Result<Value, Refusal> {
    let [signer_ref] = trust.signer.references.as_slice() else {
        return Err("signer_identity_invalid");
    };
    if !signer_ref.starts_with("refs/tags/") {
        return Err("signer_identity_invalid");
    }
    let signer_policy = signer(&trust.signer)?;
    if !valid_github_repository(&trust.repository)
        || !valid_branch(&trust.base_branch)
        || !is_repository_path(&trust.record_path)
    {
        return Err("release_input_invalid");
    }

    let (commit, failed) = release(repository, trust, host_seconds, facts, basis)?;
    if !failed.is_empty() {
        return Ok(json!({
            "status": "not_released",
            "tag": trust.tag,
            "reasons": encode(&failed)?,
        }));
    }
    let (approval_source, receipt_tests) = approval_source(repository, trust, &commit, basis)?;

    let provenance = Statement::read(&trust.statements.provenance)?;
    let sbom = Statement::read(&trust.statements.sbom)?;
    let test_result = Statement::read(&trust.statements.test_result)?;
    let summary = Statement::read(&trust.statements.summary)?;
    let expected = ExpectedRelease {
        repository: trust.repository.clone(),
        tag: trust.tag.clone(),
        commit: commit.id.clone(),
        policy_uri: policy_uri(&trust.repository, &trust.base_branch),
        verifier_id: verifier_id(
            &trust.signer.repository,
            &trust.signer.workflow_path,
            signer_ref,
        ),
        artifacts: artifacts(&trust.artifacts)?,
        input_digests: [provenance.digest()?, sbom.digest()?, test_result.digest()?],
        approval_source,
    };
    verify_release_attestation_set(
        &bundle_verifier(&trust.trusted_root_path)?,
        &signer_policy,
        &SourceWorkflowPolicy::from(&trust.source),
        &expected,
        ReleaseVerdicts {
            release_verified: failed.is_empty(),
            roles_satisfied: true,
            approval_source,
        },
        ReleaseInputs {
            provenance: provenance.signed(),
            sbom: sbom.signed(),
            test_result: test_result.signed(),
        },
        summary.signed(),
    )
    .map_err(|error| {
        if let AttestationVerificationError::TestsNotPassed(tests) = &error {
            // Above the lines that state what was checked.
            let lines = tests.lines().iter();
            facts.splice(0..0, lines.map(|(label, value)| Fact::new(label, value)));
        }
        failure_code(&error)
    })?;
    // A set over any other test result is refused.
    basis.push(Fact::new("release test result", "PASSED"));
    let mut result = json!({
        "status": "verified",
        "tag": trust.tag,
        "commit": commit.id,
    });
    // The release rests on the receipt, so what the receipt warns of is part
    // of its result.
    if !receipt_tests.is_empty() {
        facts.splice(0..0, receipt_test_facts(&receipt_tests));
        result["test_results"] = Value::Array(receipt_tests);
    }
    Ok(result)
}

/// The report lines for the test results of the receipt, within the bounds of
/// a refused release test result.
#[implements("FR-114-AC-22")]
pub(crate) fn receipt_test_facts(tests: &[Value]) -> Vec<Fact> {
    tests
        .iter()
        .filter_map(|test| check_test_result(|name| test.get(name)).err())
        .flat_map(|stated| {
            stated
                .lines()
                .iter()
                .map(|(label, value)| {
                    let label = match *label {
                        "failed test" => "receipt failed test",
                        "warned test" => "receipt warned test",
                        _ => "receipt test result",
                    };
                    Fact::new(label, value.clone())
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The commit a release tag names and every failed FR-047 check.
#[implements("FR-047-AC-5", "FR-047-AC-22", "FR-114-AC-7")]
fn release(
    repository: &LocalRepository,
    trust: &ReleaseAttestationTrust,
    host_seconds: u64,
    checked: &mut Vec<Fact>,
    basis: &mut Vec<Fact>,
) -> Result<(Commit, Vec<Reason>), Refusal> {
    let git = LocalGitError::code;
    let signers = TagSigners::capture(
        &trust.allowed_signers_path,
        trust.revoked_keys_path.as_deref(),
        trust.gitsign.as_ref(),
    )?;
    let target = repository.tag(&trust.tag).map_err(git)?;
    let TagTarget::Annotated {
        commit: Some(commit),
        ..
    } = &target
    else {
        return Err("release_tag_invalid");
    };
    let commit = repository.commit(commit).map_err(git)?;
    checked.push(Fact::new("commit", &commit.id));
    let Some(entry) = repository.entry(&commit, &trust.record_path).map_err(git)? else {
        return Ok((commit, vec![Reason::Check(Check::RecordUnreadable)]));
    };
    let Ok(record_bytes) = repository.blob(&entry, MAX_RECORD_BYTES) else {
        return Ok((commit, vec![Reason::Check(Check::RecordUnreadable)]));
    };
    let record = document::<ReleaseDocument>(&record_bytes, RELEASE_SCHEMA)
        .filter(|record| record.is_valid_at(&trust.record_path));
    let Some(record) = record else {
        return Ok((commit, vec![Reason::Check(Check::RecordInvalid)]));
    };

    let record_digest = format!("{RELEASE_RECORD_DIGEST_PREFIX}{}", entry.id);
    checked.push(Fact::new("record id", &record.id));
    checked.push(Fact::new("record digest", &record_digest));
    let approval = signers.check(
        target,
        (&record.id, &record_digest),
        ApprovalKind::Release,
        host_seconds,
    )?;
    basis.extend(tag_approval(&signers, approval.approval()));
    let facts = facts(repository, trust, &commit, &record, &approval)?;
    Ok((commit, reasons(&facts)))
}

/// What FR-047 decides a release from, read from the commit and its baseline.
#[implements("FR-114-AC-7")]
fn facts(
    repository: &LocalRepository,
    trust: &ReleaseAttestationTrust,
    commit: &Commit,
    record: &ReleaseDocument,
    approval: &Assessment,
) -> Result<Facts, Refusal> {
    let git = LocalGitError::code;
    let baseline = repository
        .has_commit(&record.baseline_commit)
        .then(|| repository.commit(&record.baseline_commit))
        .transpose()
        .map_err(git)?;
    let at_baseline = |path: &str| {
        baseline
            .as_ref()
            .map(|baseline| {
                repository
                    .entry(baseline, path)
                    .map(|entry| entry.is_some())
            })
            .transpose()
            .map_err(git)
    };
    let changes = repository.changes(commit).map_err(git)?;
    let added = |path: &str| {
        changes
            .iter()
            .any(|change| change.added && change.path == path.as_bytes())
    };
    let sbom_path = record.sbom_path();
    let report_path = record.change_report_path.as_deref();
    let sbom_valid = match &record.sbom_artifact {
        Some(artifact) => {
            let path = artifact.artifact_ref();
            let bytes = repository
                .entry(commit, path)
                .map_err(git)?
                .filter(|entry| entry.regular)
                .and_then(|entry| repository.blob(&entry, MAX_SBOM_BYTES).ok());
            Some(
                added(path)
                    && at_baseline(path)? != Some(true)
                    && bytes
                        .is_some_and(|bytes| artifact.matches_bytes(path, SBOM_MEDIA_TYPE, &bytes)),
            )
        }
        None => None,
    };
    let change_report = match (report_path, record.previous_release_tag.as_deref()) {
        (Some(path), Some(tag)) => match commit.parents.as_slice() {
            [parent] => report_outcome(
                &Objects(repository),
                &commit.id,
                parent,
                (path, tag),
                added(path),
            )?
            .failed_check(),
            _ => None,
        },
        _ => None,
    };
    Ok(Facts {
        approval: approval.status(),
        approver_is_decision_owner: approval
            .approval()
            .is_some_and(|approval| approval.approver == record.decision_owner),
        child_of_baseline: baseline
            .as_ref()
            .map(|baseline| commit.parents == [baseline.id.as_str()]),
        changes: Changes {
            only_record_and_snapshot: changes.iter().all(|change| {
                [
                    Some(trust.record_path.as_str()),
                    Some(record.snapshot_path.as_str()),
                    sbom_path,
                    report_path,
                ]
                .into_iter()
                .flatten()
                .any(|path| change.path == path.as_bytes())
            }),
            record_added: added(&trust.record_path),
            snapshot_added: added(&record.snapshot_path),
        },
        snapshot_present_at_baseline: at_baseline(&record.snapshot_path)?,
        // One object named the commit and carried the approval.
        tag_object_matches: true,
        sbom_valid,
        change_report,
        // An offline check authorizes nothing now.
        signer_authority: None,
        meaning_approves: None,
    })
}

/// The Git objects of the repository, read in process.
struct Objects<'a>(&'a LocalRepository);

impl ReportSource for Objects<'_> {
    type File = TreeEntry;
    type Failure = Refusal;

    fn is_present_at(&self, commit: &str, path: &str) -> Result<bool, Refusal> {
        let commit = self.0.commit(commit).map_err(LocalGitError::code)?;
        let entry = self.0.entry(&commit, path).map_err(LocalGitError::code)?;
        Ok(entry.is_some())
    }

    fn regular_file(&self, commit: &str, path: &str) -> Result<Option<TreeEntry>, Refusal> {
        let commit = self.0.commit(commit).map_err(LocalGitError::code)?;
        let entry = self.0.entry(&commit, path).map_err(LocalGitError::code)?;
        Ok(entry.filter(|entry| entry.regular))
    }

    fn read(&self, file: &TreeEntry) -> Result<Vec<u8>, Refusal> {
        self.0
            .blob(file, MAX_REPORT_BYTES)
            .map_err(LocalGitError::code)
    }

    fn previous_release(&self, tag: &str) -> Result<Option<PreviousCommit>, Refusal> {
        let git = LocalGitError::code;
        let Some(commit) = self.0.peeled_tag_commit(tag).map_err(git)? else {
            return Ok(None);
        };
        let parents = self.0.commit(&commit).map_err(git)?.parents;
        Ok(match <[String; 1]>::try_from(parents) {
            Ok([baseline]) => Some(PreviousCommit { commit, baseline }),
            Err(_) => None,
        })
    }

    fn follows(&self, baseline: &str, previous: &str) -> Result<bool, Refusal> {
        self.0
            .is_first_parent_ancestor(baseline, previous)
            .map_err(LocalGitError::code)
    }
}

/// Where the approvals of the release are: in the signed tag when the sink
/// configuration retains no statements, and otherwise in a verified receipt
/// for the same repository and commit, with the test results that receipt
/// shows as no clean pass.
#[implements("FR-114-AC-7", "FR-114-AC-22")]
fn approval_source(
    repository: &LocalRepository,
    trust: &ReleaseAttestationTrust,
    commit: &Commit,
    basis: &mut Vec<Fact>,
) -> Result<(ApprovalSource, Vec<Value>), Refusal> {
    let visibility = match trust.signer.transparency {
        Transparency::PublicLog => Visibility::Public,
        Transparency::TimestampOnly => Visibility::Private,
    };
    let sink = read_bounded(Path::new(&trust.sink_config_path), MAX_TRUST_BYTES)
        .ok()
        .and_then(|bytes| SinkConfig::parse(&bytes).ok())
        .and_then(|config| {
            resolve_sink_for_repository(Some(&config), visibility, &trust.repository).ok()
        })
        .ok_or("sink_config_invalid")?;
    if sink.sink == SinkKind::None {
        return Ok((ApprovalSource::SignedTag, Vec::new()));
    }
    let input = trust.receipt.as_ref().ok_or("release_receipt_missing")?;
    if input.repository != trust.repository || input.commit != commit.id {
        return Err("release_receipt_subject_mismatch");
    }
    let receipt = receipt(repository, input, basis)?;
    if receipt.status == ReceiptStatus::Verified {
        Ok((ApprovalSource::PerPrStatements, receipt.test_results))
    } else {
        Err("release_receipt_not_verified")
    }
}

/// The digest of every released file, under the name the statements give it.
fn artifacts(files: &[ReleaseArtifact]) -> Result<Vec<ArtifactSubject>, Refusal> {
    let mut names = BTreeSet::new();
    if files.len() > MAX_ARTIFACTS || !files.iter().all(|file| names.insert(&file.name)) {
        return Err("release_input_invalid");
    }
    files
        .iter()
        .map(|file| {
            let sha256 = absolute_file(Path::new(&file.path), MAX_ARTIFACT_BYTES)
                .and_then(|path| sha256_file(&path))
                .map_err(|()| "release_artifact_unavailable")?;
            Ok(ArtifactSubject {
                name: file.name.clone(),
                sha256,
            })
        })
        .collect()
}

struct Statement {
    payload: Vec<u8>,
    bundle: String,
}

impl Statement {
    fn read(files: &StatementFiles) -> Result<Self, Refusal> {
        let read = |path: &str| {
            read_bounded(Path::new(path), MAX_DOCUMENT_BYTES)
                .map_err(|()| "release_statement_unavailable")
        };
        Ok(Self {
            payload: read(&files.payload_path)?,
            bundle: String::from_utf8(read(&files.bundle_path)?)
                .map_err(|_| "release_statement_invalid")?,
        })
    }

    fn digest(&self) -> Result<String, Refusal> {
        canonical_digest(&self.payload, sha256_canonical_bytes)
            .map_err(|_| "release_statement_invalid")
    }

    fn signed(&self) -> SignedStatement<'_> {
        SignedStatement {
            payload: &self.payload,
            bundle_json: &self.bundle,
        }
    }
}

const fn failure_code(error: &AttestationVerificationError) -> Refusal {
    match error {
        AttestationVerificationError::Signature(VerificationFailure::InvalidSignature) => {
            "release_statement_signature_invalid"
        }
        AttestationVerificationError::Signature(VerificationFailure::UntrustedSigner) => {
            "release_statement_signer_untrusted"
        }
        AttestationVerificationError::Signature(VerificationFailure::WrongSubject)
        | AttestationVerificationError::WrongSubject => "release_statement_subject_mismatch",
        AttestationVerificationError::Signature(VerificationFailure::InvalidStatement)
        | AttestationVerificationError::PredicateInvalid
        | AttestationVerificationError::DigestUnavailable => "release_statement_invalid",
        AttestationVerificationError::SummaryInvalid => "release_summary_mismatch",
        AttestationVerificationError::SummaryWithoutApprovalSource => {
            "release_summary_approval_source_missing"
        }
        AttestationVerificationError::NotPassed => "release_not_verified",
        AttestationVerificationError::TestsNotPassed(_) => "release_tests_not_passed",
    }
}
