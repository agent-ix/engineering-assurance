// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Reads one policy and schema at two revisions of a local repository (FR-116).
//!
//! Git runs with a declared environment only, never reaches a remote, and reads
//! stored blobs, so nothing the repository configures runs.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use engineering_assurance::policy_analysis::{MAX_INPUT_BYTES, QuestionSet};
use ix_trace_rs::implements;

use crate::{
    cedar_analysis_host::CedarAnalysisError,
    process_host::{self, ProcessLimits, run_configured},
    receipt_host::is_full_object_id,
    signature_verify_host::{regular_file_entry, resolve_program},
    verifier_tools::NULL_DEVICE,
};

const GIT_TIMEOUT: Duration = Duration::from_secs(60);

/// A regular file of one commit.
#[derive(Debug, Eq, PartialEq)]
struct SourceFile {
    mode: String,
    bytes: Vec<u8>,
}

/// The policy at both revisions and the schema they share.
#[derive(Debug)]
pub(crate) struct Sources {
    pub(crate) from: Vec<u8>,
    pub(crate) to: Vec<u8>,
    pub(crate) schema: Vec<u8>,
}

/// One caller revision and the commit it named when it was resolved.
struct Commit<'a> {
    revision: &'a str,
    id: String,
}

/// A local repository, named by its root directory.
struct Repository {
    git: PathBuf,
    root: PathBuf,
}

impl Repository {
    #[implements("FR-116-AC-9")]
    fn open(path: &Path) -> Result<Self, CedarAnalysisError> {
        let refused = || CedarAnalysisError::Repository(path.display().to_string());
        let (git, _) = resolve_program("git").map_err(|_| refused())?;
        let root = fs::canonicalize(path).map_err(|_| refused())?;
        let repository = Self { git, root };
        // A directory inside another repository would select that repository.
        match repository.git(&["rev-parse", "--show-prefix"]) {
            Some(prefix) if prefix.trim_ascii().is_empty() => Ok(repository),
            _ => Err(refused()),
        }
    }

    /// Runs one git command and returns the stdout of a successful run.
    #[implements("FR-116-AC-9", "FR-120-AC-3")]
    fn git(&self, arguments: &[&str]) -> Option<Vec<u8>> {
        let environment = [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", NULL_DEVICE),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_ALLOW_PROTOCOL", ""),
        ]
        .map(|(name, value)| (OsStr::new(name), OsStr::new(value)));
        let inherited: Vec<_> = std::env::vars_os().map(|(name, _)| name).collect();
        let removed: Vec<_> = inherited
            .iter()
            .map(std::ffi::OsString::as_os_str)
            .filter(|name| environment.iter().all(|(set, _)| set != name))
            .collect();
        let arguments: Vec<_> = arguments.iter().map(OsStr::new).collect();
        let limits = ProcessLimits {
            timeout: GIT_TIMEOUT,
            max_output_bytes: usize::try_from(MAX_INPUT_BYTES).ok()?,
        };
        let outcome = run_configured(
            self.git.as_os_str(),
            &arguments,
            Some(&self.root),
            &environment,
            &removed,
            limits,
        );
        process_host::watched("git", &[0], outcome)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| output.stdout)
    }

    /// Resolves a caller revision. Every later read uses the returned id.
    #[implements("FR-116-AC-4", "FR-116-AC-8")]
    fn resolve<'a>(&self, revision: &'a str, path: &str) -> Result<Commit<'a>, CedarAnalysisError> {
        let commit = format!("{revision}^{{commit}}");
        self.git(&["rev-parse", "--verify", "--end-of-options", &commit])
            .and_then(|output| String::from_utf8(output).ok())
            .map(|output| output.trim_end().to_owned())
            .filter(|id| is_full_object_id(id))
            .map(|id| Commit { revision, id })
            .ok_or_else(|| CedarAnalysisError::Revision {
                revision: revision.to_owned(),
                path: path.to_owned(),
            })
    }

    /// Reads the stored bytes of a regular file of `commit`.
    #[implements("FR-116-AC-4", "FR-116-AC-9")]
    fn read(&self, commit: &Commit<'_>, path: &str) -> Result<SourceFile, CedarAnalysisError> {
        let tree = [
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--full-tree",
            &commit.id,
            "--",
            path,
        ];
        let read = || {
            let (mode, object) = regular_file_entry(&self.git(&tree)?, path)?;
            let bytes = self.git(&["cat-file", "blob", &object])?;
            Some(SourceFile { mode, bytes })
        };
        read().ok_or_else(|| CedarAnalysisError::Source {
            revision: commit.revision.to_owned(),
            path: path.to_owned(),
        })
    }

    /// Reads both sides and refuses a schema that differs in bytes or mode.
    #[implements("FR-116-AC-4")]
    fn read_sources(
        &self,
        set: &QuestionSet,
        from: &Commit<'_>,
        to: &Commit<'_>,
    ) -> Result<Sources, CedarAnalysisError> {
        let policy = &set.source_policy_path;
        let schema = &set.source_schema_path;
        let sources = Sources {
            from: self.read(from, policy)?.bytes,
            to: self.read(to, policy)?.bytes,
            schema: Vec::new(),
        };
        let before = self.read(from, schema)?;
        if before != self.read(to, schema)? {
            return Err(CedarAnalysisError::SchemaChanged(schema.clone()));
        }
        Ok(Sources {
            schema: before.bytes,
            ..sources
        })
    }
}

