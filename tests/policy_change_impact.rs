// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Order, meaning and traces of the change-impact checks (FR-115, FR-116).

use engineering_assurance::{
    policy_analysis::{
        AnalysisResult, Observation, QuestionSet, RequestEnvironment, Tools, Verdict,
    },
    policy_change_impact::{
        ChangeImpact, Comparison, Progress, Revisions, compare, progress, question_id,
    },
};
use ix_trace_rs::trace;
use serde_json::{Value, json};
use std::convert::Infallible;

use Verdict::{AnalysisFailed, DoesNotHold, Holds, TimedOut, Unavailable, UnrecognizedOutput};

fn environment(action: &str) -> RequestEnvironment {
    RequestEnvironment {
        principal_type: "ClinicApp::User".to_owned(),
        action: format!("ClinicApp::Action::\"{action}\""),
        resource_type: "ClinicApp::Document".to_owned(),
    }
}

fn binding(action: &str, ids: &[&str]) -> Value {
    let mut binding = serde_json::to_value(environment(action)).expect("environment");
    binding["trace_ids"] = json!(ids);
    binding
}

/// A set with two environments. Its questions carry traces of their own, for the
/// same environment that `edit` binds and for the one that nothing binds.
fn question_set() -> QuestionSet {
    let question = |action: &str| {
        json!({
            "id": format!("closed-{action}"),
            "kind": "action_closed",
            "request_env": environment(action),
            "traces": ["AC-ordinary"]
        })
    };
    let set = json!({
        "schema": "authorization-policy-analysis-question-set/v1",
        "status": "ready",
        "policy_path": "inputs/application.cedar",
        "schema_path": "inputs/schema.cedarschema",
        "source_policy_path": "authz/app.cedar",
        "source_schema_path": "authz/schema.cedarschema",
        "environments": [environment("edit"), environment("view")],
        "change_impact_bindings": [binding("edit", &["AC-edit-1", "AC-edit-2"])],
        "questions": [question("edit"), question("view")]
    });
    QuestionSet::parse(set.to_string().as_bytes()).expect("question set")
}

fn observation(comparison: Comparison, verdict: Verdict) -> Observation {
    let label = match comparison {
        Comparison::Equivalent => "Policy sets are equivalent",
        Comparison::ToImpliesFrom | Comparison::FromImpliesTo => {
            "Policy set 1 implies policy set 2"
        }
    };
    let witness = "principal: a, action: b, resource: c\ncontext: {}\nentities: [\n  a,\n]\n";
    let stdout = match verdict {
        Holds => format!("✓ {label}: VERIFIED\n"),
        DoesNotHold => {
            format!("✗ {label}: DOES NOT HOLD\n  Counterexample found:\n{witness}")
        }
        _ => String::new(),
    };
    Observation {
        verdict,
        exit_code: matches!(verdict, Holds | DoesNotHold).then_some(0),
        counterexample: (verdict == DoesNotHold).then(|| witness.to_owned()),
        stdout_excerpt: stdout,
        stderr_excerpt: String::new(),
    }
}

/// The result document of one environment whose checks give `verdicts`.
fn document(action: &str, verdicts: &[Verdict]) -> Value {
    let mut verdicts = verdicts.iter();
    let revisions = Revisions {
        from: "v1",
        to: "main",
    };
    let question = compare(
        &question_set(),
        &environment(action),
        revisions,
        "inputs/schema.cedarschema",
        |comparison| {
            let verdict = *verdicts.next().expect("one more check");
            Ok::<_, Infallible>(observation(comparison, verdict))
        },
    )
    .expect("infallible");
    assert_eq!(verdicts.next(), None, "a check did not run");
    let tools = Tools {
        cedar: "/opt/tools/cedar".to_owned(),
        cedar_version: "4.14.1".to_owned(),
        cvc5: "/opt/tools/cvc5".to_owned(),
        cvc5_version: "1.3.1".to_owned(),
    };
    let bytes = AnalysisResult::new(&tools, vec![question])
        .encode()
        .expect("conforming result");
    serde_json::from_slice(&bytes).expect("result JSON")
}

