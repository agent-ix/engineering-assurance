// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Process-boundary tests for the `producer-execute` command (FR-029).

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use engineering_assurance::producer_execution::{
    CapturedStream, ExecutionFailure, ExecutionTiming, ProcessEvidence, ProducerDescriptor,
    ProducerExecutionResult, ProducerExecutionState, TerminalStatus,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

const REQUEST_SCHEMA: &str =
    include_str!("../src/producer_execute_schemas/producer-execution-request-v1.schema.json");
const RESULT_SCHEMA: &str =
    include_str!("../src/producer_execute_schemas/producer-execution-result-v1.schema.json");

fn fixture() -> String {
    fs::canonicalize(test_tool(
        "EA_PRODUCER_TEST_FIXTURE",
        env!("CARGO_BIN_EXE_producer-execution-fixture"),
    ))
    .expect("Rust fixture executable must be available")
    .display()
    .to_string()
}

fn request(root: &Path, arguments: &[&str]) -> Value {
    json!({
        "protocol": "engineering-assurance.producer-execution-request/v1",
        "producer": {"name": "rust-fixture-producer", "version": "1.0.0", "executable": fixture()},
        "caller": {"kind": "fixture.request", "version": "1"},
        "procedure": "direct",
        "capabilityRoot": fs::canonicalize(root).expect("root").display().to_string(),
        "arguments": arguments
            .iter()
            .map(|value| json!({"kind": "literal", "value": value}))
            .collect::<Vec<_>>(),
        "environment": {},
        "inputs": [],
        "stdin": {"kind": "null"},
        "outputs": [],
        "containment": {
            "profile": "process-group-v1",
            "contract": {"kind": "fixture.cooperative-confinement", "version": "1"}
        },
        "cancellation": {"kind": "disabled"},
        "budget": {
            "timeoutMillis": 5000,
            "maxStdoutBytes": 1024,
            "maxStderrBytes": 1024,
            "maxInputBytes": 1024,
            "maxOutputArtifacts": 0,
            "maxOutputBytes": 0,
            "maxDescendants": 64,
            "maxConcurrency": 1
        },
        "response": {
            "protocol": {"kind": "engineering-assurance.process-evidence", "version": "1"},
            "adapter": {
                "kind": "engineering-assurance.cli-process-evidence-adapter",
                "version": "1"
            },
            "exitCodes": {"kind": "exact", "codes": [0]}
        }
    })
}

fn run(arguments: &[&str]) -> Output {
    Command::new(test_tool(
        "EA_PRODUCER_TEST_CLI",
        env!("CARGO_BIN_EXE_engineering-assurance"),
    ))
    .arg("producer-execute")
    .args(arguments)
    .output()
    .expect("the Cargo-built CLI must start")
}

// Native verification can run an intact test binary on a separate host.
fn test_tool(override_name: &str, cargo_path: &str) -> PathBuf {
    std::env::var_os(override_name).map_or_else(|| PathBuf::from(cargo_path), PathBuf::from)
}

fn run_request(request: &Value) -> Output {
    run(&["--request", &request.to_string()])
}

fn result_line(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "stderr: {:?}", output.stderr);
    assert_eq!(output.stdout.last(), Some(&b'\n'));
    let body = &output.stdout[..output.stdout.len() - 1];
    assert!(!body.contains(&b'\n'));
    let value: Value = serde_json::from_slice(body).expect("stdout must be one JSON document");
    assert_eq!(
        serde_json_canonicalizer::to_vec(&value).expect("canonicalizes"),
        body,
        "the result line must be its own RFC 8785 canonicalization"
    );
    value
}

fn error_code(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(2));
    assert_ne!(output.stderr, [] as [u8; 0]);
    let value: Value = serde_json::from_slice(&output.stdout).expect("machine error on stdout");
    assert_eq!(value["protocol"], "engineering-assurance.error/v1");
    assert_eq!(value["capability"], "producer-execute");
    value["code"].as_str().expect("code").to_owned()
}

