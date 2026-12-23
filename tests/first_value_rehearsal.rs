// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Local first signed release rehearsal with the public tool interfaces.
//! Run under one ix-build lease; each sequential fixture Cargo command
//! inherits that lease and uses four jobs and four test threads.
#![cfg(all(feature = "full", feature = "real-tool-tests"))]

#[path = "support/version_table.rs"]
mod version_table;

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Instant,
};

use ix_trace_rs::trace;
use serde_json::{Value, json};
use version_table::{
    ENGINEERING_ASSURANCE, GUIDE, IX_FLOW, MODULE, QUIRE, QUOIN, QUOIN_RELEASE, not_installed,
    record_faults, table,
};

const OWNER: &str = "release-owner@example.invalid";
const BOUNDARY: &str = "The fictional bounded-reading requirement and its local release";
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
    /// The command under rehearsal: the installed release or this build.
    ea: PathBuf,
    quoin: PathBuf,
    /// The Quoin that has `release snapshot` and `anomaly report`.
    release_quoin: PathBuf,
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
        assert_eq!(
            env::var("IX_BUILD_LEASE").as_deref(),
            Ok("1"),
            "the rehearsal must run inside the admitted ix-build build"
        );
        let output = required_path("EA_TEST_REHEARSAL_OUTPUT");
        assert!(
            fs::read_dir(&output)
                .expect("rehearsal output directory")
                .next()
                .is_none(),
            "rehearsal output directory must be empty"
        );
        let selected = |name: &str| env::var_os(name).map(|_| required_path(name));
        let quoin = required_path("EA_TEST_QUOIN");
        Self {
            ea: selected("EA_TEST_ENGINEERING_ASSURANCE")
                .unwrap_or_else(|| env!("CARGO_BIN_EXE_engineering-assurance").into()),
            release_quoin: selected("EA_TEST_QUOIN_RELEASE").unwrap_or_else(|| quoin.clone()),
            quoin,
            quire: required_path("EA_TEST_QUIRE"),
            flow: required_path("EA_TEST_IX_FLOW"),
            config: required_path("EA_TEST_CONFIG_ROOT"),
            output,
        }
    }

    fn module(&self, name: &str) -> PathBuf {
        self.config.join("filament/modules").join(name)
    }

    /// What Quoin recorded when it installed the Engineering Assurance module,
    /// without the paths of this computer.
    fn installed_module(&self) -> Value {
        let registry = self.config.join("filament/registry.json");
        let registry: Value =
            serde_json::from_slice(&fs::read(registry).expect("module registry")).expect("JSON");
        let module = registry["plugins"]
            .as_array()
            .and_then(|modules| {
                modules
                    .iter()
                    .find(|module| module["name"] == "engineering-assurance")
            })
            .expect("the Engineering Assurance module is not installed");
        let manifest = self.module("engineering-assurance").join("manifest.yaml");
        let manifest: Value =
            yaml_serde::from_str(&fs::read_to_string(manifest).expect("module manifest"))
                .expect("module manifest YAML");
        // A module from a local folder has no ref, and its source is a path.
        json!({"ref": module["ref"], "source": module["source"]["type"], "version": manifest["version"]})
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
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        // Clear Git's documented repository-local environment (git rev-parse
        // --local-env-vars), including injected configuration and object stores.
        for name in [
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_OBJECT_DIRECTORY",
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_IMPLICIT_WORK_TREE",
            "GIT_GRAFT_FILE",
            "GIT_INDEX_FILE",
            "GIT_NO_REPLACE_OBJECTS",
            "GIT_REPLACE_REF_BASE",
            "GIT_PREFIX",
            "GIT_INTERNAL_SUPER_PREFIX",
            "GIT_SHALLOW_FILE",
            "GIT_COMMON_DIR",
            "GIT_QUARANTINE_PATH",
            "GIT_NAMESPACE",
            "GIT_CONFIG_SYSTEM",
            "GIT_TEMPLATE_DIR",
            "GIT_CEILING_DIRECTORIES",
        ] {
            command.env_remove(name);
        }
        for (name, _) in env::vars_os() {
            let name_text = name.to_string_lossy();
            if [
                "GIT_AUTHOR_",
                "GIT_COMMITTER_",
                "GIT_CONFIG_KEY_",
                "GIT_CONFIG_VALUE_",
            ]
            .iter()
            .any(|prefix| name_text.starts_with(prefix))
            {
                command.env_remove(name);
            }
        }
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
        self.run(&self.ea, repo, args)
    }

    fn request(&self, repo: &Path, subcommand: &str, value: &Value) -> Output {
        let arguments = if subcommand == "onboarding" {
            vec![subcommand]
        } else {
            vec![subcommand, "--request", "-"]
        };
        let mut child = self
            .command(&self.ea, repo, &arguments)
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
                "cargo",
                repo,
                &["test", "--lib", "-j", "4", "--", "--test-threads=4"],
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
            self.command("cargo", repo, &["check", "--tests", "-j", "4"])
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
        &tools.release_quoin,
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
    // Quire requires the closed set of module roots for this clause pack.
    let module_roots = [
        "spec-objects-security",
        "spec-artifacts-iso",
        "spec-artifacts-process",
        "spec-objects-architecture",
        "spec-objects-safety",
        "spec-objects-business",
    ]
    .map(|name| tools.module(name));
    let mut arguments = vec!["clauses", "evaluate"];
    for root in &module_roots {
        arguments.extend(["--module", path_text(root)]);
    }
    arguments.extend([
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
    ]);
    let result = success(tools.run(&tools.quire, repo, &arguments));
    let report = json_output(&result);
    assert_eq!(
        report["clauseSet"],
        json!({"authority":"nist","id":"sp800-53","version":"5.2.0"})
    );
    let clauses = report["clauses"].as_array().expect("evaluated clauses");
    assert!(clauses.iter().any(|clause| clause["outcome"] == "binding"));
    assert!(
        clauses
            .iter()
            .any(|clause| clause["outcome"] == "not_binding")
    );
    fs::write(path, result.stdout).expect("retain binding report");
}

