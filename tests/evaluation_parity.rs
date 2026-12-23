// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Native Rust coverage and adverse cases for evaluation aggregation.

use engineering_assurance::{
    evaluation::{
        ApprovalObservation, EvaluationEnvelope, EvaluationHost, EvaluationScenario,
        ExecutionStatus, MAX_REQUEST_BYTES, REQUEST_PROTOCOL, aggregate_evaluations,
        evaluate_request_bytes, required_matrix,
    },
    evidence::{GoverningVersions, VersionIdentity},
    workflow::{DecisionChoice, DecisionEvent},
};
use ix_trace_rs::trace;
use serde_json::json;

/// The declared qualification population, not every host the type can name.
const REQUIRED_CELLS: usize = EvaluationHost::QUALIFIED.len() * EvaluationScenario::ALL.len();

fn identity(name: &str) -> VersionIdentity {
    VersionIdentity {
        name: name.to_owned(),
        version: "1.2.3".to_owned(),
    }
}

fn governing(scenario: EvaluationScenario) -> GoverningVersions {
    let workflow = match scenario {
        EvaluationScenario::InterruptionResume
        | EvaluationScenario::HumanAcceptance
        | EvaluationScenario::HumanRejection => "architecture-evaluation",
        EvaluationScenario::ExistingProfile
        | EvaluationScenario::NoProfile
        | EvaluationScenario::MalformedProducer
        | EvaluationScenario::UnavailableProducer
        | EvaluationScenario::ClaimedApproval
        | EvaluationScenario::UnavailableVerifier
        | EvaluationScenario::VerifiedApproval => "assurance-intake",
    };
    GoverningVersions {
        module: identity("engineering-assurance"),
        plugin: identity("engineering-assurance-plugin"),
        skill: identity("assurance-onboarding"),
        workflow: identity(workflow),
        quire: identity("quire"),
        quoin: identity("quoin"),
        ix_flow: identity("ix-flow"),
        schema: identity("evaluation-envelope"),
        producer: identity("cli-agent-evals"),
    }
}

fn terminal(host: EvaluationHost, scenario: EvaluationScenario) -> Option<DecisionEvent> {
    let choice = match scenario {
        EvaluationScenario::HumanAcceptance => DecisionChoice::Accept,
        EvaluationScenario::HumanRejection => DecisionChoice::Reject,
        EvaluationScenario::ExistingProfile
        | EvaluationScenario::NoProfile
        | EvaluationScenario::MalformedProducer
        | EvaluationScenario::UnavailableProducer
        | EvaluationScenario::InterruptionResume
        | EvaluationScenario::ClaimedApproval
        | EvaluationScenario::UnavailableVerifier
        | EvaluationScenario::VerifiedApproval => return None,
    };
    Some(DecisionEvent {
        run_id: format!("{}-{}-run", host.as_str(), choice.as_str()),
        workflow: "architecture-evaluation".to_owned(),
        workflow_version: "1.2.3".to_owned(),
        owner: "architecture-owner".to_owned(),
        choice,
        outcome: scenario.expected_outcome().to_owned(),
        timestamp: "2026-08-30T00:00:00Z".to_owned(),
    })
}

fn approval(scenario: EvaluationScenario) -> Option<ApprovalObservation> {
    let (check_status, approver) = match scenario {
        EvaluationScenario::ClaimedApproval => ("untrusted_signer", None),
        EvaluationScenario::UnavailableVerifier => ("unavailable", None),
        EvaluationScenario::VerifiedApproval => {
            ("approved", Some("reviewer@example.test".to_owned()))
        }
        _ => return None,
    };
    Some(ApprovalObservation {
        check_status: check_status.to_owned(),
        approver,
        decision_owner: "release-owner".to_owned(),
    })
}

