// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The `cedar-analysis` command over ordinary question sets (FR-115, FR-117).
//!
//! Each scenario runs against stand-ins that replay what Cedar 4.14.1 with
//! `analyze` and cvc5 1.3.1 printed. With the `real-tool-tests` feature, `make
//! cedar-analysis-integration` runs the same scenarios against those tools.

#[path = "support/cedar_analysis.rs"]
mod support;

use std::{fs, os::unix::fs::symlink, path::PathBuf, process::Command};

use ix_trace_rs::trace;
use serde_json::{Value, json};
use support::{Bundle, Tools, environment};

const PLAIN: &str = "plain.cedarschema";
const ROLES: &str = "roles.cedarschema";
const NO_USER_ROLES: &str = "no-user-roles.cedarschema";

/// Asserts the block Cedar prints after the counterexample marker. Entity order
/// differs between runs of the real solver, so only its frame is fixed.
fn assert_counterexample(step: &Value) {
    let witness = step["counterexample"].as_str().expect("counterexample");
    assert!(
        witness.starts_with("principal: ClinicApp::User::"),
        "{witness}"
    );
    assert!(
        witness.contains("\ncontext: {}\nentities: [\n"),
        "{witness}"
    );
    assert!(witness.ends_with("\n]\n"), "{witness}");
}

fn disjoint_policies_hold(tools: &Tools) {
    let bundle = Bundle::new("alice", PLAIN).never_permits("bob", "bob");
    let question = bundle.run(tools).question();
    assert_eq!(
        question,
        json!({
            "id": "bob",
            "kind": "never_permits",
            "request_env": environment(),
            "inputs": {
                "policy_path": "inputs/application.cedar",
                "schema_path": "inputs/schema.cedarschema",
                "policies2_path": "policies/000001.cedar"
            },
            "verdict": "holds",
            "steps": [{
                "id": "bob:run",
                "primitive": "disjoint",
                "inputs": {
                    "policies1_path": "inputs/application.cedar",
                    "policies2_path": "policies/000001.cedar",
                    "schema_path": "inputs/schema.cedarschema"
                },
                "verdict": "holds",
                "exit_code": 0,
                "counterexample": null,
                "stdout_excerpt": "✓ Policy sets are disjoint: VERIFIED\n",
                "stderr_excerpt": ""
            }],
            "traces": ["AC-bob"]
        })
    );
    tools.assert_calls(&[
        "validate",
        "always-denies bob.cedar",
        "disjoint alice.cedar bob.cedar",
    ]);
}

fn overlapping_policies_do_not_hold(tools: &Tools) {
    let bundle = Bundle::new("alice", PLAIN).never_permits("alice", "alice");
    let question = bundle.run(tools).question();
    assert_eq!(question["verdict"], "does_not_hold");
    let step = &question["steps"][0];
    assert_eq!(step["exit_code"], 0);
    assert_counterexample(step);
    let stdout = step["stdout_excerpt"].as_str().expect("excerpt");
    assert_eq!(
        stdout,
        format!(
            "✗ Policy sets are disjoint: DOES NOT HOLD\n  Counterexample found:\n{}",
            step["counterexample"].as_str().expect("counterexample")
        )
    );
}

fn action_closed_has_one_policy_set(tools: &Tools) {
    let bundle = Bundle::new("deny-all", PLAIN).action_closed("closed");
    let outcome = bundle.run(tools);
    let question = outcome.question();
    assert_eq!(question["verdict"], "holds");
    assert_eq!(question["steps"][0]["primitive"], "always-denies");
    assert_eq!(
        question["inputs"],
        json!({
            "policy_path": "inputs/application.cedar",
            "schema_path": "inputs/schema.cedarschema"
        })
    );
    assert_eq!(
        question["steps"][0]["inputs"],
        json!({
            "policies_path": "inputs/application.cedar",
            "schema_path": "inputs/schema.cedarschema"
        })
    );
    tools.assert_calls(&["validate", "always-denies deny-all.cedar"]);
}