fn onboard(tools: &Tools, repo: &Path) {
    let canonical_repo = repo.canonicalize().expect("fixture repository");
    let module = tools
        .module("engineering-assurance")
        .canonicalize()
        .expect("installed module");
    let manifest: Value = yaml_serde::from_str(
        &fs::read_to_string(module.join("manifest.yaml")).expect("module manifest"),
    )
    .expect("module manifest YAML");
    assert_eq!(manifest["name"], "engineering-assurance");
    let version = manifest["version"]
        .as_str()
        .filter(|value| !value.is_empty())
        .expect("module version");
    let installation = json_output(&success(tools.ea(
        repo,
        &[
            "onboard-report",
            "--module-root",
            path_text(&module),
            "--repo",
            ".",
            "--json",
        ],
    )));
    assert_eq!(installation["targetRepo"], path_text(&canonical_repo));
    assert_eq!(installation["moduleRoot"], path_text(&module));
    assert_eq!(installation["installedModuleVersion"], version);
    let checklists = installation["artifactChecklists"]
        .as_object()
        .expect("schema checklists");
    for kind in [
        "ArchitectureDescription",
        "AssuranceArgument",
        "AssuranceProfile",
        "ComponentAssuranceContract",
        "MeasurementPlan",
        "Release",
    ] {
        let checklist = &checklists[kind];
        assert!(
            checklist["required"]
                .as_array()
                .is_some_and(|fields| fields.contains(&json!("id"))),
            "missing required fields for {kind}: {checklist}"
        );
        let schema = Path::new(
            checklist["schemaPath"]
                .as_str()
                .expect("checklist schema path"),
        );
        assert!(
            schema.is_file()
                && schema
                    .canonicalize()
                    .unwrap()
                    .starts_with(module.join("schemas")),
            "{kind} checklist did not come from the selected module"
        );
    }
    assert_eq!(
        installation["specAssurance"]["existingArtifacts"],
        json!([])
    );
    tools.retain("inventory.json", &installation);
    onboard_summary(tools, &canonical_repo, &module, version);

    // An empty, identified repository with this scoped local release has no
    // justification for publishing a generic assurance artifact. Invoke the
    // supported inventory-before-proposal entry point used by the skill.
    let request = json!({"protocol":"engineering-assurance.onboarding/v1", "repository_root":canonical_repo,
        "module_root":module, "quire_executable":tools.quire, "decision_boundary":BOUNDARY, "decision_owner":OWNER});
    let result = json_output(&success(tools.request(repo, "onboarding", &request)));
    assert_eq!(result["status"], "no-applicable-work", "{result}");
    assert_eq!(result["artifact_path"], Value::Null);
    for collection in [
        "decisions",
        "measurements",
        "assurance_artifacts",
        "evidence_references",
        "producer_configurations",
        "unresolved_inputs",
    ] {
        assert_eq!(result["inventory"][collection], json!([]), "{collection}");
    }
    assert!(!repo.join("spec/assurance").exists());
    tools.retain(
        "onboarding-decision.json",
        &json!({"request":request,"result":result}),
    );
}

