// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Adapter for the `release-history` command (FR-052).
//!
//! The history is read with the `signature-verify` adapter's isolated git and
//! object access only: no working tree and no ref written. Of a record's
//! content only its `change_requests` is interpreted, from its blob at the
//! baseline commit. The pure request rules, the record path grammar and the
//! change-request grammar come from the library; this adapter walks the
//! first-parent history and renders the one result line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use engineering_assurance::release_history::{
    ChangeRequest, RecordPath, change_requests_of, is_commit_hash, is_records_dir, is_tag_name,
    record_of_path,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::release_host::{GitFailure, commit_of, git, is_shallow};

const REQUEST_PROTOCOL: &str = "engineering-assurance.release-history-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-history/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    baseline_commit: String,
    #[serde(deserialize_with = "required_tag")]
    previous_release_tag: Option<String>,
    records_dir: String,
}

/// The member must be present: a tag name or `null`. With `deserialize_with`,
/// serde no longer treats an absent `Option` member as `null`.
fn required_tag<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

/// Typed refusal that produces no list.
#[derive(Debug, Error)]
pub(crate) enum ReleaseHistoryError {
    /// The request is not readable JSON.
    #[error("release-history request is not readable JSON")]
    Unreadable,
    /// The request is not an exact release-history request.
    #[error("release-history request is not an exact release-history request")]
    Invalid,
    /// The baseline commit is not in the repository.
    #[error("release-history baseline commit is not in the repository")]
    BaselineUnknown,
    /// No tag of that name exists under `refs/tags/`.
    #[error("release-history previous release tag is not under refs/tags/")]
    PreviousTagUnknown,
    /// The tag does not peel to a commit with exactly one parent.
    #[error("release-history previous release tag does not name a one-parent commit")]
    PreviousNotReleaseCommit,
    /// The previous baseline commit is not an ancestor of the baseline commit.
    #[error("release-history previous baseline commit is not an ancestor of the baseline commit")]
    PreviousNotAncestor,
    /// The previous baseline commit is an ancestor, but not on the first-parent history.
    #[error(
        "release-history previous baseline commit is not on the baseline's first-parent history"
    )]
    PreviousNotOnFirstParent,
    /// A record path fits the grammar but cannot be reported.
    #[error("release-history record path fits the grammar but cannot be reported")]
    RecordUnrepresentable,
    /// A listed record at the baseline is not a JSON object with unique
    /// member names, or its `change_requests` breaks the grammar.
    #[error(
        "release-history record at the baseline is not a JSON object with unique member names or its change_requests is malformed"
    )]
    RecordUnreadable,
    /// The repository is a shallow clone.
    #[error("release-history repository is shallow")]
    Shallow,
    /// Git could not answer a read the list needs.
    #[error("release-history could not read the repository with git")]
    GitFailed,
    /// The result cannot be encoded.
    #[error("release-history result cannot be encoded")]
    ResultEncoding,
}

impl ReleaseHistoryError {
    /// Stable machine error code.
    #[implements("FR-052-AC-6", "FR-052-AC-18")]
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "release_history_request_unreadable",
            Self::Invalid => "release_history_request_invalid",
            Self::BaselineUnknown => "release_history_baseline_commit_unknown",
            Self::PreviousTagUnknown => "release_history_previous_tag_unknown",
            Self::PreviousNotReleaseCommit => "release_history_previous_not_a_release_commit",
            Self::PreviousNotAncestor => "release_history_previous_not_ancestor",
            Self::PreviousNotOnFirstParent => "release_history_previous_not_on_first_parent",
            Self::RecordUnrepresentable => "release_history_record_unrepresentable",
            Self::RecordUnreadable => "release_history_record_unreadable",
            Self::Shallow => "release_history_repository_shallow",
            Self::GitFailed => "release_history_git_failed",
            Self::ResultEncoding => "release_history_result_encoding_failed",
        }
    }
}

impl From<GitFailure> for ReleaseHistoryError {
    fn from(_: GitFailure) -> Self {
        Self::GitFailed
    }
}

#[derive(Serialize)]
struct PreviousRelease<'a> {
    tag: &'a str,
    commit: &'a str,
}

#[derive(Serialize)]
struct RecordLine {
    record_id: String,
    revision: u64,
    path: String,
    commit: String,
    change_requests: Vec<ChangeRequest>,
}

#[derive(Serialize)]
struct ResultLine<'a> {
    protocol: &'static str,
    baseline_commit: &'a str,
    previous_release: Option<PreviousRelease<'a>>,
    records: Vec<RecordLine>,
}

