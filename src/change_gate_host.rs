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
    attestation_signing::{
        BundleVerifier, TransparencyRequirement, WorkflowIdentityDocument, WorkflowIdentityPolicy,
    },
    change_gate::{self, Observation, Outcome, ResultView, Subject},
    change_record::canonical_digest,
    identifiers::github_url,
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
    /// Protected branch ref used to select supervisor identities.
    pub base_ref: &'a str,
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
    /// Impact identifiers this exact producer check is permitted to report.
    #[serde(default)]
    impact_ids: Vec<String>,
    #[serde(default)]
    supervisor_workflow_path: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImpactReport {
    protocol: String,
    repository: String,
    base: String,
    head: String,
    policy_digest: String,
    attempt: String,
    check_id: String,
    impacted_ids: Vec<String>,
    tool_digest: String,
    report_digest: String,
    producer_run_id: u64,
    producer_run_attempt: u64,
    supervisor_bundle: String,
}

struct VerifiedImpactReport {
    impacted_ids: Vec<String>,
    issuer: String,
    output_digest: String,
    tool_digest: String,
}

/// Collect the protected-base selection and GitHub check-run observations.
pub(crate) fn collect(source: &Source<'_>) -> Result<ResultView, &'static str> {
    let verifier = if policy_requires_supervisor(source)? {
        Some(
            crate::receipt_host::sigstore_verifier(TransparencyRequirement::TimestampOnly)
                .map_err(|_| "change_gate_supervisor_unavailable")?,
        )
    } else {
        None
    };
    collect_with_gh(
        source,
        OsStr::new("gh"),
        verifier.as_ref().map(|value| value as _),
    )
}

fn policy_requires_supervisor(source: &Source<'_>) -> Result<bool, &'static str> {
    let bytes = Command::new("git")
        .args([
            "-C",
            &source.policy_checkout.to_string_lossy(),
            "show",
            &format!("{}:{POLICY_PATH}", source.base),
        ])
        .output()
        .map_err(|_| "change_gate_policy_unavailable")?;
    if !bytes.status.success() {
        return Err("change_gate_policy_unavailable");
    }
    let policy: Policy =
        serde_json::from_slice(&bytes.stdout).map_err(|_| "change_gate_policy_invalid")?;
    Ok(!policy.required_checks.is_empty())
}

fn collect_with_gh(
    source: &Source<'_>,
    gh: &OsStr,
    verifier: Option<&dyn BundleVerifier>,
) -> Result<ResultView, &'static str> {
    let Source {
        policy_checkout,
        repository,
        base_ref,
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
        || !valid_branch_ref(base_ref)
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
    let supervisor_policies = if !policy.required_checks.is_empty() {
        let Some(verifier) = verifier else {
            return Err("change_gate_supervisor_unavailable");
        };
        let identities = Command::new("git")
            .args([
                "-C",
                &policy_checkout.to_string_lossy(),
                "show",
                &format!("{base}:.engineering-assurance/workflow-identities.json"),
            ])
            .output()
            .map_err(|_| "change_gate_supervisor_policy_unavailable")?;
        if !identities.status.success() {
            return Err("change_gate_supervisor_policy_unavailable");
        }
        let document = WorkflowIdentityDocument::parse(&identities.stdout)
            .map_err(|_| "change_gate_supervisor_policy_invalid")?;
        let all = document.execution_observers(
            repository,
            base_ref,
            TransparencyRequirement::TimestampOnly,
        );
        Some((verifier, all))
    } else {
        None
    };
    let subject = Subject {
        repository: (*repository).to_owned(),
        pull_request: *pull_request,
        base: (*base).to_owned(),
        head: (*head).to_owned(),
        policy_digest: policy_digest.clone(),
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
    let path_selected = |check: &RequiredCheck| {
        check.paths.is_empty()
            || changed_paths.as_ref().is_some_and(|changed| {
                changed
                    .iter()
                    .any(|path| check.paths.iter().any(|prefix| path.starts_with(prefix)))
            })
    };
    if policy
        .required_checks
        .iter()
        .all(|check| check.impact_ids.is_empty() && !path_selected(check))
    {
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
    let mut required_ids = Vec::new();
    let mut observations = Vec::new();
    let mut issuers = BTreeSet::new();
    for check in &policy.required_checks {
        let path_applies = path_selected(check);
        if check.impact_ids.is_empty() && !path_applies {
            continue;
        }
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
            .max_by_key(|run| (run_workflow_id(run).unwrap_or_default(), run["id"].as_u64().unwrap_or_default()));
        {
            let Some(run) = selected else {
                required_ids.push(check.id.clone());
                continue;
            };
            let Some((producer_run_id, producer_run_attempt)) =
                workflow_run_identity(gh, repository, run, head)
            else {
                required_ids.push(check.id.clone());
                observations.push(Observation {
                    check_id: check.id.clone(),
                    subject: subject.clone(),
                    outcome: Outcome::Unknown,
                    issuer: None,
                    output_digest: None,
                    tool_digest: None,
                    attested_subject: None,
                });
                continue;
            };
            let report = supervisor_policies
                .as_ref()
                .and_then(|(verifier, policies)| {
                    verify_impact_report(
                        &run["output"]["text"],
                        check,
                        &subject,
                        &policy_digest,
                        run,
                        producer_run_id,
                        producer_run_attempt,
                        base_ref,
                        policies,
                        *verifier,
                    )
                });
            let Some(report) = report else {
                required_ids.push(check.id.clone());
                observations.push(Observation {
                    check_id: check.id.clone(),
                    subject: subject.clone(),
                    outcome: Outcome::Unknown,
                    issuer: None,
                    output_digest: None,
                    tool_digest: None,
                    attested_subject: None,
                });
                continue;
            };
            issuers.insert(report.issuer.clone());
            for id in report.impacted_ids {
                required_ids.push(id.clone());
                observations.push(Observation {
                    check_id: id,
                    subject: subject.clone(),
                    outcome: if run["status"] != "completed" {
                        Outcome::Unknown
                    } else if run["conclusion"] == "success" {
                        Outcome::Passed
                    } else {
                        Outcome::Failed
                    },
                    issuer: Some(report.issuer.clone()),
                    output_digest: Some(report.output_digest.clone()),
                    tool_digest: Some(report.tool_digest.clone()),
                    attested_subject: Some(subject.clone()),
                });
            }
            continue;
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

fn run_workflow_id(check_run: &Value) -> Option<u64> {
    check_run["details_url"]
        .as_str()?
        .split("/actions/runs/")
        .nth(1)?
        .split('/')
        .next()?
        .parse()
        .ok()
}

fn workflow_run_identity(
    gh: &OsStr,
    repository: &str,
    check_run: &Value,
    expected_head: &str,
) -> Option<(u64, u64)> {
    let run_id = run_workflow_id(check_run)?;
    let response = Command::new(gh)
        .args(["api", &format!("repos/{repository}/actions/runs/{run_id}")])
        .output()
        .ok()?;
    if !response.status.success() {
        return None;
    }
    let run: Value = serde_json::from_slice(&response.stdout).ok()?;
    let run_attempt = run["run_attempt"].as_u64().filter(|attempt| *attempt > 0)?;
    (run["id"].as_u64() == Some(run_id)
        && run["head_sha"].as_str() == Some(expected_head)
        && run["status"] == "completed"
        && run["conclusion"] == check_run["conclusion"])
    .then_some((run_id, run_attempt))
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
    if pages.is_empty() || pages.iter().any(|page| !page["files"].is_array()) {
        return Err("change_gate_impact_invalid");
    }
    let file_count = pages
        .iter()
        .filter_map(|page| page["files"].as_array())
        .map(Vec::len)
        .sum::<usize>();
    if file_count >= 300 {
        return Err("change_gate_impact_incomplete");
    }
    let mut paths = BTreeSet::new();
    for file in pages
        .iter()
        .filter_map(|page| page.get("files").and_then(Value::as_array))
        .flatten()
    {
        let name = file["filename"]
            .as_str()
            .ok_or("change_gate_impact_invalid")?;
        if name.is_empty() {
            return Err("change_gate_impact_invalid");
        }
        paths.insert(name.to_owned());
        if let Some(previous) = file["previous_filename"].as_str() {
            paths.insert(previous.to_owned());
        }
    }
    Ok(paths)
}

/// Require producer-reported impact to name the exact protected revision pair
/// and only IDs assigned to this publisher by the protected policy.
fn verify_impact_report(
    output_text: &Value,
    check: &RequiredCheck,
    subject: &Subject,
    policy_digest: &str,
    run: &Value,
    producer_run_id: u64,
    producer_run_attempt: u64,
    base_ref: &str,
    supervisor_policies: &[WorkflowIdentityPolicy],
    verifier: &dyn BundleVerifier,
) -> Option<VerifiedImpactReport> {
    let Some(text) = output_text.as_str() else {
        return None;
    };
    let report = serde_json::from_str::<ImpactReport>(text).ok()?;
    if report.protocol != "engineering-assurance.change-impact-report/v1"
        || report.repository != subject.repository
        || report.base != subject.base
        || report.head != subject.head
        || report.policy_digest != policy_digest
        || report.attempt != subject.attempt
        || report.check_id != check.id
        || report.producer_run_id != producer_run_id
        || report.producer_run_attempt != producer_run_attempt
        || report.supervisor_bundle.is_empty()
        || !valid_sha256(&report.tool_digest)
    {
        return None;
    }
    let mut ids = BTreeSet::new();
    let allowed_ids = if check.impact_ids.is_empty() {
        vec![check.id.as_str()]
    } else {
        check.impact_ids.iter().map(String::as_str).collect()
    };
    for id in &report.impacted_ids {
        if !allowed_ids.iter().any(|allowed| allowed == id) || !ids.insert(id.clone()) {
            return None;
        }
    }
    if ids.is_empty() {
        return None;
    }
    let report_core = serde_json::json!({
        "protocol": &report.protocol,
        "repository": &report.repository,
        "base": &report.base,
        "head": &report.head,
        "policy_digest": &report.policy_digest,
        "attempt": &report.attempt,
        "check_id": &report.check_id,
        "impacted_ids": &report.impacted_ids,
        "tool_digest": &report.tool_digest,
        "producer_run_id": report.producer_run_id,
        "producer_run_attempt": report.producer_run_attempt,
    });
    let output_digest = canonical_digest(&report_core).ok()?;
    if output_digest != report.report_digest {
        return None;
    }
    let bundle = sigstore_types::Bundle::from_json(&report.supervisor_bundle).ok()?;
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = bundle.content else {
        return None;
    };
    let payload = envelope.payload.as_ref();
    let statement: engineering_assurance::attestation_signing::StatementV1 =
        serde_json::from_slice(payload).ok()?;
    let expected_subject = serde_json::to_value(subject).ok()?;
    let policy_for_signer = supervisor_policies.iter().find(|policy| {
        check.supervisor_workflow_path.as_deref() == Some(policy.workflow_path.as_str())
    })?;
    let claims = verifier
        .verify_with_run_claims(payload, &report.supervisor_bundle, policy_for_signer)
        .ok()??;
    let repository_uri = github_url(format_args!("{}", subject.repository));
    let run_uri = github_url(format_args!(
        "{}/actions/runs/{}/attempts/{}",
        subject.repository, report.producer_run_id, report.producer_run_attempt
    ));
    let predicate = &statement.predicate;
    if statement.type_ != engineering_assurance::attestation_signing::STATEMENT_V1_TYPE
        || statement.predicate_type
            != "https://schemas.agent-ix.ai/attestation/change-impact-observation/v1"
        || predicate.get("subject") != Some(&expected_subject)
        || predicate.get("check_id").and_then(Value::as_str) != Some(check.id.as_str())
        || predicate.get("policy_digest").and_then(Value::as_str) != Some(policy_digest)
        || predicate.get("attempt").and_then(Value::as_str) != Some(subject.attempt.as_str())
        || predicate.get("output_digest").and_then(Value::as_str) != Some(output_digest.as_str())
        || predicate.get("tool_digest").and_then(Value::as_str) != Some(report.tool_digest.as_str())
        || predicate.get("isolated").and_then(Value::as_bool) != Some(true)
        || predicate.get("completed").and_then(Value::as_bool) != Some(true)
        || claims.workflow.source_repository_uri.as_deref() != Some(repository_uri.as_str())
        || claims.workflow.source_repository_ref.as_deref() != Some(base_ref)
        || claims.source_repository_digest.as_deref() != Some(subject.head.as_str())
        || claims.run_invocation_uri.as_deref() != Some(run_uri.as_str())
    {
        return None;
    }
    Some(VerifiedImpactReport {
        impacted_ids: ids.into_iter().collect(),
        issuer: format!(
            "github-workflow:{}:{}@{}",
            policy_for_signer.repository, policy_for_signer.workflow_path, base_ref
        ),
        output_digest,
        tool_digest: report.tool_digest,
    })
}

fn valid_sha256(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn valid_branch_ref(value: &str) -> bool {
    value.starts_with("refs/heads/")
        && value.len() > "refs/heads/".len()
        && !value.contains("..")
        && !value.ends_with('/')
        && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    use engineering_assurance::attestation_signing::{
        AuthenticatedRunClaims, AuthenticatedWorkflowClaims, BundleVerifier, VerificationFailure,
        WorkflowIdentityPolicy,
    };
    use engineering_assurance::change_record::canonical_digest;
    use engineering_assurance::identifiers::github_url;
    use ix_trace_rs::trace;

    use super::{POLICY_PATH, POLICY_PROTOCOL, Source, collect_with_gh, valid_sha256};

    struct FixtureVerifier(AuthenticatedRunClaims);

    impl BundleVerifier for FixtureVerifier {
        fn verify(
            &self,
            _: &[u8],
            _: &str,
            _: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            Ok(())
        }

        fn verify_with_run_claims(
            &self,
            _: &[u8],
            _: &str,
            _: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
            Ok(Some(self.0.clone()))
        }
    }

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
        let protected_policy = serde_json::json!({
            "protocol": POLICY_PROTOCOL,
            "required_checks": [{
                "id": "FR-110-AC-1",
                "context": "spec-validation / validate",
                "app_id": 15368,
                "paths": ["spec/"],
                "supervisor_workflow_path": ".github/workflows/spec.yml"
            }]
        });
        fs::write(
            repository.join(".engineering-assurance/workflow-identities.json"),
            serde_json::json!({
                "protocol": "engineering-assurance.workflow-identities/v1",
                "identities": [{
                    "role": "execution_observer", "issuer": "fixture",
                    "repository": "fictional/project", "workflow_path": ".github/workflows/spec.yml",
                    "ref": "refs/heads/main"
                }]
            }).to_string(),
        ).expect("protected workflow identities write");
        fs::write(repository.join(POLICY_PATH), protected_policy.to_string())
            .expect("protected policy writes");
        run_git(&[
            "add",
            POLICY_PATH,
            ".engineering-assurance/workflow-identities.json",
        ]);
        run_git(&["commit", "--quiet", "-m", "fixture policy"]);
        let base = run_git(&["rev-parse", "HEAD"]).trim().to_owned();
        fs::create_dir_all(repository.join("spec")).expect("spec directory writes");
        fs::write(repository.join("spec/contracts.md"), "fictional change")
            .expect("head change writes");
        fs::write(
            repository.join(POLICY_PATH),
            serde_json::json!({"protocol": POLICY_PROTOCOL, "required_checks": []}).to_string(),
        )
        .expect("candidate policy weakens its selection");
        run_git(&["add", "spec/contracts.md", POLICY_PATH]);
        run_git(&["commit", "--quiet", "-m", "fixture change"]);
        let head = run_git(&["rev-parse", "HEAD"]).trim().to_owned();

        let compare_json = serde_json::json!([{"files":[
            {"filename":"spec/contracts.md"},
            {"filename":POLICY_PATH}
        ]}])
        .to_string();
        let policy_digest = canonical_digest(&protected_policy).unwrap();
        let subject = serde_json::json!({"repository":"fictional/project","pull_request":17,"base":base,"head":head,"policy_digest":policy_digest,"attempt":"run-9/attempt-1"});
        let tool_digest = format!("sha256:{}", "a".repeat(64));
        let report_core = serde_json::json!({"protocol":"engineering-assurance.change-impact-report/v1","repository":"fictional/project","base":base,"head":head,"policy_digest":policy_digest,"attempt":"run-9/attempt-1","check_id":"FR-110-AC-1","impacted_ids":["FR-110-AC-1"],"tool_digest":tool_digest,"producer_run_id":8,"producer_run_attempt":1});
        let report_digest = canonical_digest(&report_core).unwrap();
        let statement = engineering_assurance::attestation_signing::StatementV1 {
            type_: engineering_assurance::attestation_signing::STATEMENT_V1_TYPE.to_owned(),
            subject: vec![],
            predicate_type: "https://schemas.agent-ix.ai/attestation/change-impact-observation/v1".to_owned(),
            predicate: serde_json::json!({"subject":subject,"check_id":"FR-110-AC-1","policy_digest":policy_digest,"attempt":"run-9/attempt-1","output_digest":report_digest,"tool_digest":tool_digest,"isolated":true,"completed":true}).as_object().unwrap().clone().into_iter().collect(),
        };
        let envelope = sigstore_types::DsseEnvelope::new(
            "application/vnd.in-toto+json",
            sigstore_types::PayloadBytes::from(serde_json::to_vec(&statement).unwrap()),
            sigstore_types::DsseSignature::new(
                sigstore_types::SignatureBytes::from(vec![0]),
                sigstore_types::KeyId::default(),
            ),
        );
        let bundle = sigstore_types::Bundle::new(
            sigstore_types::MediaType::Bundle0_3,
            sigstore_types::VerificationMaterial::new(
                sigstore_types::VerificationMaterialContent::PublicKey(
                    sigstore_types::PublicKeyIdentifier::new("fixture"),
                ),
            ),
            sigstore_types::SignatureContent::DsseEnvelope(envelope),
        )
        .to_json()
        .unwrap();
        let report = serde_json::json!({"protocol":"engineering-assurance.change-impact-report/v1","repository":"fictional/project","base":base,"head":head,"policy_digest":policy_digest,"attempt":"run-9/attempt-1","check_id":"FR-110-AC-1","impacted_ids":["FR-110-AC-1"],"tool_digest":tool_digest,"report_digest":report_digest,"producer_run_id":8,"producer_run_attempt":1,"supervisor_bundle":bundle});
        let checks_json = serde_json::json!([{"check_runs":[{
            "id":9,
            "details_url":github_url(format_args!("fictional/project/actions/runs/8")),
            "name":"spec-validation / validate",
            "head_sha":head,
            "status":"completed",
            "conclusion":"success",
            "app":{"id":15368},
            "pull_requests":[{"number":17}],
            "external_id":"run-8",
            "output":{"text":report.to_string()}
        }]}])
        .to_string();
        let workflow_json = serde_json::json!({"id":8,"run_attempt":1,"head_sha":head,"status":"completed","conclusion":"success"}).to_string();

        let gh = temp.path().join("gh");
        fs::write(
            &gh,
            format!(
                "#!/bin/sh\ncase \"$*\" in\n  *compare*) printf '%s\\n' '{}' ;;\n  *actions/runs/*) printf '%s\\n' '{}' ;;\n  *) printf '%s\\n' '{}' ;;\nesac\n",
                compare_json, workflow_json, checks_json
            ),
        )
        .expect("fake gh writes");
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).expect("fake gh is executable");
        let source = Source {
            policy_checkout: &repository,
            repository: "fictional/project",
            base_ref: "refs/heads/main",
            pull_request: 17,
            base: &base,
            head: &head,
            attempt: "run-9/attempt-1",
        };
        let claims = AuthenticatedRunClaims {
            workflow: AuthenticatedWorkflowClaims {
                source_repository_uri: Some(github_url(format_args!("fictional/project"))),
                source_repository_ref: Some("refs/heads/main".to_owned()),
                build_config_uri: Some(github_url(format_args!(
                    "fictional/project/.github/workflows/spec.yml@refs/heads/main"
                ))),
                build_trigger: Some("push".to_owned()),
            },
            source_repository_digest: Some(head.clone()),
            run_invocation_uri: Some(github_url(format_args!(
                "fictional/project/actions/runs/8/attempts/1"
            ))),
            ..Default::default()
        };
        let result = collect_with_gh(
            &source,
            gh.as_os_str(),
            Some(&FixtureVerifier(claims.clone())),
        )
        .expect("trusted check data collected");
        assert!(result.passed);
        assert_eq!(result.settled_checks, vec!["FR-110-AC-1"]);
        assert_eq!(result.subject.head, head);

        let wrong_run = checks_json.replace("actions/runs/8", "actions/runs/7");
        let wrong_run_gh = temp.path().join("gh-wrong-run");
        fs::write(&wrong_run_gh, format!("#!/bin/sh\ncase \"$*\" in\n  *compare*) printf '%s\\n' '{}' ;;\n  *actions/runs/*) printf '%s\\n' '{}' ;;\n  *) printf '%s\\n' '{}' ;;\nesac\n", compare_json, workflow_json, wrong_run)).unwrap();
        fs::set_permissions(&wrong_run_gh, fs::Permissions::from_mode(0o755)).unwrap();
        let rejected = collect_with_gh(
            &source,
            wrong_run_gh.as_os_str(),
            Some(&FixtureVerifier(claims.clone())),
        )
        .unwrap();
        assert!(!rejected.passed, "report from another run is rejected");

        let wrong_repo = Source {
            policy_checkout: source.policy_checkout,
            repository: "fictional/other",
            base_ref: source.base_ref,
            pull_request: source.pull_request,
            base: source.base,
            head: source.head,
            attempt: source.attempt,
        };
        let rejected = collect_with_gh(
            &wrong_repo,
            gh.as_os_str(),
            Some(&FixtureVerifier(claims.clone())),
        )
        .unwrap();
        assert!(
            !rejected.passed,
            "report from another repository is rejected"
        );

        let wrong_head_value = "b".repeat(40);
        let wrong_head = Source {
            policy_checkout: source.policy_checkout,
            repository: source.repository,
            base_ref: source.base_ref,
            pull_request: source.pull_request,
            base: source.base,
            head: &wrong_head_value,
            attempt: source.attempt,
        };
        let rejected =
            collect_with_gh(&wrong_head, gh.as_os_str(), Some(&FixtureVerifier(claims))).unwrap();
        assert!(!rejected.passed, "report for another head is rejected");
    }

    #[trace("FR-110-AC-3")]
    #[test]
    fn report_tool_digest_requires_sha256() {
        assert!(valid_sha256(&format!("sha256:{}", "a".repeat(64))));
        assert!(!valid_sha256("sha256:short"));
    }
}

fn valid_policy(checks: &[RequiredCheck]) -> bool {
    let mut ids = HashSet::new();
    checks.len() <= 256
        && checks.iter().all(|check| {
            !check.id.is_empty()
                && !check.context.is_empty()
                && check.paths.iter().all(|path| valid_path_prefix(path))
                && check.impact_ids.iter().all(|id| !id.trim().is_empty())
                && check.impact_ids.iter().collect::<HashSet<_>>().len() == check.impact_ids.len()
                && check
                    .supervisor_workflow_path
                    .as_deref()
                    .is_some_and(valid_workflow_path)
                && check.app_id != 0
                && ids.insert(&check.id)
        })
}

fn valid_workflow_path(path: &str) -> bool {
    path.starts_with(".github/workflows/") && path.ends_with(".yml") && valid_path_prefix(path)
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