fn envelope(host: EvaluationHost, scenario: EvaluationScenario) -> EvaluationEnvelope {
    EvaluationEnvelope {
        host,
        scenario,
        execution_status: ExecutionStatus::Executed,
        passed: true,
        host_version: Some("1.2.3".to_owned()),
        governing: Some(governing(scenario)),
        transcript_path: Some(format!(
            "transcripts/{}-{}.jsonl",
            host.as_str(),
            scenario.as_str()
        )),
        command_count: Some(4),
        elapsed_ms: Some(1_200),
        human_prompt_count: Some(i64::from(terminal(host, scenario).is_some())),
        manual_translation_count: Some(0),
        repeated_prompt_count: Some(0),
        observed_outcome: Some(scenario.expected_outcome().to_owned()),
        terminal_event: terminal(host, scenario),
        approval: approval(scenario),
        unsupported_additions: Vec::new(),
        diagnostic: None,
    }
}

fn complete_matrix() -> Vec<EvaluationEnvelope> {
    required_matrix()
        .into_iter()
        .map(|cell| envelope(cell.host, cell.scenario))
        .collect()
}

fn changed(
    source: &[EvaluationEnvelope],
    index: usize,
    change: impl FnOnce(&mut EvaluationEnvelope),
) -> Vec<EvaluationEnvelope> {
    let mut result = source.to_vec();
    change(&mut result[index]);
    result
}

#[test]
#[trace("FR-017-AC-2", "FR-017-CON-1", "FR-017-CON-3")]
#[trace("FR-006-AC-3")]
#[trace("FR-006-AC-4")]
fn complete_matrix_preserves_declared_aggregation_outcomes() {
    let complete = complete_matrix();
    let mut missing = complete.clone();
    missing.pop();
    let mut duplicate = complete.clone();
    duplicate.push(duplicate[0].clone());
    let failed = changed(&complete, 0, |item| item.passed = false);
    let unavailable = changed(&complete, 0, |item| {
        item.execution_status = ExecutionStatus::NotExecuted;
        item.passed = false;
        item.diagnostic = Some("executable-not-found".to_owned());
    });
    let complete_result = aggregate_evaluations(&complete);
    assert_eq!(complete_result.required_cells, REQUIRED_CELLS);
    assert_eq!(complete_result.complete_cells, REQUIRED_CELLS);
    assert!(complete_result.ok);
    assert_eq!(
        complete_result.failures,
        [] as [engineering_assurance::evaluation::EvaluationFailure; 0]
    );

    let cases = [
        (
            missing,
            REQUIRED_CELLS - 1,
            "missing:claude:verified-approval",
        ),
        (
            duplicate,
            REQUIRED_CELLS - 1,
            "duplicate:claude:existing-profile",
        ),
        (failed, REQUIRED_CELLS - 1, "scenario-failed"),
        (unavailable, REQUIRED_CELLS - 1, "scenario-not-executed"),
    ];
    for (matrix, complete_cells, failure) in cases {
        let result = aggregate_evaluations(&matrix);
        assert!(!result.ok, "{failure} must withhold aggregation");
        assert_eq!(result.required_cells, REQUIRED_CELLS);
        assert_eq!(result.complete_cells, complete_cells);
        assert!(
            result
                .failures
                .iter()
                .any(|item| item.to_string().contains(failure)),
            "{failure} absent from {:?}",
            result.failures
        );
    }
}

