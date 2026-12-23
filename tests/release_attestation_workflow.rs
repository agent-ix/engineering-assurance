// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Guard the Engineering Assurance reusable release workflow's contract.

use std::{fs, path::Path, process::Command};

use ix_trace_rs::trace;
use serde_json::Value;

mod common;
#[path = "common/release_workflow.rs"]
mod release_workflow;

use common::is_structural_action_reference;
use release_workflow::assert_action_references_and_checkouts;

fn repository_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn reusable_workflow() -> Value {
    let path = repository_root().join(".github/workflows/release-attestation.yml");
    let bytes = fs::read(&path).expect("release-attestation reusable workflow exists");
    yaml_serde::from_slice(&bytes).expect("release-attestation reusable workflow parses as YAML")
}

#[cfg(unix)]
#[trace("FR-066-AC-9", "FR-111-AC-5")]
#[test]
fn artifact_subjects_binary_preserves_distinct_unix_relative_names() {
    let root = tempfile::tempdir().expect("fixture root");
    let artifacts = root.path().join("artifacts");
    fs::create_dir_all(artifacts.join("dir")).expect("nested artifact directory");
    fs::write(artifacts.join("dir/file.bin"), b"nested").expect("nested artifact");
    fs::write(artifacts.join("dir\\file.bin"), b"backslash name").expect("Unix filename");
    let output = root.path().join("subjects.json");
    let request = serde_json::json!({
        "protocol": "engineering-assurance.artifact-subjects-request/v1",
        "directory": artifacts,
        "output_path": output,
    });
    let command = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["artifact-subjects", "--request"])
        .arg(request.to_string())
        .output()
        .expect("run artifact-subjects binary");
    assert!(
        command.status.success(),
        "{}{}",
        String::from_utf8_lossy(&command.stdout),
        String::from_utf8_lossy(&command.stderr)
    );
    let result: Value = serde_json::from_slice(&command.stdout).expect("command result JSON");
    assert_eq!(result["status"], "written");
    let subjects: Value =
        serde_json::from_slice(&fs::read(output).expect("subject file")).expect("subject JSON");
    assert_eq!(
        subjects,
        serde_json::json!([
            {"name":"dir/file.bin", "digest":{"sha256":"233562de1a0288b139c4fa40b7d189f806e906eeb048517aeb67f34ac0e2faf1"}},
            {"name":"dir\\file.bin", "digest":{"sha256":"9a730fbf066d4abfbab6d60d7547606532cd7b888bcbd7ffaae0ffbacceed06c"}}
        ])
    );
}

/// The exporter step writes the Test Result that the attest job signs, and the
/// attest job neither runs Quoin nor accepts a caller's result.
#[cfg(unix)]
fn assert_test_result_handoff_wiring(workflow: &Value, export: &Value, script: &str) {
    assert_eq!(export["env"]["EVIDENCE_DIR"], "release-evidence");
    assert_eq!(export["env"]["RELEASE_ARTIFACTS_DIR"], "release-artifacts");
    assert!(script.contains("--arg exporter_subject_path \"$exporter_subject\""));
    assert!(script.contains("exporter_subject_path:$exporter_subject_path"));
    assert!(script.contains("--subject \"$exporter_subject\""));
    assert!(script.contains("--slurpfile subject \"$exporter_subject\""));
    assert!(script.contains("--evidence-dir \"$EVIDENCE_DIR\""));
    assert!(script.contains("--output \"$TEST_RESULT_OUTPUT\""));
    assert!(script.contains("release-evidence-verify --request"));
    assert!(script.contains("--execution-provenance \"$verified_provenance\""));
    let attest_steps = workflow["jobs"]["attest"]["steps"]
        .as_array()
        .expect("attest steps");
    assert!(attest_steps.iter().all(|step| {
        step["run"]
            .as_str()
            .is_none_or(|run| !run.contains("quoin"))
    }));
    assert!(
        workflow["on"]["workflow_call"]["inputs"]
            .get("test_result")
            .is_none()
    );
    let attest_test_result = attest_steps
        .iter()
        .find(|step| step["name"] == "Attest Quoin test result")
        .expect("Test Result attestation step exists");
    assert_eq!(
        attest_test_result["with"]["predicate-type"],
        engineering_assurance::attestation_verify::TEST_RESULT_PREDICATE
    );
    assert_eq!(
        attest_test_result["with"]["predicate-path"],
        "attestation-inputs/test-result.json"
    );
}

#[cfg(unix)]
const EXPORTER_SUBJECT_FIXTURE: &str = "fixture-export-subject.json";

#[cfg(unix)]
fn write_exporter_subject_fixture(runner_temp: &Path, bytes: &[u8], commit: &str) -> Value {
    use sha2::{Digest, Sha256};

    let subject = serde_json::json!([{
        "name": "release.tar.gz",
        "digest": {"sha256": format!("{:x}", Sha256::digest(bytes))},
        "annotations": {"revision": commit}
    }]);
    fs::write(
        runner_temp.join(EXPORTER_SUBJECT_FIXTURE),
        subject.to_string(),
    )
    .expect("fixture verifier output");
    subject
}

fn initialize_release_source(source: &Path) -> String {
    fs::create_dir_all(source).expect("source checkout directory");
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(source)
            .args(arguments)
            .output()
            .expect("git starts");
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    git(&["init", "-q"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.test"]);
    fs::write(source.join("README.md"), "fixture release\n").expect("source fixture");
    git(&["add", "README.md"]);
    git(&["commit", "-q", "-m", "release fixture"]);
    git(&["tag", "-a", "v1.2.3", "-m", "fixture release tag"]);
    String::from_utf8(git(&["rev-parse", "refs/tags/v1.2.3^{commit}"]).stdout)
        .expect("commit id is UTF-8")
        .trim()
        .to_owned()
}

#[cfg(unix)]
fn install_fake_provenance_verifier(runner_temp: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("EA tooling directory");
    let verifier = tooling.join("engineering-assurance");
    // The subject list comes from the real command; only provenance is faked.
    let real = format!(
        "#!/bin/bash\nset -euo pipefail\nif [ \"$1\" = artifact-subjects ]; then exec '{}' \"$@\"; fi\n",
        env!("CARGO_BIN_EXE_engineering-assurance")
    );
    let fake = format!(
        "[ \"$1\" = release-evidence-verify ]\n[ \"$2\" = --request ]\nEA_PROVENANCE_FIXTURE_REQUEST=\"$3\" '{}' --exact tc_553_failed_quoin_result_is_copied_to_attestation_inputs_without_rewriting --test-threads=4 >&2\ncat -- \"$RUNNER_TEMP/fixture-provenance-result.json\"\n",
        std::env::current_exe()
            .expect("workflow test executable")
            .display()
    );
    fs::write(&verifier, real + &fake).expect("fake EA provenance verifier");
    let mut permissions = fs::metadata(&verifier)
        .expect("fake verifier metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&verifier, permissions).expect("make fake verifier executable");
}

#[cfg(unix)]
fn emit_provenance_fixture(request: &str) {
    let request: Value = serde_json::from_str(request).expect("workflow verifier request");
    let path = |key: &str| Path::new(request[key].as_str().expect("verifier request path"));
    let runner_temp =
        std::path::PathBuf::from(std::env::var_os("RUNNER_TEMP").expect("runner temp"));
    let subject_output = path("exporter_subject_path");
    let bundle_output = path("verified_bundle_path");
    assert!(
        !subject_output.exists(),
        "workflow requested a fresh subject output"
    );
    assert!(
        !bundle_output.exists(),
        "workflow requested a fresh bundle output"
    );
    let status =
        std::env::var("EA_PROVENANCE_FIXTURE_STATUS").unwrap_or_else(|_| "verified".into());
    if status == "verified" {
        fs::copy(runner_temp.join(EXPORTER_SUBJECT_FIXTURE), subject_output)
            .expect("emit exporter subject at the requested path");
        fs::copy(path("bundle_path"), bundle_output).expect("emit verified bundle");
    }
    fs::write(
        runner_temp.join("fixture-provenance-result.json"),
        serde_json::json!({
            "protocol": "engineering-assurance.release-evidence-verify-result/v1",
            "status": status
        })
        .to_string(),
    )
    .expect("verifier fixture response");
}

#[cfg(unix)]
fn install_fake_release_role_tool(runner_temp: &Path, bin_dir: &Path, capture: &Path) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(bin_dir).expect("fake command directory");
    let gh = bin_dir.join("gh");
    fs::write(
        &gh,
        "#!/bin/sh\n[ \"$1\" = auth ] && [ \"$2\" = setup-git ]\n",
    )
    .expect("fake gh setup-git command");
    let mut permissions = fs::metadata(&gh).expect("fake gh metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&gh, permissions).expect("make fake gh executable");

    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("EA tooling directory");
    let tool = tooling.join("engineering-assurance");
    fs::write(
        &tool,
        format!(
            "#!/bin/bash\nset -euo pipefail\n[ \"$1\" = release-roles ]\n[ \"$2\" = --request ]\nprintf '%s\\n' \"$3\" > '{}'\nprintf '{{\"protocol\":\"engineering-assurance.release-roles-result/v1\",\"status\":\"%s\"}}\\n' \"$ROLE_RESULT_STATUS\"\n",
            capture.display()
        ),
    )
    .expect("fake release roles command");
    let mut permissions = fs::metadata(&tool).expect("fake EA metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&tool, permissions).expect("make fake EA executable");
}

#[trace("FR-070-AC-3", "FR-070-AC-19", "NFR-011-AC-1", "NFR-011-AC-2")]
#[test]
#[trace("NFR-011-M-2")]
fn signing_jobs_run_no_agent_or_repository_code() {
    let reusable = reusable_workflow();
    let signing_jobs = [
        (&reusable["jobs"]["attest"], "attest job"),
        (&reusable["jobs"]["package"], "package job"),
    ];

    for (job, name) in signing_jobs {
        let permissions = &job["permissions"];
        assert_eq!(permissions["id-token"], "write", "{name} OIDC permission");
        if name == "attest job" {
            assert_eq!(permissions["attestations"], "write", "{name} permission");
        } else {
            assert_eq!(permissions["attestations"], Value::Null);
        }
        if let Some(reference) = job["uses"].as_str() {
            assert!(
                reference.starts_with("agent-ix/engineering-assurance/.github/workflows/"),
                "{name} calls the trusted reusable workflow"
            );
            assert!(
                !reference.starts_with("./"),
                "{name} must not load local workflow code"
            );
            assert!(
                job.get("steps").is_none(),
                "{name} invokes only the reusable workflow"
            );
        } else {
            assert!(
                job["steps"]
                    .as_array()
                    .is_some_and(|steps| !steps.is_empty()),
                "{name} has explicit audited action steps"
            );
        }
    }

    let reusable_steps = reusable["jobs"]["attest"]["steps"]
        .as_array()
        .expect("reusable signing steps");
    assert!(
        !reusable_steps.is_empty(),
        "the reusable signing job is exercised"
    );
    // Each run step here is executed with a closed command set by
    // `summary_step_signs_from_the_three_bundles_and_publishes_the_signed_summary`.
    let run_steps = reusable_steps
        .iter()
        .filter(|step| step["run"].is_string())
        .map(|step| step["name"].as_str().expect("step name"))
        .collect::<Vec<_>>();
    assert_eq!(
        run_steps,
        [
            ATTEMPT_STEP,
            "Download trusted Engineering Assurance tooling",
            "Compare the downloaded files with the verified release",
            "Attest release verification summary"
        ]
    );
    for step in reusable_steps {
        if let Some(run) = step["run"].as_str() {
            // What a closed command set cannot catch: paths and sourcing.
            for repository_code in ["./", "/usr/", "/bin/", "source ", "eval "] {
                assert!(
                    !run.contains(repository_code),
                    "signing steps do not run repository commands: {repository_code}"
                );
            }
            continue;
        }
        let reference = step["uses"].as_str().expect("signing step action");
        assert!(
            !reference.starts_with("./"),
            "signing steps do not load repository actions"
        );
        assert!(
            !reference.starts_with("actions/checkout@"),
            "signing steps do not check out repository code"
        );
        assert!(
            is_structural_action_reference(reference),
            "signing action reference has a valid owner/repository/path@ref shape: {reference}"
        );
    }
}

#[trace("NFR-011-AC-3")]
#[test]
#[trace("NFR-011-M-3")]
fn signing_jobs_use_the_github_workflow_identity() {
    let workflow = reusable_workflow();
    let job = &workflow["jobs"]["attest"];
    assert_eq!(job["permissions"]["id-token"], "write");
    let steps = job["steps"].as_array().expect("attestation steps");
    let attest_steps = steps
        .iter()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|reference| reference.starts_with("actions/attest@"))
        })
        .collect::<Vec<_>>();
    assert!(
        !attest_steps.is_empty(),
        "the workflow identity signs attestations"
    );

    for step in attest_steps {
        let inputs = step["with"].as_object().expect("attestation action inputs");
        for alternate_identity in ["identity", "issuer", "signer", "token"] {
            assert!(
                !inputs.contains_key(alternate_identity),
                "the action does not override workflow identity with {alternate_identity}"
            );
        }
        assert!(
            step.get("env").is_none(),
            "no alternate signing credential is injected"
        );
    }
    assert!(
        job.get("env").is_none(),
        "the signing job has no custom identity environment"
    );
}

#[trace(
    "FR-070-AC-1",
    "FR-070-AC-3",
    "FR-070-AC-6",
    "FR-070-AC-11",
    "FR-070-AC-12",
    "FR-070-AC-19",
    "FR-067-AC-1",
    "FR-067-AC-7",
    "FR-067-AC-9"
)]
#[test]
fn reusable_release_workflow_checks_tag_and_fails_closed_before_signing_without_statement_source() {
    let workflow = reusable_workflow();
    assert_action_references_and_checkouts(&workflow);
    assert_eq!(
        workflow["on"].as_object().map(serde_json::Map::len),
        Some(1),
        "the EA workflow is reusable only"
    );
    assert!(workflow["on"].get("workflow_call").is_some());
    let job_names = workflow["jobs"]
        .as_object()
        .expect("reusable workflow jobs")
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(job_names, ["attest", "package", "verify", "windows-sbom"]);
    assert_workflow_inputs_and_permissions(&workflow);
    assert_verify_job(&workflow);
    assert_attest_job(&workflow);
    assert_package_job(&workflow);
}