/// Runs one request document and returns the result line.
#[implements("FR-052-AC-6", "FR-052-AC-18")]
pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ReleaseHistoryError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| ReleaseHistoryError::Unreadable)?;
    let request: Request =
        serde_json::from_value(value).map_err(|_| ReleaseHistoryError::Invalid)?;
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !is_commit_hash(&request.baseline_commit)
        || !is_records_dir(&request.records_dir)
        || !request
            .previous_release_tag
            .as_deref()
            .is_none_or(is_tag_name)
    {
        return Err(ReleaseHistoryError::Invalid);
    }
    let repository = request.repository.as_path();
    if is_shallow(repository)? {
        return Err(ReleaseHistoryError::Shallow);
    }
    let baseline = commit_of(repository, &request.baseline_commit)?
        .ok_or(ReleaseHistoryError::BaselineUnknown)?;
    let previous = match request.previous_release_tag.as_deref() {
        Some(tag) => Some((tag, previous_release(repository, tag)?)),
        None => None,
    };
    let previous_baseline = previous
        .as_ref()
        .map(|(_, release)| release.baseline.as_str());
    let records = if range_is_empty(repository, &baseline, previous_baseline)? {
        Vec::new()
    } else {
        records_added(
            repository,
            &baseline,
            previous_baseline,
            &request.records_dir,
        )?
    };
    let line = ResultLine {
        protocol: RESULT_PROTOCOL,
        baseline_commit: &request.baseline_commit,
        previous_release: previous.as_ref().map(|(tag, release)| PreviousRelease {
            tag,
            commit: &release.commit,
        }),
        records,
    };
    let mut bytes = serde_json::to_vec(&line).map_err(|_| ReleaseHistoryError::ResultEncoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// A previous release: the release commit a tag peels to and its single parent.
struct PreviousCommit {
    commit: String,
    baseline: String,
}

fn previous_release(repository: &Path, tag: &str) -> Result<PreviousCommit, ReleaseHistoryError> {
    let reference = format!("refs/tags/{tag}");
    let object =
        tag_object(repository, &reference)?.ok_or(ReleaseHistoryError::PreviousTagUnknown)?;
    let commit =
        commit_of(repository, &object)?.ok_or(ReleaseHistoryError::PreviousNotReleaseCommit)?;
    let mut parents = commit_ids(
        repository,
        &[
            "rev-list",
            "--parents",
            "-n",
            "1",
            "--end-of-options",
            &commit,
        ],
    )?
    .into_iter();
    // The first id is the commit itself; the release commit has exactly one parent.
    let (Some(_), Some(baseline), None) = (parents.next(), parents.next(), parents.next()) else {
        return Err(ReleaseHistoryError::PreviousNotReleaseCommit);
    };
    Ok(PreviousCommit { commit, baseline })
}

/// The whitespace-separated ids git prints for `arguments`.
fn commit_ids(repository: &Path, arguments: &[&str]) -> Result<Vec<String>, GitFailure> {
    let output = git(repository, arguments)?;
    if !output.status.success() {
        return Err(GitFailure);
    }
    let text = String::from_utf8(output.stdout).map_err(|_| GitFailure)?;
    Ok(text.split_whitespace().map(str::to_owned).collect())
}

/// The object id of the ref `reference` itself, or `None` when no such ref
/// exists. Unlike `rev-parse`, `show-ref --verify` never guesses another ref.
fn tag_object(repository: &Path, reference: &str) -> Result<Option<String>, GitFailure> {
    let output = git(
        repository,
        &["show-ref", "--verify", "--hash", "--", reference],
    )?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8(output.stdout).map_err(|_| GitFailure)?;
    let id = text.trim_end_matches('\n');
    Ok((!id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_owned()))
}

/// Whether the range from `previous` to `baseline` holds no commit, after
/// checking that `previous` is on the first-parent history of `baseline`.
fn range_is_empty(
    repository: &Path,
    baseline: &str,
    previous: Option<&str>,
) -> Result<bool, ReleaseHistoryError> {
    let Some(previous) = previous else {
        return Ok(false);
    };
    if previous == baseline {
        return Ok(true);
    }
    let ancestor = git(
        repository,
        &["merge-base", "--is-ancestor", previous, baseline],
    )?;
    match ancestor.status.code() {
        Some(0) => {}
        Some(1) => return Err(ReleaseHistoryError::PreviousNotAncestor),
        _ => return Err(ReleaseHistoryError::GitFailed),
    }
    // The commits above `previous`: it is on the first-parent line exactly when
    // the oldest of them has it as its first parent.
    let excluded = format!("^{previous}");
    let lines = git(
        repository,
        &[
            "rev-list",
            "--first-parent",
            "--parents",
            "--end-of-options",
            baseline,
            &excluded,
        ],
    )?;
    if !lines.status.success() {
        return Err(ReleaseHistoryError::GitFailed);
    }
    let text = String::from_utf8(lines.stdout).map_err(|_| GitFailure)?;
    let oldest = text.lines().next_back().ok_or(GitFailure)?;
    if oldest.split_whitespace().nth(1) == Some(previous) {
        Ok(false)
    } else {
        Err(ReleaseHistoryError::PreviousNotOnFirstParent)
    }
}

/// Records added by a commit of `range` and present at `baseline`, in result order.
#[implements("FR-052-AC-6", "FR-052-AC-14", "FR-052-AC-18")]
fn records_added(
    repository: &Path,
    baseline: &str,
    boundary: Option<&str>,
    records_dir: &str,
) -> Result<Vec<RecordLine>, ReleaseHistoryError> {
    let mut arguments = vec![
        "--literal-pathspecs",
        "log",
        "--first-parent",
        "--root",
        "--no-renames",
        "--diff-merges=first-parent",
        "--raw",
        "-z",
        "--diff-filter=A",
        "--no-show-signature",
        "--format=%H",
        "--end-of-options",
        baseline,
    ];
    let excluded = boundary.map(|boundary| format!("^{boundary}"));
    if let Some(excluded) = &excluded {
        arguments.push(excluded);
    }
    arguments.extend(["--", records_dir]);
    let output = git(repository, &arguments)?;
    if !output.status.success() {
        return Err(ReleaseHistoryError::GitFailed);
    }
    let present = files_at(repository, baseline, records_dir)?;
    // `log` lists newest first, so an older commit replaces a newer one.
    let mut commit = String::new();
    let mut found: BTreeMap<(String, u64), RecordLine> = BTreeMap::new();
    let mut tokens = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        // `log` puts a newline between the commit line and its raw entries.
        let token = token.strip_prefix(b"\n").unwrap_or(token);
        if token.starts_with(b":") {
            let path = tokens.next().ok_or(GitFailure)?;
            if !present.contains_key(path) {
                continue;
            }
            let (record_id, revision) = match record_of_path(records_dir, path) {
                RecordPath::NotARecord => continue,
                RecordPath::Unrepresentable => {
                    return Err(ReleaseHistoryError::RecordUnrepresentable);
                }
                RecordPath::Record(record_id, revision) => (record_id, revision),
            };
            found.insert(
                (record_id.to_owned(), revision),
                RecordLine {
                    record_id: record_id.to_owned(),
                    revision,
                    path: String::from_utf8_lossy(path).into_owned(),
                    commit: commit.clone(),
                    change_requests: Vec::new(),
                },
            );
        } else {
            commit = String::from_utf8(token.to_vec()).map_err(|_| GitFailure)?;
        }
    }
    let mut records: Vec<RecordLine> = found.into_values().collect();
    for record in &mut records {
        let blob = present
            .get(record.path.as_bytes())
            .ok_or(ReleaseHistoryError::GitFailed)?;
        record.change_requests = change_requests_of(&blob_bytes(repository, blob)?)
            .ok_or(ReleaseHistoryError::RecordUnreadable)?;
    }
    records.sort_by(|a, b| {
        (&a.record_id, a.revision, &a.commit).cmp(&(&b.record_id, b.revision, &b.commit))
    });
    Ok(records)
}

