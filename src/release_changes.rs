// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The `release-changes` result and its reading of git's tree comparison (FR-102).
//!
//! The module is pure: it turns the bytes git printed into the bounded, ordered
//! result members. Running git stays in the binary's adapter.

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

/// The protocol of a [`ReleaseChanges`] line.
pub const RELEASE_CHANGES_PROTOCOL: &str = "engineering-assurance.release-changes/v1";

/// Most changed paths a request may ask for.
pub const MAX_CHANGED_PATHS: u32 = 100_000;

/// The changes between a previous release baseline and a candidate baseline.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseChanges {
    /// Always [`RELEASE_CHANGES_PROTOCOL`].
    pub protocol: String,
    /// The candidate baseline commit, as requested.
    pub baseline_commit: String,
    /// The previous release.
    pub previous_release: PreviousRelease,
    /// The single parent of the previous release commit.
    pub previous_baseline_commit: String,
    /// The net tree difference in path order, at most the requested number.
    pub changed_paths: Vec<ChangedPath>,
    /// Whether more paths changed than `changed_paths` holds.
    pub truncated: bool,
    /// The run records added in the range and present at the baseline, in path order.
    pub added_evidence_runs: Vec<String>,
}

/// A previous release by its tag and the commit the tag peels to.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PreviousRelease {
    /// The tag name under `refs/tags/`.
    pub tag: String,
    /// The release commit.
    pub commit: String,
}

/// One changed path and how it changed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChangedPath {
    /// Only the candidate baseline has the path.
    Added {
        /// The path.
        path: String,
    },
    /// Both baselines have the path with a different content, type or mode.
    Modified {
        /// The path.
        path: String,
    },
    /// Only the previous baseline has the path.
    Deleted {
        /// The path.
        path: String,
    },
    /// Git paired the path with one that only the previous baseline has.
    Renamed {
        /// The path at the candidate baseline.
        path: String,
        /// The path at the previous baseline.
        from: String,
    },
}

/// Why git's comparison gives no result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComparisonError {
    /// The bytes are not `git diff-tree -z --name-status` output.
    Malformed,
    /// A path to be reported is not UTF-8.
    PathUnrepresentable,
}

/// The first `max` changed paths, in bytewise path order, of the output of
/// `git diff-tree -r -z --name-status --find-renames`, and whether more exist.
///
/// # Errors
///
/// [`ComparisonError::PathUnrepresentable`] when one of those paths, or the
/// source of one of those renames, is not UTF-8, and
/// [`ComparisonError::Malformed`] when the bytes are not such output.
#[implements("FR-102-AC-1", "FR-102-AC-4", "FR-102-AC-7")]
pub fn changed_paths(
    name_status: &[u8],
    max: usize,
) -> Result<(Vec<ChangedPath>, bool), ComparisonError> {
    let mut changes = Vec::new();
    if let Some(entries) = name_status.strip_suffix(b"\0") {
        let mut fields = entries.split(|byte| *byte == 0);
        while let Some(status) = fields.next() {
            let mut path = || {
                fields
                    .next()
                    .filter(|path| !path.is_empty())
                    .ok_or(ComparisonError::Malformed)
            };
            let first = path()?;
            changes.push(match status {
                b"A" | b"M" | b"T" | b"D" => (first, status[0], first),
                [b'R', ..] => (path()?, b'R', first),
                _ => return Err(ComparisonError::Malformed),
            });
        }
    } else if !name_status.is_empty() {
        return Err(ComparisonError::Malformed);
    }
    changes.sort_unstable();
    let truncated = changes.len() > max;
    changes.truncate(max);
    let changes = changes
        .into_iter()
        .map(|(path, status, from)| {
            let path = utf8(path)?;
            Ok(match status {
                b'A' => ChangedPath::Added { path },
                b'D' => ChangedPath::Deleted { path },
                b'R' => ChangedPath::Renamed {
                    path,
                    from: utf8(from)?,
                },
                _ => ChangedPath::Modified { path },
            })
        })
        .collect::<Result<_, _>>()?;
    Ok((changes, truncated))
}

fn utf8(path: &[u8]) -> Result<String, ComparisonError> {
    std::str::from_utf8(path)
        .map(str::to_owned)
        .map_err(|_| ComparisonError::PathUnrepresentable)
}
