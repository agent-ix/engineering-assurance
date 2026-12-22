// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The Cedar policy validation request run through `producer-execute` (FR-112).
//!
//! The cases that run Cedar compile only with the `real-tool-tests` feature and
//! run through `make cedar-integration`. The other cases exercise request rules
//! and executor states with stand-in executables that are not Cedar.

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Command, Output},
};

use ix_trace_rs::trace;
use serde_json::{Value, json};

const REQUEST_SCHEMA: &str =
    include_str!("../src/producer_execute_schemas/producer-execution-request-v1.schema.json");
const POLICIES: &str = "in/policies.cedar";
const VALID: &[u8] = include_bytes!("fixtures/cedar_validate/valid.cedar.txt");
const SCHEMA: &[u8] = include_bytes!("fixtures/cedar_validate/schema.cedarschema.txt");

/// The two admitted schema forms.
#[derive(Clone, Copy)]
enum SchemaForm {
    Cedar,
    Json,
}

impl SchemaForm {
    const fn path(self) -> &'static str {
        match self {
            Self::Cedar => "in/schema.cedarschema",
            Self::Json => "in/schema.cedarschema.json",
        }
    }

    const fn format(self) -> &'static str {
        match self {
            Self::Cedar => "cedar",
            Self::Json => "json",
        }
    }
}

/// A capability root holding the two staged inputs and the empty directories.
fn workspace(policies: &[u8], schema: &[u8], form: SchemaForm) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary root");
    for directory in ["in", "out/home", "out/config", "out/tmp"] {
        fs::create_dir_all(root.path().join(directory)).expect("capability subdirectory");
    }
    fs::write(root.path().join(POLICIES), policies).expect("staged policy");
    fs::write(root.path().join(form.path()), schema).expect("staged schema");
    root
}

fn request(root: &Path, executable: &Path, version: &str, form: SchemaForm) -> Value {
    let root = fs::canonicalize(root).expect("root").display().to_string();
    let arguments = [
        "validate",
        "--policies",
        POLICIES,
        "--policy-format",
        "cedar",
        "--schema",
        form.path(),
        "--schema-format",
        form.format(),
        "--error-format",
        "json",
    ];
    json!({
        "protocol": "engineering-assurance.producer-execution-request/v1",
        "producer": {
            "name": "cedar",
            "version": version,
            "executable": executable.display().to_string()
        },
        "caller": {
            "kind": "engineering-assurance.authorization-policy-validate",
            "version": "1"
        },
        "procedure": "direct",
        "capabilityRoot": root,
        "arguments": arguments
            .iter()
            .map(|value| json!({"kind": "literal", "value": value}))
            .collect::<Vec<_>>(),
        "environment": {
            "HOME": format!("{root}/out/home"),
            "XDG_CONFIG_HOME": format!("{root}/out/config"),
            "TMPDIR": format!("{root}/out/tmp")
        },
        "inputs": [
            {"role": "policies", "path": POLICIES},
            {"role": "schema", "path": form.path()}
        ],
        "stdin": {"kind": "null"},
        "outputs": [],
        "containment": {
            "profile": "process-group-v1",
            "contract": {"kind": "engineering-assurance.cedar-containment", "version": "1"}
        },
        "cancellation": {"kind": "disabled"},
        "budget": {
            "timeoutMillis": 30_000,
            "maxStdoutBytes": 65536,
            "maxStderrBytes": 65536,
            "maxInputBytes": 1_048_576,
            "maxOutputArtifacts": 0,
            "maxOutputBytes": 0,
            "maxDescendants": 1,
            "maxConcurrency": 1
        },
        "response": {
            "protocol": {"kind": "engineering-assurance.process-evidence", "version": "1"},
            "adapter": {
                "kind": "engineering-assurance.cli-process-evidence-adapter",
                "version": "1"
            },
            "exitCodes": {"kind": "exact", "codes": [0, 1, 3]}
        }
    })
}

fn run_request(request: &Value) -> Output {
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["producer-execute", "--request", &request.to_string()])
        .output()
        .expect("the Cargo-built CLI must start")
}

fn result(request: &Value) -> Value {
    let output = run_request(request);
    assert_eq!(output.status.code(), Some(0), "stderr: {:?}", output.stderr);
    serde_json::from_slice(&output.stdout).expect("stdout must be one JSON document")
}