/// Role result, private store token, exit status and error of the role step.
type RoleStepCase = (
    &'static str,
    &'static str,
    Option<i32>,
    Option<&'static str>,
);

const ROLE_STEP_CASES: [RoleStepCase; 5] = [
    ("satisfied", "store-token", Some(0), None),
    (
        "unsatisfied",
        "store-token",
        Some(1),
        Some("release_roles_unsatisfied"),
    ),
    ("not_retained", "", Some(0), None),
    (
        "satisfied",
        "",
        Some(1),
        Some("release_roles_source_unavailable"),
    ),
    (
        "unsatisfied",
        "",
        Some(1),
        Some("release_roles_source_unavailable"),
    ),
];

#[cfg(unix)]
#[trace("FR-067-AC-1", "FR-067-AC-4", "FR-067-AC-5", "FR-070-AC-18")]
#[test]
fn release_role_result_gates_the_attestation_inputs_and_four_statement_set() {
    let workflow = reusable_workflow();
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let role_step = verify_steps
        .iter()
        .find(|step| step["name"] == "Verify exact merged-commit approval roles")
        .expect("role step exists");
    let role_script = role_step["run"].as_str().expect("role script");
    assert!(role_script.contains("\"$status\" != \"satisfied\""));
    assert!(role_script.contains("\"$status\" == \"not_retained\""));
    let role_index = verify_steps
        .iter()
        .position(|step| step["name"] == "Verify exact merged-commit approval roles")
        .expect("role step index");
    let upload_index = verify_steps
        .iter()
        .position(|step| step["name"] == "Upload verified attestation inputs")
        .expect("verified-input upload step");
    assert!(role_index < upload_index, "role satisfaction gates upload");

    let attest_steps = workflow["jobs"]["attest"]["steps"]
        .as_array()
        .expect("attest steps");
    let attestation_names = attest_steps
        .iter()
        .filter_map(|step| step["name"].as_str())
        .filter(|name| name.starts_with("Attest "))
        .collect::<Vec<_>>();
    assert_eq!(
        attestation_names,
        [
            "Attest SLSA provenance",
            "Attest CycloneDX SBOM",
            "Attest Quoin test result",
            "Attest release verification summary"
        ]
    );

    let root = tempfile::tempdir().expect("workflow fixture root");
    let workspace = root.path().join("workspace");
    let runner_temp = root.path().join("runner-temp");
    let bin_dir = root.path().join("bin");
    let capture = root.path().join("release-roles-request.json");
    fs::create_dir_all(&workspace).expect("workflow workspace");
    fs::create_dir_all(&runner_temp).expect("runner temp");
    let commit = initialize_release_source(&workspace.join("source"));
    install_fake_release_role_tool(&runner_temp, &bin_dir, &capture);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let fake_path =
        std::env::join_paths(std::iter::once(bin_dir.clone()).chain(std::env::split_paths(&path)))
            .expect("fake PATH joins");

    for (status, store_token, expected_exit, expected_error) in ROLE_STEP_CASES {
        let output = Command::new("bash")
            .args(["-euo", "pipefail", "-c", role_script])
            .current_dir(&workspace)
            .env("PATH", &fake_path)
            .env("RUNNER_TEMP", &runner_temp)
            .env("GITHUB_WORKSPACE", &workspace)
            .env("GITHUB_REPOSITORY", "fictional/product")
            .env("EA_TOOLING_TAG", "v0.11.1")
            .env("INPUT_TAG", "v1.2.3")
            .env("BASE_BRANCH", "main")
            .env("GH_TOKEN", "read-only-test-token")
            .env("STORE_TOKEN", store_token)
            .env("ROLE_RESULT_STATUS", status)
            .env("GITHUB_OUTPUT", root.path().join("github-output"))
            .output()
            .expect("run production role step");
        assert_eq!(output.status.code(), expected_exit, "status={status}");
        let rendered = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if let Some(error) = expected_error {
            assert!(rendered.contains(error), "{rendered}");
        }
    }
    let request: Value = serde_json::from_slice(
        &fs::read(&capture).expect("request captured by fake release-roles tool"),
    )
    .expect("release-roles request is JSON");
    assert_eq!(
        request["protocol"],
        "engineering-assurance.release-roles-request/v1"
    );
    assert_eq!(request["commit"], commit);
    assert_eq!(request["tag"], "v1.2.3");
}

#[trace("FR-070-AC-9")]
#[test]
fn reusable_workflow_downloads_named_release_and_evidence_artifacts_without_an_ea_caller() {
    let workflow = reusable_workflow();
    assert_workflow_inputs_and_permissions(&workflow);
    let inputs = &workflow["on"]["workflow_call"]["inputs"];
    assert_eq!(inputs["artifact_name"]["default"], "release-artifacts");
    assert_eq!(inputs["evidence_artifact"]["default"], "release-evidence");

    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    for (step_name, input, path) in [
        (
            "Download the release artifact",
            "artifact_name",
            "release-artifacts",
        ),
        (
            "Download retained evidence when present",
            "evidence_artifact",
            "release-evidence",
        ),
    ] {
        let download = verify_steps
            .iter()
            .find(|step| step["name"] == step_name)
            .expect("artifact download step exists");
        assert!(
            download["uses"]
                .as_str()
                .is_some_and(|reference| reference.starts_with("actions/download-artifact@"))
        );
        assert_eq!(
            download["with"]["name"],
            format!("${{{{ inputs.{input} }}}}")
        );
        assert_eq!(download["with"]["path"], path);
    }
    assert!(
        !repository_root()
            .join(".github/workflows/release.yml")
            .exists(),
        "the EA tag caller remains deferred until a retained store exists"
    );
}

#[cfg(unix)]
#[trace("FR-070-AC-11", "FR-070-AC-10")]
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one workflow step run and its outputs"
)]
fn nonempty_invalid_evidence_is_refused_before_the_role_source_failure() {
    use std::os::unix::fs::PermissionsExt;

    let workflow = reusable_workflow();
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let export_index = verify_steps
        .iter()
        .position(|step| {
            step["name"] == "Validate the retained evidence store with the Quoin exporter"
        })
        .expect("Quoin evidence validation step exists");
    let role_index = verify_steps
        .iter()
        .position(|step| step["name"] == "Verify exact merged-commit approval roles")
        .expect("protected role-verification step exists");
    assert!(
        export_index < role_index,
        "invalid evidence fails before role-source refusal"
    );
    let script = verify_steps[export_index]["run"]
        .as_str()
        .expect("Quoin evidence validation script");

    let root = tempfile::tempdir().expect("temporary workflow root");
    let workspace = root.path().join("workspace");
    let runner_temp = root.path().join("runner-temp");
    let artifacts = workspace.join("release-artifacts");
    let evidence = workspace.join("release-evidence");
    fs::create_dir_all(&workspace).expect("workflow workspace");
    fs::create_dir_all(&runner_temp).expect("runner temp directory");
    fs::create_dir_all(&artifacts).expect("release artifact directory");
    let commit = initialize_release_source(&workspace.join("source"));
    install_fake_provenance_verifier(&runner_temp);
    let artifact_bytes = b"release artifact";
    write_exporter_subject_fixture(&runner_temp, artifact_bytes, &commit);
    fs::write(artifacts.join("release.tar.gz"), artifact_bytes).expect("release artifact fixture");
    fs::create_dir_all(evidence.join("runs/suite")).expect("non-empty invalid evidence directory");
    fs::write(evidence.join("bindings.json"), b"{").expect("invalid non-empty evidence fixture");
    fs::write(
        evidence.join("execution-provenance.dsse.json"),
        b"fixture signed execution provenance bundle",
    )
    .expect("source-signed provenance bundle");

    let fake_quoin = root.path().join("quoin");
    let args_capture = root.path().join("quoin-args.txt");
    fs::write(
        &fake_quoin,
        "#!/bin/bash\nprintf '%s\\n' \"$@\" > \"$QUOIN_ARGS_CAPTURE\"\nprintf '%s\\n' 'evidence_store_invalid: release-evidence/bindings.json: invalid JSON' >&2\nexit 3\n",
    )
    .expect("fake Quoin exporter script");
    fs::set_permissions(&fake_quoin, fs::Permissions::from_mode(0o755))
        .expect("fake Quoin executable");

    let output = Command::new("bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(&workspace)
        .env("RUNNER_TEMP", &runner_temp)
        .env("GITHUB_WORKSPACE", &workspace)
        .env("GITHUB_REPOSITORY", "fictional/product")
        .env("EA_TOOLING_TAG", "v0.11.1")
        .env("INPUT_TAG", "v1.2.3")
        .env("BASE_BRANCH", "main")
        .env("QUOIN_CLI", &fake_quoin)
        .env("QUOIN_ARGS_CAPTURE", &args_capture)
        .env("RELEASE_ARTIFACTS_DIR", &artifacts)
        .env("EVIDENCE_DIR", "release-evidence")
        .env("TEST_RESULT_OUTPUT", runner_temp.join("test-result.json"))
        .output()
        .expect("run the production workflow step");
    assert_eq!(output.status.code(), Some(1));
    let rendered = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        rendered.contains("no_retained_evidence_store"),
        "{rendered}"
    );
    assert!(
        !rendered.contains("release_roles_source_unavailable"),
        "{rendered}"
    );
    assert!(!runner_temp.join("test-result.json").exists());

    let arguments = fs::read_to_string(args_capture).expect("Quoin invocation was captured");
    assert!(
        arguments.contains("evidence\nexport-test-result\n"),
        "{arguments}"
    );
    assert!(arguments.contains("--evidence-dir\n"), "{arguments}");
    assert!(
        arguments.contains(&format!(
            "--subject\n{}\n",
            runner_temp.join("quoin-export-subject.json").display()
        )),
        "{arguments}"
    );
    assert!(arguments.contains("--output\n"), "{arguments}");
    let subject_path = runner_temp.join("release-artifact-subject.json");
    let subject: Value = serde_json::from_slice(
        &fs::read(subject_path).expect("subject computed from downloaded artifact"),
    )
    .expect("computed subject is JSON");
    assert_eq!(subject[0]["name"], "release.tar.gz");
    assert_eq!(
        subject[0]["digest"]["sha256"].as_str().map(str::len),
        Some(64)
    );
}

