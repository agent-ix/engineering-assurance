// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What an agent step changed, compared with its base commit (FR-104).
//!
//! The report names; it does not judge. Every frontmatter member that differs
//! is shown, whatever its name, because no list of member names can be complete.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fmt::Write as _,
    path::{Path, PathBuf},
    time::Duration,
};

use engineering_assurance::{
    release::{frontmatter, may_open_frontmatter},
    structured_yaml::parse_unambiguous_yaml_json,
};
use ix_trace_rs::implements;
use serde_json::Value;
use thiserror::Error;

use crate::{
    process_host::{ProcessError, ProcessLimits, run_configured, watched},
    receipt_host::REMOVED_GIT_ENVIRONMENT,
};

const GIT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LISTING_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 1024 * 1024;
const MAX_PATHS: usize = 1000;
/// Leaves room for the rest of the text in the 65536 characters GitHub takes.
const MAX_REPORT_BYTES: usize = 60_000;
const MAX_VALUE_CHARACTERS: usize = 200;

/// Paths at the root that decide who signs or what runs, with all below them.
const PROTECTED_FOLDERS: [&str; 2] = [".github", ".engineering-assurance"];
/// Files with the same effect in any folder.
const PROTECTED_NAMES: [&str; 4] = [
    "allowed_signers",
    "CODEOWNERS",
    ".gitattributes",
    ".gitmodules",
];

/// Why there is no report.
#[derive(Debug, Error)]
pub(crate) enum AgentStepReportError {
    /// Git cannot read a commit or the comparison.
    #[error("git cannot read the change between the two commits")]
    Unreadable,
    /// A limit is exceeded; a shortened report could leave out an approval.
    #[error("the change is too large to report completely: {0}")]
    TooLarge(&'static str),
    /// The change touches files that no agent step may change.
    #[error(
        "the change touches files that decide who signs, who reviews or what runs: {0}; a person makes such a change in a pull request of their own"
    )]
    ProtectedPath(String),
}

impl AgentStepReportError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "agent_step_change_unreadable",
            Self::TooLarge(_) => "agent_step_change_too_large",
            Self::ProtectedPath(_) => "agent_step_protected_path",
        }
    }
}

/// One side of a changed path.
enum Side {
    Absent,
    File { blob: String },
    SymbolicLink,
    Submodule,
}

impl Side {
    fn parse(mode: &str, id: &str) -> Option<Self> {
        match mode {
            "000000" => Some(Self::Absent),
            "100644" | "100755" => Some(Self::File {
                blob: id.to_owned(),
            }),
            "120000" => Some(Self::SymbolicLink),
            "160000" => Some(Self::Submodule),
            _ => None,
        }
    }

    const fn special(&self) -> Option<&'static str> {
        match self {
            Self::Absent | Self::File { .. } => None,
            Self::SymbolicLink => Some("symbolic link"),
            Self::Submodule => Some("submodule"),
        }
    }
}

struct ChangedPath {
    path: String,
    before: Side,
    after: Side,
}

impl ChangedPath {
    const fn verb(&self) -> &'static str {
        match (&self.before, &self.after) {
            (Side::Absent, _) => "added",
            (_, Side::Absent) => "removed",
            _ => "changed",
        }
    }

    fn is_protected(&self) -> bool {
        let first = self.path.split('/').next().unwrap_or(&self.path);
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        PROTECTED_FOLDERS
            .iter()
            .any(|protected| first.eq_ignore_ascii_case(protected))
            || PROTECTED_NAMES
                .iter()
                .any(|protected| name.eq_ignore_ascii_case(protected))
    }

    fn is_markdown(&self) -> bool {
        Path::new(&self.path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    }
}

type Members = BTreeMap<String, Value>;

