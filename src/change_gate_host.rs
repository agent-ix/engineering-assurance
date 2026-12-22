// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! GitHub source adapter for the protected-base review gate (FR-113).

use std::{collections::BTreeSet, env, ffi::OsStr, path::Path};

use engineering_assurance::change_gate::{self, Blocker, CheckRun, Policy, Reason};
use ix_trace_rs::implements;
use serde::{Deserialize, de::DeserializeOwned};

use crate::receipt_host::{is_full_object_id, run_host_tool, valid_github_repository};

const MAX_CHANGED_FILES: usize = 3000;
const CHECK_SUITE_LIMIT: usize = 1000;
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// The repository and revisions supplied by the protected workflow.
pub(crate) struct Subject<'a> {
    repository: String,
    pull_request: u64,
    base: String,
    head: &'a str,
}

impl<'a> Subject<'a> {
    pub(crate) fn from_environment(head: &'a str) -> Result<Self, Reason> {
        let repository = env::var("REVIEW_GATE_REPOSITORY").map_err(|_| Reason::SubjectInvalid)?;
        let pull_request = env::var("REVIEW_GATE_PULL_REQUEST")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|&number| number > 0)
            .ok_or(Reason::SubjectInvalid)?;
        let base = env::var("REVIEW_GATE_BASE_SHA").map_err(|_| Reason::SubjectInvalid)?;
        if !valid_github_repository(&repository)
            || !is_full_object_id(&base)
            || !is_full_object_id(head)
        {
            return Err(Reason::SubjectInvalid);
        }
        Ok(Self {
            repository,
            pull_request,
            base,
            head,
        })
    }

    pub(crate) fn review_subject(&self) -> String {
        format!("{}#{}", self.repository, self.pull_request)
    }

    #[implements("FR-113-AC-1")]
    pub(crate) fn collect(&self, policy_path: &Path) -> Vec<Blocker> {
        let collect = || {
            let bytes = std::fs::read(policy_path).map_err(|_| Reason::PolicyUnavailable)?;
            self.collect_checks(&Policy::parse(&bytes)?)
        };
        collect().unwrap_or_else(|reason| vec![Blocker::source(reason)])
    }

    fn collect_checks(&self, policy: &Policy) -> Result<Vec<Blocker>, Reason> {
        let endpoint = format!("repos/{}/pulls/{}", self.repository, self.pull_request);
        let pull = self.pull_request(&endpoint)?;
        if pull.changed_files >= MAX_CHANGED_FILES {
            return Err(Reason::ChangedFilesIncomplete);
        }
        let file_pages = api(
            &format!("{endpoint}/files?per_page=100"),
            true,
            Reason::ChangedFilesUnavailable,
        )?;
        let paths = changed_paths(file_pages, pull.changed_files)?;
        let (checks, mut blockers) = policy.select(&paths);
        if !checks.is_empty() {
            match self.check_runs() {
                Ok(runs) => {
                    blockers.extend(change_gate::check_blockers(self.head, &checks, &runs));
                }
                Err(reason) => blockers.push(Blocker::source(reason)),
            }
        }
        if self.pull_request(&endpoint)? != pull {
            return Err(Reason::SubjectMismatch);
        }
        Ok(blockers)
    }

    fn pull_request(&self, endpoint: &str) -> Result<PullRequest, Reason> {
        let pull: PullRequest = api(endpoint, false, Reason::PullRequestUnavailable)?;
        if pull.number != self.pull_request
            || !pull
                .base
                .repo
                .full_name
                .eq_ignore_ascii_case(&self.repository)
            || pull.base.sha != self.base
            || pull.head.sha != self.head
        {
            return Err(Reason::SubjectMismatch);
        }
        Ok(pull)
    }

    fn check_runs(&self) -> Result<Vec<CheckRun>, Reason> {
        let endpoint = format!(
            "repos/{}/commits/{}/check-runs?filter=latest&per_page=100",
            self.repository, self.head
        );
        let pages: Vec<CheckPage> = api(&endpoint, true, Reason::ChecksUnavailable)?;
        let count = pages
            .first()
            .map(|page| page.total_count)
            .ok_or(Reason::ChecksIncomplete)?;
        // The endpoint can omit suites beyond GitHub's documented limit.
        if count >= CHECK_SUITE_LIMIT
            || pages.iter().any(|page| page.total_count != count)
            || pages
                .iter()
                .map(|page| page.check_runs.len())
                .sum::<usize>()
                != count
        {
            return Err(Reason::ChecksIncomplete);
        }
        Ok(pages.into_iter().flat_map(|page| page.check_runs).collect())
    }
}

