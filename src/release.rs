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

use std::collections::BTreeMap;

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::approval_verify::ApprovalStatus;
use crate::release_history::is_tag_name;
use crate::signature_verify::SignerAuthority;

/// The release verifier's maximum supported SBOM size.
pub const MAX_SBOM_BYTES: u64 = 8 * 1024 * 1024;

/// The `Signed-off-meaning` that the `release` command writes, and the only one
/// that approves a release where the committed list of meanings is absent.
pub const RELEASE_MEANING: &str = "approved for release";

/// What the record digest of a release tag starts with, before the object id
/// git reports for the Release record at the release commit (FR-047).
pub const RELEASE_RECORD_DIGEST_PREFIX: &str = "git-blob:";

/// The media type of a release SBOM in the signed Release record.
pub const SBOM_MEDIA_TYPE: &str = "application/vnd.cyclonedx+json";

/// A list of meanings names nothing that could approve.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("a list of approving meanings is not empty and has no blank entry")]
pub struct NoApprovingMeaning;

/// The meanings that approve, as the caller of a check names them. The wording
/// is the caller's own; this product gives none of its own a verdict.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Vec<String>")]
pub struct ApprovingMeanings(Vec<String>);

impl TryFrom<Vec<String>> for ApprovingMeanings {
    type Error = NoApprovingMeaning;

    #[implements("FR-047-AC-28", "FR-111-AC-11")]
    fn try_from(meanings: Vec<String>) -> Result<Self, Self::Error> {
        if meanings.is_empty() || meanings.iter().any(|meaning| meaning.trim().is_empty()) {
            return Err(NoApprovingMeaning);
        }
        Ok(Self(meanings))
    }
}

impl ApprovingMeanings {
    /// The list of a repository that has no meanings file.
    #[implements("FR-047-AC-29")]
    #[must_use]
    pub fn without_a_file() -> Self {
        Self(vec![RELEASE_MEANING.to_owned()])
    }

    /// Whether an approval that states `meanings` approves: each of them is in
    /// the list as exact text. A second meaning that is not listed may take back
    /// what the first one says.
    #[implements("FR-047-AC-28", "FR-111-AC-11")]
    #[must_use]
    pub fn approve<T: AsRef<str>>(&self, meanings: &[T]) -> bool {
        !meanings.is_empty()
            && meanings
                .iter()
                .all(|meaning| self.0.iter().any(|listed| listed == meaning.as_ref()))
    }
}

#[derive(Deserialize)]
enum MeaningsProtocol {
    #[serde(rename = "engineering-assurance.release-meanings/v1")]
    V1,
}

/// The committed file in which a repository names its approving meanings.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseMeaningsFile {
    #[serde(rename = "protocol")]
    _protocol: MeaningsProtocol,
    /// The meanings of a release tag that approve its release.
    pub release_tag: ApprovingMeanings,
    /// For each role, the meanings of an approval that approve. Without the
    /// member the meaning of a role approval is not judged.
    #[serde(default, deserialize_with = "present_roles")]
    pub roles: Option<BTreeMap<String, ApprovingMeanings>>,
}

/// A `roles` member that is there has a value; a `null` is not an absent one.
fn present_roles<'de, D>(
    deserializer: D,
) -> Result<Option<BTreeMap<String, ApprovingMeanings>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    BTreeMap::deserialize(deserializer).map(Some)
}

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
    is_repository_path(path)
        && [record_path, snapshot_path]
            .into_iter()
            .all(|other| !conflict(path, other))
}

/// Whether two paths are equal or one is a directory of the other.
fn conflict(path: &str, other: &str) -> bool {
    fn ancestor(path: &str, other: &str) -> bool {
        other
            .strip_prefix(path)
            .is_some_and(|suffix| suffix.starts_with('/'))
    }

    path == other || ancestor(path, other) || ancestor(other, path)
}