fn is_accepted(document: &Value) -> bool {
    AnalysisResult::parse(document.to_string().as_bytes()).is_ok()
}

#[trace("FR-115-AC-7", "FR-116-AC-7", "FR-115-AC-12")]
#[test]
fn the_verdicts_so_far_decide_the_next_check_or_the_answer() {
    use ChangeImpact::{Narrowed, Unchanged, Widened, WidenedAndNarrowed};
    let run = Progress::Run;
    let done = Progress::Done;
    for (verdicts, expected) in [
        (vec![], run(Comparison::Equivalent)),
        (vec![Holds], done(Holds, Some(Unchanged))),
        (vec![DoesNotHold], run(Comparison::ToImpliesFrom)),
        (vec![DoesNotHold, Holds], run(Comparison::FromImpliesTo)),
        (
            vec![DoesNotHold, DoesNotHold],
            run(Comparison::FromImpliesTo),
        ),
        (
            vec![DoesNotHold, Holds, DoesNotHold],
            done(Holds, Some(Narrowed)),
        ),
        (
            vec![DoesNotHold, DoesNotHold, Holds],
            done(DoesNotHold, Some(Widened)),
        ),
        (
            vec![DoesNotHold, DoesNotHold, DoesNotHold],
            done(DoesNotHold, Some(WidenedAndNarrowed)),
        ),
        (vec![DoesNotHold, Holds, Holds], done(AnalysisFailed, None)),
    ] {
        assert_eq!(progress(&verdicts), expected, "{verdicts:?}");
    }
    for failure in [AnalysisFailed, UnrecognizedOutput, Unavailable, TimedOut] {
        for before in [
            vec![],
            vec![DoesNotHold],
            vec![DoesNotHold, Holds],
            vec![DoesNotHold, DoesNotHold],
        ] {
            let mut verdicts = before;
            verdicts.push(failure);
            assert_eq!(progress(&verdicts), done(failure, None), "{verdicts:?}");
        }
    }
}

#[trace("FR-116-AC-12")]
#[test]
fn each_direction_names_its_policies_in_opposite_order() {
    let (from, to) = ("inputs/policies-from.cedar", "inputs/policies-to.cedar");
    assert_eq!(Comparison::Equivalent.policies(), (from, to));
    assert_eq!(Comparison::ToImpliesFrom.policies(), (to, from));
    assert_eq!(Comparison::FromImpliesTo.policies(), (from, to));
}

#[trace("FR-115-AC-7", "FR-116-AC-7")]
#[test]
fn completed_steps_stay_in_order_when_a_later_check_fails() {
    let document = document("view", &[DoesNotHold, Holds, TimedOut]);
    let question = &document["questions"][0];
    let id = "change-impact:ClinicApp%3A%3AUser:ClinicApp%3A%3AAction%3A%3A%22view%22:\
              ClinicApp%3A%3ADocument";
    assert_eq!(question["id"], id);
    assert_eq!(question["verdict"], "timed_out");
    assert!(question.get("change_impact").is_none());
    let steps = question["steps"].as_array().expect("steps");
    let seen: Vec<_> = steps
        .iter()
        .map(|step| (step["id"].clone(), step["verdict"].clone()))
        .collect();
    assert_eq!(
        seen,
        [
            (json!(format!("{id}:equivalent")), json!("does_not_hold")),
            (json!(format!("{id}:to-implies-from")), json!("holds")),
            (json!(format!("{id}:from-implies-to")), json!("timed_out")),
        ]
    );
    assert!(!document.to_string().contains("requestId"));
}

#[trace("FR-115-AC-12")]
#[test]
fn contradictory_checks_have_no_classification() {
    let document = document("view", &[DoesNotHold, Holds, Holds]);
    let question = &document["questions"][0];
    assert_eq!(question["verdict"], "analysis_failed");
    assert!(question.get("change_impact").is_none());
    assert_eq!(question["steps"].as_array().map(Vec::len), Some(3));

    for (verdict, impact) in [
        ("holds", Some("narrowed")),
        ("holds", Some("unchanged")),
        ("does_not_hold", Some("widened")),
        ("holds", None),
        ("analysis_failed", Some("narrowed")),
    ] {
        let mut changed = document.clone();
        changed["questions"][0]["verdict"] = json!(verdict);
        if let Some(impact) = impact {
            changed["questions"][0]["change_impact"] = json!(impact);
        }
        assert!(!is_accepted(&changed), "{verdict} {impact:?}");
    }
}