/// The code of the typed error that replaces a result.
fn refusal_code(request: &Value) -> String {
    let output = run_request(request);
    assert_eq!(output.status.code(), Some(2), "{request}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("one JSON document");
    assert!(error.get("state").is_none(), "{error}");
    error["code"].as_str().expect("error code").to_owned()
}

fn is_valid_request(request: &Value) -> bool {
    let schema: Value = serde_json::from_str(REQUEST_SCHEMA).expect("schema is JSON");
    jsonschema::options()
        .build(&schema)
        .expect("schema compiles")
        .is_valid(request)
}

/// Writes a stand-in executable that leaves `launched` beside itself.
fn stand_in(root: &Path, body: &str) -> std::path::PathBuf {
    let path = root.join("stand-in");
    let marker = root.join("launched");
    fs::write(
        &path,
        format!("#!/bin/sh\n: > '{}'\n{body}\n", marker.display()),
    )
    .expect("stand-in executable");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("executable bit");
    fs::canonicalize(path).expect("stand-in path")
}

#[trace("FR-112-AC-1")]
#[test]
fn the_request_profile_matches_the_published_schema_and_fixed_values() {
    for (form, expected_schema, expected_format) in [
        (SchemaForm::Cedar, "in/schema.cedarschema", "cedar"),
        (SchemaForm::Json, "in/schema.cedarschema.json", "json"),
    ] {
        let root = workspace(VALID, SCHEMA, form);
        let request = request(root.path(), Path::new("/opt/cedar"), "4.16.0", form);
        assert!(is_valid_request(&request), "{request}");
        let base = request["capabilityRoot"].as_str().expect("root");
        assert_eq!(
            request["protocol"],
            "engineering-assurance.producer-execution-request/v1"
        );
        assert_eq!(request["producer"]["name"], "cedar");
        assert_eq!(
            request["caller"],
            json!({
                "kind": "engineering-assurance.authorization-policy-validate",
                "version": "1"
            })
        );
        assert_eq!(request["procedure"], "direct");
        let arguments: Vec<_> = request["arguments"]
            .as_array()
            .expect("arguments")
            .iter()
            .map(|argument| {
                assert_eq!(argument["kind"], "literal");
                argument["value"].as_str().expect("value")
            })
            .collect();
        assert_eq!(
            arguments.join(" "),
            format!(
                "validate --policies in/policies.cedar --policy-format cedar \
                 --schema {expected_schema} --schema-format {expected_format} \
                 --error-format json"
            )
        );
        assert_eq!(
            request["environment"],
            json!({
                "HOME": format!("{base}/out/home"),
                "XDG_CONFIG_HOME": format!("{base}/out/config"),
                "TMPDIR": format!("{base}/out/tmp")
            })
        );
        assert_eq!(
            request["inputs"],
            json!([
                {"role": "policies", "path": "in/policies.cedar"},
                {"role": "schema", "path": expected_schema}
            ])
        );
        assert_eq!(request["stdin"], json!({"kind": "null"}));
        assert_eq!(request["outputs"], json!([]));
        assert_eq!(
            request["containment"],
            json!({
                "profile": "process-group-v1",
                "contract": {
                    "kind": "engineering-assurance.cedar-containment",
                    "version": "1"
                }
            })
        );
        assert_eq!(
            request["response"],
            json!({
                "protocol": {
                    "kind": "engineering-assurance.process-evidence",
                    "version": "1"
                },
                "adapter": {
                    "kind": "engineering-assurance.cli-process-evidence-adapter",
                    "version": "1"
                },
                "exitCodes": {"kind": "exact", "codes": [0, 1, 3]}
            })
        );
    }
}

#[trace("FR-112-AC-1")]
#[test]
fn a_malformed_request_is_rejected_and_an_unsupported_binding_is_refused() {
    let root = workspace(VALID, SCHEMA, SchemaForm::Cedar);
    let executable = stand_in(root.path(), "exit 0");
    let valid = request(root.path(), &executable, "4.16.0", SchemaForm::Cedar);

    let mut malformed = valid.clone();
    malformed["unknown"] = json!(true);
    assert_eq!(refusal_code(&malformed), "producer_execute_request_invalid");

    let mut unsupported = valid;
    unsupported["response"]["adapter"]["version"] = json!("2");
    let value = result(&unsupported);
    assert_eq!(
        value["state"],
        json!({"kind": "refused", "reason": "adapter_binding"})
    );
    assert!(!root.path().join("launched").exists());
}

#[trace("FR-112-AC-7")]
#[test]
fn a_non_normalized_input_path_is_rejected_without_a_result_or_a_launch() {
    let root = workspace(VALID, SCHEMA, SchemaForm::Cedar);
    let executable = stand_in(root.path(), "exit 0");
    for path in ["/policies.cedar", "in/../outside.cedar"] {
        let mut request = request(root.path(), &executable, "4.16.0", SchemaForm::Cedar);
        request["inputs"][0]["path"] = json!(path);
        assert_eq!(
            refusal_code(&request),
            "producer_execute_request_structure_invalid",
            "{path}"
        );
    }
    assert!(!root.path().join("launched").exists());
}

#[trace("FR-112-AC-7")]
#[test]
fn an_absent_or_non_regular_input_is_refused_before_launch() {
    type Break = fn(&Path);
    let cases: [(&str, Break); 4] = [
        ("absent", |path| {
            fs::remove_file(path).expect("remove input");
        }),
        ("directory", |path| {
            fs::remove_file(path).expect("remove input");
            fs::create_dir(path).expect("directory input");
        }),
        ("unreadable", |path| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o0)).expect("no read permission");
        }),
        ("symbolic link", |path| {
            let target = path.with_file_name("elsewhere.cedar");
            fs::rename(path, &target).expect("move input");
            symlink(target, path).expect("linked input");
        }),
    ];
    for (name, break_input) in cases {
        let root = workspace(VALID, SCHEMA, SchemaForm::Cedar);
        let executable = stand_in(root.path(), "exit 0");
        let input = root.path().join(POLICIES);
        break_input(&input);
        if name == "unreadable" && fs::read(&input).is_ok() {
            // A privileged account reads the file whatever its mode.
            continue;
        }
        let value = result(&request(
            root.path(),
            &executable,
            "4.16.0",
            SchemaForm::Cedar,
        ));
        assert_eq!(value["state"]["kind"], "refused", "{name}: {value}");
        assert!(!root.path().join("launched").exists(), "{name}");
    }
}

