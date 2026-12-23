// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The signed-policy condition of the managed review gate (FR-109).

use std::path::Path;

use engineering_assurance::{
    approval_verify::ApprovalStatus, signature_grade::ApprovalKind,
    signature_verify::SignerAuthority,
};
use ix_trace_rs::implements;
use thiserror::Error;

use crate::{
    approval_verify_host::{LogLookup, assess},
    producer_identity::ProducerIdentity,
    receipt_host::is_full_object_id,
    release_host::{commit_of, git},
    release_setup_host::ALLOWED_SIGNERS_PATH,
    signature_verify_host::{
        AllowedSignersSource, CaptureFailure, ENROLLMENT_SUFFIX, Grading, POLICY_SUFFIX,
        capture_allowed_signers, check_tag, committed_trust_blob,
    },
};

const REVIEW_POLICY_PATH: &str = ".engineering-assurance/approval-policy.json";
const PROTECTED_REF_PREFIX: &str = "refs/remotes/origin/";

/// Immutable merge input and the fetched protected ref from the trusted workflow.
#[derive(Clone, Copy)]
pub(crate) struct ManagedSource<'a> {
    pub(crate) repository: &'a Path,
    pub(crate) protected_ref: &'a str,
    pub(crate) merge_preview: &'a str,
}

/// Why the signed-policy condition refused the pull request.
#[derive(Debug, Error)]
pub(crate) enum PolicyError {
    #[error(
        "managed signer verification requires a repository, protected remote ref and full preview"
    )]
    Input,
    #[error("the merge preview does not match the current protected base and reviewed head")]
    Stale,
    #[error("the managed signer policy files could not be read or validated")]
    Files,
    #[error("the temporary folder cannot hold the managed signer list")]
    TemporaryFolder,
    #[error("the reviewed head does not include the current protected base")]
    OldBase,
    #[error("the merged policy differs from the reviewed policy")]
    MergeMismatch,
    #[error(
        "the current signer policy has no valid approval of the proposed policy change by a listed key within its validity dates"
    )]
    Approval,
    #[error(
        "a key that approved the signer policy change is outside its validity dates now; a signer whose key is valid now must approve"
    )]
    SignerNotCurrent,
    #[error(
        "the check of the validity dates of the approving key did not finish, which says nothing about the key; run the gate again"
    )]
    SignerCheckIncomplete,
}

impl PolicyError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Input => "review_gate_signer_policy_input_invalid",
            Self::Stale => "review_gate_signer_policy_stale_preview",
            Self::Files => "review_gate_signer_policy_files_invalid",
            Self::TemporaryFolder => "review_gate_signer_policy_temporary_folder_unwritable",
            Self::OldBase => "review_gate_signer_policy_base_changed",
            Self::MergeMismatch => "review_gate_signer_policy_merge_mismatch",
            Self::Approval => "review_gate_signer_policy_approval_required",
            Self::SignerNotCurrent => "review_gate_signer_policy_signer_not_current",
            Self::SignerCheckIncomplete => "review_gate_signer_policy_signer_check_incomplete",
        }
    }
}

/// One captured protected base, reviewed head and candidate merge preview.
pub(crate) struct ManagedPolicy<'a> {
    source: ManagedSource<'a>,
    base: String,
    head: &'a str,
}

impl<'a> ManagedPolicy<'a> {
    #[implements("FR-109-AC-4")]
    pub(crate) fn capture(source: ManagedSource<'a>, head: &'a str) -> Result<Self, PolicyError> {
        let repository = source.repository;
        if !repository.is_absolute()
            || !source
                .protected_ref
                .strip_prefix(PROTECTED_REF_PREFIX)
                .is_some_and(|name| !name.is_empty() && name != "HEAD")
            || !is_full_object_id(source.merge_preview)
            || !is_full_object_id(head)
        {
            return Err(PolicyError::Input);
        }
        let base = protected_commit(source)?;
        if commit_of(repository, source.merge_preview)
            .map_err(|_| PolicyError::Stale)?
            .as_deref()
            != Some(source.merge_preview)
        {
            return Err(PolicyError::Stale);
        }
        let output = git(
            repository,
            &["show", "-s", "--format=%P", source.merge_preview],
        )
        .map_err(|_| PolicyError::Stale)?;
        let parents = std::str::from_utf8(&output.stdout).map_err(|_| PolicyError::Stale)?;
        if !output.status.success() || !parents.split_ascii_whitespace().eq([base.as_str(), head]) {
            return Err(PolicyError::Stale);
        }
        Ok(Self { source, base, head })
    }

    #[implements("FR-109-AC-3")]
    pub(crate) fn review_policy(&self) -> Result<String, PolicyError> {
        committed_trust_blob(self.source.repository, &self.base, REVIEW_POLICY_PATH)
            .map_err(|_| PolicyError::Files)?
            .map(|blob| blob.content)
            .ok_or(PolicyError::Files)
    }