/// The bytes of the blob `object`, read from the object database.
#[implements("FR-052-AC-14")]
fn blob_bytes(repository: &Path, object: &str) -> Result<Vec<u8>, GitFailure> {
    let output = git(repository, &["cat-file", "blob", object])?;
    if !output.status.success() {
        return Err(GitFailure);
    }
    Ok(output.stdout)
}

/// The blob paths under `records_dir` at `commit`, each with its object id.
#[implements("FR-052-AC-14")]
fn files_at(
    repository: &Path,
    commit: &str,
    records_dir: &str,
) -> Result<BTreeMap<Vec<u8>, String>, GitFailure> {
    let output = git(
        repository,
        &[
            "--literal-pathspecs",
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            commit,
            "--",
            records_dir,
        ],
    )?;
    if !output.status.success() {
        return Err(GitFailure);
    }
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else {
                return Some(Err(GitFailure));
            };
            // `<mode> SP <type> SP <object> TAB <path>`.
            let header = &entry[..tab];
            let at = header.windows(6).position(|window| window == b" blob ")?;
            let object = String::from_utf8(header[at + 6..].to_vec()).map_err(|_| GitFailure);
            Some(object.and_then(|object| {
                if object.is_empty() || !object.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    Err(GitFailure)
                } else {
                    Ok((entry[tab + 1..].to_vec(), object))
                }
            }))
        })
        .collect()
}