fn onboard_summary(tools: &Tools, repo: &Path, module: &Path, version: &str) {
    let summary = json_output(&success(tools.ea(
        repo,
        &[
            "onboard-report",
            "--module-root",
            path_text(module),
            "--repo",
            ".",
            "--summary",
            "--json",
        ],
    )));
    assert_eq!(summary["targetRepo"], path_text(repo));
    assert_eq!(summary["installedModuleVersion"], version);
    assert_eq!(summary["artifacts"], json!([]));
    let quire = json_output(&success(tools.run(&tools.quire, repo, &["provenance"])));
    let quoin_version = stdout(tools.run(&tools.quoin, repo, &["--version"]));
    assert_eq!(summary["toolchain"]["quire"], quire["cli"]["version"]);
    assert_eq!(summary["toolchain"]["quoin"], quoin_version);
    let reported = summary["toolchain"]["quoinMeasurementVerify"]
        .as_bool()
        .expect("measurement verification availability reported");
    let direct = tools.run(&tools.quoin, repo, &["measurement", "verify", "--help"]);
    assert_eq!(
        reported,
        direct.status.success(),
        "onboard-report must report measurement verify availability from `quoin measurement --help`; direct help: {}",
        String::from_utf8_lossy(&direct.stdout)
    );
    tools.retain("inventory-summary.json", &summary);
    tools.retain(
        "toolchain-measurement-probe.json",
        &json!({
            "summary_measurement_verify": reported,
            "direct_exit": direct.status.code(),
            "direct_help": String::from_utf8_lossy(&direct.stdout),
            "consistent": reported == direct.status.success()
        }),
    );
}

/// Retains what each program and the module say of themselves. A run with the
/// installed command rehearses the releases of the guide, so it fails when one
/// of them is another release.
fn retain_installed_tools(tools: &Tools, version: &impl Fn(&Path) -> String) {
    let module = tools.installed_module();
    let programs = [
        (ENGINEERING_ASSURANCE, version(&tools.ea)),
        (QUOIN, version(&tools.quoin)),
        (QUOIN_RELEASE, version(&tools.release_quoin)),
        (QUIRE, version(&tools.quire)),
        (IX_FLOW, version(&tools.flow)),
    ];
    let [ea, quoin, release_quoin, quire, flow] = &programs;
    tools.retain(
        "installed-tools.json",
        &json!({
            "engineering_assurance": ea.1, "engineering_assurance_module": module,
            "quoin": quoin.1, "quoin_release_steps": release_quoin.1,
            "quire": quire.1, "ix_flow": flow.1
        }),
    );
    let installed_command = env::var_os("EA_TEST_ENGINEERING_ASSURANCE").is_some();
    let record = env::var_os("EA_TEST_VERSION_RECORD")
        .map(|record| fs::read_to_string(record).expect("version record of the run"));
    if let Some(record) = &record {
        assert_eq!(record_faults(record, installed_command), [] as [String; 0]);
    }
    if installed_command {
        let mut installed: Vec<_> = programs
            .iter()
            .map(|(component, output)| (*component, output.as_str()))
            .collect();
        installed.push((MODULE, module["ref"].as_str().unwrap_or_default()));
        let listed = table(record.as_deref().unwrap_or(GUIDE));
        assert!(
            !listed.is_empty(),
            "the version record has no version table"
        );
        assert_eq!(not_installed(&listed, &installed), [] as [String; 0]);
    }
}