fn validator(schema: &str) -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(schema).expect("schema is JSON");
    jsonschema::options()
        .build(&schema)
        .expect("published schema compiles")
}

#[trace("FR-029-AC-1")]
#[test]
fn tc_214_valid_request_prints_one_canonical_result_line() {
    let root = tempfile::tempdir().expect("temporary root");
    let value = result_line(&run_request(&request(root.path(), &["emit", "hello"])));
    assert_eq!(
        value["protocol"],
        "engineering-assurance.producer-execution-result/v1"
    );
    assert_eq!(value["producer"]["name"], "rust-fixture-producer");
    assert!(value["timing"]["totalNanos"].is_u64());
    if cfg!(target_os = "linux") {
        assert_eq!(value["state"]["kind"], "completed");
        assert_eq!(value["state"]["observation"]["exitCode"], 0);
        assert_eq!(
            value["process"]["stdout"]["bytes"],
            json!(b"hello".to_vec())
        );
    } else {
        assert_eq!(value["state"]["kind"], "containment_failure");
    }
}

#[cfg(any(target_os = "macos", windows))]
fn native_export_request(root: &Path, arguments: &[&str]) -> Value {
    let mut value = request(root, arguments);
    value["caller"]["kind"] = json!("quire.export");
    value["containment"]["contract"]["kind"] = json!("quire.export-containment");
    value["budget"]["maxOutputArtifacts"] = json!(1);
    value["budget"]["maxOutputBytes"] = json!(64);
    value["outputs"] = json!([{"role":"document","path":"out/document","required":true}]);
    fs::create_dir_all(root.join("out")).expect("native output parent");
    value
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-16", "FR-029-AC-6")]
#[test]
fn native_export_executes_one_producer_and_refuses_unavailable_guarantees() {
    let root = tempfile::tempdir().expect("native capability root");
    let request = native_export_request(root.path(), &["write-exit", "out/document", "0"]);
    let output = run_request(&request);
    let result = result_line(&output);
    assert_eq!(result["state"]["kind"], "completed", "{output:?}");
    assert_eq!(result["artifacts"][0]["path"], "out/document");
    assert_eq!(
        result["artifacts"][0]["byteLength"],
        b"unaccepted output".len()
    );

    let occupied = run_request(&request);
    let result = result_line(&occupied);
    assert_eq!(result["state"], json!({"kind":"refused","reason":"output"}));
    assert!(result["process"].is_null());
    assert!(result["timing"]["executionNanos"].is_null());
    assert!(String::from_utf8_lossy(&occupied.stderr).contains("output"));
    assert_eq!(
        fs::read(root.path().join("out/document")).expect("retained file"),
        b"unaccepted output"
    );

    let mut event = request;
    event["cancellation"] = json!({"kind":"event","authority":"fixture","event_id":"never"});
    let unsupported = run_request(&event);
    let result = result_line(&unsupported);
    assert_eq!(result["state"]["kind"], "containment_failure");
    assert!(result["process"].is_null());
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("cancellation"));
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-16", "FR-029-AC-6")]
#[test]
fn native_export_differentiates_unavailable_producer_and_refused_paths() {
    let root = tempfile::tempdir().expect("native capability root");
    let request = native_export_request(root.path(), &["touch", "out/document"]);
    let root_path = PathBuf::from(request["capabilityRoot"].as_str().expect("absolute root"));

    let mut missing_executable = request.clone();
    missing_executable["producer"]["executable"] = json!(root_path.join("missing-producer.exe"));
    let output = run_request(&missing_executable);
    let result = result_line(&output);
    assert_eq!(result["state"], json!({"kind":"unavailable"}));
    assert!(result["process"].is_null());
    assert!(result["timing"]["executionNanos"].is_null());

    let mut missing_root = request;
    missing_root["capabilityRoot"] = json!(root_path.join("missing-root"));
    let output = run_request(&missing_root);
    let result = result_line(&output);
    assert_eq!(
        result["state"],
        json!({"kind":"refused","reason":"capability_root"})
    );
    assert!(result["process"].is_null());
    assert!(result["timing"]["executionNanos"].is_null());
    assert!(!root.path().join("out/document").exists());
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-17")]
#[test]
fn native_export_retains_only_per_stream_budget_and_enforces_deadline() {
    let root = tempfile::tempdir().expect("native capability root");
    let mut overflow = native_export_request(root.path(), &["emit", "oversize"]);
    overflow["budget"]["maxStdoutBytes"] = json!(4);
    overflow["budget"]["maxStderrBytes"] = json!(12);
    let output = run_request(&overflow);
    let result = result_line(&output);
    assert_eq!(
        result["state"],
        json!({"kind":"failed","reason":{"kind":"stdout_too_large"}}),
        "{output:?}"
    );
    assert_eq!(
        result["process"]["stdout"],
        json!({"bytes":b"over","truncated":true})
    );
    assert_eq!(result["artifacts"], json!([]));

    let mut timeout = native_export_request(root.path(), &["wait", "10000"]);
    timeout["budget"]["timeoutMillis"] = json!(500);
    let output = run_request(&timeout);
    let result = result_line(&output);
    assert_eq!(result["state"]["kind"], "timed_out", "{output:?}");
    assert!(
        result["timing"]["executionNanos"]
            .as_u64()
            .expect("execution duration")
            < 1_500_000_000
    );
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-16")]
#[test]
fn native_export_retains_an_immutable_output() {
    use std::io::Read as _;

    use engineering_assurance::producer_execution::{
        CancellationToken, MalformedResponse, OutputArtifact, ProducerExecutionRequest,
        ProducerExecutor, ProducerResponseAdapter, ResponseBinding,
    };

    struct Adapter(ResponseBinding);

    impl ProducerResponseAdapter for Adapter {
        type Observation = ();

        fn binding(&self) -> &ResponseBinding {
            &self.0
        }

        fn decode(
            &self,
            _process: &ProcessEvidence,
            _artifacts: &[OutputArtifact],
        ) -> Result<(), MalformedResponse> {
            Ok(())
        }
    }

    let root = tempfile::tempdir().expect("native capability root");
    let request = ProducerExecutionRequest::from_retained_value(&native_export_request(
        root.path(),
        &["write-exit", "out/document", "0"],
    ))
    .expect("native request");
    let executor = ProducerExecutor::new(1).expect("one concurrent producer");
    #[cfg(target_os = "macos")]
    {
        let mut diagnostic = None;
        let declined = executor
            .execute_with_platform_diagnostic(
                &request,
                &CancellationToken::new(request.cancellation.clone()),
                &Adapter(request.response.clone()),
                &mut diagnostic,
            )
            .expect("native request is valid");
        assert!(matches!(
            declined.state,
            ProducerExecutionState::ContainmentFailure
        ));
        assert!(declined.process.is_none());
        assert!(declined.timing.execution_nanos.is_none());
        assert!(diagnostic.is_some_and(|detail| detail.contains("native CLI directory bootstrap")));
    }
    #[cfg(target_os = "macos")]
    let executor = executor.with_macos_export_launcher(Some(
        fs::canonicalize(test_tool(
            "EA_PRODUCER_TEST_CLI",
            env!("CARGO_BIN_EXE_engineering-assurance"),
        ))
        .expect("trusted export bootstrap"),
    ));
    let result = executor
        .execute(
            &request,
            &CancellationToken::new(request.cancellation.clone()),
            &Adapter(request.response.clone()),
        )
        .expect("native request executes");
    let [artifact] = result.artifacts.as_slice() else {
        panic!("expected a retained output: {:?}", result.state);
    };
    let replacement = fs::write(root.path().join("out/document"), b"changed");
    #[cfg(windows)]
    assert!(
        replacement.is_err(),
        "Windows must block writes while the retained handle exists"
    );
    #[cfg(target_os = "macos")]
    replacement.expect("replacing macOS source does not affect detached output");

    let expected = b"unaccepted output";
    let mut first = artifact.try_reader().expect("first retained output reader");
    assert!(first.write_all(b"changed").is_err());
    let mut prefix = [0; 3];
    first.read_exact(&mut prefix).expect("first output prefix");
    assert_eq!(prefix, expected[..3]);

    let mut second = artifact
        .try_reader()
        .expect("second retained output reader");
    drop(result);
    #[cfg(windows)]
    assert!(fs::write(root.path().join("out/document"), b"changed").is_err());
    let mut all = Vec::new();
    second
        .read_to_end(&mut all)
        .expect("independent retained output");
    assert_eq!(all, expected);

    let mut suffix = Vec::new();
    first
        .read_to_end(&mut suffix)
        .expect("remaining retained output");
    assert_eq!(suffix, expected[3..]);
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-16")]
#[test]
fn native_export_delivers_the_exact_explicit_environment() {
    let root = tempfile::tempdir().expect("native capability root");
    let mut request = native_export_request(root.path(), &["environment"]);
    let explicit = r#"a literal value with "quotes" and \slashes"#;
    request["environment"] = json!({"ONLY":explicit});
    request["outputs"][0]["required"] = json!(false);
    let output = run_request(&request);
    let result = result_line(&output);
    assert_eq!(result["state"]["kind"], "completed", "{output:?}");
    let captured: Vec<u8> = serde_json::from_value(result["process"]["stdout"]["bytes"].clone())
        .expect("environment fixture stdout");
    assert_eq!(
        String::from_utf8(captured).expect("UTF-8"),
        format!("ONLY={explicit}\n")
    );

    #[cfg(windows)]
    {
        request["environment"]["only"] = json!("different value");
        let ambiguous = run_request(&request);
        let result = result_line(&ambiguous);
        assert_eq!(result["state"]["kind"], "containment_failure");
        assert!(result["process"].is_null());
        assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("environment names"));
    }
}

#[cfg(target_os = "macos")]
#[trace("FR-019-AC-17")]
#[test]
fn macos_export_profile_denies_child_creation() {
    let root = tempfile::tempdir().expect("native capability root");
    let mut request =
        native_export_request(root.path(), &["spawn-child", "out/started", "out/finished"]);
    request["environment"] = json!({"EA_FIXTURE_EXECUTABLE": fixture()});
    let output = run_request(&request);
    let result = result_line(&output);
    assert_eq!(result["state"]["kind"], "failed", "{output:?}");
    let error: Vec<u8> = serde_json::from_value(result["process"]["stderr"]["bytes"].clone())
        .expect("fixture stderr");
    assert!(String::from_utf8_lossy(&error).contains("cannot spawn fixture child"));
    assert!(!root.path().join("out/started").exists());
    assert!(!root.path().join("out/finished").exists());
}

#[cfg(any(target_os = "macos", windows))]
#[trace("FR-019-AC-16")]
#[test]
fn native_export_refuses_linked_output_parents_before_launch() {
    let root = tempfile::tempdir().expect("native capability root");
    let outside = tempfile::tempdir().expect("isolated link destination");
    let request = native_export_request(root.path(), &["touch", "out/document"]);
    fs::remove_dir(root.path().join("out")).expect("remove empty output parent");
    #[cfg(target_os = "macos")]
    let link = std::os::unix::fs::symlink(outside.path(), root.path().join("out"));
    #[cfg(windows)]
    let link = std::os::windows::fs::symlink_dir(outside.path(), root.path().join("out"));
    #[cfg(windows)]
    if link
        .as_ref()
        .is_err_and(|error| error.raw_os_error() == Some(1314))
    {
        eprintln!("directory symlinks require Windows developer mode or symlink privilege");
        return;
    }
    link.expect("install test link");
    let output = run_request(&request);
    let result = result_line(&output);
    assert_eq!(result["state"], json!({"kind":"refused","reason":"output"}));
    assert!(result["process"].is_null());
    assert!(String::from_utf8_lossy(&output.stderr).contains("output parent"));
    assert!(!outside.path().join("document").exists());
}

#[cfg(windows)]
#[trace("FR-019-AC-16")]
#[test]
fn windows_export_refuses_aliased_device_names_before_launch() {
    let root = tempfile::tempdir().expect("native capability root");
    for name in ["out/COM0", "out/lpt0.txt"] {
        let mut request = native_export_request(root.path(), &["touch", "out/document"]);
        request["outputs"][0]["path"] = json!(name);
        assert_eq!(
            error_code(&run_request(&request)),
            "producer_execute_request_structure_invalid"
        );
        assert!(!root.path().join("out/document").exists());
    }
}

#[trace("FR-029-AC-2")]
#[test]
fn tc_215_bad_requests_yield_typed_errors_without_launching() {
    let root = tempfile::tempdir().expect("temporary root");
    let marker = root.path().join("launched");
    let touch = marker.display().to_string();

    assert_eq!(
        error_code(&run(&["--request", "{not json"])),
        "producer_execute_request_unreadable"
    );

    let mut unknown = request(root.path(), &["touch", &touch]);
    unknown["surprise"] = json!(true);
    assert_eq!(
        error_code(&run_request(&unknown)),
        "producer_execute_request_invalid"
    );

    let mut wrong_type = request(root.path(), &["touch", &touch]);
    wrong_type["budget"]["timeoutMillis"] = json!("soon");
    assert_eq!(
        error_code(&run_request(&wrong_type)),
        "producer_execute_request_invalid"
    );

    let mut relative_root = request(root.path(), &["touch", &touch]);
    relative_root["capabilityRoot"] = json!("relative-capability");
    assert_eq!(
        error_code(&run_request(&relative_root)),
        "producer_execute_request_structure_invalid"
    );

    let mut over_limit = request(root.path(), &["touch", &touch]);
    over_limit["budget"]["timeoutMillis"] = json!(86_400_001_u64);
    assert_eq!(
        error_code(&run_request(&over_limit)),
        "producer_execute_request_structure_invalid"
    );

    let mut protocol = request(root.path(), &["touch", &touch]);
    protocol["protocol"] = json!("engineering-assurance.producer-execution-request/v2");
    assert_eq!(
        error_code(&run_request(&protocol)),
        "producer_execute_request_structure_invalid"
    );

    assert!(
        !marker.exists(),
        "no producer may launch on a refused request"
    );
}

#[trace("FR-029-AC-3")]
#[test]
fn tc_216_non_completed_states_are_results_at_exit_zero() {
    let root = tempfile::tempdir().expect("temporary root");
    let marker = root.path().join("launched");

    let mut foreign = request(root.path(), &["touch", &marker.display().to_string()]);
    foreign["response"]["adapter"]["kind"] = json!("consumer.adapter");
    let value = result_line(&run_request(&foreign));
    assert_eq!(value["state"]["kind"], "refused");
    assert_eq!(value["state"]["reason"], "adapter_binding");
    assert!(!marker.exists());

    let mut missing = request(root.path(), &["emit", "x"]);
    missing["producer"]["executable"] = json!(root.path().join("absent").display().to_string());
    let state = result_line(&run_request(&missing))["state"]["kind"].clone();
    assert!(
        state == "unavailable" || state == "containment_failure",
        "unexpected state {state}"
    );

    if cfg!(target_os = "linux") {
        let mut slow = request(root.path(), &["wait", "60000"]);
        slow["budget"]["timeoutMillis"] = json!(100);
        assert_eq!(
            result_line(&run_request(&slow))["state"]["kind"],
            "timed_out"
        );
    }
}

#[trace("FR-029-AC-4")]
#[test]
fn tc_217_published_schemas_are_printed_and_enforced() {
    for (kind, published) in [("request", REQUEST_SCHEMA), ("result", RESULT_SCHEMA)] {
        let output = run(&["--schema", kind]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, published.as_bytes());
    }

    let root = tempfile::tempdir().expect("temporary root");
    let good = request(root.path(), &["emit", "x"]);
    let request_schema = validator(REQUEST_SCHEMA);
    assert!(request_schema.is_valid(&good));
    for field in good.as_object().expect("object").keys() {
        let mut mutant = good.clone();
        mutant.as_object_mut().expect("object").remove(field);
        assert!(
            !request_schema.is_valid(&mutant),
            "{field} must be required"
        );
    }
    let mut unknown = good.clone();
    unknown["surprise"] = json!(1);
    assert!(!request_schema.is_valid(&unknown));
    let mut protocol = good.clone();
    protocol["protocol"] = json!("other/v1");
    assert!(!request_schema.is_valid(&protocol));

    let result_schema = validator(RESULT_SCHEMA);
    let result = result_line(&run_request(&good));
    assert!(result_schema.is_valid(&result), "{result}");
    let mut state = result.clone();
    state["state"] = json!({"kind": "invented"});
    assert!(!result_schema.is_valid(&state));
}

#[trace("FR-029-AC-5")]
#[test]
fn tc_218_binary_runs_from_an_unrelated_directory_with_empty_environment() {
    let root = tempfile::tempdir().expect("temporary root");
    let elsewhere = tempfile::tempdir().expect("unrelated directory");
    let body = request(root.path(), &["emit", "ok"]).to_string();
    let mut child = Command::new(test_tool(
        "EA_PRODUCER_TEST_CLI",
        env!("CARGO_BIN_EXE_engineering-assurance"),
    ))
    .args(["producer-execute", "--request", "-"])
    .current_dir(elsewhere.path())
    .env_clear()
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body.as_bytes())
        .expect("request must be writable");
    let output = child.wait_with_output().expect("CLI must terminate");
    let value = result_line(&output);
    assert_eq!(
        value["protocol"],
        "engineering-assurance.producer-execution-result/v1"
    );
}

/// Serializes results with the real library encoder so the `completed` and
/// `failed` shapes are checked against the published schema on every host.
#[trace("FR-029-AC-4")]
#[test]
fn tc_217_result_schema_accepts_completed_and_failed_serializer_output() {
    let result_schema = validator(RESULT_SCHEMA);
    let process = || ProcessEvidence {
        terminal_status: Some(TerminalStatus::ExitCode(0)),
        stdout: CapturedStream {
            bytes: b"hello".to_vec(),
            truncated: false,
        },
        stderr: CapturedStream {
            bytes: Vec::new(),
            truncated: false,
        },
    };
    let result = |state| ProducerExecutionResult {
        protocol: "engineering-assurance.producer-execution-result/v1",
        producer: ProducerDescriptor {
            name: "p".to_owned(),
            version: "1".to_owned(),
            executable: "/bin/p".to_owned(),
        },
        cancellation_event: None,
        timing: ExecutionTiming {
            preflight_nanos: 1,
            execution_nanos: Some(2),
            total_nanos: 3,
        },
        observed_host: None,
        process: Some(process()),
        artifacts: Vec::new(),
        state,
    };
    let completed = result(ProducerExecutionState::Completed {
        observation: json!({"exitCode": 0}),
    });
    let failed = result(ProducerExecutionState::<Value>::Failed {
        reason: ExecutionFailure::ExitCode(3),
    });
    for document in [completed.canonical_bytes(), failed.canonical_bytes()] {
        let value: Value = serde_json::from_slice(&document.expect("canonical")).expect("json");
        assert!(result_schema.is_valid(&value), "{value}");
    }
}

#[trace("FR-029-AC-2")]
#[test]
fn tc_215_oversized_stdin_request_is_unreadable() {
    let mut child = Command::new(test_tool(
        "EA_PRODUCER_TEST_CLI",
        env!("CARGO_BIN_EXE_engineering-assurance"),
    ))
    .args(["producer-execute", "--request", "-"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("CLI must start");
    let mut stdin = child.stdin.take().expect("stdin");
    // The CLI stops reading at its limit, so a write error after that is expected.
    let _ = stdin.write_all(&vec![b' '; 8 * 1024 * 1024 + 1024]);
    drop(stdin);
    let output = child.wait_with_output().expect("CLI must terminate");
    assert_eq!(error_code(&output), "producer_execute_request_unreadable");
}