/// A user can hold both roles, so "billing never views" is only a question
/// about users who are not also clinicians.
fn role_questions_answer_for_users_with_both_roles(tools: &Tools) {
    let bundle = Bundle::new("clinician", ROLES)
        .never_permits("exclusive", "billing-unless-clinician")
        .never_permits("any-billing", "billing");
    let document = bundle.run(tools).document();
    assert_eq!(document["questions"][0]["id"], "exclusive");
    assert_eq!(document["questions"][0]["verdict"], "holds");
    let both = &document["questions"][1];
    assert_eq!(both["id"], "any-billing");
    assert_eq!(both["verdict"], "does_not_hold");
    let witness = both["steps"][0]["counterexample"]
        .as_str()
        .expect("witness");
    for role in ["billing", "clinician"] {
        assert!(
            witness.contains(&format!("ClinicApp::Role::\"{role}\"")),
            "{witness}"
        );
    }

    let granted = Bundle::new("clinician-and-billing", ROLES)
        .never_permits("exclusive", "billing-unless-clinician");
    let question = granted.run(tools).question();
    assert_eq!(question["verdict"], "does_not_hold");
    assert_counterexample(&question["steps"][0]);
}

fn a_json_schema_gives_the_same_verdict(tools: &Tools) {
    let bundle = Bundle::new("clinician", "roles.cedarschema.json")
        .never_permits("exclusive", "billing-unless-clinician");
    let question = bundle.run(tools).question();
    assert_eq!(question["verdict"], "holds");
    assert_eq!(
        question["inputs"]["schema_path"],
        "inputs/schema.cedarschema.json"
    );
}

fn ignored_templates_are_a_failed_analysis(tools: &Tools) {
    let first = Bundle::new("alice-and-template", PLAIN).never_permits("first", "bob");
    let step = first.run(tools).question()["steps"][0].clone();
    assert_eq!(step["verdict"], "analysis_failed");
    assert_eq!(step["exit_code"], 0);
    assert_eq!(
        step["stdout_excerpt"],
        "✓ Policy sets are disjoint: VERIFIED\n"
    );
    let warning = step["stderr_excerpt"].as_str().expect("stderr");
    assert!(
        warning.contains("first policy set contains 1 policy template(s)"),
        "{warning}"
    );

    // The question guard reads the question's policy first.
    let second = Bundle::new("alice", PLAIN).never_permits("second", "alice-and-template");
    let step = second.run(tools).question()["steps"][0].clone();
    assert_eq!(step["verdict"], "analysis_failed");
    assert!(step.get("exit_code").is_none(), "{step}");
    assert_eq!(step["stdout_excerpt"], "");
    let warning = step["stderr_excerpt"].as_str().expect("stderr");
    assert!(warning.contains("policy set contains 1 policy template(s)"));
}

fn a_broken_policy_is_a_failed_analysis(tools: &Tools) {
    let bundle = Bundle::new("broken", PLAIN).action_closed("broken");
    let step = bundle.run(tools).question()["steps"][0].clone();
    assert_eq!(step["verdict"], "analysis_failed");
    assert_eq!(step["exit_code"], 1);
    assert_eq!(step["counterexample"], Value::Null);
}

fn a_malformed_schema_decides_every_question(tools: &Tools) {
    let bundle = Bundle::new("alice", "malformed.cedarschema")
        .action_closed("closed")
        .never_permits("bob", "bob");
    let document = bundle.run(tools).document();
    for question in document["questions"].as_array().expect("questions") {
        assert_eq!(question["verdict"], "analysis_failed", "{question}");
        let step = &question["steps"][0];
        assert!(step.get("exit_code").is_none(), "{step}");
        let diagnostic = step["stderr_excerpt"].as_str().expect("diagnostic");
        assert!(
            diagnostic.contains("failed to parse schema from file"),
            "{diagnostic}"
        );
    }
    tools.assert_calls(&["validate"]);
}

