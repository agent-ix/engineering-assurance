// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Local first signed release rehearsal with the public tool interfaces.
//! Run the named real-tool lane outside an existing build lease because its
//! fictional project's CI job obtains its own Cargo admission.
#![cfg(all(feature = "full", feature = "real-tool-tests"))]

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Instant,
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const OWNER: &str = "release-owner@example.invalid";
const TAG: &str = "v1.0.0";
const CRITERION: &str = "FR-001-AC-1";
const TEST: &str = "tests::existing_reading_test";
const SOURCE: &str = include_str!("fixtures/first-value/lib.rs.txt");
const REQUIREMENT: &str = include_str!("fixtures/first-value/FR-001.md.txt");
const MANIFEST: &str =
    "[package]\nname = \"fixture-reading\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
const TRACE_DEPENDENCY: &str = r#"
[dev-dependencies]
ix-trace-rs = { git = "https://github.com/agent-ix/ix-trace-rs", rev = "2ce4ebf47f726b9d76388220545cd0abda8a5cfb" }
"#;
const SUITE: &str = r#"---
id: SR-001
type: SuiteRegistry
title: "Fixture suite registry"
---
# Fixture suite registry

## Suites

| ID | Name | Command | Tool | Evidence Kind |
| --- | --- | --- | --- | --- |
| SUITE-001 | Existing reading test | cargo test --lib | rustc | Unit |
"#;

struct Tools {
    quoin: PathBuf,
    quire: PathBuf,
    flow: PathBuf,
    config: PathBuf,
    output: PathBuf,
}

fn required_path(name: &str) -> PathBuf {
    let path = PathBuf::from(env::var_os(name).unwrap_or_else(|| panic!("{name} is required")));
    assert!(
        path.is_absolute() && path.exists(),
        "{name} must name an existing absolute path"
    );
    path
}

fn path_text(path: &Path) -> &str {
    path.to_str().expect("fixture path is UTF-8")
}

fn write(root: &Path, relative: &str, data: impl AsRef<[u8]>) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().expect("file parent")).expect("create directory");
    fs::write(path, data).expect("write fixture file");
}

fn json_output(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("command did not emit JSON: {output:?}"))
}

fn success(output: Output) -> Output {
    assert!(output.status.success(), "command failed: {output:?}");
    output
}

fn stdout(output: Output) -> String {
    String::from_utf8(success(output).stdout)
        .expect("UTF-8 stdout")
        .trim()
        .to_owned()
}

impl Tools {
    fn new() -> Self {
        Self {
            quoin: required_path("EA_TEST_QUOIN"),
            quire: required_path("EA_TEST_QUIRE"),
            flow: required_path("EA_TEST_IX_FLOW"),
            config: required_path("EA_TEST_CONFIG_ROOT"),
            output: required_path("EA_TEST_REHEARSAL_OUTPUT"),
        }
    }

    fn module(&self, name: &str) -> PathBuf {
        self.config.join("filament/modules").join(name)
    }

    fn command(&self, program: impl AsRef<Path>, repo: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(program.as_ref());
        command
            .args(args)
            .current_dir(repo)
            .env("IX_HOME", &self.config)
            .env("IX_CONFIG_ROOT", &self.config)
            .env_remove("IX_FILAMENT_MODULES_PATH")
            .env_remove("IX_SCHEMA_PATH")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE");
        // The report and workflow also discover the supported executables on PATH.
        let mut paths = vec![
            self.quoin.parent().unwrap().to_path_buf(),
            self.quire.parent().unwrap().to_path_buf(),
            self.flow.parent().unwrap().to_path_buf(),
        ];
        paths.extend(env::split_paths(&env::var_os("PATH").expect("PATH")));
        command.env("PATH", env::join_paths(paths).expect("valid PATH"));
        command
    }

    fn run(&self, program: impl AsRef<Path>, repo: &Path, args: &[&str]) -> Output {
        self.command(program, repo, args)
            .output()
            .expect("start command")
    }