// These structs project only fields used by the gate from GitHub's larger API payloads.
#[derive(Deserialize, Eq, PartialEq)]
struct PullRequest {
    number: u64,
    base: BaseRevision,
    head: Revision,
    changed_files: usize,
}

#[derive(Deserialize, Eq, PartialEq)]
struct BaseRevision {
    sha: String,
    repo: Repository,
}

#[derive(Deserialize, Eq, PartialEq)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize, Eq, PartialEq)]
struct Revision {
    sha: String,
}

#[derive(Deserialize)]
struct ChangedFile {
    filename: String,
    status: String,
    previous_filename: Option<String>,
}

#[derive(Deserialize)]
struct CheckPage {
    total_count: usize,
    check_runs: Vec<CheckRun>,
}

fn changed_paths(
    pages: Vec<Vec<ChangedFile>>,
    expected: usize,
) -> Result<BTreeSet<String>, Reason> {
    if pages.is_empty() || pages.iter().map(Vec::len).sum::<usize>() != expected {
        return Err(Reason::ChangedFilesIncomplete);
    }
    let mut destinations = BTreeSet::new();
    let mut previous_paths = BTreeSet::new();
    for file in pages.into_iter().flatten() {
        if !change_gate::valid_path(&file.filename)
            || !valid_file_status(&file)
            || file.previous_filename.as_deref() == Some(file.filename.as_str())
            || !destinations.insert(file.filename)
        {
            return Err(Reason::ChangedFilesIncomplete);
        }
        if let Some(path) = file.previous_filename {
            if !change_gate::valid_path(&path) {
                return Err(Reason::ChangedFilesIncomplete);
            }
            previous_paths.insert(path);
        }
    }
    destinations.extend(previous_paths);
    Ok(destinations)
}

fn valid_file_status(file: &ChangedFile) -> bool {
    match file.status.as_str() {
        "added" | "changed" | "copied" | "modified" | "removed" | "unchanged" => true,
        "renamed" => file.previous_filename.is_some(),
        _ => false,
    }
}

fn api<T: DeserializeOwned>(
    endpoint: &str,
    paginate: bool,
    unavailable: Reason,
) -> Result<T, Reason> {
    let mut arguments = vec![
        OsStr::new("api"),
        OsStr::new("--hostname"),
        OsStr::new("github.com"),
    ];
    if paginate {
        arguments.extend(["--paginate", "--slurp"].map(OsStr::new));
    }
    arguments.push(OsStr::new(endpoint));
    let bytes = run_host_tool(OsStr::new("gh"), &arguments, None, MAX_RESPONSE_BYTES)
        .map_err(|()| unavailable)?;
    serde_json::from_slice(&bytes).map_err(|_| unavailable)
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;

    #[test]
    #[trace("FR-113-AC-1")]
    fn rename_selects_checks_for_both_paths_and_requires_complete_file_evidence() {
        let pages = br#"[[{"filename":"docs/moved.md","previous_filename":"src/before.md","status":"renamed"}]]"#;
        let paths = changed_paths(serde_json::from_slice(pages).expect("fixture pages"), 1)
            .expect("complete rename");
        let policy = Policy::parse(
            br#"{"rules":[{"prefix":"src/","check":"spec","app_id":123},{"prefix":"","check":"repository","app_id":456}]}"#,
        )
        .expect("protected fixture policy");
        let (checks, blockers) = policy.select(&paths);
        assert_eq!(blockers, Vec::new());
        assert_eq!(
            checks.into_keys().collect::<Vec<_>>(),
            ["repository", "spec"]
        );
        assert_eq!(
            changed_paths(serde_json::from_slice(pages).expect("fixture pages"), 2),
            Err(Reason::ChangedFilesIncomplete)
        );
        let missing_source = br#"[[{"filename":"docs/moved.md","status":"renamed"}]]"#;
        assert_eq!(
            changed_paths(
                serde_json::from_slice(missing_source).expect("fixture pages"),
                1
            ),
            Err(Reason::ChangedFilesIncomplete)
        );
    }
}