    #[implements("FR-109-AC-1", "FR-109-AC-4", "FR-109-AC-5")]
    pub(crate) fn verify(&self) -> Result<(), PolicyError> {
        let repository = self.source.repository;
        let previous = PolicyFiles::read(repository, &self.base)?;
        let proposed = PolicyFiles::read(repository, self.head)?;
        let preview = PolicyFiles::read(repository, self.source.merge_preview)?;
        if proposed != preview {
            return Err(PolicyError::MergeMismatch);
        }
        if previous != proposed {
            let ancestor = git(
                repository,
                &["merge-base", "--is-ancestor", &self.base, self.head],
            )
            .map_err(|_| PolicyError::OldBase)?;
            if !ancestor.status.success() {
                return Err(PolicyError::OldBase);
            }
            self.verify_approval(&proposed)?;
        }
        if protected_commit(self.source)? != self.base {
            return Err(PolicyError::Stale);
        }
        Ok(())
    }

    /// The approval must verify at the date its tag claims, and its signer's
    /// entry must also be valid at the clock sample of this run.
    #[implements(
        "FR-109-AC-1",
        "FR-109-AC-2",
        "FR-109-AC-5",
        "FR-109-AC-10",
        "FR-109-AC-11",
        "FR-109-AC-13",
        "FR-037-AC-27"
    )]
    fn verify_approval(&self, proposed: &PolicyFiles) -> Result<(), PolicyError> {
        let snapshot = |commit| {
            let address = format!("{commit}:{ALLOWED_SIGNERS_PATH}");
            let source = AllowedSignersSource::parse(&address).ok_or(PolicyError::Files)?;
            capture_allowed_signers(self.source.repository, &source).map_err(
                |failure| match failure {
                    CaptureFailure::TemporaryFolder => PolicyError::TemporaryFolder,
                    CaptureFailure::Invalid | CaptureFailure::Git(_) => PolicyError::Files,
                },
            )
        };
        snapshot(self.head)?;
        let trust = snapshot(&self.base)?;
        let tag = format!("refs/tags/ea-signer-policy/{}/{}", self.base, self.head);
        let record_id = format!("signer-policy:{}:{}", self.base, self.head);
        let digest = proposed.digest();
        let producer = ProducerIdentity::sample().ok_or(PolicyError::Approval)?;
        let log = LogLookup::production();
        let checked = check_tag(
            self.source.repository,
            &tag,
            &trust,
            None,
            Grading {
                kind: Some(ApprovalKind::ChangeApproval),
                host_seconds: producer.generated_seconds(),
                log_time: None,
            },
        );
        let directly_targets_head = checked.tag_object.as_deref().is_some_and(|object| {
            let mut lines = object.split(|byte| *byte == b'\n');
            lines.next().and_then(|line| line.strip_prefix(b"object "))
                == Some(self.head.as_bytes())
                && lines.next() == Some(b"type commit".as_slice())
        });
        let assessment = assess(&checked, &record_id, &digest, &log);
        if !directly_targets_head || assessment.status() != ApprovalStatus::Approved {
            return Err(PolicyError::Approval);
        }
        let (approval, object) = assessment
            .approval()
            .zip(checked.tag_object.as_deref())
            .ok_or(PolicyError::Approval)?;
        match trust.authority_at(object, &approval.approver, producer.generated_seconds()) {
            SignerAuthority::Current => Ok(()),
            SignerAuthority::NotCurrent | SignerAuthority::ExpiresSoon => {
                Err(PolicyError::SignerNotCurrent)
            }
            SignerAuthority::WithoutEntry => Err(PolicyError::Approval),
            SignerAuthority::Unchecked => Err(PolicyError::SignerCheckIncomplete),
        }
    }
}

fn protected_commit(source: ManagedSource<'_>) -> Result<String, PolicyError> {
    let output = git(
        source.repository,
        &["show-ref", "--hash", "--verify", "--", source.protected_ref],
    )
    .map_err(|_| PolicyError::Stale)?;
    let id = std::str::from_utf8(&output.stdout)
        .map_err(|_| PolicyError::Stale)?
        .trim_end();
    if !output.status.success()
        || !is_full_object_id(id)
        || commit_of(source.repository, id)
            .map_err(|_| PolicyError::Stale)?
            .as_deref()
            != Some(id)
    {
        return Err(PolicyError::Stale);
    }
    Ok(id.to_owned())
}

/// Git identities of the three files captured as one signer policy.
#[derive(Eq, PartialEq)]
struct PolicyFiles {
    signers: String,
    enrollment: Option<String>,
    verifier_policy: Option<String>,
}

impl PolicyFiles {
    fn read(repository: &Path, commit: &str) -> Result<Self, PolicyError> {
        let blob_id = |path| {
            committed_trust_blob(repository, commit, path)
                .map(|blob| blob.map(|blob| blob.id))
                .map_err(|_| PolicyError::Files)
        };
        Ok(Self {
            signers: blob_id(ALLOWED_SIGNERS_PATH)?.ok_or(PolicyError::Files)?,
            enrollment: blob_id(&format!("{ALLOWED_SIGNERS_PATH}{ENROLLMENT_SUFFIX}"))?,
            verifier_policy: blob_id(&format!("{ALLOWED_SIGNERS_PATH}{POLICY_SUFFIX}"))?,
        })
    }

    fn digest(&self) -> String {
        format!(
            "git-blobs:{}:{}:{}",
            self.signers,
            self.enrollment.as_deref().unwrap_or("absent"),
            self.verifier_policy.as_deref().unwrap_or("absent")
        )
    }
}