#[trace("FR-112-AC-8")]
#[test]
fn executor_states_are_not_policy_outcomes() {
    let root = workspace(VALID, SCHEMA, SchemaForm::Cedar);
    let missing = root.path().join("absent-cedar");
    let value = result(&request(root.path(), &missing, "4.16.0", SchemaForm::Cedar));
    assert_eq!(value["state"], json!({"kind": "unavailable"}));

    for (body, timeout, kind) in [
        ("exit 2", 30_000, "failed"),
        ("kill -9 $$", 30_000, "failed"),
        ("exec sleep 30", 300, "timed_out"),
    ] {
        let root = workspace(VALID, SCHEMA, SchemaForm::Cedar);
        let executable = stand_in(root.path(), body);
        let mut request = request(root.path(), &executable, "4.16.0", SchemaForm::Cedar);
        request["budget"]["timeoutMillis"] = json!(timeout);
        let value = result(&request);
        assert_eq!(value["state"]["kind"], kind, "{body}: {value}");
        assert!(value["state"].get("observation").is_none(), "{body}");
        assert!(root.path().join("launched").exists(), "{body}");
    }
}

#[trace("FR-112-AC-9")]
#[test]
fn the_integration_target_refuses_an_invalid_cedar_path() {
    let plain = tempfile::NamedTempFile::new().expect("plain file");
    let directory = tempfile::tempdir().expect("directory");
    for path in [
        None,
        Some("relative/cedar"),
        plain.path().to_str(),
        directory.path().to_str(),
    ] {
        let mut make = Command::new("make");
        make.args(["-C", env!("CARGO_MANIFEST_DIR"), "cedar-integration"])
            .env("CARGO", "/bin/false")
            .env_remove("EA_TEST_CEDAR");
        if let Some(path) = path {
            make.env("EA_TEST_CEDAR", path);
        }
        let output = make.output().expect("make must start");
        assert_eq!(output.status.code(), Some(2), "{path:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("EA_TEST_CEDAR"),
            "{path:?}"
        );
    }
}

/// The real Cedar CLI and the version it reports.
#[cfg(feature = "real-tool-tests")]
fn real_cedar() -> (std::path::PathBuf, String) {
    let path = std::env::var_os("EA_TEST_CEDAR").expect("EA_TEST_CEDAR must be set");
    let path = fs::canonicalize(path).expect("EA_TEST_CEDAR must exist");
    let output = Command::new(&path)
        .arg("--version")
        .output()
        .expect("EA_TEST_CEDAR must start");
    let version = String::from_utf8(output.stdout).expect("version text");
    let version = version
        .split_whitespace()
        .last()
        .expect("version")
        .to_owned();
    (path, version)
}