#[cfg(unix)]
#[trace(
    "FR-069-AC-1",
    "FR-069-AC-4",
    "FR-069-AC-5",
    "FR-069-AC-6",
    "FR-070-AC-10"
)]
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one workflow step run and its outputs"
)]
fn tc_553_failed_quoin_result_is_copied_to_attestation_inputs_without_rewriting() {
    use std::os::unix::fs::PermissionsExt;

    if let Ok(request) = std::env::var("EA_PROVENANCE_FIXTURE_REQUEST") {
        emit_provenance_fixture(&request);
        return;
    }

    let workflow = reusable_workflow();
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let export = verify_steps
        .iter()
        .find(|step| step["name"] == "Validate the retained evidence store with the Quoin exporter")
        .expect("Quoin exporter step exists");
    let script = export["run"].as_str().expect("export script");
    assert_test_result_handoff_wiring(&workflow, export, script);

    let root = tempfile::tempdir().expect("temporary workflow root");
    let workspace = root.path().join("workspace");
    let runner_temp = root.path().join("runner-temp");
    let artifacts = workspace.join("release-artifacts");
    let evidence = workspace.join("release-evidence");
    fs::create_dir_all(&workspace).expect("workflow workspace");
    fs::create_dir_all(&runner_temp).expect("runner temp directory");
    fs::create_dir_all(&artifacts).expect("release artifact directory");
    let commit = initialize_release_source(&workspace.join("source"));
    install_fake_provenance_verifier(&runner_temp);
    let artifact_bytes = b"fixture release";
    let subject = write_exporter_subject_fixture(&runner_temp, artifact_bytes, &commit);
    fs::write(artifacts.join("release.tar.gz"), artifact_bytes).expect("release artifact");
    fs::create_dir_all(evidence.join("runs/suite")).expect("evidence run directory");
    fs::write(evidence.join("bindings.json"), "{}\n").expect("valid evidence bindings");
    let provenance_bundle = b"fixture signed execution provenance bundle";
    fs::write(
        evidence.join("execution-provenance.dsse.json"),
        provenance_bundle,
    )
    .expect("source-signed provenance bundle");

    let statement = serde_json::json!({
        "_type": "https://in-toto.io/Statement/v1",
        "predicateType": "https://in-toto.io/attestation/test-result/v0.1",
        "subject": subject,
        "predicate": {
            "result": "FAILED", "failedTests": [{"name": "retained-check", "result": "FAILED"}]
        }
    });
    let fixture_result = root.path().join("fixture-test-result.json");
    fs::write(&fixture_result, statement.to_string()).expect("Quoin result fixture");
    let fake_quoin = root.path().join("quoin");
    let captured_provenance = root.path().join("captured-provenance.dsse.json");
    fs::write(
        &fake_quoin,
        "#!/bin/bash\nset -euo pipefail\nwhile (($#)); do\n  if [[ \"$1\" == --output ]]; then shift; output=$1; fi\n  if [[ \"$1\" == --execution-provenance ]]; then shift; cp -- \"$1\" \"$CAPTURED_PROVENANCE\"; fi\n  shift\ndone\ncp -- \"$FIXTURE_TEST_RESULT\" \"$output\"\n",
    )
    .expect("fake Quoin exporter");
    let mut permissions = fs::metadata(&fake_quoin)
        .expect("fake Quoin metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&fake_quoin, permissions).expect("make fake Quoin executable");

    let output = Command::new("bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(&workspace)
        .env("RUNNER_TEMP", &runner_temp)
        .env("GITHUB_WORKSPACE", &workspace)
        .env("GITHUB_REPOSITORY", "fictional/product")
        .env("EA_TOOLING_TAG", "v0.11.1")
        .env("INPUT_TAG", "v1.2.3")
        .env("BASE_BRANCH", "main")
        .env("RELEASE_COMMIT", commit)
        .env("QUOIN_CLI", &fake_quoin)
        .env("FIXTURE_TEST_RESULT", &fixture_result)
        .env("CAPTURED_PROVENANCE", &captured_provenance)
        .env("RELEASE_ARTIFACTS_DIR", &artifacts)
        .env("EVIDENCE_DIR", "release-evidence")
        .env("TEST_RESULT_OUTPUT", runner_temp.join("test-result.json"))
        .output()
        .expect("run the production workflow step");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(runner_temp.join("quoin-export-subject.json")).expect("verifier supplied subject"),
        fs::read(runner_temp.join(EXPORTER_SUBJECT_FIXTURE)).expect("fixture subject source")
    );
    let raw_subject_bytes =
        fs::read(runner_temp.join("release-artifact-subject.json")).expect("raw computed subjects");
    assert_eq!(
        fs::read(workspace.join("attestation-inputs/release-artifact-subjects.json"))
            .expect("package sealing input"),
        raw_subject_bytes
    );
    let raw_subject: Value =
        serde_json::from_slice(&raw_subject_bytes).expect("raw computed subjects are JSON");
    assert_eq!(
        raw_subject,
        serde_json::json!([{
            "name": statement["subject"][0]["name"],
            "digest": statement["subject"][0]["digest"]
        }])
    );
    let predicate: Value = serde_json::from_slice(
        &fs::read(workspace.join("attestation-inputs/test-result.json"))
            .expect("attestation input exists"),
    )
    .expect("predicate JSON");
    assert_eq!(
        predicate, statement["predicate"],
        "the failed Quoin result is signed unchanged"
    );
    assert_eq!(
        fs::read(captured_provenance).expect("Quoin received verified provenance"),
        provenance_bundle,
        "EA transports the source-signed provenance bytes unchanged to Quoin"
    );
}

#[cfg(unix)]
#[trace("FR-069-AC-2", "FR-069-AC-4", "FR-070-AC-19")]
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one workflow step run per export variant"
)]
fn tc_670_missing_or_mismatched_quoin_export_is_rejected_before_handoff() {
    use std::os::unix::fs::PermissionsExt;

    let workflow = reusable_workflow();
    assert_eq!(
        workflow["jobs"]["attest"]["needs"],
        serde_json::json!(["verify", "package", "windows-sbom"])
    );
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let export = verify_steps
        .iter()
        .find(|step| step["name"] == "Validate the retained evidence store with the Quoin exporter")
        .expect("Quoin exporter step exists");
    let script = export["run"].as_str().expect("export script");

    for mode in [
        "missing",
        "mismatched-subject",
        "mismatched-revision",
        "refused-provenance",
    ] {
        let root = tempfile::tempdir().expect("temporary workflow root");
        let workspace = root.path().join("workspace");
        let runner_temp = root.path().join("runner-temp");
        let artifacts = workspace.join("release-artifacts");
        let evidence = workspace.join("release-evidence");
        fs::create_dir_all(&workspace).expect("workflow workspace");
        fs::create_dir_all(&runner_temp).expect("runner temp directory");
        fs::create_dir_all(&artifacts).expect("release artifact directory");
        let commit = initialize_release_source(&workspace.join("source"));
        install_fake_provenance_verifier(&runner_temp);
        let artifact_bytes = b"fixture release";
        let mut subject = write_exporter_subject_fixture(&runner_temp, artifact_bytes, &commit);
        fs::write(artifacts.join("release.tar.gz"), artifact_bytes).expect("release artifact");
        fs::create_dir_all(evidence.join("runs/suite")).expect("evidence run directory");
        fs::write(evidence.join("bindings.json"), "{}\n").expect("evidence bindings");
        fs::write(
            evidence.join("execution-provenance.dsse.json"),
            b"fixture signed execution provenance bundle",
        )
        .expect("source-signed provenance bundle");

        let fixture_result = root.path().join("fixture-test-result.json");
        match mode {
            "mismatched-subject" => {
                subject[0]["digest"]["sha256"] = Value::from("f".repeat(64));
            }
            "mismatched-revision" => {
                subject[0]["annotations"]["revision"] = Value::from("f".repeat(40));
            }
            _ => {}
        }
        fs::write(
            &fixture_result,
            serde_json::json!({
                "_type": "https://in-toto.io/Statement/v1",
                "predicateType": "https://in-toto.io/attestation/test-result/v0.1",
                "subject": subject,
                "predicate": {"result": "FAILED", "failedTests": []}
            })
            .to_string(),
        )
        .expect("mismatched export fixture");

        let fake_quoin = root.path().join("quoin");
        let quoin_script = match mode {
            "missing" => "#!/bin/sh\nexit 0\n".to_owned(),
            "mismatched-subject" | "mismatched-revision" => {
                "#!/bin/sh\ncp -- \"$FIXTURE_TEST_RESULT\" \"$TEST_RESULT_OUTPUT\"\n".to_owned()
            }
            "refused-provenance" => "#!/bin/sh\nexit 99\n".to_owned(),
            _ => unreachable!("mode is listed above"),
        };
        fs::write(&fake_quoin, quoin_script).expect("fake Quoin exporter");
        let mut permissions = fs::metadata(&fake_quoin)
            .expect("fake Quoin metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&fake_quoin, permissions).expect("make fake Quoin executable");

        let verified = mode != "refused-provenance";
        let output = Command::new("bash")
            .args(["-euo", "pipefail", "-c", script])
            .current_dir(&workspace)
            .env("RUNNER_TEMP", &runner_temp)
            .env("GITHUB_WORKSPACE", &workspace)
            .env("GITHUB_REPOSITORY", "fictional/product")
            .env(
                "EA_PROVENANCE_FIXTURE_STATUS",
                if verified { "verified" } else { "refused" },
            )
            .env("EA_TOOLING_TAG", "v0.11.1")
            .env("INPUT_TAG", "v1.2.3")
            .env("BASE_BRANCH", "main")
            .env("QUOIN_CLI", &fake_quoin)
            .env("FIXTURE_TEST_RESULT", &fixture_result)
            .env("RELEASE_ARTIFACTS_DIR", &artifacts)
            .env("EVIDENCE_DIR", "release-evidence")
            .env("TEST_RESULT_OUTPUT", runner_temp.join("test-result.json"))
            .output()
            .expect("run the production workflow step");
        assert_eq!(output.status.code(), Some(1), "{mode}");
        let rendered = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let expected_error = if verified {
            "test_result_export_invalid"
        } else {
            "execution_provenance_invalid"
        };
        assert!(rendered.contains(expected_error), "{mode}: {rendered}");
        for name in [
            "quoin-export-subject.json",
            "verified-execution-provenance.dsse.json",
        ] {
            assert_eq!(runner_temp.join(name).exists(), verified, "{mode}: {name}");
        }
        assert!(
            !workspace
                .join("attestation-inputs/test-result.json")
                .exists(),
            "{mode}: invalid exports are not handed to the signing job"
        );
    }
}

fn assert_workflow_inputs_and_permissions(workflow: &Value) {
    let inputs = &workflow["on"]["workflow_call"]["inputs"];
    assert_eq!(
        inputs,
        &serde_json::json!({
            "tag": {"required": true, "type": "string"},
            "ea_tooling_tag": {
                "description": "The Engineering Assurance release tag; call this workflow at the same tag.",
                "required": true,
                "type": "string"
            },
            "quoin_tooling_tag": {"required": true, "type": "string"},
            "record_path": {"required": true, "type": "string"},
            "allowed_signers_path": {"required": true, "type": "string"},
            "artifact_name": {"required": false, "type": "string", "default": "release-artifacts"},
            "evidence_artifact": {"required": false, "type": "string", "default": "release-evidence"},
            "assurance_package_artifact": {
                "description": "Optional immutable package handoff artifact from the release producer.",
                "required": false,
                "type": "string",
                "default": ""
            },
            "assurance_package_policy_path": {
                "description": "Protected-base path containing the expected engineering-assurance.assurance-package-verify-request/v2 document.",
                "required": false,
                "type": "string",
                "default": ""
            }
        })
    );
    assert_eq!(
        workflow["on"]["workflow_call"]["outputs"]["assurance_package_artifact"]["value"],
        "${{ jobs.package.outputs.assurance_package_artifact }}"
    );

    let verify = &workflow["jobs"]["verify"];
    assert_eq!(
        verify["permissions"],
        serde_json::json!({"contents": "read"})
    );
    assert_eq!(
        verify["outputs"]["attestation_inputs_artifact"],
        "${{ steps.attestation-artifact-name.outputs.name }}"
    );
}

fn assert_verify_job(workflow: &Value) {
    let verify = &workflow["jobs"]["verify"];
    let verify_steps = verify["steps"].as_array().expect("verify steps");
    assert!(verify_steps.iter().any(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|reference| reference.starts_with("actions/download-artifact@"))
            && step["with"]["name"] == "${{ inputs.artifact_name }}"
    }));
    assert!(verify_steps.iter().any(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|reference| reference.starts_with("actions/download-artifact@"))
            && step["with"]["name"] == "${{ inputs.evidence_artifact }}"
    }));
    assert!(verify_steps.iter().any(|step| {
        step["id"] == "attestation-artifact-name"
            && step["run"]
                .as_str()
                .is_some_and(|run| run.contains("openssl rand -hex 32"))
    }));
    let tooling_download = verify_steps
        .iter()
        .find(|step| step["name"] == "Download trusted Engineering Assurance tooling")
        .expect("trusted EA release tooling is downloaded");
    assert_eq!(
        tooling_download["env"]["EA_TOOLING_TAG"],
        "${{ inputs.ea_tooling_tag }}"
    );
    let tooling_script = tooling_download["run"]
        .as_str()
        .expect("tool download script");
    assert!(tooling_script.contains("gh release download \"$EA_TOOLING_TAG\""));
    assert!(tooling_script.contains("--repo agent-ix/engineering-assurance"));
    let tag_check = verify_steps
        .iter()
        .position(|step| step["name"] == "Check the triggering release tag")
        .expect("trigger tag check exists");
    let release_check = verify_steps
        .iter()
        .position(|step| step["name"] == "Verify the signed release tag against protected policy")
        .expect("release-verify check exists");
    let openssh_install = verify_steps
        .iter()
        .position(|step| step["name"] == "Install verified OpenSSH 10.6p2")
        .expect("verified OpenSSH is installed before release verification");
    let release_check_run = verify_steps[release_check]["run"]
        .as_str()
        .expect("release verification script");
    assert!(release_check_run.contains("if [[ \"$status\" != \"released\" ]]"));
    assert!(release_check_run.contains("release_verify_status=$status"));
    assert!(release_check_run.contains("allowed_signers=\"$base_commit:$ALLOWED_SIGNERS_PATH\""));
    let role_source_check = verify_steps
        .iter()
        .position(|step| step["name"] == "Verify exact merged-commit approval roles")
        .expect("protected role-verification step exists");
    assert!(
        tag_check < openssh_install
            && openssh_install < release_check
            && release_check < role_source_check
    );
    let missing_store = verify_steps
        .iter()
        .position(|step| step["name"] == "Refuse an empty retained release evidence artifact")
        .expect("empty or absent evidence refuses");
    let quoin_install = verify_steps
        .iter()
        .position(|step| step["name"] == "Install the exact published Quoin exporter")
        .expect("Quoin installer exists");
    assert!(missing_store < quoin_install && quoin_install < role_source_check);
    assert!(verify_steps.iter().any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("release_input_tag_mismatch"))
    }));
    assert!(verify_steps.iter().any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("no_retained_evidence_store"))
    }));
    assert!(verify_steps.iter().any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("release_roles_source_unavailable"))
    }));
    for step in verify_steps {
        if let Some(run) = step["run"].as_str() {
            assert!(!run.contains("${{"), "run values use env for expressions");
        }
    }
}