fn an_environment_the_schema_does_not_admit_is_refused(tools: &Tools) {
    for resource in ["ClinicApp::Documnet", "ClinicApp::User"] {
        let bundle = Bundle::new("clinician", ROLES)
            .action_closed("closed")
            .in_environment("resource_type", resource);
        let message = bundle.run(tools).refusal("cedar_environment_invalid");
        assert!(message.contains(resource), "{message}");
        assert!(message.contains("for policy `policy0`"), "{message}");
    }
    if let Some(calls) = tools.calls() {
        let primitives = calls.iter().filter(|call| call.contains(".cedar"));
        assert_eq!(primitives.count(), 0, "{calls:?}");
    }
}

/// The schema declares the action, and Cedar warns about its name. The refusal
/// says what Cedar said, not that the schema lacks the environment.
fn a_warning_about_a_declared_environment_is_refused_with_its_diagnostic(tools: &Tools) {
    let action = "ClinicApp::Action::\"閲覧view\"";
    let bundle = Bundle::new("deny-all", "mixed-script.cedarschema")
        .action_closed("closed")
        .in_environment("action", action);
    let message = bundle.run(tools).refusal("cedar_environment_invalid");
    assert!(message.contains(action), "{message}");
    assert!(message.contains("contains mixed scripts"), "{message}");
    assert!(!message.contains("schema does not"), "{message}");
    tools.assert_calls(&["validate"]);
}

/// The first question could be answered; the refused one comes second.
fn a_refused_second_question_stops_the_first(tools: impl Fn() -> Tools) {
    let bundle = Bundle::new("clinician", ROLES)
        .never_permits("good", "billing-unless-clinician")
        .never_permits("empty-question", "billing-edit");
    let run = tools();
    let message = bundle.run(&run).refusal("cedar_question_matches_nothing");
    assert!(message.contains("empty-question"), "{message}");
    run.assert_calls(&[
        "validate",
        "always-denies billing-unless-clinician.cedar",
        "always-denies billing-edit.cedar",
    ]);

    let mut bundle = Bundle::new("clinician", ROLES)
        .action_closed("good")
        .action_closed("other");
    let mut mistyped = environment();
    mistyped["resource_type"] = json!("ClinicApp::Documnet");
    bundle.questions["questions"][1]["request_env"] = mistyped.clone();
    bundle.questions["environments"] = json!([environment(), mistyped]);
    let run = tools();
    let message = bundle.run(&run).refusal("cedar_environment_invalid");
    assert!(message.contains("ClinicApp::Documnet"), "{message}");
    run.assert_calls(&["validate", "validate"]);
}

fn a_question_policy_that_matches_no_request_is_refused(tools: &Tools) {
    // The first policy names another action than the environment. The second
    // names a role that no user can belong to under its schema.
    for (schema, policy) in [(ROLES, "billing-edit"), (NO_USER_ROLES, "billing")] {
        let bundle = Bundle::new("clinician", schema).never_permits("empty-question", policy);
        let message = bundle.run(tools).refusal("cedar_question_matches_nothing");
        assert!(message.contains("empty-question"), "{message}");
    }
    if let Some(calls) = tools.calls() {
        assert!(!calls.iter().any(|call| call.starts_with("disjoint")));
    }
}

/// The application grants billing access, and the schema says that no user has
/// a role. Cedar verifies both questions; the verdicts say nothing about a
/// service that puts users in roles all the same.
fn a_grant_the_schema_cannot_express_is_not_seen(tools: &Tools) {
    let bundle = Bundle::new("billing", NO_USER_ROLES)
        .action_closed("closed")
        .never_permits("anyone", "anyone");
    let document = bundle.run(tools).document();
    assert_eq!(document["questions"][0]["verdict"], "holds");
    assert_eq!(document["questions"][1]["verdict"], "holds");
}

