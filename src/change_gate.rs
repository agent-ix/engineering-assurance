// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Protected path policy and exact-head GitHub check decisions (FR-113).

use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};

const GITHUB_ACTIONS_APP_ID: u64 = 15368;

/// Rules read from the protected base revision.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    prefix: String,
    check: String,
    app_id: u64,
}

/// A stable reason for withholding a technical pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// A repository, pull request or revision is missing or invalid.
    SubjectInvalid,
    /// GitHub reports a different repository, pull request or revision.
    SubjectMismatch,
    /// The authoritative pull request could not be read.
    PullRequestUnavailable,
    /// The protected base policy could not be read.
    PolicyUnavailable,
    /// The protected base policy has an invalid rule.
    PolicyInvalid,
    /// GitHub's changed-file response could not be read.
    ChangedFilesUnavailable,
    /// The response does not account for every changed file.
    ChangedFilesIncomplete,
    /// No policy rule covers the changed path.
    PathUncovered,
    /// GitHub's check-run response could not be read.
    ChecksUnavailable,
    /// The check-run pages do not account for the reported total.
    ChecksIncomplete,
    /// The required check name is absent.
    CheckMissing,
    /// The check name is present only from other origins.
    CheckWrongApp,
    /// The required App's check does not match the exact head.
    CheckStale,
    /// The required App has more than one current run for this check.
    CheckAmbiguous,
    /// The required check has not completed.
    CheckPending,
    /// The completed check lacks a successful conclusion.
    CheckFailed,
}

/// An outstanding technical condition, with a policy check or path when known.
#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Blocker {
    reason: Reason,
    #[serde(skip_serializing_if = "Option::is_none")]
    check: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

impl Blocker {
    /// A blocker that affects the source or policy as a whole.
    #[must_use]
    pub const fn source(reason: Reason) -> Self {
        Self {
            reason,
            check: None,
            path: None,
        }
    }
}

impl Policy {
    /// Read a protected policy and reject invalid or conflicting check definitions.
    ///
    /// # Errors
    ///
    /// Returns `PolicyInvalid` when the policy is malformed or specifies an
    /// invalid check name, path prefix or GitHub App.
    pub fn parse(bytes: &[u8]) -> Result<Self, Reason> {
        let policy: Self = serde_json::from_slice(bytes).map_err(|_| Reason::PolicyInvalid)?;
        let mut apps = BTreeMap::new();
        for rule in &policy.rules {
            if (!rule.prefix.is_empty()
                && !valid_path(rule.prefix.strip_suffix('/').unwrap_or(&rule.prefix)))
                || rule.check.is_empty()
                || rule.check.trim() != rule.check
                || rule.check.chars().any(char::is_control)
                || matches!(rule.app_id, 0 | GITHUB_ACTIONS_APP_ID)
                || apps
                    .insert(rule.check.as_str(), rule.app_id)
                    .is_some_and(|app| app != rule.app_id)
            {
                return Err(Reason::PolicyInvalid);
            }
        }
        Ok(policy)
    }

    /// Select all checks matching each changed path and report uncovered paths.
    /// Empty prefixes apply to all changed paths.
    #[implements("FR-113-AC-1")]
    #[must_use]
    pub fn select(&self, paths: &BTreeSet<String>) -> (BTreeMap<&str, u64>, Vec<Blocker>) {
        let mut checks = BTreeMap::new();
        let mut blockers = Vec::new();
        for path in paths {
            let matching = self
                .rules
                .iter()
                .filter(|rule| path.starts_with(&rule.prefix));
            let mut matching = matching.peekable();
            if matching.peek().is_none() {
                blockers.push(Blocker {
                    reason: Reason::PathUncovered,
                    check: None,
                    path: Some(path.clone()),
                });
            }
            checks.extend(matching.map(|rule| (rule.check.as_str(), rule.app_id)));
        }
        (checks, blockers)
    }
}

/// A GitHub check run as observed by the trusted Checks API client.
///
/// GitHub supplies additional fields which are not inputs to this decision.
#[derive(Deserialize)]
pub struct CheckRun {
    name: String,
    head_sha: String,
    status: String,
    conclusion: Option<String>,
    app: Option<App>,
}