#[trace("FR-067-AC-13")]
#[test]
fn release_verification_uses_authenticated_openssh_10_6p2() {
    let workflow = reusable_workflow();
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let install = verify_steps
        .iter()
        .find(|step| step["name"] == "Install verified OpenSSH 10.6p2")
        .expect("OpenSSH install step");
    let mut script = install["run"].as_str().expect("OpenSSH install script");
    for required in [
        "export GNUPGHOME=\"$openssh_root/gnupg\"",
        "gpg --no-options --batch --import RELEASE_KEY.asc",
        "gpg --no-options --batch --export '7168B983815A5EEF59A4ADFD2A3F414E736060BA!' > \"$openssh_root/pinned-release.gpg\"",
        "test -s \"$openssh_root/pinned-release.gpg\"",
        "gpgv --keyring \"$openssh_root/pinned-release.gpg\" openssh-10.6p2.tar.gz.asc openssh-10.6p2.tar.gz",
        "tar -xzf openssh-10.6p2.tar.gz",
        "OpenSSH_10.6p2",
        "$GITHUB_PATH",
    ] {
        let (_, remainder) = script
            .split_once(required)
            .unwrap_or_else(|| panic!("OpenSSH install script omits or misorders {required}"));
        script = remainder;
    }
}

fn assert_attest_job(workflow: &Value) {
    let attest = &workflow["jobs"]["attest"];
    assert_eq!(
        attest["needs"],
        serde_json::json!(["verify", "package", "windows-sbom"])
    );
    assert_eq!(
        attest["permissions"],
        serde_json::json!({
            "contents": "read",
            "id-token": "write",
            "attestations": "write"
        })
    );
    let attest_steps = attest["steps"].as_array().expect("attest steps");
    assert_eq!(attest_steps.len(), 10);
    for step in attest_steps {
        let Some(reference) = step["uses"].as_str() else {
            continue;
        };
        assert!(
            is_structural_action_reference(reference),
            "attestation action reference has a valid owner/repository/path@ref shape: {reference}"
        );
    }
    assert!(
        attest_steps
            .iter()
            .filter(|step| step["uses"]
                .as_str()
                .is_some_and(|name| name.starts_with("actions/attest@")))
            .all(|step| step["with"]["create-storage-record"] == false)
    );
    assert!(attest_steps.iter().any(|step| {
        step["run"]
            .as_str()
            .is_some_and(|run| run.contains("release-summary --request"))
    }));
    assert_eq!(
        attest_steps[2]["with"]["name"],
        "${{ needs.verify.outputs.attestation_inputs_artifact }}"
    );
}

#[allow(clippy::too_many_lines)]
fn assert_package_job(workflow: &Value) {
    let package = &workflow["jobs"]["package"];
    assert_eq!(package["needs"], "verify");
    assert_eq!(
        package["permissions"],
        serde_json::json!({"contents": "read", "id-token": "write"})
    );
    assert_eq!(
        package["outputs"]["assurance_package_artifact"],
        "${{ steps.seal-package.outputs.name }}"
    );
    let steps = package["steps"].as_array().expect("package steps");
    assert!(steps.iter().all(|step| {
        step["uses"]
            .as_str()
            .is_none_or(|reference| !reference.starts_with("actions/checkout@"))
    }));
    let tooling_download = steps
        .iter()
        .find(|step| {
            step["name"] == "Download trusted Engineering Assurance tooling for package sealing"
        })
        .expect("package tooling download exists");
    let tooling_script = tooling_download["run"].as_str().expect("download script");
    assert!(tooling_script.contains("gh release download"));
    assert!(!tooling_script.contains("if [[") && !tooling_script.contains("jq "));
    let seal = steps
        .iter()
        .find(|step| step["name"] == "Seal and verify release assurance package")
        .expect("package sealer exists");
    let script = seal["run"].as_str().expect("package sealer script");
    assert!(script.contains("assurance-package release-seal"));
    assert!(script.contains("--expected-policy-sha256"));
    assert!(script.contains("--server-url \"$GITHUB_SERVER_URL\""));
    for returned_asset in [
        "release-assurance-package.tar.gz",
        "manifest.json",
        "package-manifest.sigstore.json",
        "verification-receipt.json",
        "release-context.json",
        "release-context.sigstore.json",
        "receipt_sha256",
        "package_id",
        "manifest_sha256",
        "archive_sha256",
    ] {
        assert!(
            include_str!("../src/assurance_package/release.rs").contains(returned_asset),
            "the caller receives {returned_asset}"
        );
    }
    for forbidden_operation in [
        "actions/checkout@",
        "gh release create",
        "gh release upload",
        "gh release edit",
        "git push",
    ] {
        assert!(
            !script.contains(forbidden_operation),
            "the package job does not run {forbidden_operation}"
        );
    }
    assert!(
        !script.contains("${{"),
        "run values use env for expressions"
    );
    assert!(
        seal["if"]
            .as_str()
            .is_some_and(|condition| { condition == "inputs.assurance_package_artifact != ''" })
    );
    let output_upload = steps
        .iter()
        .find(|step| step["name"] == "Upload sealed release assurance package for the caller")
        .expect("package result upload exists");
    assert_eq!(
        output_upload["with"]["name"],
        "${{ steps.seal-package.outputs.name }}"
    );
    assert!(
        output_upload["if"]
            .as_str()
            .is_some_and(|condition| { condition == "inputs.assurance_package_artifact != ''" })
    );
    assert_eq!(output_upload["with"]["if-no-files-found"], "error");
    assert_eq!(package["permissions"]["contents"], "read");

    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let preflight = verify_steps
        .iter()
        .find(|step| step["name"] == "Validate optional assurance package handoff")
        .expect("package handoff preflight exists");
    let preflight_script = preflight["run"].as_str().expect("preflight script");
    assert!(preflight_script.contains("assurance-package release-preflight"));
    assert!(preflight_script.contains("--protected-base"));
    assert!(!preflight_script.contains("if [[") && !preflight_script.contains("jq "));
    assert!(include_str!("../src/assurance_package_host.rs").contains("software_archive"));
    assert_eq!(
        workflow["jobs"]["verify"]["outputs"]["assurance_package_policy_sha256"],
        "${{ steps.package-preflight.outputs.policy_sha256 }}"
    );
    assert!(
        !preflight_script.contains("${{"),
        "run values use env for expressions"
    );
}