/// Reads the sources that the question set names at two revisions.
pub(crate) fn read_revisions(
    set: &QuestionSet,
    repository: &Path,
    from: &str,
    to: &str,
) -> Result<Sources, CedarAnalysisError> {
    let repository = Repository::open(repository)?;
    let from = repository.resolve(from, &set.source_policy_path)?;
    let to = repository.resolve(to, &set.source_policy_path)?;
    repository.read_sources(set, &from, &to)
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    fn git(root: &Path, arguments: &[&str]) {
        let identity = ["-c", "user.name=E", "-c", "user.email=e@example.invalid"];
        let arguments: Vec<_> = identity.iter().chain(arguments).map(OsStr::new).collect();
        let (git, _) = resolve_program("git").expect("git");
        let output = run_configured(
            git.as_os_str(),
            &arguments,
            Some(root),
            &[(OsStr::new("GIT_CONFIG_GLOBAL"), OsStr::new(NULL_DEVICE))],
            &[OsStr::new("GIT_DIR")],
            ProcessLimits {
                timeout: GIT_TIMEOUT,
                max_output_bytes: 65_536,
            },
        )
        .expect("git runs");
        assert!(output.status.success(), "{arguments:?}");
    }

    fn commit(root: &Path, policy: &str) {
        fs::write(root.join("app.cedar"), policy).expect("policy");
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "Change the policy"]);
    }

    #[test]
    #[trace("FR-116-AC-8", "FR-116-AC-4")]
    fn a_branch_that_moves_after_resolution_does_not_change_what_is_read() {
        let directory = tempfile::tempdir().expect("repository");
        let root = directory.path();
        git(root, &["init", "-q", "-b", "main"]);
        fs::write(root.join("app.cedarschema"), "schema").expect("schema");
        commit(root, "first");
        git(root, &["branch", "earlier"]);
        commit(root, "second");
        let set = QuestionSet::parse(
            json!({
                "schema": "authorization-policy-analysis-question-set/v1",
                "status": "no_work",
                "policy_path": "app.cedar",
                "schema_path": "app.cedarschema",
                "source_policy_path": "app.cedar",
                "source_schema_path": "app.cedarschema",
                "environments": [],
                "change_impact_bindings": [],
                "questions": []
            })
            .to_string()
            .as_bytes(),
        )
        .expect("question set");

        let repository = Repository::open(root).expect("repository");
        let from = repository.resolve("earlier", "app.cedar").expect("from");
        let to = repository.resolve("main", "app.cedar").expect("to");
        commit(root, "third");
        git(root, &["branch", "-f", "earlier", "main"]);
        let moved = repository.resolve("earlier", "app.cedar").expect("moved");
        assert_ne!(moved.id, from.id);

        let sources = repository
            .read_sources(&set, &from, &to)
            .expect("both sides");
        assert_eq!(sources.from, b"first");
        assert_eq!(sources.to, b"second");
    }
}

#[cfg(all(test, unix))]
mod child_reason_tests {
    use ix_trace_rs::trace;

    use super::*;
    use crate::process_host::{broken_repository, take_reports};

    #[trace("FR-120-AC-3")]
    #[test]
    fn a_failed_git_read_of_the_change_impact_shows_gits_reason() {
        let directory = tempfile::tempdir().expect("directory");
        broken_repository(directory.path());
        take_reports();
        assert!(Repository::open(directory.path()).is_err());
        let reports = take_reports();
        assert!(reports.contains("stand-in-git-dir"), "{reports}");
    }
}
