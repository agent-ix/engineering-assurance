// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release-changes` command (FR-102).
//!
//! The range is the one `release-history` reads. This adapter compares the two
//! baseline trees and lists the run records added in the range, with the same
//! isolated git and object access only: no working tree and no ref written. It
//! opens no run record.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use engineering_assurance::release_changes::{
    ChangedPath, ComparisonError, MAX_CHANGED_PATHS, PreviousRelease, RELEASE_CHANGES_PROTOCOL,
    ReleaseChanges, changed_paths,
};
use engineering_assurance::release_history::{is_commit_hash, is_records_dir, is_tag_name};
use ix_trace_rs::implements;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::release_history_host::{files_added, files_at};
use crate::release_host::{GitFailure, commit_of, git, is_shallow};
use crate::release_range_host::{RangeError, previous_release, range_is_empty};
use crate::verifier_tools::NULL_DEVICE;

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-changes-request/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    baseline_commit: String,
    #[serde(deserialize_with = "required_tag")]
    previous_release_tag: Option<String>,
    #[serde(default = "default_evidence_runs_dir")]
    evidence_runs_dir: String,
    max_paths: u32,
}

/// The member must be present: a tag name or `null`. With `deserialize_with`,
/// serde no longer treats an absent `Option` member as `null`.
fn required_tag<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

/// The run directory of FR-030.
fn default_evidence_runs_dir() -> String {
    "spec/evidence/runs".to_owned()
}

/// Typed refusal that produces no result.
#[derive(Debug, Error)]
pub(crate) enum ReleaseChangesError {
    /// The request is not readable JSON.
    #[error("release-changes request is not readable JSON")]
    Unreadable,
    /// The request is not an exact release-changes request.
    #[error("release-changes request is not an exact release-changes request")]
    Invalid,
    /// The request names no previous release.
    #[error("release-changes has nothing to compare a first release with")]
    FirstRelease,
    /// The baseline commit is not in the repository.
    #[error("release-changes baseline commit is not in the repository")]
    BaselineUnknown,
    /// No tag of that name exists under `refs/tags/`.
    #[error("release-changes previous release tag is not under refs/tags/")]
    PreviousTagUnknown,
    /// The tag does not peel to a commit with exactly one parent.
    #[error("release-changes previous release tag does not name a one-parent commit")]
    PreviousNotReleaseCommit,
    /// The previous baseline commit is not an ancestor of the baseline commit.
    #[error("release-changes previous baseline commit is not an ancestor of the baseline commit")]
    PreviousNotAncestor,
    /// The previous baseline commit is an ancestor, but not on the first-parent history.
    #[error(
        "release-changes previous baseline commit is not on the baseline's first-parent history"
    )]
    PreviousNotOnFirstParent,
    /// A path to be reported is not UTF-8.
    #[error("release-changes path to be reported is not UTF-8")]
    PathUnrepresentable,
    /// The repository is a shallow clone.
    #[error("release-changes repository is shallow")]
    Shallow,
    /// Git could not answer a read the result needs.
    #[error("release-changes could not read the repository with git")]
    GitFailed,
    /// The result cannot be encoded.
    #[error("release-changes result cannot be encoded")]
    ResultEncoding,
}

impl ReleaseChangesError {
    /// Stable machine error code.
    #[implements("FR-102-AC-5", "FR-102-AC-7")]
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "release_changes_request_unreadable",
            Self::Invalid => "release_changes_request_invalid",
            Self::FirstRelease => "release_changes_first_release_has_no_previous",
            Self::BaselineUnknown => "release_changes_baseline_commit_unknown",
            Self::PreviousTagUnknown => "release_changes_previous_tag_unknown",
            Self::PreviousNotReleaseCommit => "release_changes_previous_not_a_release_commit",
            Self::PreviousNotAncestor => "release_changes_previous_not_ancestor",
            Self::PreviousNotOnFirstParent => "release_changes_previous_not_on_first_parent",
            Self::PathUnrepresentable => "release_changes_path_unrepresentable",
            Self::Shallow => "release_changes_repository_shallow",
            Self::GitFailed => "release_changes_git_failed",
            Self::ResultEncoding => "release_changes_result_encoding_failed",
        }
    }
}

impl From<GitFailure> for ReleaseChangesError {
    fn from(_: GitFailure) -> Self {
        Self::GitFailed
    }
}

impl From<RangeError> for ReleaseChangesError {
    fn from(error: RangeError) -> Self {
        match error {
            RangeError::TagUnknown => Self::PreviousTagUnknown,
            RangeError::NotReleaseCommit => Self::PreviousNotReleaseCommit,
            RangeError::NotAncestor => Self::PreviousNotAncestor,
            RangeError::NotOnFirstParent => Self::PreviousNotOnFirstParent,
            RangeError::Git => Self::GitFailed,
        }
    }
}

impl From<ComparisonError> for ReleaseChangesError {
    fn from(error: ComparisonError) -> Self {
        match error {
            ComparisonError::Malformed => Self::GitFailed,
            ComparisonError::PathUnrepresentable => Self::PathUnrepresentable,
        }
    }
}

