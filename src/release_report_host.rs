// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The change report checks of a release commit (FR-103), shared by
//! `release-verify` and `offline-verify` so that both give one verdict. The
//! rules live here; each route supplies only how it reads Git objects.

use engineering_assurance::change_report::ReportOutcome;
use ix_trace_rs::implements;

/// A previous release: the release commit a tag peels to and its single parent.
pub(crate) struct PreviousCommit {
    pub(crate) commit: String,
    pub(crate) baseline: String,
}

/// How a route reads the Git objects the report checks need. `Failure` is the
/// route's own refusal for an object it cannot read.
pub(crate) trait ReportSource {
    /// A file of a commit, read lazily.
    type File;
    type Failure;

    /// Whether anything at all, file or directory, is at `path` in `commit`.
    fn is_present_at(&self, commit: &str, path: &str) -> Result<bool, Self::Failure>;

    /// The regular file at `path` in `commit`; `None` for any other entry and
    /// for none.
    fn regular_file(&self, commit: &str, path: &str) -> Result<Option<Self::File>, Self::Failure>;

    /// The bytes of a file that `regular_file` returned.
    fn read(&self, file: &Self::File) -> Result<Vec<u8>, Self::Failure>;

    /// The release `refs/tags/<tag>` peels to; `None` when the tag is unknown,
    /// does not peel to a commit, or that commit has no single parent.
    fn previous_release(&self, tag: &str) -> Result<Option<PreviousCommit>, Self::Failure>;

    /// Whether `previous` is `baseline` or on its first-parent history.
    fn follows(&self, baseline: &str, previous: &str) -> Result<bool, Self::Failure>;
}

/// The first failed check of the change report at `path`, in the order FR-103
/// gives, or that every check passed. `baseline` is the parent of
/// `release_commit`, `tag` names the previous release and `added` says whether
/// the release commit adds `path`.
#[implements(
    "FR-103-AC-2",
    "FR-103-AC-3",
    "FR-103-AC-6",
    "FR-103-AC-7",
    "FR-103-AC-8"
)]
pub(crate) fn report_outcome<S: ReportSource>(
    source: &S,
    release_commit: &str,
    baseline: &str,
    (path, tag): (&str, &str),
    added: bool,
) -> Result<ReportOutcome, S::Failure> {
    let file = if added && !source.is_present_at(baseline, path)? {
        source.regular_file(release_commit, path)?
    } else {
        None
    };
    let Some(file) = file else {
        return Ok(ReportOutcome::Missing);
    };
    let previous = source
        .previous_release(tag)?
        .filter(|previous| previous.commit != release_commit);
    let Some(previous) = previous else {
        return Ok(ReportOutcome::PreviousInvalid);
    };
    if !source.follows(baseline, &previous.baseline)? {
        return Ok(ReportOutcome::PreviousInvalid);
    }
    let bytes = source.read(&file)?;
    Ok(ReportOutcome::of_report(
        &bytes,
        &previous.baseline,
        baseline,
    ))
}