fn another_version_is_refused(mut tools: Tools) {
    let bundle = Bundle::new("deny-all", PLAIN).action_closed("closed");
    for (cedar, cvc5, named) in [
        ("4.14.10", "1.3.1", "cedar"),
        ("4.14", "1.3.1", "cedar"),
        ("4.14.1", "1.3.10", "cvc5"),
        ("4.14.1", "1.3", "cvc5"),
    ] {
        cedar.clone_into(&mut tools.cedar_version);
        cvc5.clone_into(&mut tools.cvc5_version);
        let message = bundle.run(&tools).refusal("tool_version_mismatch");
        assert!(message.starts_with(named), "{message}");
    }
    if let Some(calls) = tools.calls() {
        assert!(calls.iter().all(|call| call == "--version"), "{calls:?}");
    }
}

fn a_missing_tool_is_unavailable(tools: impl Fn() -> Tools) {
    let bundle = Bundle::new("alice", PLAIN)
        .never_permits("bob", "bob")
        .action_closed("closed");
    let mut without_cedar = tools();
    without_cedar.cedar = PathBuf::from("/opt/absent/cedar");
    let mut without_cvc5 = tools();
    without_cvc5.cvc5 = PathBuf::from("/opt/absent/cvc5");
    for (tools, named) in [
        (without_cedar, "cedar"),
        (without_cvc5, "cvc5"),
        (tools().with_unreadable("cvc5"), "cvc5"),
    ] {
        bundle.run(&tools).assert_unavailable(named, 2);
        if let Some(calls) = tools.calls() {
            assert_eq!(calls, ["--version"]);
        }
        fs::remove_file(bundle.result_path()).expect("remove result");
    }
}

#[trace("FR-120-AC-4")]
#[test]
fn a_tool_that_fails_its_version_run_shows_why() {
    let mut tools = Tools::replay();
    fs::write(
        &tools.cedar,
        "#!/bin/sh\necho stand-in-cedar-reason >&2\nexit 3\n",
    )
    .expect("failing stand-in");
    "9.9.9".clone_into(&mut tools.cedar_version);
    let bundle = Bundle::new("alice", PLAIN).action_closed("closed");
    let outcome = bundle.run(&tools);
    outcome.assert_unavailable("cedar", 1);
    assert!(
        outcome
            .stderr
            .contains("exit status: 3 and said: stand-in-cedar-reason"),
        "{}",
        outcome.stderr
    );
}

#[trace("FR-117-AC-1", "FR-115-AC-2", "FR-115-AC-6")]
#[test]
fn replayed_disjoint_policies_hold() {
    disjoint_policies_hold(&Tools::replay());
}

#[trace("FR-115-AC-2")]
#[test]
fn replayed_overlapping_policies_do_not_hold() {
    overlapping_policies_do_not_hold(&Tools::replay());
}

#[trace("FR-115-AC-13", "FR-117-AC-4")]
#[test]
fn replayed_action_closed_has_one_policy_set() {
    action_closed_has_one_policy_set(&Tools::replay());
}

#[trace("FR-115-AC-5")]
#[test]
fn replayed_role_questions_answer_for_users_with_both_roles() {
    role_questions_answer_for_users_with_both_roles(&Tools::replay());
}

#[trace("FR-117-AC-1")]
#[test]
fn replayed_json_schema_gives_the_same_verdict() {
    a_json_schema_gives_the_same_verdict(&Tools::replay());
}

#[trace("FR-115-AC-9", "FR-115-AC-14")]
#[test]
fn replayed_ignored_templates_are_a_failed_analysis() {
    ignored_templates_are_a_failed_analysis(&Tools::replay());
}

#[trace("FR-115-AC-4", "FR-117-AC-5")]
#[test]
fn replayed_broken_policy_is_a_failed_analysis() {
    a_broken_policy_is_a_failed_analysis(&Tools::replay());
}

#[trace("FR-117-AC-10")]
#[test]
fn replayed_malformed_schema_decides_every_question() {
    a_malformed_schema_decides_every_question(&Tools::replay());
}

#[trace("FR-117-AC-10")]
#[test]
fn replayed_environment_the_schema_does_not_admit_is_refused() {
    an_environment_the_schema_does_not_admit_is_refused(&Tools::replay());
}

#[trace("FR-117-AC-10")]
#[test]
fn replayed_warning_about_a_declared_environment_is_refused_with_its_diagnostic() {
    a_warning_about_a_declared_environment_is_refused_with_its_diagnostic(&Tools::replay());
}

