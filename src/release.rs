// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Decision of whether a signed release tag is a named person's release of one
//! baseline commit, the single parent of the release commit (FR-047, FR-051).
//!
//! The module is pure. It takes the `approval-verify` status of the tag
//! (FR-041), which owns every signature, trailer and meaning rule, and the
//! facts the git adapter read about the baseline commit and the release commit, and
//! lists every failed check. The SBOM binding also supplies the byte check
//! shared by the release writer, verifier and evidence consumers.

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

use crate::approval_verify::ApprovalStatus;

/// The release verifier's maximum supported SBOM size.
pub const MAX_SBOM_BYTES: u64 = 8 * 1024 * 1024;

/// The media type of a release SBOM in the signed Release record.
pub const SBOM_MEDIA_TYPE: &str = "application/vnd.cyclonedx+json";

/// A signed Release record's identity for a `CycloneDX` JSON artifact.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SbomArtifact {
    artifact_ref: String,
    media_type: String,
    digest: String,
}

impl SbomArtifact {
    /// Captures the identity of a bounded SBOM at a valid repository path.
    #[implements("FR-094-AC-9")]
    #[must_use]
    pub fn capture(artifact_ref: String, bytes: &[u8]) -> Option<Self> {
        (is_repository_path(&artifact_ref) && within_sbom_bound(bytes)).then(|| Self {
            artifact_ref,
            media_type: SBOM_MEDIA_TYPE.to_owned(),
            digest: ix_signet::grading::sha256_digest(bytes),
        })
    }

    /// The repository-relative path to read at the verified release commit.
    #[must_use]
    pub fn artifact_ref(&self) -> &str {
        &self.artifact_ref
    }

    /// The media type declared for the artifact.
    #[must_use]
    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    /// The digest of the exact artifact bytes, including the algorithm prefix.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Checks the signed tuple and its path against the other release paths.
    #[implements("FR-047-AC-22", "FR-048-AC-22")]
    #[must_use]
    pub fn is_valid_for(&self, record_path: &str, snapshot_path: &str) -> bool {
        self.is_valid() && is_sbom_path(&self.artifact_ref, record_path, snapshot_path)
    }

    /// Checks exact bytes and their identity against a binding obtained from
    /// a trusted release verification. The caller can parse the same byte
    /// slice after a match, even if the BOM has no components.
    #[implements("FR-047-AC-25", "FR-047-AC-22", "FR-047-AC-23")]
    #[must_use]
    pub fn matches_bytes(&self, artifact_ref: &str, media_type: &str, bytes: &[u8]) -> bool {
        self.is_valid()
            && self.artifact_ref == artifact_ref
            && self.media_type == media_type
            && within_sbom_bound(bytes)
            && self.digest == ix_signet::grading::sha256_digest(bytes)
    }

    fn is_valid(&self) -> bool {
        is_repository_path(&self.artifact_ref)
            && self.media_type == SBOM_MEDIA_TYPE
            && self.digest.strip_prefix("sha256:").is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
    }
}

fn within_sbom_bound(bytes: &[u8]) -> bool {
    u64::try_from(bytes.len()).is_ok_and(|len| len <= MAX_SBOM_BYTES)
}

/// Whether the prospective SBOM path can coexist with the release's record
/// and snapshot as a repository file.
#[implements("FR-047-AC-22", "FR-094-AC-10")]
#[must_use]
pub fn is_sbom_path(path: &str, record_path: &str, snapshot_path: &str) -> bool {
    fn ancestor(path: &str, other: &str) -> bool {
        other
            .strip_prefix(path)
            .is_some_and(|suffix| suffix.starts_with('/'))
    }

    is_repository_path(path)
        && [record_path, snapshot_path]
            .into_iter()
            .all(|other| path != other && !ancestor(path, other) && !ancestor(other, path))
}

/// Whether `path` is a repository-relative path of a release record, a release
/// evidence snapshot or another repository file: not empty, no leading `/`, no empty,
/// `.` or `..` segment, no glob character, no control character and no segment
/// starting with a space.
#[must_use]
pub fn is_repository_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && !segment.starts_with(' ')
                && !segment.chars().any(|c| {
                    c.is_control() || matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\')
                })
        })
}

/// The YAML frontmatter of a Markdown document: the text between an opening
/// `---` line at the very start and the next `---` line.
#[must_use]
pub fn frontmatter(document: &str) -> Option<&str> {
    let body = document
        .strip_prefix("---\n")
        .or_else(|| document.strip_prefix("---\r\n"))?;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some(&body[..offset]);
        }
        offset += line.len();
    }
    None
}

/// A failed check of a release other than the FR-041 status.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    /// The release record cannot be read at the release commit.
    RecordUnreadable,
    /// The release record is not a valid Release document.
    RecordInvalid,
    /// The baseline commit the record names is not in the repository.
    BaselineCommitUnknown,
    /// The release commit has no single parent equal to the baseline commit.
    ReleaseCommitNotChildOfBaseline,
    /// The release commit changes a path outside the record, snapshot or bound SBOM.
    ReleaseCommitChangesOtherPaths,
    /// The release commit does not add the record.
    ReleaseCommitRecordNotAdded,
    /// The release commit does not add the snapshot.
    ReleaseCommitSnapshotNotAdded,
    /// The snapshot path exists at the baseline commit.
    SnapshotPathPresentAtBaseline,
    /// The approver is not the record's `decision_owner`.
    DecisionOwnerMismatch,
    /// The approving tag object differs from the object that resolved the commit.
    ReleaseTagObjectChanged,
    /// The bound SBOM does not match the artifact added in the release commit.
    SbomArtifactInvalid,
}