/// Runs one real validation and returns its exit code and parsed diagnostics.
#[cfg(feature = "real-tool-tests")]
fn validate(policies: &[u8], schema: &[u8], form: SchemaForm) -> (i64, Value) {
    let (cedar, version) = real_cedar();
    let root = workspace(policies, schema, form);
    let request = request(root.path(), &cedar, &version, form);
    let retained = result(&request);
    assert_eq!(retained["state"]["kind"], "completed", "{retained}");
    assert!(retained.get("inputs").is_none());
    // The retained bytes are Cedar's own: a direct run prints the same.
    let arguments = request["arguments"].as_array().expect("arguments");
    let direct = Command::new(&cedar)
        .args(
            arguments
                .iter()
                .map(|value| value["value"].as_str().expect("literal")),
        )
        .current_dir(root.path())
        .env_clear()
        .output()
        .expect("Cedar must start");
    let stdout: Vec<u8> = serde_json::from_value(retained["process"]["stdout"]["bytes"].clone())
        .expect("retained stdout");
    assert_eq!(stdout, direct.stdout);
    let exit = retained["state"]["observation"]["exitCode"]
        .as_i64()
        .expect("exit code");
    assert_eq!(Some(exit), direct.status.code().map(i64::from));
    (
        exit,
        serde_json::from_slice(&stdout).expect("Cedar emits JSON"),
    )
}

/// Asserts the message and the one label span Cedar reports, and that Cedar
/// names no file: the request supplies the source.
#[cfg(feature = "real-tool-tests")]
fn assert_diagnostic(report: &Value, message: &str, offset: u64, length: u64) {
    assert!(report.to_string().contains(message), "{report}");
    let span = json!({"offset": offset, "length": length});
    let mut found = false;
    let mut pending = vec![report];
    while let Some(value) = pending.pop() {
        if value.get("span") == Some(&span) {
            found = true;
        }
        if let Some(filename) = value.get("filename") {
            assert_eq!(filename, "", "{report}");
        }
        match value {
            Value::Array(items) => pending.extend(items),
            Value::Object(fields) => pending.extend(fields.values()),
            _ => {}
        }
    }
    assert!(found, "no span {span} in {report}");
}

#[cfg(feature = "real-tool-tests")]
#[trace("FR-112-AC-2", "FR-112-AC-3")]
#[test]
fn real_cedar_accepts_the_policy_under_both_schema_forms() {
    let json_schema = include_bytes!("fixtures/cedar_validate/schema.cedarschema.json");
    for (schema, form) in [
        (SCHEMA, SchemaForm::Cedar),
        (json_schema.as_slice(), SchemaForm::Json),
    ] {
        let (exit, report) = validate(VALID, schema, form);
        assert_eq!(exit, 0, "{report}");
        assert_eq!(report["message"], "policy set validation passed");
    }
}

#[cfg(feature = "real-tool-tests")]
#[trace("FR-112-AC-4")]
#[test]
fn real_cedar_locates_the_syntax_error_in_the_policy() {
    let policies = include_bytes!("fixtures/cedar_validate/syntax-error.cedar.txt");
    let (exit, report) = validate(policies, SCHEMA, SchemaForm::Cedar);
    assert_eq!(exit, 1, "{report}");
    assert_diagnostic(&report, "failed to parse policy set", 119, 1);
    assert_eq!(&policies[119..120], b";");
}

#[cfg(feature = "real-tool-tests")]
#[trace("FR-112-AC-5")]
#[test]
fn real_cedar_locates_the_undeclared_entity_in_the_policy() {
    let policies = include_bytes!("fixtures/cedar_validate/undeclared-entity.cedar.txt");
    let (exit, report) = validate(policies, SCHEMA, SchemaForm::Cedar);
    assert_eq!(exit, 3, "{report}");
    assert_diagnostic(&report, "unrecognized entity type `Example::Ghost`", 83, 14);
    assert_eq!(&policies[83..97], b"Example::Ghost");
}

#[cfg(feature = "real-tool-tests")]
#[trace("FR-112-AC-6")]
#[test]
fn real_cedar_locates_the_end_of_the_malformed_schema() {
    let schema = include_bytes!("fixtures/cedar_validate/malformed.cedarschema.txt");
    let (exit, report) = validate(VALID, schema, SchemaForm::Cedar);
    assert_eq!(exit, 1, "{report}");
    assert_diagnostic(&report, "failed to parse schema from file", 102, 0);
}