#[trace("FR-117-AC-10", "FR-117-AC-11")]
#[test]
fn replayed_refused_second_question_stops_the_first() {
    a_refused_second_question_stops_the_first(Tools::replay);
}

#[trace("FR-117-AC-9")]
#[test]
fn a_tool_without_an_established_version_answers_no_question() {
    for (tools, name, checks) in Tools::without_established_version() {
        let bundle = Bundle::new("alice", PLAIN)
            .never_permits("bob", "bob")
            .action_closed("closed");
        bundle.run(&tools).assert_unavailable(name, 2);
        assert_eq!(tools.calls(), Some(vec!["--version".to_owned(); checks]));
    }
}

#[trace("FR-117-AC-11")]
#[test]
fn replayed_question_policy_that_matches_no_request_is_refused() {
    a_question_policy_that_matches_no_request_is_refused(&Tools::replay());
}

#[trace("FR-117-AC-12")]
#[test]
fn replayed_grant_the_schema_cannot_express_is_not_seen() {
    a_grant_the_schema_cannot_express_is_not_seen(&Tools::replay());
}

/// The page for customers knows every verdict and refusal it is about, and shows
/// the policies that the real tools answer below.
#[trace("FR-117-AC-14")]
#[test]
fn the_page_and_the_help_name_what_the_analysis_does_not_cover() {
    let page = include_str!("../docs/policy-analysis-limits.md");
    for verdict in [
        "holds",
        "does_not_hold",
        "analysis_failed",
        "unrecognized_output",
        "unavailable",
        "timed_out",
    ] {
        assert!(page.contains(&format!("\n| `{verdict}` |")), "{verdict}");
    }
    for code in [
        "cedar_question_matches_nothing",
        "cedar_environment_invalid",
        "tool_version_mismatch",
        "cedar_analysis_input_invalid",
        "schema_changed",
        "cedar_analysis_too_many_environments",
    ] {
        assert!(page.contains(&format!("`{code}`")), "{code}");
    }
    assert!(page.contains("larger than 8388608 bytes"));
    for (policy, statement) in [
        ("alice-and-template", 0),
        ("template-written-out", 0),
        ("approved-checked", 1),
    ] {
        let bytes = support::fixture(&format!("policies/{policy}.cedar"));
        let text = String::from_utf8(bytes).expect("policy text");
        let line = text.lines().nth(statement).expect("policy line");
        assert!(page.contains(line.trim_end_matches(';')), "{line}");
    }

    let help = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["cedar-analysis", "--help"])
        .output()
        .expect("help");
    let help = String::from_utf8(help.stdout).expect("help text");
    for case in ["policy templates", "`has` check", "analysis_failed"] {
        assert!(help.contains(case), "{case}: {help}");
    }
}

#[trace("FR-117-AC-9")]
#[test]
fn replayed_other_version_is_refused() {
    another_version_is_refused(Tools::replay());
}

#[trace("FR-117-AC-5", "FR-117-AC-9")]
#[test]
fn replayed_missing_tool_is_unavailable() {
    a_missing_tool_is_unavailable(Tools::replay);
}

#[cfg(feature = "real-tool-tests")]
mod real {
    use super::{Bundle, PLAIN, Tools, trace};

    const OPTIONAL: &str = "optional-attribute.cedarschema";

    #[trace("FR-117-AC-2", "FR-115-AC-2")]
    #[test]
    fn disjoint_policies_hold() {
        super::disjoint_policies_hold(&Tools::real());
    }

    #[trace("FR-117-AC-3", "FR-115-AC-2")]
    #[test]
    fn overlapping_policies_do_not_hold() {
        super::overlapping_policies_do_not_hold(&Tools::real());
    }

    #[trace("FR-117-AC-4", "FR-115-AC-13")]
    #[test]
    fn action_closed_has_one_policy_set() {
        super::action_closed_has_one_policy_set(&Tools::real());
        super::a_json_schema_gives_the_same_verdict(&Tools::real());
    }