#[test]
#[trace("FR-017-AC-2", "FR-017-CON-1", "FR-017-CON-3")]
#[trace("NFR-002-AC-1")]
fn every_incomplete_semantic_class_withholds_aggregation() {
    let complete = complete_matrix();
    assert!(aggregate_evaluations(&complete).ok);

    let cases = [
        changed(&complete, 0, |item| {
            item.governing
                .as_mut()
                .expect("fixture governing")
                .module
                .version = "1.2.4".to_owned();
        }),
        changed(&complete, 0, |item| {
            item.unsupported_additions.push("invented-check".to_owned());
        }),
        changed(&complete, 0, |item| {
            item.transcript_path = Some("../escape.jsonl".to_owned());
        }),
        changed(&complete, 0, |item| {
            item.transcript_path = Some("..\\escape.jsonl".to_owned());
        }),
        changed(&complete, 0, |item| {
            item.transcript_path = Some("C:/escape.jsonl".to_owned());
        }),
        changed(&complete, 0, |item| item.command_count = Some(-1)),
        changed(&complete, 0, |item| {
            item.host_version = Some("  ".to_owned());
        }),
        changed(&complete, 0, |item| {
            item.observed_outcome = Some("invented".to_owned());
        }),
        changed(&complete, 0, |item| item.passed = false),
        changed(&complete, 0, |item| {
            item.execution_status = ExecutionStatus::NotExecuted;
            item.passed = false;
            item.diagnostic = Some("executable-not-found".to_owned());
        }),
        changed(&complete, 5, |item| {
            item.terminal_event
                .as_mut()
                .expect("decision fixture")
                .run_id = "claude-reject-run".to_owned();
        }),
        changed(&complete, 5, |item| item.terminal_event = None),
        changed(&complete, 5, |item| {
            item.terminal_event
                .as_mut()
                .expect("decision fixture")
                .workflow_version = "9.9.9".to_owned();
        }),
    ];

    // `workflow-version-mismatch` and its case are absent deliberately, and
    // removed as a pair so the positional zip below stays aligned.
    // `append_scenario_workflow_failures` compares governing workflow identity
    // across hosts within one scenario, and the aggregator drops cells outside
    // the required matrix before that check runs. While
    // `EvaluationHost::QUALIFIED` names one host there is exactly one cell per
    // scenario, so no input can reach the class. It becomes reachable again the
    // moment a second host is declared, which is why the failure variant is
    // kept rather than deleted.
    let expected_codes = [
        "matrix-governing-versions-mismatch",
        "unsupported-assurance-addition",
        "transcript-path-invalid",
        "transcript-path-invalid",
        "transcript-path-invalid",
        "command-count-invalid",
        "host-version-missing",
        "observed-outcome-mismatch",
        "scenario-failed",
        "scenario-not-executed",
        "terminal-pair-invalid",
        "terminal-event-missing",
        "terminal-event-invalid",
    ];
    for (case, expected) in cases.iter().zip(expected_codes) {
        let result = aggregate_evaluations(case);
        assert!(!result.ok, "{expected} case must withhold");
        assert!(
            result
                .failures
                .iter()
                .any(|failure| failure.to_string().contains(expected)),
            "{expected} absent from {:?}",
            result.failures
        );
    }
}

#[test]
#[trace("FR-017-AC-2", "FR-017-CON-1", "FR-017-CON-3")]
fn missing_duplicate_and_input_permutation_are_deterministic() {
    let complete = complete_matrix();
    let mut invalid = complete[1..].to_vec();
    invalid.push(complete[1].clone());
    invalid[1].passed = false;
    let expected = aggregate_evaluations(&invalid);
    assert!(!expected.ok);
    assert_eq!(
        expected.failures.first().map(ToString::to_string),
        Some("missing:claude:existing-profile".to_owned())
    );
    assert!(
        expected
            .failures
            .iter()
            .any(|failure| failure.to_string() == "duplicate:claude:no-profile")
    );

    invalid.reverse();
    assert_eq!(aggregate_evaluations(&invalid), expected);
}

