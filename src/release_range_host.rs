// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The range from a previous release to a baseline commit, read with git object
//! access (FR-052). The commands that report on that range share these rules
//! and give each refusal their own machine code.

use std::path::Path;

use crate::release_host::{GitFailure, commit_of, git};

/// Why a tag and a baseline commit give no range.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RangeError {
    /// No tag of that name exists under `refs/tags/`.
    TagUnknown,
    /// The tag does not peel to a commit with exactly one parent.
    NotReleaseCommit,
    /// The previous baseline commit is not an ancestor of the baseline commit.
    NotAncestor,
    /// The previous baseline commit is an ancestor, but not on the first-parent history.
    NotOnFirstParent,
    /// Git could not answer a read the range needs.
    Git,
}

impl From<GitFailure> for RangeError {
    fn from(_: GitFailure) -> Self {
        Self::Git
    }
}

/// A previous release: the release commit a tag peels to and its single parent.
pub(crate) struct PreviousCommit {
    pub(crate) commit: String,
    pub(crate) baseline: String,
}

/// Resolves `tag` only as `refs/tags/<tag>` to a one-parent commit.
pub(crate) fn previous_release(repository: &Path, tag: &str) -> Result<PreviousCommit, RangeError> {
    let reference = format!("refs/tags/{tag}");
    let object = tag_object(repository, &reference)?.ok_or(RangeError::TagUnknown)?;
    let commit = commit_of(repository, &object)?.ok_or(RangeError::NotReleaseCommit)?;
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
        return Err(RangeError::NotReleaseCommit);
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
pub(crate) fn range_is_empty(
    repository: &Path,
    baseline: &str,
    previous: Option<&str>,
) -> Result<bool, RangeError> {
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
        Some(1) => return Err(RangeError::NotAncestor),
        _ => return Err(RangeError::Git),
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
        return Err(RangeError::Git);
    }
    let text = String::from_utf8(lines.stdout).map_err(|_| GitFailure)?;
    let oldest = text.lines().next_back().ok_or(GitFailure)?;
    if oldest.split_whitespace().nth(1) == Some(previous) {
        Ok(false)
    } else {
        Err(RangeError::NotOnFirstParent)
    }
}