#[trace(
    "FR-001-AC-2",
    "FR-047-AC-1",
    "FR-094-AC-1",
    "FR-108-AC-12",
    "FR-108-AC-14"
)]
#[test]
#[ignore = "named EA-296 real-tool rehearsal under an ix-build lease"]
#[allow(
    clippy::too_many_lines,
    reason = "one ordered first-release rehearsal with explicit command inputs and assertions"
)]
fn first_signed_release_and_three_recoveries() {
    let started = Instant::now();
    let tools = Tools::new();
    let scratch = tempfile::tempdir().expect("scratch directory");
    let state = scratch.path();
    let ssh = success(tools.run("ssh", state, &["-V"]));
    let git_version = stdout(tools.run("git", state, &["--version"]));
    let version = |program: &Path| {
        let output = tools.run(program, state, &["--version"]);
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    retain_installed_tools(&tools, &version);
    tools.retain(
        "signing-toolchain.json",
        &json!({
            "ssh": String::from_utf8_lossy(&ssh.stderr).trim(), "git": git_version
        }),
    );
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
    onboard(&tools, &repo);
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
    let recorded = json_output(&record);
    assert_eq!(recorded["bound"], json!([CRITERION]), "{recorded}");
    assert_eq!(recorded["unmatched"], json!([]));
    tools.retain("evidence-record.json", &recorded);
    let audit = success(tools.run(
        &tools.quoin,
        &repo,
        &["evidence", "audit", "--repo", ".", "--json"],
    ));
    tools.retain("evidence-audit.json", &json_output(&audit));
    // The audit names a missing mock inspection for a newly recorded suite.
    // Follow that supported corrective command and retain the resulting audit.
    let inspection = success(tools.run(
        &tools.quoin,
        &repo,
        &[
            "evidence",
            "inspect-mocks",
            "--repo",
            ".",
            "--suite",
            "SUITE-001",
            "--timestamp",
            &timestamp,
            "--json",
        ],
    ));
    tools.retain("mock-inspection.json", &json_output(&inspection));
    let checked_audit = json_output(&success(tools.run(
        &tools.quoin,
        &repo,
        &["evidence", "audit", "--repo", ".", "--json"],
    )));
    assert_eq!(checked_audit["findings"], json!([]), "{checked_audit}");
    assert!(
        !checked_audit["unevaluated"]
            .as_array()
            .expect("unevaluated checks")
            .iter()
            .any(|check| check["check"] == "mocked-confirmation"),
        "{checked_audit}"
    );
    tools.retain("evidence-audit-after-inspection.json", &checked_audit);
    tools.commit(&repo, "Retain the local CI run record");
    let (baseline, history_path) = history(&tools, &repo, state);

    // Second recovery: an absent declared prerequisite must yield an actual
    // snapshot refusal, and correcting it must produce a fresh snapshot.
    let binding_path = state.join("binding.json");
    binding(&tools, &repo, &binding_path);
    fs::copy(&binding_path, tools.output.join("binding.json"))
        .expect("retain selected clause binding");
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
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    let diagnostics: Value = serde_json::from_slice(&failed.stderr)
        .unwrap_or_else(|_| panic!("expected structured snapshot refusal: {failed:?}"));
    let entries = diagnostics.as_array().expect("snapshot diagnostics array");
    assert_eq!(entries.len(), 1, "{diagnostics}");
    assert_eq!(entries[0]["code"], "release_snapshot_input_unreadable");
    assert_eq!(entries[0]["context"]["input"], "--binding", "{diagnostics}");
    assert!(
        entries[0]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    assert!(!missing_state.join("snapshot.json").exists());
    tools.retain(
        "missing-prerequisite.json",
        &json!({"exit":failed.status.code(),"diagnostics":diagnostics}),
    );
    binding(&tools, &missing_repo, &omitted);
    fs::copy(&omitted, tools.output.join("repaired-binding.json"))
        .expect("retain corrected clause binding");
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
        path_text(&tools.release_quoin),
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
    let corrected = tools.ea(&signer_repo, &release_args);
    tools.retain("repaired-signer-attempt.json", &json!({
        "exit":corrected.status.code(), "stdout":String::from_utf8_lossy(&corrected.stdout),
        "stderr":String::from_utf8_lossy(&corrected.stderr), "elapsed_seconds":started.elapsed().as_secs_f64()
    }));
    let repaired = json_output(&success(corrected));
    assert_eq!(repaired["status"], "released");
    assert_eq!(repaired["baseline_commit"], baseline);
    tools.retain("repaired-signer-release.json", &repaired);
    let release = json_output(&success(tools.ea(&repo, &release_args)));
    assert_eq!(release["status"], "released");
    assert_eq!(release["baseline_commit"], baseline);
    assert_eq!(release["pushed"], false);
    let release_commit = tools.git(&repo, &["rev-parse", "v1.0.0^{commit}"]);
    assert_eq!(tools.git(&repo, &["rev-parse", "v1.0.0^{}^1"]), baseline);
    assert_eq!(
        tools.git(&repo, &["rev-list", "--parents", "-n", "1", "v1.0.0^{}"]),
        format!("{release_commit} {baseline}")
    );
    let changed_paths = tools.git(
        &repo,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            &release_commit,
        ],
    );
    assert_eq!(
        changed_paths.lines().collect::<Vec<_>>(),
        ["release/v1.0.0.md", "release/v1.0.0.snapshot.json"]
    );
    assert_eq!(tools.git(&repo, &["rev-parse", "HEAD"]), baseline);
    assert_eq!(tools.git(&repo, &["status", "--porcelain"]), "");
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
    tools.retain("independent-verification.json", &result);
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(result["reasons"], json!([]));
    assert_eq!(result["approver"], OWNER);
    assert_eq!(result["baseline_commit"], baseline);
    assert_eq!(result["meaning"], json!(["approved for release"]));
    assert_eq!(result["signed_at_source"], "tagger_date");
    assert!(
        result["signed_at"]
            .as_str()
            .is_some_and(|value| value.ends_with('Z'))
    );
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