/// One reason a release is not a release.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Reason {
    /// The FR-041 status of the tag, when it is not `approved`.
    Approval(ApprovalStatus),
    /// Another failed check.
    Check(Check),
}

/// What a release commit changes against its parent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Changes {
    /// Whether it changes only the paths permitted by the release record.
    pub only_record_and_snapshot: bool,
    /// Whether it adds the record.
    pub record_added: bool,
    /// Whether it adds the snapshot.
    pub snapshot_added: bool,
}

/// The facts of a release whose record was readable and valid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Facts {
    /// The FR-041 status of the tag.
    pub approval: ApprovalStatus,
    /// Whether the FR-041 approver equals `decision_owner` byte for byte; only
    /// read when the approval is `approved`.
    pub approver_is_decision_owner: bool,
    /// Whether the release commit has exactly one parent, the baseline commit
    /// the record names; `None` when that commit is not in the repository.
    pub child_of_baseline: Option<bool>,
    /// What the release commit changes.
    pub changes: Changes,
    /// Whether the snapshot path exists at the baseline commit; `None` when the
    /// baseline commit is unknown.
    pub snapshot_present_at_baseline: Option<bool>,
    /// Whether the approved tag object resolved the release commit. Read
    /// only when the approval is `approved`.
    pub tag_object_matches: bool,
    /// Whether the declared SBOM matches the added file. `None` means the
    /// signed record has no SBOM binding.
    pub sbom_valid: Option<bool>,
}

/// Every failed check, in a fixed order. The release is `released` exactly when
/// the list is empty.
#[implements("FR-047-AC-12", "FR-047-AC-22", "FR-047-AC-24", "FR-097-AC-16")]
#[must_use]
pub fn reasons(facts: &Facts) -> Vec<Reason> {
    let mut found = Vec::new();
    let approved = facts.approval == ApprovalStatus::Approved;
    if !approved {
        found.push(Reason::Approval(facts.approval));
    }
    let mut check = |failed: bool, reason: Check| {
        if failed {
            found.push(Reason::Check(reason));
        }
    };
    check(
        facts.child_of_baseline.is_none(),
        Check::BaselineCommitUnknown,
    );
    check(
        facts.child_of_baseline == Some(false),
        Check::ReleaseCommitNotChildOfBaseline,
    );
    check(
        !facts.changes.only_record_and_snapshot,
        Check::ReleaseCommitChangesOtherPaths,
    );
    check(
        !facts.changes.record_added,
        Check::ReleaseCommitRecordNotAdded,
    );
    check(
        !facts.changes.snapshot_added,
        Check::ReleaseCommitSnapshotNotAdded,
    );
    check(
        facts.snapshot_present_at_baseline == Some(true),
        Check::SnapshotPathPresentAtBaseline,
    );
    check(
        approved && !facts.approver_is_decision_owner,
        Check::DecisionOwnerMismatch,
    );
    check(
        approved && !facts.tag_object_matches,
        Check::ReleaseTagObjectChanged,
    );
    check(facts.sbom_valid == Some(false), Check::SbomArtifactInvalid);
    found
}

#[cfg(kani)]
mod proofs {
    use super::{ApprovalStatus, Changes, Facts, reasons};
    use crate::signature_grade::SignatureGrade;

    fn approval() -> ApprovalStatus {
        match kani::any::<u8>() {
            0 => ApprovalStatus::Approved,
            1 => ApprovalStatus::WrongRecord,
            2 => ApprovalStatus::UntrustedSigner,
            3 => ApprovalStatus::MeaningMissing,
            4 => ApprovalStatus::SignedBad,
            5 => ApprovalStatus::Unsigned,
            6 => ApprovalStatus::Unverifiable,
            grade => ApprovalStatus::Graded(
                SignatureGrade::ALL[usize::from(grade) % SignatureGrade::ALL.len()],
            ),
        }
    }

    /// FR-047-AC-12: over every approval status and every combination of facts,
    /// a release has no reason against it exactly when each fact holds. The
    /// proof takes the facts as given; it says nothing about how they are read
    /// from the repository. The bound is the eleven reasons `reasons` can push.
    #[kani::proof]
    #[kani::unwind(12)]
    fn a_release_is_released_exactly_when_every_fact_holds() {
        let facts = Facts {
            approval: approval(),
            approver_is_decision_owner: kani::any(),
            child_of_baseline: kani::any(),
            changes: Changes {
                only_record_and_snapshot: kani::any(),
                record_added: kani::any(),
                snapshot_added: kani::any(),
            },
            snapshot_present_at_baseline: kani::any(),
            tag_object_matches: kani::any(),
            sbom_valid: kani::any(),
        };
        let every_fact_holds = facts.approval == ApprovalStatus::Approved
            && facts.approver_is_decision_owner
            && facts.tag_object_matches
            && facts.child_of_baseline == Some(true)
            && facts.changes.only_record_and_snapshot
            && facts.changes.record_added
            && facts.changes.snapshot_added
            && facts.snapshot_present_at_baseline != Some(true)
            && facts.sbom_valid != Some(false);
        let count = reasons(&facts).len();
        assert!((count == 0) == every_fact_holds);
        kani::cover!(count == 0, "a release without a reason against it");
        kani::cover!(count == 1, "one reason alone");
        kani::cover!(count == 8, "every reason an approved tag can have");
    }
}