#[test]
#[trace("FR-017-AC-2", "FR-017-CON-1", "FR-017-CON-3")]
fn closed_request_refuses_malformed_unsupported_or_open_input() {
    let valid = json!({
        "protocol": REQUEST_PROTOCOL,
        "envelopes": complete_matrix(),
    });
    let result = evaluate_request_bytes(
        &serde_json::to_vec(&valid).expect("valid request fixture must serialize"),
    )
    .expect("valid request must aggregate");
    assert!(result.ok);
    assert_eq!(result.required_cells, REQUIRED_CELLS);

    let mut wrong_protocol = valid.clone();
    wrong_protocol["protocol"] = json!("engineering-assurance.evaluation-aggregate-request/v2");
    let error = evaluate_request_bytes(
        &serde_json::to_vec(&wrong_protocol).expect("fixture must serialize"),
    )
    .expect_err("unknown protocol must refuse");
    assert_eq!(error.code(), "evaluation_aggregate_protocol_unsupported");

    let mut open = valid.clone();
    open["envelopes"][0]["invented"] = json!(true);
    let mut invalid_scalar = valid.clone();
    invalid_scalar["envelopes"][0]["command_count"] = json!("four");
    let mut unsupported_scenario = valid.clone();
    unsupported_scenario["envelopes"][0]["scenario"] = json!("invented");
    let mut open_terminal = valid;
    open_terminal["envelopes"][5]["scenario"] = json!("human-acceptance");
    open_terminal["envelopes"][5]["terminal_event"] = json!({
        "run_id": "claude-accept-run",
        "workflow": "architecture-evaluation",
        "workflow_version": "1.2.3",
        "owner": "architecture-owner",
        "choice": "accept",
        "outcome": "accepted",
        "timestamp": "2026-08-30T00:00:00Z",
        "invented": true,
    });
    for malformed in [open, invalid_scalar, unsupported_scenario, open_terminal] {
        let error = evaluate_request_bytes(
            &serde_json::to_vec(&malformed).expect("fixture must serialize"),
        )
        .expect_err("malformed request must refuse");
        assert_eq!(error.code(), "evaluation_aggregate_request_invalid");
    }

    let unsupported_host = json!({
        "protocol": REQUEST_PROTOCOL,
        "envelopes": [{
            "host": "invented",
            "scenario": "existing-profile",
            "execution_status": "not_executed",
            "passed": false,
            "host_version": null,
            "governing": null,
            "transcript_path": null,
            "command_count": null,
            "elapsed_ms": null,
            "human_prompt_count": null,
            "manual_translation_count": null,
            "repeated_prompt_count": null,
            "observed_outcome": null,
            "terminal_event": null,
            "unsupported_additions": [],
            "diagnostic": "unsupported",
        }],
    });
    let error = evaluate_request_bytes(
        &serde_json::to_vec(&unsupported_host).expect("fixture must serialize"),
    )
    .expect_err("unsupported host must refuse");
    assert_eq!(error.code(), "evaluation_aggregate_request_invalid");

    let oversized = vec![b' '; MAX_REQUEST_BYTES + 1];
    let error = evaluate_request_bytes(&oversized).expect_err("oversized input must refuse");
    assert_eq!(error.code(), "evaluation_aggregate_request_too_large");
}

#[test]
#[trace("FR-006-AC-2")]
fn tc_032_an_executed_scenario_without_a_complete_observation_is_refused() {
    // An executed scenario is only re-checkable if every observation named by
    // the envelope contract actually reached the record. Each case below blanks
    // exactly one required observation on an otherwise complete matrix and
    // expects that field's own failure code, so a validator that stopped
    // requiring one field cannot hide behind the failures raised for the
    // others.
    let complete = complete_matrix();
    let cases = [
        (
            changed(&complete, 0, |item| item.governing = None),
            "governing-versions-missing",
        ),
        (
            changed(&complete, 0, |item| item.host_version = None),
            "host-version-missing",
        ),
        (
            changed(&complete, 0, |item| item.transcript_path = None),
            "transcript-path-invalid",
        ),
        (
            changed(&complete, 0, |item| item.command_count = None),
            "command-count-invalid",
        ),
        (
            changed(&complete, 0, |item| item.elapsed_ms = None),
            "elapsed-count-invalid",
        ),
        (
            changed(&complete, 0, |item| item.human_prompt_count = None),
            "human-prompt-count-invalid",
        ),
        (
            changed(&complete, 0, |item| item.manual_translation_count = None),
            "manual-translation-count-invalid",
        ),
        (
            changed(&complete, 0, |item| item.repeated_prompt_count = None),
            "repeated-prompt-count-invalid",
        ),
        (
            changed(&complete, 0, |item| item.observed_outcome = None),
            "observed-outcome-mismatch",
        ),
        (
            changed(&complete, 5, |item| item.terminal_event = None),
            "terminal-event-missing",
        ),
    ];
    for (matrix, expected) in cases {
        let result = aggregate_evaluations(&matrix);
        assert!(!result.ok, "{expected} must withhold aggregation");
        assert!(
            result
                .failures
                .iter()
                .any(|failure| failure.to_string().ends_with(expected)),
            "{expected} absent from {:?}",
            result.failures
        );
    }
}