#[derive(Deserialize)]
struct App {
    id: u64,
}

/// Report the checks lacking exactly one successful run from the required App.
#[implements("FR-113-AC-1")]
#[must_use]
pub fn check_blockers(head: &str, checks: &BTreeMap<&str, u64>, runs: &[CheckRun]) -> Vec<Blocker> {
    checks
        .iter()
        .filter_map(|(&name, &app)| {
            check_reason(head, name, app, runs).map(|reason| Blocker {
                reason,
                check: Some(name.to_owned()),
                path: None,
            })
        })
        .collect()
}

fn check_reason(head: &str, name: &str, app: u64, runs: &[CheckRun]) -> Option<Reason> {
    let named = runs.iter().filter(|run| run.name == name);
    let mut trusted = named
        .clone()
        .filter(|run| run.app.as_ref().is_some_and(|issuer| issuer.id == app));
    let Some(run) = trusted.next() else {
        return Some(if named.count() == 0 {
            Reason::CheckMissing
        } else {
            Reason::CheckWrongApp
        });
    };
    if trusted.next().is_some() {
        return Some(Reason::CheckAmbiguous);
    }
    if run.head_sha != head {
        return Some(Reason::CheckStale);
    }
    if run.status != "completed" {
        return Some(Reason::CheckPending);
    }
    (run.conclusion.as_deref() != Some("success")).then_some(Reason::CheckFailed)
}

/// Validate a repository-relative path used for literal prefix matching.
#[must_use]
pub fn valid_path(path: &str) -> bool {
    !path.chars().any(char::is_control)
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

#[cfg(test)]
mod tests {
    use ix_trace_rs::trace;

    use super::*;

    const POLICY: &[u8] = br#"{"rules":[{"prefix":"src/","check":"spec","app_id":123}]}"#;
    const BEFORE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const AFTER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn run(head: &str, conclusion: &str, app_id: u64) -> CheckRun {
        CheckRun {
            name: "spec".to_owned(),
            head_sha: head.to_owned(),
            status: "completed".to_owned(),
            conclusion: Some(conclusion.to_owned()),
            app: Some(App { id: app_id }),
        }
    }

    #[test]
    #[trace("FR-113-AC-1")]
    fn failed_head_requires_a_successful_check_for_the_corrected_head() {
        let policy = Policy::parse(POLICY).expect("fixture policy");
        let paths = BTreeSet::from(["src/example.rs".to_owned()]);
        let (checks, blockers) = policy.select(&paths);
        assert_eq!(blockers, Vec::new(), "unexpected blockers: {blockers:?}");
        assert_eq!(
            check_blockers(BEFORE, &checks, &[run(BEFORE, "failure", 123)])[0].reason,
            Reason::CheckFailed,
        );
        assert_eq!(
            check_blockers(AFTER, &checks, &[run(BEFORE, "success", 123)])[0].reason,
            Reason::CheckStale,
        );
        let blockers = check_blockers(AFTER, &checks, &[run(AFTER, "success", 123)]);
        assert_eq!(blockers, Vec::new(), "unexpected blockers: {blockers:?}");
    }

    #[test]
    #[trace("FR-113-AC-1")]
    fn missing_wrong_origin_and_ambiguous_checks_cannot_pass() {
        let checks = BTreeMap::from([("spec", 123)]);
        for (runs, expected) in [
            (vec![], Reason::CheckMissing),
            (vec![run(BEFORE, "success", 456)], Reason::CheckWrongApp),
            (
                vec![run(BEFORE, "success", 123), run(BEFORE, "failure", 123)],
                Reason::CheckAmbiguous,
            ),
        ] {
            assert_eq!(check_blockers(BEFORE, &checks, &runs)[0].reason, expected);
        }
        let shared_actions_policy =
            br#"{"rules":[{"prefix":"src/","check":"spec","app_id":15368}]}"#;
        assert!(matches!(
            Policy::parse(shared_actions_policy),
            Err(Reason::PolicyInvalid)
        ));
    }
}