    #[trace("FR-117-AC-4")]
    #[test]
    fn role_questions_answer_for_users_with_both_roles() {
        super::role_questions_answer_for_users_with_both_roles(&Tools::real());
    }

    #[trace("FR-115-AC-9", "FR-115-AC-14")]
    #[test]
    fn ignored_templates_are_a_failed_analysis() {
        super::ignored_templates_are_a_failed_analysis(&Tools::real());
    }

    /// What `docs/policy-analysis-limits.md` tells a customer to write instead.
    #[trace("FR-117-AC-14")]
    #[test]
    fn the_rewritten_policies_of_the_page_are_answered() {
        let verdict = |policy: &str, schema: &str, question: &str| {
            let bundle = Bundle::new(policy, schema).never_permits("question", question);
            bundle.run(&Tools::real()).question()["verdict"].clone()
        };
        for (policy, bob, anyone) in [
            ("alice-and-template", "analysis_failed", "analysis_failed"),
            ("template-written-out", "holds", "does_not_hold"),
        ] {
            assert_eq!(verdict(policy, PLAIN, "bob"), bob, "{policy}");
            assert_eq!(verdict(policy, PLAIN, "anyone"), anyone, "{policy}");
        }
        for (policy, not_approved, checked) in [
            ("approved", "analysis_failed", "analysis_failed"),
            ("approved-checked", "holds", "does_not_hold"),
        ] {
            assert_eq!(
                verdict(policy, OPTIONAL, "not-approved"),
                not_approved,
                "{policy}"
            );
            assert_eq!(
                verdict(policy, OPTIONAL, "approved-checked"),
                checked,
                "{policy}"
            );
        }
    }

    #[trace("FR-117-AC-5", "FR-117-AC-10")]
    #[test]
    fn broken_inputs_are_a_failed_analysis() {
        super::a_broken_policy_is_a_failed_analysis(&Tools::real());
        super::a_malformed_schema_decides_every_question(&Tools::real());
    }

    #[trace("FR-117-AC-10")]
    #[test]
    fn an_environment_the_schema_does_not_admit_is_refused() {
        super::an_environment_the_schema_does_not_admit_is_refused(&Tools::real());
        super::a_warning_about_a_declared_environment_is_refused_with_its_diagnostic(&Tools::real());
        super::a_refused_second_question_stops_the_first(Tools::real);
    }

    #[trace("FR-117-AC-11")]
    #[test]
    fn a_question_policy_that_matches_no_request_is_refused() {
        super::a_question_policy_that_matches_no_request_is_refused(&Tools::real());
    }

    #[trace("FR-117-AC-12")]
    #[test]
    fn a_grant_the_schema_cannot_express_is_not_seen() {
        super::a_grant_the_schema_cannot_express_is_not_seen(&Tools::real());
    }

    #[trace("FR-117-AC-5", "FR-117-AC-9")]
    #[test]
    fn another_version_is_refused_and_a_missing_tool_is_unavailable() {
        super::another_version_is_refused(Tools::real());
        super::a_missing_tool_is_unavailable(Tools::real);
    }
}

#[trace("FR-117-AC-5")]
#[test]
fn a_cedar_build_without_symbolic_analysis_is_unavailable() {
    let tools = Tools::replay().with_standard_cedar();
    let bundle = Bundle::new("alice", PLAIN).action_closed("closed");
    let step = bundle.run(&tools).question()["steps"][0].clone();
    assert_eq!(step["verdict"], "unavailable");
    assert_eq!(step["exit_code"], 2);
}