#[trace("FR-115-AC-1", "FR-115-AC-7", "FR-116-AC-12")]
#[test]
fn a_changed_step_or_field_is_refused() {
    let document = document("view", &[DoesNotHold, DoesNotHold, Holds]);
    assert!(is_accepted(&document));
    let steps = document["questions"][0]["steps"].clone();
    for (path, value) in [
        ("/questions/0/change_impact", json!("other")),
        ("/questions/0/change_impact", json!("narrowed")),
        ("/questions/0/kind", json!("action_closed")),
        ("/questions/0/id", json!("change-impact:other")),
        ("/questions/0/steps", json!([steps[0], steps[2], steps[1]])),
        ("/questions/0/steps", json!([steps[0], steps[1]])),
        (
            "/questions/0/steps",
            json!([steps[0], steps[1], steps[2], steps[2]]),
        ),
        ("/questions/0/steps/1/inputs", steps[0]["inputs"].clone()),
        ("/questions/0/steps/1/primitive", json!("equivalent")),
        ("/questions/0/inputs/from", json!("")),
    ] {
        let mut changed = document.clone();
        *changed.pointer_mut(path).expect("path") = value;
        assert!(!is_accepted(&changed), "{path}");
    }
}

#[trace("FR-115-AC-15", "FR-116-AC-5", "FR-116-AC-11")]
#[test]
fn traces_come_only_from_the_binding_of_the_same_environment() {
    let bound = document("edit", &[Holds]);
    let question = &bound["questions"][0];
    assert_eq!(question["traces"], json!(["AC-edit-1", "AC-edit-2"]));
    assert_eq!(
        question["trace_binding"],
        binding("edit", &["AC-edit-1", "AC-edit-2"])
    );
    // Its environment has an ordinary question with a trace, but no binding.
    let unbound = document("view", &[Holds]);
    let question = &unbound["questions"][0];
    assert_eq!(question["change_impact"], "unchanged");
    assert_eq!(question["traces"], json!([]));
    assert_eq!(question["trace_binding"], Value::Null);
}

#[trace("FR-115-AC-16", "FR-116-AC-11")]
#[test]
fn a_binding_that_does_not_match_its_question_is_refused() {
    let bound = document("edit", &[Holds]);
    let unbound = document("view", &[Holds]);
    assert!(is_accepted(&bound) && is_accepted(&unbound));
    let mut reordered = bound.clone();
    reordered["questions"][0]["traces"] = json!(["AC-edit-2", "AC-edit-1"]);
    assert!(is_accepted(&reordered));
    for (document, field, value) in [
        (
            &bound,
            "trace_binding",
            binding("view", &["AC-edit-1", "AC-edit-2"]),
        ),
        (&bound, "trace_binding", binding("edit", &["AC-edit-1"])),
        (&bound, "trace_binding", Value::Null),
        (&bound, "traces", json!(["AC-edit-1"])),
        (&unbound, "traces", json!(["AC-ordinary"])),
    ] {
        let mut changed = document.clone();
        changed["questions"][0][field] = value;
        assert!(!is_accepted(&changed), "{changed}");
    }
    let mut absent = unbound;
    let question = absent["questions"][0].as_object_mut().expect("question");
    question.remove("trace_binding");
    assert!(!is_accepted(&absent));
}

#[trace("FR-116-AC-11")]
#[test]
fn different_environments_never_share_an_id() {
    let id = |principal: &str, action: &str| {
        question_id(&RequestEnvironment {
            principal_type: principal.to_owned(),
            action: action.to_owned(),
            resource_type: "R".to_owned(),
        })
    };
    assert_eq!(id("A", "é %"), "change-impact:A:%C3%A9%20%25:R");
    assert_ne!(id("A:B", "C"), id("A", "B:C"));
    assert_ne!(id("A", "%3A"), id("A", ":"));
}