/// The report on the change from `base` to `head`, as Markdown.
#[implements("FR-104-AC-7", "FR-104-AC-8", "FR-104-AC-9", "FR-104-AC-10")]
pub(crate) fn execute(
    repository: &Path,
    base: &str,
    head: &str,
) -> Result<String, AgentStepReportError> {
    let repository = Repository(repository.to_owned());
    let base = repository.commit(base)?;
    let head = repository.commit(head)?;
    let changes = repository.changes(&base, &head)?;
    let protected: Vec<String> = changes
        .iter()
        .filter(|change| change.is_protected())
        .map(|change| encoded(&Value::from(change.path.as_str())))
        .collect();
    if !protected.is_empty() {
        return Err(AgentStepReportError::ProtectedPath(protected.join(", ")));
    }

    let mut members = String::new();
    let mut paths = String::new();
    for change in &changes {
        let path = whole(&Value::from(change.path.as_str()));
        let _ = writeln!(paths, "- {}: {path}", change.verb());
        if let Some(kind) = change.before.special().or_else(|| change.after.special()) {
            let _ = writeln!(members, "- not compared: {path} ({kind})");
            continue;
        }
        if !change.is_markdown() {
            continue;
        }
        let (before, after) = (
            repository.members(&change.before)?,
            repository.members(&change.after)?,
        );
        let (Some(before), Some(after)) = (before, after) else {
            let _ = writeln!(
                members,
                "- not compared: {path} (frontmatter that cannot be read)"
            );
            continue;
        };
        write_differences(&mut members, &path, &before, &after);
    }
    if members.is_empty() {
        members.push_str("No frontmatter member differs.\n");
    }
    let report = format!(
        "## What the change does\n\n\
         This report compares the change with the base commit. It names every changed path and \
         every frontmatter member that differs. It does not judge them, and it does not read the \
         text below the frontmatter or any other file. An approval or a signature can stand \
         there too, so read the whole change.\n\n\
         ### Frontmatter members that differ\n\n{members}\n\
         ### Changed paths\n\n{paths}"
    );
    if report.len() > MAX_REPORT_BYTES {
        return Err(AgentStepReportError::TooLarge(
            "the report has more than 60000 bytes",
        ));
    }
    Ok(report)
}

fn write_differences(out: &mut String, path: &str, before: &Members, after: &Members) {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort_unstable();
    names.dedup();
    let mut first = true;
    for name in names {
        let (old, new) = (before.get(name), after.get(name));
        if old == new {
            continue;
        }
        if first {
            let _ = writeln!(out, "- {path}");
            first = false;
        }
        let shown = |value: Option<&Value>| value.map_or_else(|| "absent".to_owned(), code);
        let _ = writeln!(
            out,
            "  - {}: {} → {}",
            whole(&Value::from(name.as_str())),
            shown(old),
            shown(new)
        );
    }
}

/// The value as JSON in which no character can end a code span, start a line or
/// change the reading direction.
fn encoded(value: &Value) -> String {
    let mut out = String::new();
    for character in value.to_string().chars() {
        if character == '`'
            || character.is_control()
            || matches!(
                character,
                '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
            )
        {
            let _ = write!(out, "\\u{:04x}", u32::from(character));
        } else {
            out.push(character);
        }
    }
    out
}

/// The whole value as a Markdown code span: a path or a member name, which a
/// reader needs to find what changed.
#[implements("FR-104-AC-15")]
fn whole(value: &Value) -> String {
    format!("`{}`", encoded(value))
}

/// The value as a Markdown code span, cut when it is long.
fn code(value: &Value) -> String {
    let text = encoded(value);
    match text.char_indices().nth(MAX_VALUE_CHARACTERS) {
        Some((end, _)) => format!("`{}` (cut)", &text[..end]),
        None => format!("`{text}`"),
    }
}

/// The frontmatter members of a Markdown file; `None` when they cannot be read.
fn parse_members(bytes: &[u8]) -> Option<Members> {
    let text = std::str::from_utf8(bytes).ok()?;
    let Some(block) = frontmatter(text) else {
        return (!may_open_frontmatter(text)).then(Members::new);
    };
    match parse_unambiguous_yaml_json(block.as_bytes())? {
        Value::Object(members) => Some(members.into_iter().collect()),
        Value::Null => Some(Members::new()),
        _ => None,
    }
}