#[trace("FR-115-AC-3", "FR-115-AC-5")]
#[test]
fn equal_evidence_gives_equal_bytes_and_keeps_question_order() {
    let run = || {
        let bundle = Bundle::new("clinician", ROLES)
            .never_permits("z-last-by-name", "billing")
            .never_permits("a-first-by-name", "billing-unless-clinician");
        bundle.run(&Tools::replay()).result.expect("result")
    };
    let first = run();
    assert_eq!(first, run());
    let document: Value = serde_json::from_slice(&first).expect("result JSON");
    assert_eq!(document["questions"][0]["id"], "z-last-by-name");
    assert_eq!(document["questions"][1]["id"], "a-first-by-name");
    assert_eq!(
        engineering_assurance::policy_analysis::AnalysisResult::parse(&first)
            .expect("a conforming result")
            .encode()
            .expect("the same result"),
        first
    );

    let bundle =
        Bundle::new("approved", "attributes.cedarschema").never_permits("attr", "approved");
    let question = bundle.run(&Tools::replay()).question();
    assert_eq!(
        question["steps"][0]["counterexample"],
        "principal: ClinicApp::User::\"\", action: ClinicApp::Action::\"view\", \
         resource: ClinicApp::Document::\"\"\ncontext: {}\nentities: [\n  \
         ClinicApp::User::\"\" {\n    approved: true,\n  },\n  \
         ClinicApp::Action::\"view\",\n  ClinicApp::Document::\"\",\n]\n"
    );
}