    fn ea(&self, repo: &Path, args: &[&str]) -> Output {
        self.run(env!("CARGO_BIN_EXE_engineering-assurance"), repo, args)
    }

    fn request(&self, repo: &Path, subcommand: &str, value: &Value) -> Output {
        let mut child = self
            .command(
                env!("CARGO_BIN_EXE_engineering-assurance"),
                repo,
                &[subcommand, "--request", "-"],
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start EA request");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(&serde_json::to_vec(value).expect("serialize request"))
            .expect("write request");
        child.wait_with_output().expect("EA output")
    }

    fn git(&self, repo: &Path, args: &[&str]) -> String {
        stdout(self.run("git", repo, args))
    }

    fn commit(&self, repo: &Path, message: &str) -> String {
        self.git(repo, &["add", "."]);
        self.git(repo, &["commit", "-q", "-m", message]);
        self.git(repo, &["rev-parse", "HEAD"])
    }

    fn identity(&self, repo: &Path) {
        self.git(repo, &["config", "user.name", "Fictional release owner"]);
        self.git(repo, &["config", "user.email", OWNER]);
    }

    fn clone_repo(&self, source: &Path, destination: &Path) {
        self.git(
            destination.parent().unwrap(),
            &["clone", "-q", path_text(source), path_text(destination)],
        );
        self.identity(destination);
    }

    fn matrix(&self, repo: &Path, label: &str, expected: &str) -> Value {
        let report = json_output(&success(self.run(
            &self.quire,
            repo,
            &["matrix", "--format", "json"],
        )));
        let row = &report["coverage_matrix"]["entries"][0]["criteria"][0];
        assert_eq!(row["id"], CRITERION);
        assert_eq!(row["status"], expected, "{report}");
        if expected == "tagged" {
            assert!(row["binders"].as_array().unwrap().iter().any(
                |binder| binder["qualified_name"] == TEST && binder["kind"] == "test_function"
            ));
        } else {
            assert_eq!(row["binders"], json!([]));
        }
        self.retain(label, &report);
        report
    }

    fn retain(&self, name: &str, value: &Value) {
        write(
            &self.output,
            name,
            serde_json::to_vec_pretty(value).expect("serialize evidence"),
        );
    }

    fn ci(&self, repo: &Path, state: &Path, label: &str, matrix: &Value) -> PathBuf {
        let build_target = state.join(format!("{label}-target"));
        let output = self
            .command(
                "ix-build",
                repo,
                &[
                    "run",
                    "--units",
                    "4",
                    "--memory",
                    "12GB",
                    "--",
                    "cargo",
                    "test",
                    "--lib",
                    "-j",
                    "4",
                    "--",
                    "--test-threads=4",
                ],
            )
            .env("CARGO_TARGET_DIR", build_target)
            .output()
            .expect("start local CI job");
        let output = success(output);
        let observed = String::from_utf8(output.stdout).expect("test output UTF-8");
        assert!(
            observed
                .lines()
                .any(|line| line == format!("test {TEST} ... ok")),
            "existing test did not pass: {observed}"
        );
        assert!(
            observed.contains("1 passed; 0 failed"),
            "unexpected test population: {observed}"
        );
        write(&self.output, &format!("{label}-ci.stdout.txt"), &observed);
        // Transcribe the one observed test. The trace property comes from Quire's
        // binder report, so a passing unlinked test cannot discharge a criterion.
        let binder = &matrix["coverage_matrix"]["entries"][0]["criteria"][0];
        let property = if binder["status"] == "tagged" {
            format!(r#"<properties><property name="trace" value="{CRITERION}"/></properties>"#)
        } else {
            String::new()
        };
        let junit = format!(
            r#"<testsuite name="fixture-reading" tests="1" failures="0"><testcase classname="tests" name="existing_reading_test" file="src/lib.rs">{property}</testcase></testsuite>"#
        );
        let name = format!("{label}-ci.xml");
        write(state, &name, &junit);
        write(&self.output, &name, junit);
        state.join(name)
    }

    fn prepare_lock(&self, repo: &Path, state: &Path) {
        success(
            self.command(
                "ix-build",
                repo,
                &[
                    "run", "--units", "4", "--memory", "12GB", "--", "cargo", "check", "--tests",
                    "-j", "4",
                ],
            )
            .env("CARGO_TARGET_DIR", state.join("candidate-target"))
            .output()
            .expect("prepare the project's dependency lock"),
        );
    }
}

fn add_trace(repo: &Path) {
    write(repo, "Cargo.toml", format!("{MANIFEST}{TRACE_DEPENDENCY}"));
    write(
        repo,
        "src/lib.rs",
        SOURCE.replace(
            "    #[test]",
            "    use ix_trace_rs::trace;\n    #[trace(\"FR-001-AC-1\")]\n    #[test]",
        ),
    );
}

fn initial_repo(tools: &Tools, root: &Path) {
    fs::create_dir(root).expect("create fixture repository");
    tools.git(root, &["init", "-q", "-b", "main"]);
    tools.identity(root);
    write(root, "Cargo.toml", MANIFEST);
    write(root, "src/lib.rs", SOURCE);
    tools.commit(root, "Existing fictional reading library and test");
}

fn requirement(repo: &Path) {
    write(repo, "spec/functional/FR-001.md", REQUIREMENT);
    write(repo, "spec/evidence/suites.md", SUITE);
    // The program uses only the standard library. The test trace macro is
    // a development dependency and is included in the project's inventory.
    write(
        repo,
        "spec/soup/SOUP-001.md",
        r#"---
id: SOUP-001
title: "Trace marker test dependency"
type: soup_record
object: soup_record
purl: "pkg:cargo/ix-trace-rs@0.1.0"
version: "0.1.0"
---
# Trace marker test dependency

## Properties

| Field | Type | Multiplicity | Constraints |
| --- | --- | --- | --- |
| component_id | UUID | 1..1 | identity |
| purl | String | 1..1 | minLength: 1 |
"#,
    );
}

fn history(tools: &Tools, repo: &Path, state: &Path) -> (String, PathBuf) {
    let baseline = tools.git(repo, &["rev-parse", "HEAD"]);
    let report = json_output(&success(tools.request(repo, "release-history", &json!({
        "protocol":"engineering-assurance.release-history-request/v1", "repository":repo,
        "baseline_commit":baseline, "previous_release_tag":null,"records_dir":"spec/evidence/change-assurance/records"
    }))));
    write(state, "history.json", serde_json::to_vec(&report).unwrap());
    (baseline, state.join("history.json"))
}

fn snapshot(
    tools: &Tools,
    repo: &Path,
    state: &Path,
    baseline: &str,
    history: &Path,
    binding: &Path,
    timestamp: &str,
) -> Output {
    tools.run(
        &tools.quoin,
        repo,
        &[
            "release",
            "snapshot",
            "--repo",
            ".",
            "--baseline-commit",
            baseline,
            "--history",
            path_text(history),
            "--binding",
            path_text(binding),
            "--as-of",
            timestamp,
            "--out",
            path_text(&state.join("snapshot.json")),
        ],
    )
}

fn binding(tools: &Tools, repo: &Path, path: &Path) {
    let result = success(tools.run(
        &tools.quire,
        repo,
        &[
            "clauses",
            "evaluate",
            "--module",
            path_text(&tools.module("spec-objects-security")),
            "--authority",
            "nist",
            "--set",
            "sp800-53",
            "--version",
            "5.2.0",
            "--context",
            "baseline=low",
            "--format",
            "json",
        ],
    ));
    fs::write(path, result.stdout).expect("retain binding report");
}

#[trace(
    "FR-108-AC-2",
    "FR-108-AC-4",
    "FR-108-AC-6",
    "FR-108-AC-7",
    "FR-108-AC-8"
)]
#[test]
#[ignore = "named EA-296 real-tool rehearsal; invoke after the compile lease completes"]
#[allow(
    clippy::too_many_lines,
    reason = "one ordered first-release rehearsal with explicit command inputs and assertions"
)]
fn first_signed_release_and_three_recoveries() {
    let started = Instant::now();
    let tools = Tools::new();
    let scratch = tempfile::tempdir().expect("scratch directory");
    let state = scratch.path();
    let sample = state.join("sample");
    initial_repo(&tools, &sample);
    requirement(&sample);
    add_trace(&sample);
    let matrix = tools.matrix(&sample, "sample-matrix.json", "tagged");
    tools.ci(&sample, state, "sample", &matrix);

    let upstream = state.join("existing-upstream");
    initial_repo(&tools, &upstream);
    let repo = state.join("candidate");
    tools.clone_repo(&upstream, &repo);
    let original = tools.git(&repo, &["rev-parse", "HEAD"]);
    let installation = json_output(&success(tools.ea(
        &repo,
        &[
            "onboard-report",
            "--module-root",
            path_text(&tools.module("engineering-assurance")),
            "--repo",
            ".",
            "--json",
        ],
    )));
    assert!(
        installation["artifactChecklists"].is_object()
            || installation["artifactChecklists"].is_array()
    );
    tools.retain("inventory.json", &installation);
    requirement(&repo);
    success(tools.run(
        &tools.quire,
        &repo,
        &["validate", "--scope", ".", "spec/functional/FR-001.md"],
    ));
    // First recovery, in a separate clone of the existing repository. Remove
    // only the trace attribute from the linked test, leaving the test present.
    let trace_repo = state.join("missing-trace");
    tools.clone_repo(&upstream, &trace_repo);
    requirement(&trace_repo);
    add_trace(&trace_repo);
    let linked_source = fs::read_to_string(trace_repo.join("src/lib.rs")).unwrap();
    write(
        &trace_repo,
        "src/lib.rs",
        linked_source.replace("    #[trace(\"FR-001-AC-1\")]\n", ""),
    );
    let unlinked = tools.matrix(&trace_repo, "missing-trace-matrix.json", "untagged");
    tools.ci(&trace_repo, state, "missing-trace", &unlinked);
    write(&trace_repo, "src/lib.rs", linked_source);
    let repaired = tools.matrix(&trace_repo, "repaired-trace-matrix.json", "tagged");
    tools.ci(&trace_repo, state, "repaired-trace", &repaired);
    add_trace(&repo);
    let matrix = tools.matrix(&repo, "candidate-matrix.json", "tagged");
    tools.prepare_lock(&repo, state);

    let key = state.join("release-owner-key");
    let untrusted = state.join("untrusted-key");
    for key in [&key, &untrusted] {
        success(tools.run(
            "ssh-keygen",
            state,
            &["-q", "-t", "ed25519", "-N", "", "-f", path_text(key)],
        ));
    }
    success(tools.ea(
        &repo,
        &["release-setup", "--reuse", "--key", path_text(&key)],
    ));
    let ci_candidate_commit = tools.commit(
        &repo,
        "Review fictional signer, evidence suite and linked requirement",
    );
    let junit = tools.ci(&repo, state, "candidate", &matrix);
    let timestamp = time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("whole-second CI completion time")
        .format(&time::format_description::well_known::Rfc3339)
        .expect("format CI completion time");
    assert!(
        tools.git(&repo, &["status", "--porcelain"]).is_empty(),
        "CI changed its candidate baseline"
    );
    let rustc = stdout(tools.run("rustc", &repo, &["--version"]));
    let version = rustc.split_whitespace().nth(1).expect("compiler version");
    let tool = format!("rustc {version}");
    let record = success(tools.run(
        &tools.quoin,
        &repo,
        &[
            "evidence",
            "record",
            "--repo",
            ".",
            "--suite",
            "SUITE-001",
            "--tool",
            &tool,
            "--adapter",
            "junit",
            "--results",
            path_text(&junit),
            "--timestamp",
            &timestamp,
            "--json",
        ],
    ));
    tools.retain("evidence-record.json", &json_output(&record));
    let audit = success(tools.run(
        &tools.quoin,
        &repo,
        &["evidence", "audit", "--repo", ".", "--json"],
    ));
    tools.retain("evidence-audit.json", &json_output(&audit));
    tools.commit(&repo, "Retain the local CI run record");
    let (baseline, history_path) = history(&tools, &repo, state);

    // Second recovery: an absent declared prerequisite must yield an actual
    // snapshot refusal, and correcting it must produce a fresh snapshot.
    let binding_path = state.join("binding.json");
    binding(&tools, &repo, &binding_path);
    let missing_repo = state.join("missing-prerequisite");
    tools.clone_repo(&repo, &missing_repo);
    let missing_state = state.join("missing-state");
    fs::create_dir(&missing_state).unwrap();
    let omitted = missing_state.join("binding.json");
    let (negative_baseline, negative_history) = history(&tools, &missing_repo, &missing_state);
    assert_eq!(negative_baseline, baseline);
    let failed = snapshot(
        &tools,
        &missing_repo,
        &missing_state,
        &baseline,
        &negative_history,
        &omitted,
        &timestamp,
    );
    assert!(
        !failed.status.success(),
        "missing binding unexpectedly succeeded"
    );
    let diagnostics = String::from_utf8_lossy(&failed.stderr);
    assert!(
        diagnostics.contains("release_snapshot_input_unreadable"),
        "{failed:?}"
    );
    assert!(!missing_state.join("snapshot.json").exists());
    tools.retain(
        "missing-prerequisite.json",
        &json!({"exit":failed.status.code(),"diagnostic":"release_snapshot_input_unreadable"}),
    );
    binding(&tools, &missing_repo, &omitted);
    success(snapshot(
        &tools,
        &missing_repo,
        &missing_state,
        &baseline,
        &negative_history,
        &omitted,
        &timestamp,
    ));
    let recovered: Value =
        serde_json::from_slice(&fs::read(missing_state.join("snapshot.json")).unwrap()).unwrap();
    tools.retain("repaired-prerequisite-snapshot.json", &recovered);
    success(snapshot(
        &tools,
        &repo,
        state,
        &baseline,
        &history_path,
        &binding_path,
        &timestamp,
    ));
    let snapshot_path = state.join("snapshot.json");
    let snapshot_bytes = fs::read(&snapshot_path).expect("snapshot bytes");
    let report: Value = serde_json::from_slice(&snapshot_bytes).unwrap();
    let row = &report["coverage"][0]["criteria"][0];
    assert_eq!(row["id"], CRITERION);
    assert_eq!(row["static_status"], "tagged");
    assert_eq!(row["evidence_status"], "bound", "{report}");
    assert_eq!(recovered["coverage"], report["coverage"]);
    tools.retain("snapshot.json", &report);

    let skill = tools
        .module("engineering-assurance")
        .join("skills/assurance-onboarding");
    let release_args = [
        "release",
        TAG,
        "--name",
        "Fictional reading library",
        "--snapshot",
        path_text(&snapshot_path),
        "--quoin",
        path_text(&tools.quoin),
        "--ix-flow",
        path_text(&tools.flow),
        "--skill-root",
        path_text(&skill),
        "--no-push",
    ];
    // Third recovery: configure an actual different signing key. The committed
    // trust list remains untouched. The release owner corrects Git setup.
    let signer_repo = state.join("untrusted-signer");
    tools.clone_repo(&repo, &signer_repo);
    success(tools.ea(
        &signer_repo,
        &["release-setup", "--reuse", "--key", path_text(&key)],
    ));
    tools.git(
        &signer_repo,
        &["config", "user.signingkey", path_text(&untrusted)],
    );
    let refused = tools.ea(&signer_repo, &release_args);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    let refusal = json_output(&refused);
    assert_eq!(refusal["code"], "release_signer_not_listed", "{refusal}");
    assert_eq!(tools.git(&signer_repo, &["tag", "--list"]), "");
    tools.retain("untrusted-signer-refusal.json", &refusal);
    tools.git(
        &signer_repo,
        &["config", "user.signingkey", path_text(&key)],
    );
    let repaired = json_output(&success(tools.ea(&signer_repo, &release_args)));
    assert_eq!(repaired["status"], "released");
    assert_eq!(repaired["baseline_commit"], baseline);
    tools.retain("repaired-signer-release.json", &repaired);
    let release = json_output(&success(tools.ea(&repo, &release_args)));
    assert_eq!(release["status"], "released");
    assert_eq!(release["baseline_commit"], baseline);
    assert_eq!(release["pushed"], false);
    let release_commit = tools.git(&repo, &["rev-parse", "v1.0.0^{commit}"]);
    assert_eq!(tools.git(&repo, &["rev-parse", "v1.0.0^{}^1"]), baseline);
    let tagged_snapshot = format!(
        "{TAG}:{}",
        release["snapshot_path"].as_str().expect("snapshot path")
    );
    assert_eq!(
        success(tools.run("git", &repo, &["show", &tagged_snapshot])).stdout,
        snapshot_bytes
    );
    tools.retain("release.json", &release);

    // A second, clean verifier clone has the signed tag and public trust file,
    // but never the signing key or the release owner's Git configuration.
    let verifier = state.join("independent-verifier");
    tools.git(
        state,
        &["clone", "-q", path_text(&repo), path_text(&verifier)],
    );
    let result = json_output(&success(tools.request(
        &verifier,
        "release-verify",
        &json!({
            "protocol":"engineering-assurance.release-verify-request/v1", "repository":verifier,
            "tag":TAG, "record_path":release["record_path"],
            "allowed_signers":verifier.join(".engineering-assurance/allowed_signers")
        }),
    )));
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(result["reasons"], json!([]));
    assert_eq!(result["approver"], OWNER);
    assert_eq!(result["baseline_commit"], baseline);
    assert_eq!(result["meaning"], "approved for release");
    tools.retain("independent-verification.json", &result);
    tools.git(
        &repo,
        &[
            "bundle",
            "create",
            path_text(&tools.output.join("signed-release.bundle")),
            "--all",
        ],
    );
    fs::copy(
        repo.join(".engineering-assurance/allowed_signers"),
        tools.output.join("allowed_signers"),
    )
    .expect("retain only public trust material");
    tools.retain("rehearsal.json", &json!({
        "case":"synthetic-first-signed-release", "original_commit":original, "ci_candidate_commit":ci_candidate_commit,
        "baseline_commit":baseline, "release_commit":release_commit,
        "elapsed_seconds":started.elapsed().as_secs_f64(), "ci_completed_at":timestamp,
        "simulated_operator_steps":["select synthetic scope and owner", "author requirement and link existing test", "review and commit signer list and inventory", "review local CI report and commit evidence", "restore missing trace", "evaluate missing clause binding", "restore trusted signing key", "review snapshot and authorize fictional local release"],
        "manual_interventions_during_automated_run":0,
        "sample":"passed", "missing_trace":"test passed; untagged; repaired", "missing_prerequisite":"refused; repaired", "untrusted_signer":"refused; repaired", "signed_release":"independently verified",
        "independent_rehearsal":"pending human assessment", "customer_first_value":"pending", "customer_confirmation":"not_requested"
    }));
}
