// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Protected-base GitHub check-run collection for FR-110.

use std::{
    collections::{BTreeSet, HashSet},
    ffi::OsStr,
    path::Path,
    process::Command,
};

use engineering_assurance::{
    change_gate::{self, Observation, Outcome, ResultView, Subject},
    change_record::canonical_digest,
};
use serde::Deserialize;
use serde_json::Value;

const POLICY_PATH: &str = ".engineering-assurance/change-gate-policy.json";
const POLICY_PROTOCOL: &str = "engineering-assurance.change-gate-policy/v1";

/// Protected workflow subject passed to the source adapter.
pub(crate) struct Source<'a> {
    /// Checkout that contains the protected base object.
    pub policy_checkout: &'a Path,
    /// GitHub owner/repository.
    pub repository: &'a str,
    /// Pull request number.
    pub pull_request: u64,
    /// Protected base commit.
    pub base: &'a str,
    /// Exact candidate head commit.
    pub head: &'a str,
    /// Trusted workflow run and retry identity.
    pub attempt: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    protocol: String,
    required_checks: Vec<RequiredCheck>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequiredCheck {
    id: String,
    context: String,
    app_id: u64,
    #[serde(default)]
    paths: Vec<String>,
}

/// Collect the protected-base selection and GitHub check-run observations.
pub(crate) fn collect(source: &Source<'_>) -> Result<ResultView, &'static str> {
    collect_with_gh(source, OsStr::new("gh"))
}

fn collect_with_gh(source: &Source<'_>, gh: &OsStr) -> Result<ResultView, &'static str> {
    let Source {
        policy_checkout,
        repository,
        pull_request,
        base,
        head,
        attempt,
    } = source;
    if !valid_repository(repository)
        || !valid_commit(base)
        || !valid_commit(head)
        || *pull_request == 0
        || attempt.is_empty()
    {
        return Err("change_gate_subject_invalid");
    }
    let policy_bytes = Command::new("git")
        .args([
            "-C",
            &policy_checkout.to_string_lossy(),
            "show",
            &format!("{base}:{POLICY_PATH}"),
        ])
        .output()
        .map_err(|_| "change_gate_policy_unavailable")?;
    if !policy_bytes.status.success() {
        return Err("change_gate_policy_unavailable");
    }
    let policy_value: Value =
        serde_json::from_slice(&policy_bytes.stdout).map_err(|_| "change_gate_policy_invalid")?;
    let policy: Policy =
        serde_json::from_value(policy_value.clone()).map_err(|_| "change_gate_policy_invalid")?;
    if policy.protocol != POLICY_PROTOCOL || !valid_policy(&policy.required_checks) {
        return Err("change_gate_policy_invalid");
    }
    let policy_digest =
        canonical_digest(&policy_value).map_err(|_| "change_gate_policy_invalid")?;
    let subject = Subject {
        repository: (*repository).to_owned(),
        pull_request: *pull_request,
        base: (*base).to_owned(),
        head: (*head).to_owned(),
        policy_digest,
        attempt: (*attempt).to_owned(),
    };
    if policy.required_checks.is_empty() {
        return Ok(change_gate::evaluate(
            &subject,
            &[],
            true,
            &[],
            &BTreeSet::new(),
        ));
    }
    let changed_paths = if policy
        .required_checks
        .iter()
        .any(|check| !check.paths.is_empty())
    {
        Some(changed_paths(gh, repository, base, head)?)
    } else {
        None
    };
    let required_checks = policy
        .required_checks
        .iter()
        .filter(|check| {
            check.paths.is_empty()
                || changed_paths.as_ref().is_some_and(|changed| {
                    changed
                        .iter()
                        .any(|path| check.paths.iter().any(|prefix| path.starts_with(prefix)))
                })
        })
        .collect::<Vec<_>>();
    if required_checks.is_empty() {
        return Ok(change_gate::evaluate(
            &subject,
            &[],
            true,
            &[],
            &BTreeSet::new(),
        ));
    }
    let response = Command::new(gh)
        .args([
            "api",
            "--paginate",
            "--slurp",
            &format!("repos/{repository}/commits/{head}/check-runs?per_page=100"),
        ])
        .output()
        .map_err(|_| "change_gate_source_unavailable")?;
    if !response.status.success() {
        return Err("change_gate_source_unavailable");
    }
    let pages: Vec<Value> =
        serde_json::from_slice(&response.stdout).map_err(|_| "change_gate_source_invalid")?;
    let runs: Vec<&Value> = pages
        .iter()
        .filter_map(|page| page.get("check_runs").and_then(Value::as_array))
        .flat_map(|page| page.iter())
        .collect();
    let mut required_ids = Vec::with_capacity(required_checks.len());
    let mut observations = Vec::with_capacity(required_checks.len());
    let mut issuers = BTreeSet::new();
    for check in required_checks {
        required_ids.push(check.id.clone());
        let issuer = format!("github-app:{}", check.app_id);
        issuers.insert(issuer.clone());
        let selected = runs
            .iter()
            .copied()
            .filter(|run| {
                run["name"] == check.context
                    && run["head_sha"] == *head
                    && run["app"]["id"].as_u64() == Some(check.app_id)
                    && run["pull_requests"]
                        .as_array()
                        .is_some_and(|pull_requests| {
                            pull_requests.iter().any(|associated_pr| {
                                associated_pr["number"].as_u64() == Some(*pull_request)
                            })
                        })
            })
            .max_by_key(|run| {
                (
                    run["run_id"].as_u64().unwrap_or_default(),
                    run["run_attempt"].as_u64().unwrap_or_default(),
                    run["id"].as_u64().unwrap_or_default(),
                )
            });
        if let Some(run) = selected {
            let outcome = if run["status"] != "completed" {
                Outcome::Unknown
            } else if run["conclusion"] == "success" {
                Outcome::Passed
            } else {
                Outcome::Failed
            };
            let output_digest = canonical_digest(run).map_err(|_| "change_gate_source_invalid")?;
            let tool_digest = canonical_digest(&serde_json::json!({
                "app_id": check.app_id,
                "context": check.context,
                "external_id": run["external_id"],
            }))
            .map_err(|_| "change_gate_source_invalid")?;
            observations.push(Observation {
                check_id: check.id.clone(),
                subject: subject.clone(),
                outcome,
                issuer: Some(issuer),
                output_digest: Some(output_digest),
                tool_digest: Some(tool_digest),
                attested_subject: Some(subject.clone()),
            });
        }
    }
    Ok(change_gate::evaluate(
        &subject,
        &required_ids,
        true,
        &observations,
        &issuers,
    ))
}

fn changed_paths(
    gh: &OsStr,
    repository: &str,
    base: &str,
    head: &str,
) -> Result<BTreeSet<String>, &'static str> {
    let comparison = Command::new(gh)
        .args([
            "api",
            "--paginate",
            "--slurp",
            &format!("repos/{repository}/compare/{base}...{head}?per_page=100"),
        ])
        .output()
        .map_err(|_| "change_gate_impact_unavailable")?;
    if !comparison.status.success() {
        return Err("change_gate_impact_unavailable");
    }
    let pages: Vec<Value> =
        serde_json::from_slice(&comparison.stdout).map_err(|_| "change_gate_impact_invalid")?;
    let mut paths = BTreeSet::new();
    for file in pages
        .iter()
        .filter_map(|page| page.get("files").and_then(Value::as_array))
        .flatten()
    {
        let name = file["filename"]
            .as_str()
            .ok_or("change_gate_impact_invalid")?;
        paths.insert(name.to_owned());
        if let Some(previous) = file["previous_filename"].as_str() {
            paths.insert(previous.to_owned());
        }
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    use ix_trace_rs::trace;

    use super::{POLICY_PATH, POLICY_PROTOCOL, Source, collect_with_gh};

    #[trace("FR-110-AC-1", "FR-110-AC-2", "FR-110-AC-3")]
    #[test]
    fn protected_policy_selects_only_exact_head_check_runs_from_authorized_app() {
        let temp = tempfile::tempdir().expect("temporary directory");
        let repository = temp.path().join("policy");
        fs::create_dir_all(repository.join(".engineering-assurance")).expect("policy directory");
        let run_git = |args: &[&str]| {
            let output = Command::new("git")
                .args(args)
                .current_dir(&repository)
                .output()
                .expect("git process starts");
            assert!(
                output.status.success(),
                "git command failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).expect("git output is UTF-8")
        };
        run_git(&["init", "--quiet", "--initial-branch=main"]);
        run_git(&["config", "user.name", "Fixture"]);
        run_git(&["config", "user.email", "fixture@example.invalid"]);
        fs::write(
            repository.join(POLICY_PATH),
            serde_json::json!({
                "protocol": POLICY_PROTOCOL,
                "required_checks": [{
                    "id": "FR-110-AC-1",
                    "context": "spec-validation / validate",
                    "app_id": 15368,
                    "paths": ["spec/"]
                }]
            })
            .to_string(),
        )
        .expect("protected policy writes");
        run_git(&["add", POLICY_PATH]);
        run_git(&["commit", "--quiet", "-m", "fixture policy"]);
        let base = run_git(&["rev-parse", "HEAD"]).trim().to_owned();
        fs::create_dir_all(repository.join("spec")).expect("spec directory writes");
        fs::write(repository.join("spec/contracts.md"), "fictional change")
            .expect("head change writes");
        run_git(&["add", "spec/contracts.md"]);
        run_git(&["commit", "--quiet", "-m", "fixture change"]);
        let head = run_git(&["rev-parse", "HEAD"]).trim().to_owned();

        let gh = temp.path().join("gh");
        fs::write(
            &gh,
            format!(
                "#!/bin/sh\ncase \"$*\" in\n  *compare*) printf '%s\\n' '[{{\"files\":[{{\"filename\":\"spec/contracts.md\"}}]}}]' ;;\n  *) printf '%s\\n' '[{{\"check_runs\":[{{\"id\":9,\"run_id\":8,\"run_attempt\":1,\"name\":\"spec-validation / validate\",\"head_sha\":\"{head}\",\"status\":\"completed\",\"conclusion\":\"success\",\"app\":{{\"id\":15368}},\"pull_requests\":[{{\"number\":17}}],\"external_id\":\"run-8\"}}]}}]' ;;\nesac\n"
            ),
        )
        .expect("fake gh writes");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).expect("fake gh is executable");
        let source = Source {
            policy_checkout: &repository,
            repository: "fictional/project",
            pull_request: 17,
            base: &base,
            head: &head,
            attempt: "run-9/attempt-1",
        };
        let result =
            collect_with_gh(&source, gh.as_os_str()).expect("trusted check data collected");
        assert!(result.passed);
        assert_eq!(result.settled_checks, vec!["FR-110-AC-1"]);
        assert_eq!(result.subject.head, head);
    }
}

fn valid_policy(checks: &[RequiredCheck]) -> bool {
    let mut ids = HashSet::new();
    checks.len() <= 256
        && checks.iter().all(|check| {
            !check.id.is_empty()
                && !check.context.is_empty()
                && check.paths.iter().all(|path| valid_path_prefix(path))
                && check.app_id != 0
                && ids.insert(&check.id)
        })
}

fn valid_path_prefix(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    !path.is_empty()
        && !path.starts_with('/')
        && !path.split('/').any(|part| part == ".." || part.is_empty())
}

fn valid_repository(value: &str) -> bool {
    value.split_once('/').is_some_and(|(owner, name)| {
        !owner.is_empty()
            && !name.is_empty()
            && owner
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    })
}

fn valid_commit(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