/// Whether the optional `previous_release_tag` and `change_report_path` of a
/// Release record are valid together with the paths of its record, snapshot and
/// declared SBOM.
#[implements("FR-103-AC-5")]
#[must_use]
pub fn is_change_report_valid(
    previous_release_tag: Option<&str>,
    change_report_path: Option<&str>,
    (record_path, snapshot_path, sbom_path): (&str, &str, Option<&str>),
) -> bool {
    previous_release_tag.is_none_or(is_tag_name)
        && change_report_path.is_none_or(|path| {
            previous_release_tag.is_some()
                && is_repository_path(path)
                && path != record_path
                && path != snapshot_path
                && sbom_path.is_none_or(|sbom| !conflict(path, sbom))
        })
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

/// Whether a more tolerant reader could find frontmatter in a document in which
/// [`frontmatter`] finds none: the block has no end, or a byte order mark or
/// white space stands before it.
#[must_use]
pub fn may_open_frontmatter(document: &str) -> bool {
    document
        .trim_start_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
        .starts_with("---")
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
    /// A key that signed the tag is outside the validity dates of the trust input
    /// at the time of the run, and the request asks for a current signer.
    SignerNotCurrent,
    /// A key that signed the tag is valid at the time of the run, but not at the
    /// later time that the request names.
    SignerExpiresSoon,
    /// The check of a current signer could not be completed.
    SignerCheckIncomplete,
    /// The tag is signed with gitsign, and the request asks for a current signer.
    GitsignSignerNotAccepted,
    /// The tag states a meaning that the request does not list as approving.
    MeaningNotApproving,
    /// The release commit does not add the named change report as a regular file.
    ChangeReportMissing,
    /// The previous release tag gives no release to compare with.
    ChangeReportPreviousInvalid,
    /// The change report does not name the baselines of the two releases.
    ChangeReportMismatch,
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
    /// The first failed check of the change report the record names. `None`
    /// means the record names none, the report passed every check, or the
    /// release commit has no single parent to check it against.
    pub change_report: Option<Check>,
    /// What the run found about the signer at its own time, not at the date the
    /// tag claims. `None` means the question was not asked.
    pub signer_authority: Option<SignerAuthority>,
    /// Whether the caller lists every meaning of the tag as approving. `None`
    /// means the caller named no meanings.
    pub meaning_approves: Option<bool>,
}

/// Every failed check, in a fixed order. The release is `released` exactly when
/// the list is empty.
#[implements(
    "FR-047-AC-12",
    "FR-047-AC-22",
    "FR-047-AC-24",
    "FR-047-AC-27",
    "FR-047-AC-28",
    "FR-047-AC-31",
    "FR-047-AC-33",
    "FR-097-AC-16"
)]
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
    if let Some(failed) = facts.change_report {
        check(true, failed);
    }
    for (authority, reason) in [
        (SignerAuthority::NotCurrent, Check::SignerNotCurrent),
        (SignerAuthority::ExpiresSoon, Check::SignerExpiresSoon),
        (SignerAuthority::Unchecked, Check::SignerCheckIncomplete),
        (
            SignerAuthority::WithoutEntry,
            Check::GitsignSignerNotAccepted,
        ),
    ] {
        check(
            approved && facts.signer_authority == Some(authority),
            reason,
        );
    }
    check(
        approved && facts.meaning_approves == Some(false),
        Check::MeaningNotApproving,
    );
    found
}

#[cfg(kani)]
mod proofs {
    use ix_trace_rs::trace;

    use super::{ApprovalStatus, Changes, Facts, SignerAuthority, reasons};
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

    /// Every approval status and combination of release facts with no change
    /// report, with at most ten reasons for an approved tag.
    #[trace("FR-047-AC-12")]
    #[kani::proof]
    #[kani::unwind(12)]
    fn release_has_no_reasons_exactly_when_the_required_facts_hold() {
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
            change_report: None,
            signer_authority: match kani::any::<u8>() % 6 {
                0 => None,
                1 => Some(SignerAuthority::Current),
                2 => Some(SignerAuthority::NotCurrent),
                3 => Some(SignerAuthority::ExpiresSoon),
                4 => Some(SignerAuthority::WithoutEntry),
                _ => Some(SignerAuthority::Unchecked),
            },
            meaning_approves: kani::any(),
        };
        let expected = facts.approval == ApprovalStatus::Approved
            && facts.approver_is_decision_owner
            && facts.tag_object_matches
            && facts.child_of_baseline == Some(true)
            && facts.changes.only_record_and_snapshot
            && facts.changes.record_added
            && facts.changes.snapshot_added
            && facts.snapshot_present_at_baseline != Some(true)
            && facts.sbom_valid != Some(false)
            && matches!(
                facts.signer_authority,
                None | Some(SignerAuthority::Current)
            )
            && facts.meaning_approves != Some(false);
        let reasons = reasons(&facts);
        assert_eq!(reasons.is_empty(), expected);
        kani::cover!(
            reasons.is_empty() && facts.sbom_valid.is_none(),
            "release without declared SBOM"
        );
        kani::cover!(
            reasons.is_empty() && facts.sbom_valid == Some(true),
            "release with valid SBOM"
        );
        kani::cover!(
            reasons.len() == 1 && facts.sbom_valid == Some(false),
            "invalid SBOM alone"
        );
        kani::cover!(
            reasons.len() == 10 && facts.approval == ApprovalStatus::Approved,
            "all reasons for an approved tag"
        );
    }
}