#[trace("FR-070-AC-19")]
#[test]
fn package_preflight_cli_preserves_no_input_and_fails_closed_for_missing_or_wrong_policy() {
    use sha2::{Digest, Sha256};
    use std::process::Command;

    let workspace = tempfile::tempdir().expect("temporary workflow workspace");
    let handoff = workspace.path().join("handoff");
    let protected = workspace.path().join("protected");
    let output = workspace.path().join("attestation-inputs");
    let github_output = workspace.path().join("github-output");
    fs::create_dir_all(&protected).expect("protected base");
    let run = |artifact: &str, policy: &str, tooling_tag: &str| {
        Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args([
                "assurance-package",
                "release-preflight",
                "--handoff-dir",
                handoff.to_str().unwrap(),
                "--protected-base",
                protected.to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
                "--artifact-name",
                artifact,
                "--policy-path",
                policy,
                "--tooling-tag",
                tooling_tag,
            ])
            .env("GITHUB_OUTPUT", &github_output)
            .output()
            .expect("preflight CLI starts")
    };
    assert!(
        run("", "", "v1.2.3").status.success(),
        "no-input mode remains supported"
    );
    assert!(!output.exists(), "no-input mode has no protected outputs");
    assert!(
        !run("handoff", "", "v1.2.3").status.success(),
        "missing policy fails closed"
    );
    assert!(
        !run("handoff", "policy.json", "v1.2.3").status.success(),
        "missing handoff fails closed"
    );
    assert!(
        !run("handoff", "../policy.json", "v1.2.3").status.success(),
        "unsafe policy path fails closed"
    );

    let prepare_result = write_preflight_fixture(&handoff, &protected);
    let mut mismatched_digest = prepare_result.clone();
    mismatched_digest["evidenceSetSha256"] = serde_json::json!("c".repeat(64));
    fs::write(
        handoff.join("prepare-result.json"),
        serde_json::to_vec(&mismatched_digest).unwrap(),
    )
    .unwrap();
    assert!(
        !run("handoff", "policy.json", "v1.2.3").status.success(),
        "inconsistent prepare result digest fails closed"
    );
    assert!(
        !output.join("assurance-package-verify-policy.json").exists(),
        "inconsistent prepare result is not forwarded"
    );
    fs::write(
        handoff.join("prepare-result.json"),
        serde_json::to_vec(&prepare_result).unwrap(),
    )
    .unwrap();
    assert!(
        !run("handoff", "policy.json", "v1.2.4").status.success(),
        "wrong protected signer tag fails closed"
    );
    assert!(
        !output.join("assurance-package-verify-policy.json").exists(),
        "rejected policy is not forwarded"
    );
    assert!(run("handoff", "policy.json", "v1.2.3").status.success());
    assert_eq!(
        fs::read(output.join("assurance-package-verify-policy.json")).unwrap(),
        fs::read(protected.join("policy.json")).unwrap()
    );
    assert_eq!(
        fs::read(output.join("assurance-package-trusted-root.json")).unwrap(),
        b"{}"
    );
    let digest_output = fs::read_to_string(github_output).unwrap();
    let expected_policy_sha256 = format!(
        "{:x}",
        Sha256::digest(fs::read(protected.join("policy.json")).unwrap())
    );
    assert_eq!(
        digest_output.trim(),
        format!("policy_sha256={expected_policy_sha256}")
    );
}

fn write_preflight_fixture(handoff: &Path, protected: &Path) -> Value {
    fs::create_dir_all(handoff.join("package")).expect("package directory");
    fs::write(handoff.join("package/archive.tar.gz"), b"archive").expect("archive fixture");
    fs::write(protected.join("trust-root.json"), b"{}").expect("protected trust root");
    let policy = serde_json::json!({
        "protocol": "engineering-assurance.assurance-package-verify-request/v2",
        "version": 2,
        "operation": "verify",
        "package_root": "/protected/package",
        "verify": {
            "expected_package_id": "",
            "expected_manifest_sha256": "",
            "expected_evidence_set_sha256": "",
            "evidence_set_path": "evidence-set.json",
            "trusted_root_path": "trust-root.json",
            "signer": {
                "repository": "agent-ix/engineering-assurance",
                "workflow_path": ".github/workflows/release-attestation.yml",
                "references": ["refs/tags/v1.2.3"],
                "issuer": "https://token.actions.githubusercontent.com",
                "transparency": "timestamp_only"
            },
            "expected_subjects": [{
                "subjectId": "release", "name": "release", "version": "1",
                "sourceRevision": null, "artifactName": "archive.tar.gz", "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            }],
            "signed_statements": [{
                "id": "build", "payloadPath": "evidence/build.json", "bundlePath": "evidence/build.sigstore.json",
                "predicateType": "https://slsa.dev/provenance/v1",
                "subject": {"fixed": {"kind": "commit", "value": "deadbeef"}},
                "signer": {
                    "repository": "example/repo", "workflow_path": ".github/workflows/build.yml",
                    "references": ["refs/tags/v1.2.3"], "issuer": "https://token.actions.githubusercontent.com",
                    "transparency": "timestamp_only"
                }
            }],
            "required_statement_ids": ["build"]
        }
    });
    fs::write(
        protected.join("policy.json"),
        serde_json::to_vec(&policy).unwrap(),
    )
    .unwrap();
    let manifest = serde_json::json!({
        "protocol": "engineering-assurance.package-manifest/v1", "version": 1,
        "packageId": "pkg-1", "evidenceSetDigest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "members": [{"path": "archive.tar.gz", "kind": "software_archive", "byteLength": 7,
            "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}],
        "manifestPath": "manifest.json", "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
        "attempt": {"protocol": "engineering-assurance.verification-attempt/v1", "version": 1,
            "attemptId": "attempt-1", "packageId": "pkg-1", "kind": "initial", "predecessor": null,
            "reason": null, "actor": "producer", "occurredAt": "2026-12-06T00:00:00Z", "predecessorReceipt": null}
    });
    let prepare_result = serde_json::json!({
        "protocol": "engineering-assurance.assurance-package-result/v1", "packageId": "pkg-1",
        "evidenceSetSha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "manifest": manifest
    });
    fs::write(
        handoff.join("prepare-result.json"),
        serde_json::to_vec(&prepare_result).unwrap(),
    )
    .unwrap();
    prepare_result
}

#[trace("FR-070-AC-19")]
#[test]
fn package_signing_workflow_invokes_rust_and_uploads_only_the_returned_assets() {
    let workflow = reusable_workflow();
    let package = &workflow["jobs"]["package"];
    let steps = package["steps"].as_array().expect("package steps");
    let seal = steps
        .iter()
        .find(|step| step["name"] == "Seal and verify release assurance package")
        .expect("package sealer exists");
    let script = seal["run"].as_str().expect("package invocation");
    assert!(script.contains("assurance-package release-seal"));
    assert!(script.contains("--expected-policy-sha256"));
    assert!(
        !script.contains("jq ") && !script.contains("tar -"),
        "workflow shell contains invocation only"
    );
    let upload = steps
        .iter()
        .find(|step| step["name"] == "Upload sealed release assurance package for the caller")
        .expect("artifact upload step");
    assert_eq!(
        upload["with"]["path"],
        "${{ runner.temp }}/sealed-assurance-package-output/"
    );
    for asset in [
        "release-assurance-package.tar.gz",
        "manifest.json",
        "package-manifest.sigstore.json",
        "verification-receipt.json",
        "release-context.json",
        "release-context.sigstore.json",
    ] {
        assert!(
            include_str!("../src/assurance_package/release.rs").contains(asset),
            "Rust assembles {asset}"
        );
    }
}

#[trace("FR-070-AC-13")]
#[test]
fn reusable_workflow_installs_exact_quoin_version_from_explicit_npmjs_registry() {
    let workflow = reusable_workflow();
    let verify_steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let install = verify_steps
        .iter()
        .find(|step| step["name"] == "Install the exact published Quoin exporter")
        .expect("Quoin installer exists");
    assert_eq!(
        install["env"]["NPMJS_REGISTRY"],
        "https://registry.npmjs.org"
    );
    assert_eq!(install["env"]["NPM_CONFIG_USERCONFIG"], "/dev/null");
    assert_eq!(
        install["env"]["QUOIN_TOOLING_TAG"],
        "${{ inputs.quoin_tooling_tag }}"
    );
    assert_eq!(
        install["working-directory"],
        "${{ runner.temp }}/quoin-tooling"
    );
    let run = install["run"].as_str().expect("Quoin install script");
    assert!(run.contains("npm install --ignore-scripts --registry=\"$NPMJS_REGISTRY\" \"@agent-ix/quoin@$QUOIN_TOOLING_TAG\""));
    assert!(!run.contains("${{"), "input is passed through env");
    assert!(!run.contains("latest"), "the published version is exact");
    assert!(!run.contains("caller"), "the caller binary is not used");
}

#[cfg(unix)]
fn write_executable(path: &Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;

    let staged = path.with_extension("staged");
    fs::write(&staged, script).expect("stand-in script");
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).expect("executable");
    fs::rename(&staged, path).expect("install stand-in");
}

fn step_script(workflow: &Value, job: &str, name: &str) -> String {
    workflow["jobs"][job]["steps"]
        .as_array()
        .expect("job steps")
        .iter()
        .find(|step| step["name"] == name)
        .unwrap_or_else(|| panic!("step {name} exists"))["run"]
        .as_str()
        .expect("step script")
        .to_owned()
}

const ATTEMPT_STEP: &str = "Require a verification from this run attempt";

#[trace("FR-067-AC-18", "FR-067-AC-19")]
#[test]
fn signing_jobs_refuse_a_verification_from_another_run_attempt_or_too_long_ago() {
    let workflow = reusable_workflow();
    let jobs = &workflow["jobs"];
    assert_eq!(
        jobs["verify"]["outputs"]["run_attempt"],
        "${{ steps.release-verify.outputs.run_attempt }}"
    );
    assert_eq!(
        jobs["verify"]["outputs"]["signer_current_until"],
        "${{ steps.release-verify.outputs.signer_current_until }}"
    );
    let in_seconds =
        |seconds: i64| (time::OffsetDateTime::now_utc().unix_timestamp() + seconds).to_string();
    for job in ["attest", "package"] {
        let first = &jobs[job]["steps"][0];
        assert_eq!(first["name"], ATTEMPT_STEP, "{job}");
        assert!(first.get("if").is_none(), "{job}");
        assert_eq!(
            first["env"],
            serde_json::json!({
                "VERIFIED_ATTEMPT": "${{ needs.verify.outputs.run_attempt }}",
                "SIGNER_CURRENT_UNTIL": "${{ needs.verify.outputs.signer_current_until }}",
            }),
            "{job}"
        );
        for (verified, attempt, until, accepted) in [
            ("1", "1", in_seconds(600), true),
            ("2", "2", in_seconds(600), true),
            ("1", "2", in_seconds(600), false),
            ("", "1", in_seconds(600), false),
            ("1", "1", in_seconds(-1), false),
            ("1", "1", String::new(), false),
            ("1", "1", "null".to_owned(), false),
        ] {
            let output = Command::new("bash")
                .args([
                    "-euo",
                    "pipefail",
                    "-c",
                    first["run"].as_str().expect("script"),
                ])
                .env("VERIFIED_ATTEMPT", verified)
                .env("SIGNER_CURRENT_UNTIL", &until)
                .env("GITHUB_RUN_ATTEMPT", attempt)
                .output()
                .expect("bash starts");
            let rendered = String::from_utf8_lossy(&output.stdout);
            let context = format!("{job}, {verified:?} in {attempt} until {until:?}: {rendered}");
            assert_eq!(output.status.success(), accepted, "{context}");
            assert_eq!(rendered.contains("Re-run all jobs"), !accepted, "{context}");
        }
    }
}

#[trace("FR-111-AC-3")]
#[test]
fn windows_sbom_flow_is_bounded_and_is_the_single_cyclonedx_statement_input() {
    let workflow = reusable_workflow();
    let windows_job = &workflow["jobs"]["windows-sbom"];
    assert_eq!(windows_job["runs-on"], "windows-2025");
    let steps = windows_job["steps"].as_array().expect("Windows job steps");
    let source_build = steps
        .iter()
        .find(|step| step["name"] == "Build the pinned Windows release-tool verifier")
        .expect("pinned EA source build");
    assert!(source_build["run"].as_str().unwrap().contains(
        "cargo build --locked --release --features full --bin engineering-assurance -j 4"
    ));
    let resolve = steps
        .iter()
        .find(|step| step["name"] == "Resolve and install pinned Windows Syft")
        .expect("pinned Syft installer");
    let script = resolve["run"].as_str().expect("Windows PowerShell script");
    assert!(script.contains("blob-signature-verify"));
    assert!(script.contains("--checksums $checksums"));
    assert!(script.contains("WaitForExit(120000)"));
    assert!(script.contains("$process.Kill($true)"));
    assert!(script.contains("$sbom.bomFormat -ne \"CycloneDX\""));
    assert!(script.contains("Copy-Item $sbomPath"));
    assert!(!script.contains("producer-execute"));
    let attest = workflow["jobs"]["attest"]["steps"]
        .as_array()
        .expect("attest steps");
    let sbom = attest
        .iter()
        .find(|step| step["name"] == "Attest CycloneDX SBOM")
        .expect("single SBOM statement");
    assert_eq!(
        sbom["with"]["sbom-path"],
        "attestation-inputs/sbom.cdx.json"
    );
    assert_eq!(
        attest
            .iter()
            .filter(|step| step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("Attest") && name.contains("SBOM")))
            .count(),
        1
    );
    assert!(
        attest
            .iter()
            .any(|step| step["name"] == "Attest release verification summary")
    );
}