/// Runs one request document and returns the result line.
#[implements("FR-102-AC-1", "FR-102-AC-5", "FR-049-AC-5")]
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ReleaseChangesError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| ReleaseChangesError::Unreadable)?;
    let request: Request =
        serde_json::from_value(value).map_err(|_| ReleaseChangesError::Invalid)?;
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !is_commit_hash(&request.baseline_commit)
        || !is_records_dir(&request.evidence_runs_dir)
        || !(1..=MAX_CHANGED_PATHS).contains(&request.max_paths)
        || !request
            .previous_release_tag
            .as_deref()
            .is_none_or(is_tag_name)
    {
        return Err(ReleaseChangesError::Invalid);
    }
    let Some(tag) = request.previous_release_tag.clone() else {
        return Err(ReleaseChangesError::FirstRelease);
    };
    let repository = request.repository.as_path();
    if is_shallow(repository)? {
        return Err(ReleaseChangesError::Shallow);
    }
    let baseline = commit_of(repository, &request.baseline_commit)?
        .ok_or(ReleaseChangesError::BaselineUnknown)?;
    let previous = previous_release(repository, &tag)?;
    // Refuses a previous baseline off the first-parent history. Without a commit
    // in the range both readings below are empty.
    range_is_empty(repository, &baseline, Some(&previous.baseline))?;
    let (changed_paths, truncated) = compare(&request, &previous.baseline, &baseline)?;
    let added_evidence_runs = runs_added(&request, &previous.baseline, &baseline)?;
    let result = ReleaseChanges {
        protocol: RELEASE_CHANGES_PROTOCOL.to_owned(),
        baseline_commit: request.baseline_commit,
        previous_release: PreviousRelease {
            tag,
            commit: previous.commit,
        },
        previous_baseline_commit: previous.baseline,
        changed_paths,
        truncated,
        added_evidence_runs,
    };
    let mut line = serde_json::to_vec(&result).map_err(|_| ReleaseChangesError::ResultEncoding)?;
    line.push(b'\n');
    Ok(line)
}

/// The net difference of the two baseline trees. Every setting that the
/// repository's configuration or working tree could supply is fixed here:
/// the rename limit, the ignoring of submodules, and the attributes that tell
/// rename detection which files are binary. The comparison runs in a scratch
/// repository that reads the objects of the request's repository through an
/// alternate and has no working tree, index, configuration or attributes, so
/// that no git version can take any of them from the repository.
#[implements(
    "FR-102-AC-1",
    "FR-102-AC-2",
    "FR-102-AC-4",
    "FR-102-AC-6",
    "FR-102-AC-8"
)]
fn compare(
    request: &Request,
    previous: &str,
    baseline: &str,
) -> Result<(Vec<ChangedPath>, bool), ReleaseChangesError> {
    let objects = git(
        &request.repository,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    )?;
    if !objects.status.success() {
        return Err(ReleaseChangesError::GitFailed);
    }
    let objects = String::from_utf8(objects.stdout).map_err(|_| ReleaseChangesError::GitFailed)?;
    let scratch = tempfile::tempdir().map_err(|_| ReleaseChangesError::GitFailed)?;
    let (root, info) = (scratch.path(), scratch.path().join("objects/info"));
    fs::create_dir_all(&info)
        .and_then(|()| fs::create_dir(root.join("refs")))
        .and_then(|()| fs::write(root.join("HEAD"), "ref: refs/heads/none\n"))
        .and_then(|()| fs::write(info.join("alternates"), objects))
        .map_err(|_| ReleaseChangesError::GitFailed)?;
    // A scratch repository of the id width of the request has no other format.
    if baseline.len() == 64 {
        fs::write(
            root.join("config"),
            "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectFormat = sha256\n",
        )
        .map_err(|_| ReleaseChangesError::GitFailed)?;
    }
    let git_dir = format!("--git-dir={}", root.display());
    let attributes = format!("core.attributesFile={NULL_DEVICE}");
    let output = git(
        root,
        &[
            "-c",
            attributes.as_str(),
            git_dir.as_str(),
            "diff-tree",
            "-r",
            "-z",
            "--name-status",
            "--find-renames=50%",
            "-l1000",
            "--ignore-submodules=none",
            previous,
            baseline,
        ],
    )?;
    if !output.status.success() {
        return Err(ReleaseChangesError::GitFailed);
    }
    let max = usize::try_from(request.max_paths).map_err(|_| ReleaseChangesError::Invalid)?;
    Ok(changed_paths(&output.stdout, max)?)
}

/// The files under `evidence_runs_dir` that a commit of the range added and
/// that are present at `baseline`, in path order.
#[implements("FR-102-AC-1", "FR-102-AC-3", "FR-102-AC-7")]
fn runs_added(
    request: &Request,
    previous: &str,
    baseline: &str,
) -> Result<Vec<String>, ReleaseChangesError> {
    let directory = request.evidence_runs_dir.trim_end_matches('/');
    let under = format!("{directory}/");
    let present = files_at(&request.repository, baseline, directory)?;
    files_added(&request.repository, baseline, Some(previous), directory)?
        .into_iter()
        .map(|file| file.path)
        .filter(|path| path.starts_with(under.as_bytes()) && present.contains_key(path))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|path| String::from_utf8(path).map_err(|_| ReleaseChangesError::PathUnrepresentable))
        .collect()
}
