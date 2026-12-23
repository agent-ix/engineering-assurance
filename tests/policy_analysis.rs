// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Requests, classification and documents of the policy analysis (FR-115, FR-117).

use engineering_assurance::{
    policy_analysis::{
        AnalysisResult, Guard, Observation, PolicyFiles, Primitive, QuestionResult, QuestionSet,
        RequestEnvironment, RequestProfile, Tool, Tools, Verdict, classify, diagnostic,
        environment_guard, question_guard, translated_schema,
    },
    policy_change_impact::{MAX_ENVIRONMENTS, SchemaEnvironmentsError, schema_environments},
    producer_execution::{
        CapturedStream, ExecutionFailure, ExecutionRefusal, MAX_STREAM_BYTES, ProcessEvidence,
        ProducerExecutionRequest, ProducerExecutionState, TerminalStatus,
    },
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

const REQUEST_SCHEMA: &str =
    include_str!("../src/producer_execute_schemas/producer-execution-request-v1.schema.json");
const RECORDED: &str = include_str!("fixtures/cedar_analysis/recorded.json");
const ENVIRONMENT: &str = "--principal-type ClinicApp::User --action ClinicApp::Action::\"view\" \
                           --resource-type ClinicApp::Document";
const HELD: &str = "✓ Policy sets are disjoint: VERIFIED\n";

type State = ProducerExecutionState<()>;
const COMPLETED: State = State::Completed { observation: () };

fn environment() -> RequestEnvironment {
    RequestEnvironment {
        principal_type: "ClinicApp::User".to_owned(),
        action: "ClinicApp::Action::\"view\"".to_owned(),
        resource_type: "ClinicApp::Document".to_owned(),
    }
}

fn tools() -> Tools {
    Tools {
        cedar: "/opt/tools/cedar".to_owned(),
        cedar_version: "4.14.1".to_owned(),
        cvc5: "/opt/tools/cvc5".to_owned(),
        cvc5_version: "1.3.1".to_owned(),
    }
}

fn process(exit: i32, stdout: &str, stderr: &str) -> ProcessEvidence {
    let stream = |text: &str| CapturedStream {
        bytes: text.as_bytes().to_vec(),
        truncated: false,
    };
    ProcessEvidence {
        terminal_status: Some(TerminalStatus::ExitCode(exit)),
        stdout: stream(stdout),
        stderr: stream(stderr),
    }
}

fn verdict(primitive: Primitive, exit: i32, stdout: &str, stderr: &str) -> Verdict {
    classify(primitive, &COMPLETED, Some(&process(exit, stdout, stderr))).verdict
}

/// What the real Cedar CLI printed for one recorded call.
fn recorded(solver: &str, schema: &str, call: &str) -> ProcessEvidence {
    let recorded: Value = serde_json::from_str(RECORDED).expect("recorded output");
    let key = format!(
        "cedar symcc {solver} {ENVIRONMENT} {schema} --schema-format cedar --counterexample {call}"
    );
    let output = recorded
        .get(&key)
        .unwrap_or_else(|| panic!("no recorded output for {key}"));
    process(
        i32::try_from(output["exit"].as_i64().expect("exit")).expect("exit code"),
        output["stdout"].as_str().expect("stdout"),
        output["stderr"].as_str().expect("stderr"),
    )
}

fn assert_published_schema(request: &ProducerExecutionRequest) -> Value {
    request.validate().expect("structurally valid request");
    let request = serde_json::to_value(request).expect("request JSON");
    let schema: Value = serde_json::from_str(REQUEST_SCHEMA).expect("schema is JSON");
    let validator = jsonschema::options()
        .build(&schema)
        .expect("schema compiles");
    assert!(validator.is_valid(&request), "{request}");
    request
}

/// The ordered arguments, with an artifact binding written as `<role>`.
fn arguments(request: &Value) -> String {
    let arguments = request["arguments"].as_array().expect("arguments");
    let words: Vec<_> = arguments
        .iter()
        .map(|argument| match argument["kind"].as_str() {
            Some("literal") => argument["value"].as_str().expect("value").to_owned(),
            Some("input_artifact") => format!("<{}>", argument["role"].as_str().expect("role")),
            other => panic!("unexpected argument kind {other:?}"),
        })
        .collect();
    words.join(" ")
}

#[trace("FR-117-AC-1", "FR-117-AC-4")]
#[test]
#[allow(clippy::too_many_lines)]
fn each_symbolic_request_has_the_exact_fixed_profile() {
    let tools = tools();
    let profile = RequestProfile {
        tools: &tools,
        capability_root: "/private/capability",
    };
    let one = PolicyFiles::One("inputs/policies.cedar");
    let two = PolicyFiles::Two("inputs/policies1.cedar", "inputs/policies2.cedar");
    let one_inputs = json!([
        {"role": "policies", "path": "inputs/policies.cedar"},
        {"role": "schema", "path": "inputs/schema.cedarschema"}
    ]);
    let two_inputs = json!([
        {"role": "policies1", "path": "inputs/policies1.cedar"},
        {"role": "policies2", "path": "inputs/policies2.cedar"},
        {"role": "schema", "path": "inputs/schema.cedarschema"}
    ]);
    let pair = "--policies1 <policies1> --policies2 <policies2>";
    for (primitive, policies, tail, inputs) in [
        (
            Primitive::AlwaysDenies,
            one,
            "always-denies --policies <policies>".to_owned(),
            one_inputs,
        ),
        (
            Primitive::Disjoint,
            two,
            format!("disjoint {pair}"),
            two_inputs.clone(),
        ),
        (
            Primitive::Equivalent,
            two,
            format!("equivalent {pair}"),
            two_inputs.clone(),
        ),
        (
            Primitive::Implies,
            two,
            format!("implies {pair}"),
            two_inputs,
        ),
    ] {
        let request = profile.symbolic_analysis(
            primitive,
            &environment(),
            policies,
            "inputs/schema.cedarschema",
        );
        let request = assert_published_schema(&request);
        assert_eq!(
            arguments(&request),
            format!(
                "symcc --cvc5-path /opt/tools/cvc5 {ENVIRONMENT} --schema <schema> \
                 --schema-format cedar --counterexample {tail}"
            )
        );
        assert_eq!(
            request,
            json!({
                "protocol": "engineering-assurance.producer-execution-request/v1",
                "producer": {
                    "name": "cedar",
                    "version": "4.14.1",
                    "executable": "/opt/tools/cedar"
                },
                "caller": {
                    "kind": "engineering-assurance.authorization-policy-analysis",
                    "version": "1"
                },
                "procedure": "direct",
                "capabilityRoot": "/private/capability",
                "arguments": request["arguments"],
                "environment": {
                    "HOME": "/private/capability/out/home",
                    "XDG_CONFIG_HOME": "/private/capability/out/config",
                    "TMPDIR": "/private/capability/out/tmp"
                },
                "inputs": inputs,
                "stdin": {"kind": "null"},
                "outputs": [],
                "containment": {
                    "profile": "process-group-v1",
                    "contract": {
                        "kind": "engineering-assurance.cedar-containment",
                        "version": "1"
                    }
                },
                "cancellation": {"kind": "disabled"},
                "budget": {
                    "timeoutMillis": 120_000,
                    "maxStdoutBytes": 1_048_576,
                    "maxStderrBytes": 65_536,
                    "maxInputBytes": 8_388_608,
                    "maxOutputArtifacts": 0,
                    "maxOutputBytes": 0,
                    "maxDescendants": 1,
                    "maxConcurrency": 1
                },
                "response": {
                    "protocol": {
                        "kind": "engineering-assurance.process-evidence",
                        "version": "1"
                    },
                    "adapter": {
                        "kind": "engineering-assurance.cli-process-evidence-adapter",
                        "version": "1"
                    },
                    "exitCodes": {"kind": "exact", "codes": [0, 1, 2]}
                }
            })
        );
    }
}

#[trace("FR-117-AC-1")]
#[test]
fn the_schema_translation_has_its_exact_profile() {
    let tools = tools();
    let profile = RequestProfile {
        tools: &tools,
        capability_root: "/private/capability",
    };
    let request = assert_published_schema(&profile.schema_translation("inputs/schema.cedarschema"));
    assert_eq!(
        arguments(&request),
        "translate-schema --direction cedar-to-json-with-resolved-types --schema <schema>"
    );
    assert_eq!(
        request["inputs"],
        json!([{"role": "schema", "path": "inputs/schema.cedarschema"}])
    );
    assert_eq!(request["response"]["exitCodes"]["codes"], json!([0, 1]));
    // The translation is longer than the schema; a version line is not.
    assert_eq!(request["budget"]["maxStdoutBytes"], json!(MAX_STREAM_BYTES));
    let version = assert_published_schema(&profile.version(Tool::Cedar));
    assert_eq!(version["budget"]["maxStdoutBytes"], json!(1_048_576));
}

#[trace("FR-116-AC-14")]
#[test]
fn a_schema_allows_the_combinations_of_each_action() {
    let action = |principals: Value, resources: Value| json!({"appliesTo": {"principalTypes": principals, "resourceTypes": resources}});
    let schema = json!({
        "": {
            "entityTypes": {"Guest": {}},
            "actions": {"open": action(json!(["Guest"]), json!(["Clinic::Chart"]))}
        },
        "Clinic": {
            "entityTypes": {"User": {}, "Staff": {}, "Chart": {}},
            "actions": {
                "view": action(json!(["User", "Clinic::Staff", "Guest"]), json!(["Chart"])),
                r#"say "a\b""#: action(json!(["User"]), json!(["Chart"])),
                "group": {},
                "nobody": action(json!([]), json!(["Chart"]))
            }
        }
    });
    let environments = schema_environments(schema.to_string().as_bytes()).expect("environments");
    let seen: Vec<_> = environments
        .iter()
        .map(|environment| {
            (
                environment.principal_type.as_str(),
                environment.action.as_str(),
                environment.resource_type.as_str(),
            )
        })
        .collect();
    let view = "Clinic::Action::\"view\"";
    assert_eq!(
        seen,
        [
            ("Clinic::Staff", view, "Clinic::Chart"),
            (
                "Clinic::User",
                r#"Clinic::Action::"say \"a\\b\"""#,
                "Clinic::Chart"
            ),
            ("Clinic::User", view, "Clinic::Chart"),
            ("Guest", "Action::\"open\"", "Clinic::Chart"),
            ("Guest", view, "Clinic::Chart"),
        ]
    );
}

#[trace("FR-116-AC-14")]
#[test]
fn a_schema_with_too_many_environments_is_refused() {
    let schema = |principals: usize| {
        let types: Vec<_> = (0..principals).map(|number| format!("T{number}")).collect();
        json!({"": {"entityTypes": {}, "actions": {
            "view": {"appliesTo": {"principalTypes": types, "resourceTypes": ["Chart"]}}
        }}})
        .to_string()
    };
    let most = schema_environments(schema(MAX_ENVIRONMENTS).as_bytes()).expect("the most");
    assert_eq!(most.len(), MAX_ENVIRONMENTS);
    assert!(matches!(
        schema_environments(schema(MAX_ENVIRONMENTS + 1).as_bytes()),
        Err(SchemaEnvironmentsError::TooMany)
    ));
    assert!(matches!(
        schema_environments(b"namespace Clinic {}"),
        Err(SchemaEnvironmentsError::Unreadable(_))
    ));
}

#[trace("FR-116-AC-15")]
#[test]
fn a_translation_that_did_not_complete_keeps_its_category() {
    let printed = process(0, "{}", "a warning");
    assert_eq!(
        translated_schema(&COMPLETED, Some(&printed)),
        Ok(&b"{}"[..])
    );
    let failed = process(1, "", "type is not defined");
    for (state, verdict) in [
        (COMPLETED, Verdict::AnalysisFailed),
        (State::TimedOut, Verdict::TimedOut),
        (State::Unavailable, Verdict::Unavailable),
    ] {
        let observation = translated_schema(&state, Some(&failed)).expect_err("no schema");
        assert_eq!(observation.verdict, verdict);
        assert_eq!(observation.stderr_excerpt, "type is not defined");
    }

    let mut cut_off = process(0, "{\"ClinicApp\": {", "");
    cut_off.stdout.truncated = true;
    let state = State::Failed {
        reason: ExecutionFailure::StdoutTooLarge,
    };
    let observation = translated_schema(&state, Some(&cut_off)).expect_err("no schema");
    assert_eq!(observation.verdict, Verdict::AnalysisFailed);
    assert_eq!(
        observation.stderr_excerpt,
        "the schema that Cedar translated to JSON is larger than 8388608 bytes"
    );
}

#[trace("FR-117-AC-9", "FR-117-AC-10")]
#[test]
fn the_guard_and_version_requests_have_their_exact_profile() {
    let tools = tools();
    let profile = RequestProfile {
        tools: &tools,
        capability_root: "/private/capability",
    };
    let guard =
        profile.environment_guard("inputs/policies.cedar", "inputs/schema.cedarschema.json");
    let guard = assert_published_schema(&guard);
    assert_eq!(
        arguments(&guard),
        "validate --deny-warnings --policies <policies> --policy-format cedar \
         --schema <schema> --schema-format json"
    );
    assert_eq!(guard["response"]["exitCodes"]["codes"], json!([0, 1, 3]));
    for (tool, name, version, path) in [
        (Tool::Cedar, "cedar", "4.14.1", "/opt/tools/cedar"),
        (Tool::Cvc5, "cvc5", "1.3.1", "/opt/tools/cvc5"),
    ] {
        let request = assert_published_schema(&profile.version(tool));
        assert_eq!(arguments(&request), "--version");
        assert_eq!(
            request["producer"],
            json!({"name": name, "version": version, "executable": path})
        );
        assert_eq!(request["inputs"], json!([]));
        assert_eq!(request["response"]["exitCodes"]["codes"], json!([0]));
    }
}

#[trace("FR-117-AC-9")]
#[test]
fn a_reported_version_is_one_whole_token() {
    let cvc5 = "This is cvc5 version 1.3.1 [git ea1b484 on branch HEAD]\nmore\n";
    assert_eq!(Tool::Cvc5.reported_version(cvc5.as_bytes()), Some("1.3.1"));
    let cedar = b"cedar-policy-cli 4.14.10\n";
    assert_eq!(Tool::Cedar.reported_version(cedar), Some("4.14.10"));
    assert_eq!(Tool::Cedar.reported_version(cvc5.as_bytes()), None);
    assert_eq!(Tool::Cedar.reported_version(b""), None);
    assert_eq!(Tool::Cedar.reported_version(b"cedar-policy-cli \n"), None);
}

#[trace("FR-117-AC-9")]
#[test]
fn only_a_completed_run_that_names_a_release_establishes_a_version() {
    let banner = "cedar-policy-cli 4.14.1\n";
    let clean = process(0, banner, "");
    let killed = ProcessEvidence {
        terminal_status: Some(TerminalStatus::Signal(9)),
        ..clean.clone()
    };
    let failed = process(1, banner, "broken");
    let silent = process(0, "", "");
    assert_eq!(
        Tool::Cedar.established_version(&COMPLETED, Some(&clean)),
        Ok("4.14.1")
    );
    for (state, evidence, shown) in [
        (State::Unavailable, None, ""),
        (State::TimedOut, Some(&clean), banner),
        (
            State::Failed {
                reason: ExecutionFailure::ExitCode(1),
            },
            Some(&failed),
            "broken",
        ),
        (COMPLETED, Some(&failed), "broken"),
        (COMPLETED, Some(&killed), banner),
        (COMPLETED, Some(&silent), ""),
        (COMPLETED, None, ""),
    ] {
        assert_eq!(
            Tool::Cedar.established_version(&state, evidence),
            Err(Observation {
                verdict: Verdict::Unavailable,
                exit_code: None,
                counterexample: None,
                stdout_excerpt: String::new(),
                stderr_excerpt: shown.to_owned(),
            }),
            "{state:?}"
        );
    }
}

#[trace("FR-115-AC-2", "FR-115-AC-3")]
#[test]
fn only_the_exact_verdict_of_the_asked_primitive_is_read() {
    let plain = "plain.cedarschema";
    let held = recorded("solver", plain, "disjoint alice.cedar bob.cedar");
    assert_eq!(held.stdout.bytes, HELD.as_bytes());
    let observation = classify(Primitive::Disjoint, &COMPLETED, Some(&held));
    assert_eq!(observation.verdict, Verdict::Holds);
    assert_eq!(observation.exit_code, Some(0));

    let failed = recorded(
        "solver",
        "attributes.cedarschema",
        "disjoint approved.cedar approved.cedar",
    );
    let stdout = String::from_utf8(failed.stdout.bytes.clone()).expect("UTF-8");
    let observation = classify(Primitive::Disjoint, &COMPLETED, Some(&failed));
    assert_eq!(observation.verdict, Verdict::DoesNotHold);
    let witness = observation.counterexample.expect("counterexample");
    assert!(witness.contains("{\n    approved: true,\n  },\n"));
    assert!(stdout.ends_with(&witness));

    for primitive in [
        Primitive::AlwaysDenies,
        Primitive::Equivalent,
        Primitive::Implies,
    ] {
        for stdout in [HELD, &stdout] {
            assert_eq!(
                verdict(primitive, 0, stdout, ""),
                Verdict::UnrecognizedOutput,
                "{primitive:?}"
            );
        }
    }

    let marker = "✗ Policy sets are disjoint: DOES NOT HOLD\n  Counterexample found:\n";
    let malformed = [
        String::new(),
        HELD.trim_end().to_owned(),
        HELD.repeat(2),
        format!("{HELD}\n"),
        format!(" {HELD}"),
        format!("\u{1b}[32m{HELD}"),
        HELD.replace('\n', "\r\n"),
        HELD.replace("VERIFIED", "verified"),
        format!("{HELD}{stdout}"),
        format!("{stdout}{HELD}"),
        format!("{stdout}\n"),
        stdout.trim_end().to_owned(),
        stdout.replace("  Counterexample found:\n", ""),
        stdout.replace("context: {}\n", ""),
        stdout.replace("context: {}\n", "context: \n"),
        stdout.replace("entities: [\n", "entities:\n"),
        stdout.replace(", resource: ", " "),
        stdout.replace("\n]\n", "\n"),
        stdout.replace("\n]\n", "\n]\n]\n"),
        marker.to_owned(),
        format!("{marker}principal: a, action: b, resource: c\ncontext: {{}}\nentities: [\n]\n"),
        format!("{marker}principal: a, action: b, resource: c\ncontext: {{}}\nentities: [\n\n]\n"),
    ];
    for output in malformed {
        assert_eq!(
            verdict(Primitive::Disjoint, 0, &output, ""),
            Verdict::UnrecognizedOutput,
            "{output:?}"
        );
    }
}

#[trace("FR-115-AC-4", "FR-115-AC-10", "FR-117-AC-5")]
#[test]
fn a_run_that_did_not_complete_cleanly_never_holds() {
    let clean = process(0, HELD, "");
    let killed = ProcessEvidence {
        terminal_status: Some(TerminalStatus::Signal(9)),
        ..clean.clone()
    };
    for (state, evidence, expected) in [
        (State::Unavailable, None, Verdict::Unavailable),
        (State::TimedOut, Some(&clean), Verdict::TimedOut),
        (
            State::Failed {
                reason: ExecutionFailure::ExitCode(0),
            },
            Some(&clean),
            Verdict::AnalysisFailed,
        ),
        (
            State::Refused {
                reason: ExecutionRefusal::Input,
            },
            None,
            Verdict::AnalysisFailed,
        ),
        (
            State::MalformedResponse,
            Some(&clean),
            Verdict::AnalysisFailed,
        ),
        (
            State::ContainmentFailure,
            Some(&clean),
            Verdict::AnalysisFailed,
        ),
        (State::Cancelled, Some(&clean), Verdict::AnalysisFailed),
        (COMPLETED, Some(&killed), Verdict::AnalysisFailed),
        (COMPLETED, None, Verdict::AnalysisFailed),
    ] {
        let observation = classify(Primitive::Disjoint, &state, evidence);
        assert_eq!(observation.verdict, expected, "{state:?}");
        assert_eq!(observation.exit_code, None, "{state:?}");
        assert!(!matches!(
            environment_guard(&state, evidence),
            Guard::Admitted | Guard::Refused
        ));
        assert!(matches!(
            question_guard(&state, evidence),
            Guard::Undecided(found) if found.verdict == expected
        ));
    }

    for (exit, stdout, stderr, expected) in [
        (1, HELD, "", Verdict::AnalysisFailed),
        (2, HELD, "", Verdict::AnalysisFailed),
        (0, HELD, "\n", Verdict::AnalysisFailed),
        (
            2,
            "",
            "error: unexpected argument '--cvc5-path' found\n",
            Verdict::Unavailable,
        ),
        (
            2,
            "",
            "error: unexpected argument '--schema' found\n",
            Verdict::AnalysisFailed,
        ),
        (
            0,
            HELD,
            "error: unexpected argument '--cvc5-path' found\n",
            Verdict::AnalysisFailed,
        ),
    ] {
        assert_eq!(
            verdict(Primitive::Disjoint, exit, stdout, stderr),
            expected,
            "{exit} {stderr:?}"
        );
    }

    let missing = recorded(
        "no-solver",
        "plain.cedarschema",
        "disjoint alice.cedar bob.cedar",
    );
    let observation = classify(Primitive::Disjoint, &COMPLETED, Some(&missing));
    assert_eq!(observation.verdict, Verdict::Unavailable);
    assert_eq!(observation.exit_code, Some(1));
    let styled = "\u{1b}[31m×\u{1b}[0m Analysis failed\n  ├─▶ CVC5 solver not\n  │ found or \
                  failed to\n  │ start at '/opt/absent/cvc5'\n";
    assert_eq!(
        verdict(Primitive::Disjoint, 1, "", styled),
        Verdict::Unavailable
    );
}

#[trace("FR-115-AC-14")]
#[test]
fn a_warning_beside_a_verified_line_is_a_failed_analysis() {
    let schema = "plain.cedarschema";
    for (primitive, call, wrapped) in [
        (
            Primitive::Disjoint,
            "disjoint alice-and-template.cedar bob.cedar",
            "first policy set contains 1 policy template(s), which will be ignored by\n  │ analysis",
        ),
        (
            Primitive::Equivalent,
            "equivalent alice.cedar alice-and-template.cedar",
            "second policy set contains 1 policy template(s), which will be ignored by\n  │ analysis",
        ),
    ] {
        let evidence = recorded("solver", schema, call);
        let stdout = String::from_utf8(evidence.stdout.bytes.clone()).expect("UTF-8");
        assert!(stdout.ends_with(": VERIFIED\n"), "{stdout}");
        let observation = classify(primitive, &COMPLETED, Some(&evidence));
        assert_eq!(observation.verdict, Verdict::AnalysisFailed);
        assert!(observation.stderr_excerpt.contains(wrapped));
    }
}

#[trace("FR-117-AC-3")]
#[test]
fn an_excerpt_is_cut_at_a_character_boundary() {
    let text = "é".repeat(3000);
    let observation = classify(
        Primitive::Disjoint,
        &COMPLETED,
        Some(&process(1, &format!("a{text}"), &text)),
    );
    assert_eq!(observation.stdout_excerpt.len(), 4095);
    assert_eq!(observation.stderr_excerpt.len(), 4096);
    assert!(text.starts_with(&observation.stderr_excerpt));
    assert_eq!(diagnostic(Some(&process(3, &text, ""))).len(), 4096);
}

fn question_set() -> Value {
    let environment = serde_json::to_value(environment()).expect("environment");
    json!({
        "schema": "authorization-policy-analysis-question-set/v1",
        "status": "ready",
        "policy_path": "inputs/application.cedar",
        "schema_path": "inputs/schema.cedarschema",
        "source_policy_path": "authz/app.cedar",
        "source_schema_path": "authz/schema.cedarschema",
        "environments": [environment],
        "change_impact_bindings": [],
        "questions": [
            {
                "id": "never-permits:ROLE-billing:view:ASSET-record",
                "kind": "never_permits",
                "role_id": "ROLE-billing",
                "asset_id": "ASSET-record",
                "verb": "view",
                "request_env": environment,
                "policies2_path": "policies/000001.cedar",
                "traces": ["AC-1"]
            },
            {
                "id": "closed",
                "kind": "action_closed",
                "request_env": environment,
                "traces": []
            }
        ]
    })
}

fn result_document() -> Value {
    let set = QuestionSet::parse(question_set().to_string().as_bytes()).expect("question set");
    let lines = [HELD, "✓ Policy set always denies: VERIFIED\n"];
    let questions = set
        .questions
        .iter()
        .zip(lines)
        .map(|(question, line)| {
            let holds = Observation {
                verdict: Verdict::Holds,
                exit_code: Some(0),
                counterexample: None,
                stdout_excerpt: line.to_owned(),
                stderr_excerpt: String::new(),
            };
            QuestionResult::ordinary(&set, question, holds)
        })
        .collect();
    let bytes = AnalysisResult::new(&tools(), questions)
        .encode()
        .expect("conforming result");
    assert_eq!(bytes.last(), Some(&b'\n'));
    serde_json::from_slice(&bytes).expect("result JSON")
}

#[trace("FR-115-AC-1", "FR-115-AC-6", "FR-115-AC-8", "FR-115-AC-13")]
#[test]
fn the_generated_schema_closes_the_result_document() {
    let document = result_document();
    assert!(AnalysisResult::parse(document.to_string().as_bytes()).is_ok());
    for path in [
        "",
        "/questions/0",
        "/questions/0/request_env",
        "/questions/0/inputs",
        "/questions/0/steps/0",
        "/questions/0/steps/0/inputs",
        "/questions/1/inputs",
        "/questions/1/steps/0/inputs",
    ] {
        let refused = |change: &dyn Fn(&mut serde_json::Map<String, Value>)| {
            let mut changed = document.clone();
            let object = changed.pointer_mut(path).expect("path");
            change(object.as_object_mut().expect("object"));
            assert!(
                AnalysisResult::parse(changed.to_string().as_bytes()).is_err(),
                "{path}"
            );
        };
        refused(&|object| {
            object.insert("sha256".to_owned(), json!("0"));
        });
        let object = document.pointer(path).and_then(Value::as_object);
        for name in object.expect("object").keys() {
            if name == "exit_code" {
                continue;
            }
            refused(&|object| {
                object.remove(name);
            });
        }
    }
    for (path, value) in [
        ("/questions", json!([])),
        ("/questions/0/steps", json!([])),
        ("/questions/0/kind", json!("other")),
        ("/questions/0/verdict", json!("passed")),
        ("/questions/0/steps/0/verdict", json!("passed")),
        ("/questions/0/steps/0/primitive", json!("always-denies")),
        ("/cedar_version", json!("4.14")),
        ("/analysis_feature", json!("other")),
    ] {
        let mut changed = document.clone();
        *changed.pointer_mut(path).expect("path") = value;
        assert!(
            AnalysisResult::parse(changed.to_string().as_bytes()).is_err(),
            "{path}"
        );
    }
}

#[trace("FR-115-AC-6", "FR-115-AC-11")]
#[test]
fn ids_are_unique_by_value_and_steps_agree_with_their_question() {
    let document = result_document();
    let mut duplicate = document.clone();
    let mut second = document["questions"][0].clone();
    second["verdict"] = json!("analysis_failed");
    second["steps"][0]["verdict"] = json!("analysis_failed");
    duplicate["questions"][1] = second;
    let error = AnalysisResult::parse(duplicate.to_string().as_bytes()).expect_err("duplicate id");
    assert!(error.to_string().contains("questions.id"), "{error}");

    for (path, value) in [
        ("/questions/0/verdict", json!("does_not_hold")),
        ("/questions/0/steps/0/verdict", json!("timed_out")),
        ("/questions/0/steps/0/id", json!("other:run")),
        ("/questions/0/steps/0/exit_code", json!(1)),
        ("/questions/0/steps/0/stderr_excerpt", json!("warning")),
        (
            "/questions/0/steps/0/inputs/policies1_path",
            json!("other.cedar"),
        ),
    ] {
        let mut changed = document.clone();
        *changed.pointer_mut(path).expect("path") = value;
        let error = AnalysisResult::parse(changed.to_string().as_bytes()).expect_err(path);
        assert!(
            error.to_string().contains("inconsistent"),
            "{path}: {error}"
        );
    }
}

#[trace("FR-115-AC-17")]
#[test]
fn a_step_whose_evidence_does_not_show_its_verdict_is_refused() {
    let holds = result_document();
    // The witness is longer than the excerpt of stdout.
    let body = "  ClinicApp::User::\"é\",\n".repeat(400);
    let witness =
        format!("principal: a, action: b, resource: c\ncontext: {{}}\nentities: [\n{body}]\n");
    let refuted =
        format!("✗ Policy sets are disjoint: DOES NOT HOLD\n  Counterexample found:\n{witness}");
    let observation = classify(
        Primitive::Disjoint,
        &COMPLETED,
        Some(&process(0, &refuted, "")),
    );
    assert_eq!(observation.verdict, Verdict::DoesNotHold);
    assert!(observation.stdout_excerpt.len() < refuted.len());
    let mut fails = holds.clone();
    let question = &mut fails["questions"][0];
    question["verdict"] = json!("does_not_hold");
    for (name, value) in serde_json::to_value(&observation)
        .expect("observation")
        .as_object()
        .expect("fields")
    {
        question["steps"][0][name] = value.clone();
    }
    let read = |document: &Value| AnalysisResult::parse(document.to_string().as_bytes());
    assert!(read(&holds).is_ok());
    assert!(read(&fails).is_ok());

    let excerpt = &observation.stdout_excerpt;
    let other = excerpt.replace("sets are disjoint", "set always denies");
    let always_denies = "✓ Policy set always denies: VERIFIED\n";
    let short = "principal: a, action: b, resource: c\ncontext: {}\nentities: [\n  a,\n]\n";
    for (document, field, value) in [
        (&holds, "stdout_excerpt", json!("")),
        (&holds, "stdout_excerpt", json!(always_denies)),
        (&holds, "stdout_excerpt", json!(HELD.trim_end())),
        (&holds, "stdout_excerpt", json!(HELD.repeat(2))),
        (&holds, "stdout_excerpt", json!(excerpt)),
        (&holds, "stderr_excerpt", json!("warning")),
        (&holds, "exit_code", json!(1)),
        (&holds, "counterexample", json!(witness)),
        (&fails, "stdout_excerpt", json!("")),
        (&fails, "stdout_excerpt", json!(HELD)),
        (&fails, "stdout_excerpt", json!(other)),
        (&fails, "stderr_excerpt", json!("warning")),
        (&fails, "exit_code", json!(1)),
        (&fails, "counterexample", Value::Null),
        (&fails, "counterexample", json!("principal: a")),
        (&fails, "counterexample", json!(short)),
    ] {
        let mut changed = document.clone();
        changed["questions"][0]["steps"][0][field] = value.clone();
        assert!(read(&changed).is_err(), "{field}: {value}");
    }
    for document in [&holds, &fails] {
        let mut changed = document.clone();
        let step = changed["questions"][0]["steps"][0].as_object_mut();
        step.expect("step").remove("exit_code");
        assert!(read(&changed).is_err(), "no exit code");
    }
}

#[trace("FR-115-AC-11", "FR-117-AC-8")]
#[test]
fn a_question_set_is_read_only_when_it_conforms() {
    let set = question_set();
    assert!(QuestionSet::parse(set.to_string().as_bytes()).is_ok());
    let environment = set["environments"][0].clone();
    let mut edit = environment.clone();
    edit["action"] = json!("ClinicApp::Action::\"edit\"");
    let binding = |environment: &Value, ids: Value| {
        let mut binding = environment.clone();
        binding["trace_ids"] = ids;
        binding
    };
    for (path, value) in [
        ("/questions/1/id", set["questions"][0]["id"].clone()),
        ("/environments", json!([environment, edit])),
        (
            "/change_impact_bindings",
            json!([
                binding(&environment, json!(["AC-1"])),
                binding(&environment, json!(["AC-2"]))
            ]),
        ),
        (
            "/change_impact_bindings",
            json!([binding(&environment, json!(["AC-2", "AC-1"]))]),
        ),
        (
            "/change_impact_bindings",
            json!([binding(&environment, json!([]))]),
        ),
        ("/schema", json!("other/v1")),
    ] {
        let mut changed = set.clone();
        *changed.pointer_mut(path).expect("path") = value;
        assert!(
            QuestionSet::parse(changed.to_string().as_bytes()).is_err(),
            "{path}"
        );
    }
}