#[cfg(unix)]
#[trace("FR-066-AC-1", "FR-068-AC-2")]
#[test]
fn summary_step_signs_from_the_three_bundles_and_publishes_the_signed_summary() {
    let workflow = reusable_workflow();
    let attest = workflow["jobs"]["attest"]["steps"]
        .as_array()
        .expect("attest steps");
    let summary = attest
        .iter()
        .find(|step| step["name"] == "Attest release verification summary")
        .expect("summary step");
    for (variable, expression) in [
        ("RELEASE_COMMIT", "needs.verify.outputs.release_commit"),
        ("RELEASE_STATUS", "needs.verify.outputs.release_status"),
        ("ROLE_STATUS", "needs.verify.outputs.role_status"),
        ("PROVENANCE_BUNDLE", "steps.provenance.outputs.bundle-path"),
        ("SBOM_BUNDLE", "steps.sbom.outputs.bundle-path"),
        (
            "TEST_RESULT_BUNDLE",
            "steps.test-result.outputs.bundle-path",
        ),
    ] {
        assert_eq!(summary["env"][variable], format!("${{{{ {expression} }}}}"));
    }

    let root = tempfile::tempdir().expect("workflow fixture root");
    let runner_temp = root.path().join("runner-temp");
    let bin = root.path().join("bin");
    fs::create_dir_all(runner_temp.join("ea-tooling")).expect("tooling");
    fs::create_dir_all(&bin).expect("fake commands");
    let request = root.path().join("request.json");
    let uploaded = root.path().join("uploaded.json");
    write_executable(
        &runner_temp.join("ea-tooling/engineering-assurance"),
        &format!(
            "#!/bin/bash\nset -euo pipefail\n[ \"$1\" = release-summary ]\nprintf '%s' \"$3\" > '{}'\nprintf '%s' '{{\"signed\":true}}' > \"$(jq -r .output_bundle <<<\"$3\")\"\nprintf '%s\\n' '{{\"status\":\"signed\"}}'\n",
            request.display()
        ),
    );
    write_executable(
        &bin.join("gh"),
        &format!(
            "#!/bin/sh\n[ \"$1 $2\" = 'release download' ] && exit 0\n[ \"$4\" = repos/fictional/product/attestations ] || exit 2\ncat > '{}'\n",
            uploaded.display()
        ),
    );
    // Only these commands exist, so a step that runs anything else fails.
    link_commands(&bin, &["bash", "cat", "chmod", "jq", "mkdir"]);
    let download = step_script(
        &workflow,
        "attest",
        "Download trusted Engineering Assurance tooling",
    );

    let script = format!(
        "{download}\n{}",
        summary["run"].as_str().expect("summary script")
    );
    let output = Command::new("/bin/bash")
        .args(["-euo", "pipefail", "-c", &script])
        .env_clear()
        .env("PATH", &bin)
        .env("RUNNER_TEMP", &runner_temp)
        .env("GITHUB_REPOSITORY", "fictional/product")
        .env("EA_TOOLING_TAG", "v1.0.0")
        .env("INPUT_TAG", "v1.2.3")
        .env("BASE_BRANCH", "main")
        .env("PRIVATE_REPOSITORY", "false")
        .env("RELEASE_COMMIT", "a".repeat(40))
        .env("RELEASE_STATUS", "released")
        .env("ROLE_STATUS", "satisfied")
        .env("PROVENANCE_BUNDLE", "provenance.bundle")
        .env("SBOM_BUNDLE", "sbom.bundle")
        .env("TEST_RESULT_BUNDLE", "test-result.bundle")
        .output()
        .expect("run the production summary step");

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let request: Value =
        serde_json::from_slice(&fs::read(request).expect("request")).expect("request JSON");
    assert_eq!(request["transparency"], "public_log");
    assert_eq!(request["release_status"], "released");
    assert_eq!(request["role_status"], "satisfied");
    assert_eq!(request["signer_ref"], "refs/tags/v1.0.0");
    assert_eq!(request["test_result_bundle"], "test-result.bundle");
    let uploaded: Value =
        serde_json::from_slice(&fs::read(uploaded).expect("upload")).expect("upload JSON");
    assert_eq!(uploaded, serde_json::json!({"bundle": {"signed": true}}));
}

/// Make exactly the named host commands reachable through `bin`.
fn link_commands(bin: &Path, names: &[&str]) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    for name in names {
        let found = std::env::split_paths(&path)
            .map(|directory| directory.join(name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| panic!("{name} is on PATH"));
        std::os::unix::fs::symlink(found, bin.join(name)).expect("link command");
    }
}

#[cfg(unix)]
#[trace("FR-070-AC-17")]
#[test]
fn syft_is_extracted_only_from_a_tarball_its_signed_checksums_name() {
    let workflow = reusable_workflow();
    let script = step_script(&workflow, "verify", "Install Syft");
    let run = |signature: &str, listed_content: &str| {
        let root = tempfile::tempdir().expect("workflow fixture root");
        let runner_temp = root.path().join("runner-temp");
        let bin = root.path().join("bin");
        let published = root.path().join("published");
        fs::create_dir_all(runner_temp.join("ea-tooling")).expect("tooling");
        fs::create_dir_all(&bin).expect("fake commands");
        fs::create_dir_all(&published).expect("published release");
        fs::write(published.join("syft"), "fixture syft").expect("binary");
        let shell = |script: &str| {
            let status = Command::new("bash")
                .args(["-euo", "pipefail", "-c", script])
                .current_dir(&published)
                .status()
                .expect("fixture shell");
            assert!(status.success(), "{script}");
        };
        // The checksum file is written over the listed content, so a different
        // listing stands for a tarball that was replaced after signing.
        shell("tar -czf syft_1.57.1_linux_amd64.tar.gz syft");
        shell(&format!(
            "printf '%s  syft_1.57.1_linux_amd64.tar.gz\\n' \"$({listed_content} | shasum -a 256 | cut -d' ' -f1)\" > syft_1.57.1_checksums.txt"
        ));
        write_executable(
            &bin.join("gh"),
            &format!(
                "#!/bin/sh\ncp '{0}'/syft_1.57.1_linux_amd64.tar.gz '{0}'/syft_1.57.1_checksums.txt \"$RUNNER_TEMP/syft/\"\n",
                published.display()
            ),
        );
        write_executable(
            &runner_temp.join("ea-tooling/engineering-assurance"),
            &format!(
                concat!(
                    "#!/bin/sh\n",
                    "case \"$1\" in\n",
                    "  release-tool-resolve) printf '%s\\n' '{{\"asset_name\":\"syft_1.57.1_linux_amd64.tar.gz\",\"release_tag\":\"v1.57.1\"}}' ;;\n",
                    "  blob-signature-verify) printf '%s\\n' '{{\"status\":\"{}\"}}' ;;\n",
                    "  release-tool-install)\n",
                    "    shift; archive= checksums= destination=\n",
                    "    while [ $# -gt 0 ]; do case \"$1\" in\n",
                    "      --archive) archive=$2; shift 2 ;;\n",
                    "      --checksums) checksums=$2; shift 2 ;;\n",
                    "      --destination) destination=$2; shift 2 ;;\n",
                    "      *) exit 2 ;;\n",
                    "    esac; done\n",
                    "    name=$(basename \"$archive\")\n",
                    "    expected=$(awk -v name=\"$name\" '$2 == name {{ print $1 }}' \"$checksums\")\n",
                    "    actual=$(sha256sum \"$archive\" | cut -d' ' -f1)\n",
                    "    [ -n \"$expected\" ] && [ \"$expected\" = \"$actual\" ] || exit 1\n",
                    "    tar -xzf \"$archive\" -C \"$destination\" syft ;;\n",
                    "  *) exit 2 ;;\n",
                    "esac\n"
                ),
                signature
            ),
        );
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path)))
            .expect("PATH joins");
        let status = Command::new("bash")
            .args(["-euo", "pipefail", "-c", &script])
            .env("PATH", path)
            .env("RUNNER_TEMP", &runner_temp)
            .env(
                "EA_TOOLING",
                runner_temp.join("ea-tooling/engineering-assurance"),
            )
            .status()
            .expect("run the production Syft install step");
        (status.success(), runner_temp.join("syft/syft").exists())
    };

    let tarball = "cat syft_1.57.1_linux_amd64.tar.gz";
    assert_eq!(run("verified", tarball), (true, true));
    assert_eq!(run("verified", "echo other"), (false, false));
    assert_eq!(run("refused", tarball), (false, false));
}