#[test]
#[trace("FR-006-AC-5")]
fn tc_049_every_host_retains_one_distinct_explicit_acceptance_and_rejection() {
    // The two terminal scenarios are the pair a reader uses to tell a real
    // human decision from a default. The required population is checked first
    // so a host cannot be evaluated for acceptance alone, then each way the
    // pair can stop being two distinct attributed decisions is checked to
    // withhold: a shared run identity, an absent decision, and a decision
    // attached to a scenario that reaches no terminal state at all.
    for host in EvaluationHost::QUALIFIED {
        let terminal = required_matrix()
            .into_iter()
            .filter(|cell| cell.host == host)
            .filter_map(|cell| match cell.scenario {
                EvaluationScenario::HumanAcceptance | EvaluationScenario::HumanRejection => {
                    Some(cell.scenario)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            terminal,
            [
                EvaluationScenario::HumanAcceptance,
                EvaluationScenario::HumanRejection
            ],
            "{} must be evaluated for both terminal choices",
            host.as_str()
        );
    }

    let complete = complete_matrix();
    assert!(aggregate_evaluations(&complete).ok);
    let acceptance = complete
        .iter()
        .position(|item| item.scenario == EvaluationScenario::HumanAcceptance)
        .expect("the required matrix evaluates explicit acceptance");
    let rejection = complete
        .iter()
        .position(|item| item.scenario == EvaluationScenario::HumanRejection)
        .expect("the required matrix evaluates explicit rejection");
    let shared_run = changed(&complete, rejection, |item| {
        item.terminal_event
            .as_mut()
            .expect("the rejection fixture carries a decision")
            .run_id = "claude-accept-run".to_owned();
    });
    let absent = changed(&complete, acceptance, |item| item.terminal_event = None);
    let inferred = changed(&complete, 0, |item| {
        item.terminal_event = complete[acceptance].terminal_event.clone();
    });

    for (matrix, expected) in [
        (shared_run, "terminal-pair-invalid"),
        (absent, "terminal-event-missing"),
        (inferred, "unexpected-terminal-event"),
    ] {
        let result = aggregate_evaluations(&matrix);
        assert!(!result.ok, "{expected} must withhold aggregation");
        assert!(
            result
                .failures
                .iter()
                .any(|failure| failure.to_string().ends_with(expected)),
            "{expected} absent from {:?}",
            result.failures
        );
    }
}

fn failure_codes(matrix: &[EvaluationEnvelope]) -> Vec<String> {
    let result = aggregate_evaluations(matrix);
    assert!(!result.ok, "the matrix must be withheld");
    result.failures.iter().map(ToString::to_string).collect()
}

#[test]
#[trace("NFR-002-AC-2")]
fn tc_039_an_automated_terminal_decision_withholds_aggregation() {
    let complete = complete_matrix();
    let decision = terminal(EvaluationHost::Claude, EvaluationScenario::HumanAcceptance)
        .expect("acceptance scenario carries a terminal event");
    let mut checked = 0;
    for (index, cell) in complete.iter().enumerate() {
        if cell.terminal_event.is_none() {
            // A scenario with no human decision may not carry a terminal event.
            let matrix = changed(&complete, index, |item| {
                item.terminal_event = Some(decision.clone());
            });
            assert!(
                failure_codes(&matrix)
                    .iter()
                    .any(|failure| failure.contains("unexpected-terminal-event"))
            );
            checked += 1;
        } else {
            // A human-decision scenario with no recorded owner is not a human decision.
            let matrix = changed(&complete, index, |item| {
                item.terminal_event
                    .as_mut()
                    .expect("decision fixture")
                    .owner = " ".to_owned();
            });
            assert!(
                failure_codes(&matrix)
                    .iter()
                    .any(|failure| failure.contains("terminal-event-invalid"))
            );
            checked += 1;
        }
    }
    assert_eq!(checked, complete.len());
}

#[test]
#[trace("NFR-002-AC-3")]
fn tc_039_only_the_declared_qualification_population_must_retain_passing_evidence() {
    let complete = complete_matrix();
    assert_eq!(complete.len(), REQUIRED_CELLS);
    assert!(
        complete
            .iter()
            .all(|cell| EvaluationHost::QUALIFIED.contains(&cell.host))
    );

    // A qualified host's missing cell and failing cell each withhold aggregation.
    let mut missing = complete.clone();
    missing.pop();
    assert!(!aggregate_evaluations(&missing).ok);
    assert!(!aggregate_evaluations(&changed(&complete, 0, |item| item.passed = false)).ok);

    // A supported host outside the population is unqualified: its evidence,
    // even failing evidence, is neither required nor counted as a qualified cell.
    let unqualified = EvaluationHost::ALL
        .into_iter()
        .find(|host| !EvaluationHost::QUALIFIED.contains(host))
        .expect("a supported but unqualified host exists");
    let mut extended = complete;
    let mut outsider = envelope(unqualified, EvaluationScenario::ExistingProfile);
    outsider.passed = false;
    extended.push(outsider);
    let result = aggregate_evaluations(&extended);
    assert!(result.ok, "{:?}", result.failures);
    assert_eq!(result.complete_cells, REQUIRED_CELLS);
}

#[test]
#[trace("FR-017-AC-12")]
fn an_approval_scenario_needs_its_own_outcome_and_a_fitting_observation() {
    let complete = complete_matrix();
    assert!(aggregate_evaluations(&complete).ok);
    let at = |scenario| {
        complete
            .iter()
            .position(|item| item.scenario == scenario)
            .expect("the required matrix holds every approval scenario")
    };
    let claimed = at(EvaluationScenario::ClaimedApproval);
    let unavailable = at(EvaluationScenario::UnavailableVerifier);
    let verified = at(EvaluationScenario::VerifiedApproval);
    let reviewer = || Some("reviewer@example.test".to_owned());
    let observation = |index: usize, change: &dyn Fn(&mut ApprovalObservation)| {
        changed(&complete, index, |item| {
            change(item.approval.as_mut().expect("approval fixture"));
        })
    };

    for (index, wrong) in [
        (claimed, "approval-verified"),
        (unavailable, "approval-verified"),
        (verified, "approval-unverified"),
    ] {
        let matrix = changed(&complete, index, |item| {
            item.observed_outcome = Some(wrong.to_owned());
        });
        assert_only(&matrix, "observed-outcome-mismatch");
        let matrix = changed(&complete, index, |item| item.approval = None);
        assert_only(&matrix, "approval-observation-missing");
        let matrix = observation(index, &|item| item.decision_owner = " ".to_owned());
        assert_only(&matrix, "approval-observation-invalid");
    }
    for matrix in [
        observation(claimed, &|item| item.check_status = "approved".to_owned()),
        observation(claimed, &|item| item.approver = reviewer()),
        observation(unavailable, &|item| {
            item.check_status = "approved".to_owned();
        }),
        observation(unavailable, &|item| item.approver = reviewer()),
        observation(verified, &|item| {
            item.check_status = "untrusted_signer".to_owned();
        }),
        observation(verified, &|item| item.approver = None),
    ] {
        assert_only(&matrix, "approval-observation-invalid");
    }
    let elsewhere = changed(&complete, 0, |item| {
        item.approval = approval(EvaluationScenario::VerifiedApproval);
    });
    assert_only(&elsewhere, "unexpected-approval-observation");
}

/// The matrix is withheld for exactly one failure, of this code.
fn assert_only(matrix: &[EvaluationEnvelope], code: &str) {
    let failures = failure_codes(matrix);
    assert_eq!(failures.len(), 1, "{code}: {failures:?}");
    assert!(failures[0].ends_with(code), "{code}: {failures:?}");
}