struct Repository(PathBuf);

impl Repository {
    fn git(&self, arguments: &[&str], limit: usize) -> Result<Vec<u8>, AgentStepReportError> {
        let mut all = vec![OsStr::new("-C"), self.0.as_os_str()];
        all.extend(arguments.iter().map(OsStr::new));
        let output = watched(
            "git",
            &[0],
            run_configured(
                OsStr::new("git"),
                &all,
                None,
                &[],
                &REMOVED_GIT_ENVIRONMENT.map(OsStr::new),
                ProcessLimits {
                    timeout: GIT_TIMEOUT,
                    max_output_bytes: limit,
                },
            ),
        )
        .map_err(|error| match error {
            ProcessError::OutputTooLarge { .. } => {
                AgentStepReportError::TooLarge("git prints more than the limit for one answer")
            }
            _ => AgentStepReportError::Unreadable,
        })?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(AgentStepReportError::Unreadable)
        }
    }

    fn commit(&self, revision: &str) -> Result<String, AgentStepReportError> {
        let revision = format!("{revision}^{{commit}}");
        let bytes = self.git(
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &revision,
            ],
            1024,
        )?;
        String::from_utf8(bytes)
            .map(|id| id.trim().to_owned())
            .map_err(|_| AgentStepReportError::Unreadable)
    }

    fn changes(&self, base: &str, head: &str) -> Result<Vec<ChangedPath>, AgentStepReportError> {
        let listing = self.git(
            &[
                "diff-tree",
                "-r",
                "-z",
                "--raw",
                "--no-abbrev",
                "--no-renames",
                "--ignore-submodules=none",
                base,
                head,
            ],
            MAX_LISTING_BYTES,
        )?;
        let mut fields = listing.split(|byte| *byte == 0);
        let mut changes = Vec::new();
        while let Some(entry) = fields.next().filter(|entry| !entry.is_empty()) {
            let path = fields.next().ok_or(AgentStepReportError::Unreadable)?;
            let entry = std::str::from_utf8(entry).map_err(|_| AgentStepReportError::Unreadable)?;
            changes.push(changed_path(entry, path).ok_or(AgentStepReportError::Unreadable)?);
            if changes.len() > MAX_PATHS {
                return Err(AgentStepReportError::TooLarge(
                    "it has more than 1000 paths",
                ));
            }
        }
        Ok(changes)
    }

    /// The members of one side; an absent file has none.
    fn members(&self, side: &Side) -> Result<Option<Members>, AgentStepReportError> {
        let Side::File { blob } = side else {
            return Ok(Some(Members::new()));
        };
        self.git(&["cat-file", "blob", blob], MAX_FILE_BYTES)
            .map(|bytes| parse_members(&bytes))
    }
}

/// One raw entry: `:<old mode> <new mode> <old id> <new id> <status>`.
fn changed_path(entry: &str, path: &[u8]) -> Option<ChangedPath> {
    let mut fields = entry.strip_prefix(':')?.split(' ');
    let (old_mode, new_mode) = (fields.next()?, fields.next()?);
    let (old_id, new_id) = (fields.next()?, fields.next()?);
    Some(ChangedPath {
        path: String::from_utf8_lossy(path).into_owned(),
        before: Side::parse(old_mode, old_id)?,
        after: Side::parse(new_mode, new_id)?,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[test]
    #[trace("FR-120-AC-1")]
    fn a_failed_git_run_of_the_step_report_shows_its_reason() {
        let directory = tempfile::tempdir().expect("directory");
        broken_repository(directory.path());
        take_reports();
        let repository = Repository(directory.path().to_owned());
        assert!(repository.commit("HEAD").is_err());
        assert!(take_reports().contains("stand-in-git-dir"));
    }
}