#[trace("FR-070-AC-18")]
#[test]
fn every_verify_step_that_reads_through_gh_works_with_an_empty_store_token() {
    let workflow = reusable_workflow();
    let steps = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps");
    let mut readers = 0;
    for step in steps {
        let Some(token) = step["env"]["GH_TOKEN"].as_str() else {
            continue;
        };
        readers += 1;
        if token.contains("private_store_read_token") {
            assert_eq!(
                token, "${{ secrets.private_store_read_token || github.token }}",
                "{}",
                step["name"]
            );
        }
    }
    assert!(readers >= 3, "the gh-using verify steps are found");
    for name in [
        "Validate the retained evidence store with the Quoin exporter",
        "Verify exact merged-commit approval roles",
    ] {
        let step = steps
            .iter()
            .find(|step| step["name"] == name)
            .expect("step exists");
        assert_eq!(
            step["env"]["GH_TOKEN"],
            "${{ secrets.private_store_read_token || github.token }}"
        );
    }
}

#[cfg(unix)]
#[trace("FR-067-AC-3", "FR-067-AC-12")]
#[test]
fn release_verify_step_passes_the_committed_source_of_the_protected_base() {
    use std::os::unix::fs::PermissionsExt;

    let workflow = reusable_workflow();
    let script = workflow["jobs"]["verify"]["steps"]
        .as_array()
        .expect("verify steps")
        .iter()
        .find(|step| step["name"] == "Verify the signed release tag against protected policy")
        .and_then(|step| step["run"].as_str())
        .expect("release verification script");

    let root = tempfile::tempdir().expect("temporary workflow root");
    let workspace = root.path().join("workspace");
    let runner_temp = root.path().join("runner-temp");
    let tooling = runner_temp.join("ea-tooling");
    fs::create_dir_all(&tooling).expect("tooling directory");
    let base = workspace.join("protected-base");
    let source = workspace.join("source");
    for repository in [&base, &source] {
        fs::create_dir_all(repository).expect("repository directory");
        git_in(repository, &["init", "-q", "-b", "main"]);
    }
    fs::write(base.join("allowed_signers"), "protected\n").expect("signers");
    fs::write(base.join("allowed_signers.verifier-policy.json"), "{}\n").expect("policy");
    git_in(&base, &["add", "-A"]);
    git_in(&base, &["commit", "-qm", "protected policy"]);
    let base_commit = git_in(&base, &["rev-parse", "HEAD"]);
    let captured = root.path().join("request.json");
    fs::write(
        tooling.join("engineering-assurance"),
        "#!/bin/bash\nprintf '%s' \"$3\" > \"$REQUEST_CAPTURE\"\nprintf '%s\\n' '{\"status\":\"released\",\"signer_current_until\":\"2030-01-02T03:04:05Z\"}'\n",
    )
    .expect("stand-in");
    fs::set_permissions(
        tooling.join("engineering-assurance"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("executable");

    let output = Command::new("bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(&workspace)
        .env("RUNNER_TEMP", &runner_temp)
        .env("GITHUB_WORKSPACE", &workspace)
        .env("GITHUB_OUTPUT", root.path().join("output"))
        .env("GITHUB_RUN_ATTEMPT", "3")
        .env("INPUT_TAG", "v1.2.3")
        .env("RECORD_PATH", "records/release.md")
        .env("ALLOWED_SIGNERS_PATH", "allowed_signers")
        .env("REQUEST_CAPTURE", &captured)
        .output()
        .expect("run the production workflow step");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(root.path().join("output")).expect("step outputs"),
        "status=released\nrun_attempt=3\nsigner_current_until=1893553445\n"
    );
    let request: Value =
        serde_json::from_slice(&fs::read(captured).expect("request")).expect("request JSON");
    let allowed = format!("{base_commit}:allowed_signers");
    assert_eq!(request["allowed_signers"], allowed.as_str());
    // The source checkout can now read the files beside the trust source.
    assert_eq!(
        git_in(
            &source,
            &["show", &format!("{allowed}.verifier-policy.json")]
        ),
        "{}"
    );
}

#[cfg(unix)]
fn git_in(repository: &std::path::Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repository)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(arguments)
        .output()
        .expect("git");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .trim()
        .to_owned()
}

/// Each step that PowerShell runs, in every workflow, as (workflow, step,
/// script). It is the shell of a Windows runner when the step names none.
fn powershell_steps() -> Vec<(String, String, String)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).expect("workflows") {
        let path = entry.expect("workflow entry").path();
        let file = path.file_name().expect("file name").to_string_lossy();
        let workflow: Value =
            yaml_serde::from_slice(&fs::read(&path).expect("workflow")).expect("workflow YAML");
        for job in workflow["jobs"].as_object().expect("jobs").values() {
            let windows = format!("{} {}", job["runs-on"], job["strategy"]).contains("windows");
            for step in job["steps"].as_array().into_iter().flatten() {
                let powershell = match step["shell"].as_str() {
                    Some(shell) => matches!(shell, "pwsh" | "powershell"),
                    None => windows,
                };
                if let (true, Some(script)) = (powershell, step["run"].as_str()) {
                    found.push((
                        file.clone().into_owned(),
                        step["name"].as_str().expect("step name").to_owned(),
                        script.to_owned(),
                    ));
                }
            }
        }
    }
    found.sort();
    found
}

#[trace("FR-111-AC-13")]
#[test]
fn no_powershell_step_assigns_a_variable_that_powershell_keeps() {
    // `Get-Variable` of PowerShell 7.4.6, read-only and constant.
    const KEPT: [&str; 19] = [
        "enabledexperimentalfeatures",
        "error",
        "executioncontext",
        "false",
        "home",
        "host",
        "iscoreclr",
        "islinux",
        "ismacos",
        "iswindows",
        "pid",
        "psculture",
        "psedition",
        "pshome",
        "psstyle",
        "psuiculture",
        "psversiontable",
        "shellid",
        "true",
    ];
    let steps = powershell_steps();
    assert_eq!(
        steps
            .iter()
            .map(|(file, name, _)| (file.as_str(), name.as_str()))
            .collect::<Vec<_>>(),
        [
            (
                "native-release-check.yml",
                "Build the production controls program"
            ),
            (
                "native-release-check.yml",
                "Build the release binary and test it with an empty PATH"
            ),
            (
                "native-release-check.yml",
                "Check Windows process containment"
            ),
            (
                "native-release-check.yml",
                "Verify the exact macOS-signed fixture and native paths"
            ),
            (
                "release-attestation.yml",
                "Build the pinned Windows release-tool verifier"
            ),
            (
                "release-attestation.yml",
                "Resolve and install pinned Windows Syft"
            ),
        ]
    );
    for (file, name, script) in steps {
        for line in script.to_lowercase().lines() {
            for (at, _) in line.match_indices('$') {
                let rest = &line[at + 1..];
                let end = rest
                    .find(|character: char| !(character.is_alphanumeric() || character == '_'))
                    .unwrap_or(rest.len());
                let (variable, after) = rest.split_at(end);
                let after = after.trim_start();
                let assigned = ["=", "+=", "-=", "*=", "/=", "%=", "??=", "++", "--", "in "]
                    .iter()
                    .any(|operator| after.starts_with(operator));
                assert!(
                    !(assigned && KEPT.contains(&variable)),
                    "{file}: {name}: ${variable} is assigned: {line}"
                );
            }
        }
    }
}

/// Runs the Windows step as written. `EA_TEST_PWSH` names a PowerShell 7; on
/// Linux it shows that the script ends, not that Windows runs it.
#[cfg(all(unix, feature = "real-tool-tests"))]
#[trace("FR-111-AC-13")]
#[test]
fn powershell_runs_the_windows_sbom_step_to_its_end() {
    let pwsh = std::path::PathBuf::from(
        std::env::var_os("EA_TEST_PWSH").expect("EA_TEST_PWSH must be set"),
    );
    assert!(pwsh.is_absolute(), "EA_TEST_PWSH must be an absolute path");
    let root = tempfile::tempdir().expect("workflow fixture root");
    let (bin, temp, workspace) = (
        root.path().join("bin"),
        root.path().join("runner-temp"),
        root.path().join("workspace"),
    );
    let tooling = workspace.join("ea-tooling-source/target/release");
    for folder in [
        &bin,
        &temp,
        &tooling,
        &workspace.join("release-artifacts"),
        &root.path().join("home"),
    ] {
        fs::create_dir_all(folder).expect("fixture folder");
    }
    fs::write(workspace.join("release-artifacts/app.zip"), "artifact").expect("artifact");
    write_executable(&bin.join("gh"), "#!/bin/sh\nexit 0\n");
    let syft = bin.join("syft-stand-in");
    write_executable(
        &syft,
        "#!/bin/sh\n[ -f scan/release-artifacts/app.zip ] || exit 3\nprintf '%s' '{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.6\"}' > out/sbom.cdx.json\n",
    );
    let installed = temp.join("syft");
    write_executable(
        &tooling.join("engineering-assurance.exe"),
        &format!(
            "#!/bin/sh\ncase \"$1\" in\nrelease-tool-resolve) echo '{{\"asset_name\":\"syft_1.57.1_windows_amd64.zip\",\"release_tag\":\"v1.57.1\",\"source_repository\":\"anchore/syft\"}}' ;;\nblob-signature-verify) echo '{{\"status\":\"verified\"}}' ;;\nrelease-tool-install) mkdir -p '{0}' && cp '{1}' '{0}/syft.exe' ;;\n*) exit 2 ;;\nesac\n",
            installed.display(),
            syft.display()
        ),
    );
    // GitHub puts this line before a script with `shell: pwsh`.
    let script = root.path().join("step.ps1");
    fs::write(
        &script,
        format!(
            "$ErrorActionPreference = 'stop'\n{}",
            step_script(
                &reusable_workflow(),
                "windows-sbom",
                "Resolve and install pinned Windows Syft"
            )
        ),
    )
    .expect("script");
    let output = Command::new(pwsh)
        .args(["-NoProfile", "-Command"])
        .arg(format!(". '{}'", script.display()))
        .current_dir(&workspace)
        .env("HOME", root.path().join("home"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").expect("PATH")),
        )
        .env("RUNNER_TEMP", &temp)
        .env("DOTNET_SYSTEM_GLOBALIZATION_INVARIANT", "1")
        .env("POWERSHELL_TELEMETRY_OPTOUT", "1")
        .output()
        .expect("PowerShell starts");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(workspace.join("sbom.cdx.json")).expect("the SBOM"),
        "{\"bomFormat\":\"CycloneDX\",\"specVersion\":\"1.6\"}"
    );
}

#[cfg(unix)]
const CHECK_STEP: &str = "Compare the downloaded files with the verified release";

#[cfg(unix)]
struct SigningJob {
    root: tempfile::TempDir,
    scanned_subjects_sha256: String,
    built_sbom_sha256: String,
}

#[cfg(unix)]
const BUILT_SBOM: &str = r#"{"bomFormat":"CycloneDX","specVersion":"1.6","serialNumber":"urn:uuid:built","metadata":{"timestamp":"2030-01-02T00:00:00Z"},"components":[{"type":"library","name":"alpha","version":"1.0.0","purl":"pkg:cargo/alpha@1.0.0","bom-ref":"built-a"},{"type":"library","name":"beta","version":"2.0.0","purl":"pkg:cargo/beta@2.0.0"},{"type":"file","name":"/release-artifacts/app.bin"}]}"#;

#[cfg(unix)]
const RECORD_SBOM: &str = r#"{
  "bomFormat": "CycloneDX", "specVersion": "1.6", "serialNumber": "urn:uuid:approved",
  "metadata": {"timestamp": "2030-01-01T00:00:00Z"},
  "components": [
    {"type": "library", "name": "beta", "version": "2.0.0", "purl": "pkg:cargo/beta@2.0.0"},
    {"type": "library", "name": "alpha", "version": "1.0.0", "purl": "pkg:cargo/alpha@1.0.0"}
  ]
}
"#;