#[trace("FR-117-AC-8")]
#[test]
fn a_set_without_work_or_with_an_unknown_field_is_refused_before_launch() {
    let tools = Tools::replay();
    let empty = Bundle::new("alice", PLAIN);
    empty.run(&tools).refusal("cedar_analysis_no_questions");

    let refuse = |change: fn(&mut Value), named: &str| {
        let mut bundle = Bundle::new("alice", PLAIN)
            .never_permits("one", "bob")
            .never_permits("two", "bob");
        change(&mut bundle.questions);
        let message = bundle
            .run(&tools)
            .refusal("cedar_analysis_question_set_invalid");
        assert!(message.contains(named), "{named}: {message}");
    };
    refuse(|set| set["extra"] = json!(1), "extra");
    refuse(
        |set| set["questions"][0]["extra"] = json!(1),
        "/questions/0",
    );
    refuse(|set| set["questions"][1]["id"] = json!("one"), "one");
    refuse(|set| set["status"] = json!("no_work"), "status");
    refuse(
        |set| set["policy_path"] = json!("../a.cedar"),
        "/policy_path",
    );
    refuse(
        |set| set["policy_path"] = json!("/etc/a.cedar"),
        "/policy_path",
    );
    refuse(
        |set| set["schema_path"] = json!("inputs/schema.txt"),
        "/schema_path",
    );
    refuse(
        |set| {
            let environment = set["environments"][0].clone();
            set["environments"] = json!([environment, environment]);
        },
        "/environments",
    );
    // A type name that would add policy text to the environment guard.
    refuse(
        |set| {
            set["questions"][0]["request_env"]["resource_type"] =
                json!("ClinicApp::Document); permit(principal, action, resource");
        },
        "/questions/0",
    );
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-117-AC-8")]
#[test]
fn an_absent_or_linked_input_is_refused_before_launch() {
    let tools = Tools::replay();
    for (field, path) in [
        ("policy_path", "inputs/application.cedar"),
        ("schema_path", "inputs/schema.cedarschema"),
        ("policies2_path", "policies/000001.cedar"),
    ] {
        let bundle = Bundle::new("alice", PLAIN).never_permits("bob", "bob");
        let input = bundle.directory.path().join(path);
        let moved = bundle.directory.path().join("moved");
        fs::rename(&input, &moved).expect("move input");
        let absent = bundle.run(&tools).refusal("cedar_analysis_input_invalid");
        symlink(&moved, &input).expect("linked input");
        let linked = bundle.run(&tools).refusal("cedar_analysis_input_invalid");
        fs::remove_file(&input).expect("remove link");
        fs::create_dir(&input).expect("directory input");
        let directory = bundle.run(&tools).refusal("cedar_analysis_input_invalid");
        for message in [absent, linked, directory] {
            assert!(message.contains(field), "{message}");
            assert!(message.contains(path), "{message}");
        }
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-117-AC-13")]
#[test]
fn the_result_path_and_the_tool_options_are_checked_before_launch() {
    let tools = Tools::replay();
    let bundle = Bundle::new("deny-all", PLAIN).action_closed("closed");
    fs::write(bundle.result_path(), b"kept").expect("existing result");
    let outcome = bundle.run(&tools);
    assert_eq!(outcome.code, Some(2));
    assert_eq!(
        outcome.error.expect("typed error")["code"],
        "cedar_analysis_result_exists"
    );
    assert_eq!(outcome.result.as_deref(), Some(b"kept".as_slice()));
    fs::remove_file(bundle.result_path()).expect("remove result");

    for relative in ["cedar", "cvc5"] {
        let mut tools = Tools::replay();
        let path = if relative == "cedar" {
            &mut tools.cedar
        } else {
            &mut tools.cvc5
        };
        *path = PathBuf::from("bin").join(relative);
        let message = bundle
            .run(&tools)
            .refusal("cedar_analysis_tool_path_invalid");
        assert!(message.contains(&format!("--{relative} ")), "{message}");
    }

    for option in ["--cedar", "--cedar-version", "--cvc5", "--cvc5-version"] {
        let complete = bundle.command(&tools);
        let arguments: Vec<_> = complete.get_args().map(ToOwned::to_owned).collect();
        let at = arguments
            .iter()
            .position(|argument| argument == option)
            .expect("option");
        let mut command = Command::new(complete.get_program());
        command.args(&arguments[..at]).args(&arguments[at + 2..]);
        let outcome = bundle.outcome(&mut command);
        assert_eq!(outcome.code, Some(2), "{option}");
        assert!(outcome.stderr.contains(option), "{}", outcome.stderr);
        assert!(outcome.result.is_none());
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-117-AC-12")]
#[test]
fn the_help_text_states_the_limit_of_a_holds_verdict() {
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["cedar-analysis", "--help"])
        .output()
        .expect("the Cargo-built CLI must start");
    let help = String::from_utf8(output.stdout).expect("help text");
    let help = help.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        help.contains(
            "A holds verdict covers only requests and entities that conform to the supplied \
             schema. It says nothing about a service that does not validate its entities \
             against that schema."
        ),
        "{help}"
    );
}

#[trace("FR-117-AC-6")]
#[test]
fn the_integration_target_refuses_an_invalid_tool_path() {
    let plain = tempfile::NamedTempFile::new().expect("plain file");
    let plain = plain.path().to_str();
    for (cedar, cvc5, named) in [
        (None, Some("/bin/true"), "EA_TEST_CEDAR"),
        (Some("bin/cedar"), Some("/bin/true"), "EA_TEST_CEDAR"),
        (plain, Some("/bin/true"), "EA_TEST_CEDAR"),
        (Some("/bin/true"), None, "EA_TEST_CVC5"),
        (Some("/bin/true"), Some("bin/cvc5"), "EA_TEST_CVC5"),
        (Some("/bin/true"), plain, "EA_TEST_CVC5"),
    ] {
        let mut make = Command::new("make");
        make.args([
            "-C",
            env!("CARGO_MANIFEST_DIR"),
            "cedar-analysis-integration",
        ])
        .env("CARGO", "/bin/false")
        .env_remove("EA_TEST_CEDAR")
        .env_remove("EA_TEST_CVC5");
        for (name, value) in [("EA_TEST_CEDAR", cedar), ("EA_TEST_CVC5", cvc5)] {
            if let Some(value) = value {
                make.env(name, value);
            }
        }
        let output = make.output().expect("make must start");
        assert_eq!(output.status.code(), Some(2), "{cedar:?} {cvc5:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(named), "{stderr}");
    }
}

#[test]
fn every_fixture_has_distinct_bytes() {
    // The stand-in names a staged file by its bytes.
    for directory in ["policies", "schemas"] {
        let mut contents: Vec<_> = fs::read_dir(format!("{}/{directory}", support::FIXTURES))
            .expect("fixtures")
            .map(|entry| fs::read(entry.expect("entry").path()).expect("fixture file"))
            .collect();
        let files = contents.len();
        contents.sort();
        contents.dedup();
        assert_eq!(contents.len(), files);
    }
}
