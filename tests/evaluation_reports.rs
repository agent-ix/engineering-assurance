// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Closed-decoder and relationship tests for retained cli-agent-evals reports.

use engineering_assurance::{
    evaluation::{EvaluationHost, EvaluationScenario},
    evaluation_reports::{
        CLI_REPORT_PROTOCOL, DecodedEvaluationSample, MAX_CLI_REPORT_BYTES, MAX_CLI_REPORT_RESULTS,
        RUNNER_DEFAULT_MODEL, decode_cli_eval_report,
    },
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

fn identity(name: &str) -> Value {
    json!({"name": name, "version": "1.2.3"})
}

fn governing() -> Value {
    json!({
        "module": identity("engineering-assurance"),
        "plugin": identity("engineering-assurance-plugin"),
        "skill": identity("assurance-onboarding"),
        "workflow": identity("assurance-intake"),
        "quire": identity("quire"),
        "quoin": identity("quoin"),
        "ix_flow": identity("ix-flow"),
        "schema": identity("evaluation-envelope"),
        "producer": identity("cli-agent-evals")
    })
}

fn evaluation_result() -> Value {
    json!({
        "host": "codex",
        "host_version": "1.2.3",
        "governing": governing(),
        "command_count": 4,
        "elapsed_ms": 1000,
        "human_prompt_count": 0,
        "manual_translation_count": 0,
        "repeated_prompt_count": 0,
        "observed_outcome": "reused",
        "terminal_event": null,
        "unsupported_additions": []
    })
}

fn sample(ok: bool) -> Value {
    let mut value = json!({
        "ok": ok,
        "latencyMs": 1200,
        "exitReason": if ok { "complete" } else { "timeout" },
        "metricStatus": "available",
        "tokenUsage": {
            "input": 1,
            "output": 2,
            "cacheCreation": 0,
            "cacheRead": 0,
            "contextInput": 1,
            "total": 3
        },
        "toolCalls": 1,
        "toolBreakdown": {"Read": 1},
        "classified": {"assistantTurns": 1},
        "checks": if ok { json!({"evaluation_result": evaluation_result()}) } else { json!({}) },
        "failures": if ok { json!([]) } else { json!(["result envelope unreadable"]) },
        "workDir": "/workspace/codex-existing-profile",
        "sessionId": "session-1",
        "transcriptRetention": if ok { "retained" } else { "not-retained" },
        "transcriptPath": ".cli-agent-evals/transcripts/sample.transcript"
    });
    if !ok {
        value
            .as_object_mut()
            .expect("sample fixture must be an object")
            .remove("transcriptPath");
    }
    value
}

fn report(ok: bool) -> Value {
    json!({
        "reportVersion": CLI_REPORT_PROTOCOL,
        "ok": ok,
        "generatedAt": "2026-09-10T00:00:00Z",
        "suite": "engineering-assurance-onboarding",
        "agent": "codex",
        "repeats": 1,
        "results": [{
            "id": "EA-001",
            "useCase": "existing-profile",
            "ok": ok,
            "passRate": if ok { "1/1" } else { "0/1" },
            "aggregate": {"latencyMs": {"p50": 1200, "p95": 1200}},
            "runs": [sample(ok)]
        }],
        "aggregates": {"successRate": if ok { "1/1" } else { "0/1" }}
    })
}

fn decode(
    value: &Value,
) -> Result<engineering_assurance::evaluation_reports::DecodedEvaluationReport, String> {
    decode_cli_eval_report(&serde_json::to_vec(value).expect("fixture must encode"))
        .map_err(|error| error.code().to_owned())
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1", "FR-017-CON-3")]
fn tc_129_decodes_one_retained_success_into_a_typed_envelope() {
    let decoded = decode(&report(true)).expect("valid retained report must decode");

    assert_eq!(decoded.host(), EvaluationHost::Codex);
    assert_eq!(decoded.model(), RUNNER_DEFAULT_MODEL);
    let [
        DecodedEvaluationSample::Retained {
            work_dir,
            transcript_path,
            envelope,
        },
    ] = decoded.samples()
    else {
        panic!("one retained sample is required")
    };
    assert_eq!(work_dir, "/workspace/codex-existing-profile");
    assert_eq!(
        transcript_path,
        ".cli-agent-evals/transcripts/sample.transcript"
    );
    assert_eq!(envelope.host, EvaluationHost::Codex);
    assert_eq!(envelope.scenario, EvaluationScenario::ExistingProfile);
    assert_eq!(
        envelope.errors(),
        [] as [engineering_assurance::evaluation::EnvelopeFailure; 0]
    );

    let mut empty_model = report(true);
    empty_model["model"] = json!("");
    assert_eq!(
        decode(&empty_model)
            .expect("empty producer model must preserve retained defaulting")
            .model(),
        RUNNER_DEFAULT_MODEL
    );
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1")]
fn tc_129_preserves_failed_attempts_without_admitting_envelopes() {
    let decoded = decode(&report(false)).expect("well-formed failure must decode");
    let [
        DecodedEvaluationSample::Failed {
            scenario,
            diagnostic,
        },
    ] = decoded.samples()
    else {
        panic!("one failed observation is required")
    };
    assert_eq!(*scenario, EvaluationScenario::ExistingProfile);
    assert_eq!(
        diagnostic,
        "codex:existing-profile:timeout:result envelope unreadable"
    );
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1")]
fn tc_129_rejects_open_or_malformed_nested_shapes() {
    let mut cases = Vec::new();
    let mut top = report(true);
    top["unexpected"] = json!(true);
    cases.push(top);
    let mut result = report(true);
    result["results"][0]["unexpected"] = json!(true);
    cases.push(result);
    let mut usage = report(true);
    usage["results"][0]["runs"][0]["tokenUsage"]["unexpected"] = json!(true);
    cases.push(usage);
    let mut observation = report(true);
    observation["results"][0]["runs"][0]["checks"]["evaluation_result"]["unexpected"] = json!(true);
    cases.push(observation);
    let mut wrong_type = report(true);
    wrong_type["results"][0]["runs"][0]["tokenUsage"]["input"] = json!("1");
    cases.push(wrong_type);

    for value in cases {
        assert_eq!(decode(&value), Err("evaluation_report_invalid".to_owned()));
    }
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1")]
fn tc_129_rejects_version_outcome_and_identity_contradictions() {
    let mut version = report(true);
    version["reportVersion"] = json!("cli-agent-evals.report/v2");
    assert_eq!(
        decode(&version),
        Err("evaluation_report_protocol_unsupported".to_owned())
    );

    for (pointer, replacement) in [
        ("/ok", json!(false)),
        ("/results/0/ok", json!(false)),
        ("/results/0/passRate", json!("0/1")),
        (
            "/results/0/runs/0/checks/evaluation_result/host",
            json!("claude"),
        ),
    ] {
        let mut value = report(true);
        *value
            .pointer_mut(pointer)
            .expect("fixture pointer must exist") = replacement;
        assert_eq!(
            decode(&value),
            Err("evaluation_report_contract_invalid".to_owned())
        );
    }
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1")]
fn tc_129_rejects_unsafe_or_contradictory_retention_state() {
    for path in [
        "",
        "/absolute",
        "C:/absolute",
        "dir\\file",
        ".",
        "../escape",
        "a//b",
        "a/\u{7f}b",
    ] {
        let mut value = report(true);
        value["results"][0]["runs"][0]["transcriptPath"] = json!(path);
        assert!(
            decode(&value).is_err(),
            "unsafe path was accepted: {path:?}"
        );
    }

    let mut unavailable = report(true);
    unavailable["results"][0]["runs"][0]["transcriptRetention"] = json!("unavailable");
    assert!(decode(&unavailable).is_err());
    let mut null_path = report(true);
    null_path["results"][0]["runs"][0]["transcriptPath"] = Value::Null;
    assert_eq!(
        decode(&null_path),
        Err("evaluation_report_invalid".to_owned())
    );
}

#[test]
#[trace("FR-017-AC-1", "FR-017-CON-1")]
fn tc_129_enforces_predecode_and_result_population_ceilings() {
    let encoded = serde_json::to_vec(&report(true)).expect("fixture must encode");
    let mut exact = encoded;
    exact.resize(MAX_CLI_REPORT_BYTES, b' ');
    decode_cli_eval_report(&exact).expect("a valid report exactly at the byte ceiling must decode");
    let oversized = vec![b' '; MAX_CLI_REPORT_BYTES + 1];
    let error = decode_cli_eval_report(&oversized)
        .expect_err("one byte beyond the report ceiling must refuse");
    assert_eq!(error.code(), "evaluation_report_too_large");

    let mut value = report(true);
    let result = value["results"][0].clone();
    value["results"] = Value::Array(vec![result.clone(); MAX_CLI_REPORT_RESULTS]);
    decode(&value).expect("the exact result population ceiling must decode");
    value["results"] = Value::Array(vec![result; MAX_CLI_REPORT_RESULTS + 1]);
    let error = decode(&value).expect_err("one result beyond the ceiling must refuse");
    assert_eq!(error, "evaluation_report_result_limit");
}

#[test]
#[trace("FR-017-AC-12")]
fn an_approval_observation_reaches_the_envelope() {
    let mut value = report(true);
    value["results"][0]["useCase"] = json!("claimed-approval");
    let result = "/results/0/runs/0/checks/evaluation_result";
    let result = value.pointer_mut(result).expect("evaluation result");
    result["observed_outcome"] = json!("approval-unverified");
    result["approval"] = json!({
        "check_status": "untrusted_signer", "approver": null, "decision_owner": "release-owner"
    });
    let codes = |value: &Value| {
        let decoded = decode(value).expect("report must decode");
        let [DecodedEvaluationSample::Retained { envelope, .. }] = decoded.samples() else {
            panic!("one retained sample is required")
        };
        assert_eq!(envelope.scenario, EvaluationScenario::ClaimedApproval);
        let errors = envelope.errors();
        errors
            .iter()
            .map(|error| error.code().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(&value), [] as [String; 0]);
    value["results"][0]["runs"][0]["checks"]["evaluation_result"]
        .as_object_mut()
        .expect("evaluation result")
        .remove("approval");
    assert_eq!(codes(&value), ["approval-observation-missing"]);
}