/// Run a workflow step with only the named host commands reachable.
#[cfg(unix)]
fn run_step(script: &str, directory: &Path, environment: &[(&str, &str)]) -> std::process::Output {
    let bin = tempfile::tempdir().expect("command directory");
    link_commands(bin.path(), &["bash", "jq", "mkdir", "sha256sum"]);
    Command::new("/bin/bash")
        .args(["-euo", "pipefail", "-c", script])
        .current_dir(directory)
        .env_clear()
        .env("PATH", bin.path())
        .envs(environment.iter().copied())
        .output()
        .expect("run the production workflow step")
}

#[cfg(unix)]
fn step_output(path: &Path) -> String {
    fs::read_to_string(path)
        .expect("step outputs")
        .trim()
        .strip_prefix("sha256=")
        .expect("a digest output")
        .to_owned()
}

/// The downloads of the signing job, with the two digests as the steps of the
/// `windows-sbom` job state them.
#[cfg(unix)]
fn signing_job() -> SigningJob {
    let workflow = reusable_workflow();
    let root = tempfile::tempdir().expect("workflow fixture root");
    let at = |path: &str| root.path().join(path);
    for folder in [
        "release-artifacts/nested",
        "attestation-inputs",
        "built-sbom",
        "ea-tooling",
        "ea-tooling-source/target/release",
    ] {
        fs::create_dir_all(at(folder)).expect("fixture folder");
    }
    for tooling in [
        "ea-tooling/engineering-assurance",
        "ea-tooling-source/target/release/engineering-assurance",
    ] {
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_engineering-assurance"), at(tooling))
            .expect("tooling");
    }
    fs::write(at("release-artifacts/app.bin"), "app").expect("artifact");
    fs::write(at("release-artifacts/nested/lib.bin"), "lib").expect("artifact");
    fs::write(at("sbom.cdx.json"), BUILT_SBOM).expect("built SBOM");
    fs::write(at("built-sbom/sbom.cdx.json"), BUILT_SBOM).expect("built SBOM download");
    let state = |step: &str| {
        let output = at("step-output");
        let _ = fs::remove_file(&output);
        let ran = run_step(
            &step_script(&workflow, "windows-sbom", step),
            root.path(),
            &[("GITHUB_OUTPUT", output.to_str().expect("path"))],
        );
        assert!(ran.status.success(), "{ran:?}");
        step_output(&output)
    };
    let scanned_subjects_sha256 = state("State which files are scanned");
    let built_sbom_sha256 = state("State the digest of the Windows-generated SBOM");
    // The `verify` job writes its subject list with the same command.
    fs::copy(
        at("scanned-subjects.json"),
        at("attestation-inputs/release-artifact-subjects.json"),
    )
    .expect("verified subjects");
    SigningJob {
        root,
        scanned_subjects_sha256,
        built_sbom_sha256,
    }
}

#[cfg(unix)]
impl SigningJob {
    fn path(&self, path: &str) -> std::path::PathBuf {
        self.root.path().join(path)
    }

    fn check(&self) -> (bool, String) {
        let output = run_step(
            &step_script(&reusable_workflow(), "attest", CHECK_STEP),
            self.root.path(),
            &[
                ("RUNNER_TEMP", self.root.path().to_str().expect("path")),
                ("SCANNED_SUBJECTS_SHA256", &self.scanned_subjects_sha256),
                ("BUILT_SBOM_SHA256", &self.built_sbom_sha256),
            ],
        );
        (
            output.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        )
    }

    fn signed_sbom(&self) -> Option<Vec<u8>> {
        fs::read(self.path("attestation-inputs/sbom.cdx.json")).ok()
    }

    fn refuses(&self, code: &str, named: &str) {
        let (accepted, said) = self.check();
        assert!(!accepted, "{said}");
        assert!(said.contains(&format!("::error::{code}: ")), "{said}");
        assert!(said.contains(named), "{said}");
        assert_eq!(self.signed_sbom(), None, "nothing is left to sign");
    }
}

#[cfg(unix)]
#[trace("FR-066-AC-10")]
#[test]
fn the_signing_job_compares_the_files_with_the_verified_subjects() {
    let workflow = reusable_workflow();
    let attest = workflow["jobs"]["attest"]["steps"]
        .as_array()
        .expect("attest steps");
    let position = |name: &str| {
        attest
            .iter()
            .position(|step| step["name"] == name)
            .unwrap_or_else(|| panic!("step {name} exists"))
    };
    assert!(position(CHECK_STEP) < position("Attest SLSA provenance"));
    assert!(attest[position(CHECK_STEP)].get("if").is_none());
    assert_eq!(
        attest[position(CHECK_STEP)]["env"],
        serde_json::json!({
            "SCANNED_SUBJECTS_SHA256":
                "${{ needs.windows-sbom.outputs.scanned_subjects_sha256 }}",
            "BUILT_SBOM_SHA256": "${{ needs.windows-sbom.outputs.sbom_sha256 }}",
        })
    );
    assert_eq!(
        workflow["jobs"]["windows-sbom"]["outputs"],
        serde_json::json!({
            "scanned_subjects_sha256": "${{ steps.scanned.outputs.sha256 }}",
            "sbom_sha256": "${{ steps.built.outputs.sha256 }}",
        })
    );
    // A download into the verified inputs could replace one of them.
    assert_eq!(
        attest[position("Download Windows-generated SBOM")]["with"]["path"],
        "built-sbom"
    );

    let unchanged = signing_job();
    let (accepted, said) = unchanged.check();
    assert!(accepted, "{said}");

    let replaced = signing_job();
    fs::write(replaced.path("release-artifacts/nested/lib.bin"), "other").expect("replace");
    replaced.refuses("release_artifacts_changed", "nested/lib.bin");

    let added = signing_job();
    fs::write(added.path("release-artifacts/extra.bin"), "extra").expect("add");
    added.refuses("release_artifacts_changed", "extra.bin");

    let removed = signing_job();
    fs::remove_file(removed.path("release-artifacts/app.bin")).expect("remove");
    removed.refuses("release_artifacts_changed", "app.bin");

    let other_sbom = signing_job();
    fs::write(other_sbom.path("built-sbom/sbom.cdx.json"), RECORD_SBOM).expect("replace SBOM");
    other_sbom.refuses("release_built_sbom_changed", "built SBOM");

    let mut other_scan = signing_job();
    other_scan.scanned_subjects_sha256 = "0".repeat(64);
    other_scan.refuses("release_built_sbom_changed", "verified files");
}

#[cfg(unix)]
#[trace("FR-066-AC-11", "FR-066-AC-3")]
#[test]
fn the_signing_job_signs_the_records_sbom_only_when_it_lists_what_was_built() {
    let record_path = "attestation-inputs/record-sbom.cdx.json";

    let without = signing_job();
    let (accepted, said) = without.check();
    assert!(
        accepted && said.contains("SBOM to sign: workflow"),
        "{said}"
    );
    assert_eq!(without.signed_sbom(), Some(BUILT_SBOM.as_bytes().to_vec()));

    let named = signing_job();
    fs::write(named.path(record_path), RECORD_SBOM).expect("record SBOM");
    let (accepted, said) = named.check();
    assert!(
        accepted && said.contains("SBOM to sign: release_record"),
        "{said}"
    );
    assert_eq!(named.signed_sbom(), Some(RECORD_SBOM.as_bytes().to_vec()));

    for (record, code, detail) in [
        (
            RECORD_SBOM.replace("alpha@1.0.0", "alpha@9.0.0"),
            "release_sbom_mismatch",
            "only in the record [alpha 1.0.0], only in the built files [alpha 1.0.0]",
        ),
        (
            RECORD_SBOM.replace(
                r#""components": ["#,
                r#""components": [{"type": "library", "name": "gamma", "version": "3"},"#,
            ),
            "release_sbom_mismatch",
            "only in the record [gamma 3], only in the built files []",
        ),
        (
            r#"{"bomFormat":"CycloneDX","specVersion":"1.6","serialNumber":"urn:uuid:x"}"#
                .to_owned(),
            "release_sbom_mismatch",
            "only in the built files [alpha 1.0.0, beta 2.0.0]",
        ),
        (
            RECORD_SBOM.replace("serialNumber", "serial"),
            "release_sbom_invalid",
            "SBOM of the release record",
        ),
        (
            "not JSON".to_owned(),
            "release_sbom_invalid",
            "SBOM of the release record",
        ),
    ] {
        let job = signing_job();
        fs::write(job.path(record_path), record).expect("record SBOM");
        job.refuses(code, detail);
    }
}

#[cfg(unix)]
#[trace("FR-066-AC-11")]
#[test]
fn the_verify_job_exports_the_sbom_bytes_of_the_release_commit() {
    use sha2::{Digest, Sha256};

    let workflow = reusable_workflow();
    let script = step_script(
        &workflow,
        "verify",
        "Export the SBOM the release record names",
    );
    let root = tempfile::tempdir().expect("workflow fixture root");
    let source = root.path().join("source");
    fs::create_dir_all(source.join("release")).expect("source");
    fs::create_dir_all(root.path().join("ea-tooling")).expect("tooling");
    std::os::unix::fs::symlink(
        env!("CARGO_BIN_EXE_engineering-assurance"),
        root.path().join("ea-tooling/engineering-assurance"),
    )
    .expect("tooling");
    git_in(&source, &["init", "-q", "-b", "main"]);
    fs::write(source.join("release/sbom.json"), RECORD_SBOM).expect("SBOM");
    git_in(&source, &["add", "-A"]);
    git_in(&source, &["commit", "-qm", "release"]);
    let commit = git_in(&source, &["rev-parse", "HEAD"]);
    // The working tree is not what was approved.
    fs::write(source.join("release/sbom.json"), BUILT_SBOM).expect("later edit");

    let exported = root.path().join("attestation-inputs/record-sbom.cdx.json");
    let run = |release: Value| {
        fs::write(
            root.path().join("release-verify-result.json"),
            serde_json::json!({"status": "released", "release_commit": commit, "release": release})
                .to_string(),
        )
        .expect("result");
        let directory = root.path().to_str().expect("path");
        let path = std::env::var("PATH").expect("PATH");
        Command::new("bash")
            .args(["-euo", "pipefail", "-c", &script])
            .current_dir(root.path())
            .env("PATH", path)
            .env("RUNNER_TEMP", directory)
            .env("GITHUB_WORKSPACE", directory)
            .output()
            .expect("run the production workflow step")
    };
    let binding = |digest: &[u8]| {
        serde_json::json!({"sbom_artifact": {
            "artifact_ref": "release/sbom.json",
            "media_type": "application/vnd.cyclonedx+json",
            "digest": format!("sha256:{:x}", Sha256::digest(digest)),
        }})
    };

    let none = run(serde_json::json!({}));
    assert!(none.status.success(), "{none:?}");
    assert!(!exported.exists());

    let other = run(binding(BUILT_SBOM.as_bytes()));
    assert!(!other.status.success(), "{other:?}");
    assert!(
        String::from_utf8_lossy(&other.stdout).contains("::error::release_sbom_unreadable: "),
        "{other:?}"
    );
    assert!(!exported.exists());

    let named = run(binding(RECORD_SBOM.as_bytes()));
    assert!(named.status.success(), "{named:?}");
    assert_eq!(
        fs::read(exported).expect("exported SBOM"),
        RECORD_SBOM.as_bytes()
    );
}
