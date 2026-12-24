// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! `cedar-analysis --change-impact` over real git repositories (FR-116).
//!
//! The scenarios run against replayed Cedar output, and with the
//! `real-tool-tests` feature against the real Cedar CLI and cvc5.

#[path = "support/cedar_analysis.rs"]
mod support;

use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};

use ix_trace_rs::trace;
use serde_json::{Value, json};
use support::{Bundle, Outcome, Tools, environment, fixture};
use tempfile::TempDir;

const POLICY: &str = "authz/app.cedar";
const SCHEMA: &str = "authz/schema.cedarschema";
const JSON_SCHEMA: &str = "authz/schema.cedarschema.json";
const ROLES: &str = "roles.cedarschema";
/// What the stand-in calls the translation of the `roles` schema.
const TRANSLATION: &str =
    "cedar translate-schema --direction cedar-to-json-with-resolved-types roles.cedarschema";

/// Git with no configuration of the host.
fn git_command(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .env_remove("GIT_DIR")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=example@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ]);
    command
}

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = git_command(directory)
        .args(arguments)
        .output()
        .expect("git must start");
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output")
        .trim()
        .to_owned()
}

/// A repository in which each tag holds one version of the policy.
struct Repository {
    directory: TempDir,
}

impl Repository {
    fn new(schema: &str) -> Self {
        let directory = tempfile::tempdir().expect("repository directory");
        git(directory.path(), &["init", "-q", "-b", "main"]);
        fs::create_dir(directory.path().join("authz")).expect("authz");
        let path = if schema.ends_with("json") {
            JSON_SCHEMA
        } else {
            SCHEMA
        };
        fs::write(
            directory.path().join(path),
            fixture(&format!("schemas/{schema}")),
        )
        .expect("schema");
        Self { directory }
    }

    /// A repository with one tag for each named policy, named after it.
    fn with_policies(schema: &str, policies: &[&str]) -> Self {
        let repository = Self::new(schema);
        for policy in policies {
            let bytes = fixture(&format!("policies/{policy}.cedar"));
            fs::write(repository.path().join(POLICY), bytes).expect("policy");
            repository.commit(policy);
        }
        repository
    }

    fn path(&self) -> &Path {
        self.directory.path()
    }

    fn commit(&self, tag: &str) {
        git(self.path(), &["add", "-A"]);
        git(
            self.path(),
            &["commit", "-q", "--allow-empty", "-m", "Change the policy"],
        );
        git(self.path(), &["tag", tag]);
    }
}

fn command(bundle: &Bundle, tools: &Tools, repository: &Path, from: &str, to: &str) -> Command {
    let mut command = bundle.command(tools);
    command
        .arg("--change-impact")
        .arg("--repository")
        .arg(repository)
        .args(["--from", from, "--to", to]);
    command
}

/// Compares two tags with a question set that asks no question of its own.
fn compare(tools: &Tools, repository: &Path, from: &str, to: &str) -> Outcome {
    let bundle = Bundle::new("clinician", ROLES);
    bundle.outcome(&mut command(&bundle, tools, repository, from, to))
}

/// The environment of the `roles` schema that [`compare`] does not list.
fn edit_environment() -> Value {
    let mut edit = environment();
    edit["action"] = json!("ClinicApp::Action::\"edit\"");
    edit
}

const ID: &str = "change-impact:ClinicApp%3A%3AUser:ClinicApp%3A%3AAction%3A%3A%22view%22:\
                  ClinicApp%3A%3ADocument";

/// Asserts the ordered steps of a question: name, verdict and policy order.
fn assert_steps(question: &Value, expected: &[(&str, &str)]) {
    let steps = question["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), expected.len(), "{question}");
    for (step, (name, verdict)) in steps.iter().zip(expected) {
        assert_eq!(step["id"], format!("{ID}:{name}"));
        assert_eq!(step["verdict"], *verdict, "{step}");
        let primitive = if *name == "equivalent" {
            "equivalent"
        } else {
            "implies"
        };
        assert_eq!(step["primitive"], primitive);
        let (first, second) = if *name == "to-implies-from" {
            ("to", "from")
        } else {
            ("from", "to")
        };
        assert_eq!(
            step["inputs"],
            json!({
                "policies1_path": format!("inputs/policies-{first}.cedar"),
                "policies2_path": format!("inputs/policies-{second}.cedar"),
                "schema_path": "inputs/schema.cedarschema"
            })
        );
        let witness = step["counterexample"].as_str();
        assert_eq!(witness.is_some(), *verdict == "does_not_hold", "{step}");
        assert!(witness.is_none_or(|text| text.starts_with("principal: ClinicApp::User::")));
    }
}

/// Asserts that a witness names a user of one role only.
fn assert_witness_role(step: &Value, role: &str, other: &str) {
    let witness = step["counterexample"].as_str().expect("witness");
    let principal = witness
        .lines()
        .find(|line| line.trim_start().starts_with("ClinicApp::User::"))
        .expect("the principal's entity");
    assert!(
        principal.contains(&format!("ClinicApp::Role::\"{role}\"")),
        "{witness}"
    );
    assert!(
        !principal.contains(&format!("ClinicApp::Role::\"{other}\"")),
        "{witness}"
    );
}

fn an_equivalent_policy_is_unchanged(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-restated"]);
    let outcome = compare(tools, repository.path(), "clinician", "clinician-restated");
    let question = outcome.listed_question();
    assert_eq!(question["id"], ID);
    assert_eq!(question["kind"], "change_impact");
    assert_eq!(question["request_env"], environment());
    assert_eq!(question["verdict"], "holds");
    assert_eq!(question["change_impact"], "unchanged");
    assert_eq!(question["trace_binding"], Value::Null);
    assert_eq!(question["traces"], json!([]));
    assert_eq!(
        question["inputs"],
        json!({
            "source_policy_path": POLICY,
            "source_schema_path": SCHEMA,
            "from_policy_path": "inputs/policies-from.cedar",
            "to_policy_path": "inputs/policies-to.cedar",
            "schema_path": "inputs/schema.cedarschema",
            "from": "clinician",
            "to": "clinician-restated"
        })
    );
    assert_steps(&question, &[("equivalent", "holds")]);
    tools.assert_calls(&[
        "validate",
        "translate-schema",
        "validate",
        "equivalent clinician.cedar clinician-restated.cedar",
        "equivalent clinician.cedar clinician-restated.cedar",
    ]);
    // The document names the caller's revisions, never the commits.
    let text = String::from_utf8(outcome.result.expect("result")).expect("UTF-8");
    for tag in ["clinician", "clinician-restated"] {
        let id = git(repository.path(), &["rev-parse", tag]);
        assert!(!text.contains(&id));
    }
}

/// Every mapped environment has its own answer, in the order of the set.
fn each_mapped_environment_is_classified(tools: &Tools) {
    let policies = ["clinician", "clinician-restated", "clinician-and-billing"];
    let repository = Repository::with_policies(ROLES, &policies);
    for (to, view) in [
        ("clinician-restated", "unchanged"),
        ("clinician-and-billing", "widened"),
    ] {
        let mut bundle = Bundle::new("clinician", ROLES);
        let edit = edit_environment();
        bundle.questions["environments"] = json!([edit, environment()]);
        let mut command = command(&bundle, tools, repository.path(), "clinician", to);
        let outcome = bundle.outcome(&mut command);
        assert!(
            !outcome.stderr.contains("does not list"),
            "{}",
            outcome.stderr
        );
        let document = outcome.document();
        let questions = document["questions"].as_array().expect("questions");
        let seen: Vec<_> = questions
            .iter()
            .map(|question| (&question["request_env"], &question["change_impact"]))
            .collect();
        // No revision lets anyone edit.
        assert_eq!(
            seen,
            [(&edit, &json!("unchanged")), (&environment(), &json!(view))]
        );
    }
}

fn a_new_grant_is_widened(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let outcome = compare(
        tools,
        repository.path(),
        "clinician",
        "clinician-and-billing",
    );
    let question = outcome.listed_question();
    assert_eq!(question["verdict"], "does_not_hold");
    assert_eq!(question["change_impact"], "widened");
    assert_steps(
        &question,
        &[
            ("equivalent", "does_not_hold"),
            ("to-implies-from", "does_not_hold"),
            ("from-implies-to", "holds"),
        ],
    );
    assert_witness_role(&question["steps"][1], "billing", "clinician");
    tools.assert_calls(&[
        "validate",
        "translate-schema",
        "validate",
        "equivalent clinician.cedar clinician-and-billing.cedar",
        "implies clinician-and-billing.cedar clinician.cedar",
        "implies clinician.cedar clinician-and-billing.cedar",
        "equivalent clinician.cedar clinician-and-billing.cedar",
    ]);
}

/// The question set lists the action that nobody gains, and the later policy
/// widens the other one.
fn a_widening_in_an_unlisted_environment_is_reported(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let mut bundle = Bundle::new("clinician", ROLES);
    bundle.questions["environments"] = json!([edit_environment()]);
    let (from, to) = ("clinician", "clinician-and-billing");
    let outcome = bundle.outcome(&mut command(&bundle, tools, repository.path(), from, to));
    let document = outcome.document();
    let questions = document["questions"].as_array().expect("questions");
    assert_eq!(questions.len(), 2, "{document}");
    assert_eq!(questions[0]["request_env"], edit_environment());
    assert_eq!(questions[0]["change_impact"], "unchanged");
    assert_eq!(questions[1]["request_env"], environment());
    assert_eq!(questions[1]["verdict"], "does_not_hold");
    assert_eq!(questions[1]["change_impact"], "widened");
    assert_eq!(questions[1]["trace_binding"], Value::Null);
    assert_eq!(questions[1]["traces"], json!([]));
    assert_steps(
        &questions[1],
        &[
            ("equivalent", "does_not_hold"),
            ("to-implies-from", "does_not_hold"),
            ("from-implies-to", "holds"),
        ],
    );
    let named = "does not list principal type ClinicApp::User, \
                 action ClinicApp::Action::\"view\", resource type ClinicApp::Document";
    assert!(outcome.stderr.contains(named), "{}", outcome.stderr);
}

/// A schema in JSON format names its environments itself.
fn a_json_schema_needs_no_translation(tools: &Tools) -> Value {
    let schema = "roles.cedarschema.json";
    let (from, to) = ("clinician", "clinician-and-billing");
    let repository = Repository::with_policies(schema, &[from, to]);
    let bundle = Bundle::new("clinician", schema);
    let outcome = bundle.outcome(&mut command(&bundle, tools, repository.path(), from, to));
    let document = outcome.document();
    let questions = document["questions"].as_array().expect("questions");
    let seen: Vec<_> = questions
        .iter()
        .map(|asked| &asked["request_env"])
        .collect();
    assert_eq!(seen, [&environment(), &edit_environment()]);
    document
}

fn a_removed_grant_is_narrowed(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician-and-billing", "billing"]);
    let outcome = compare(tools, repository.path(), "clinician-and-billing", "billing");
    let question = outcome.listed_question();
    assert_eq!(question["verdict"], "holds");
    assert_eq!(question["change_impact"], "narrowed");
    assert_steps(
        &question,
        &[
            ("equivalent", "does_not_hold"),
            ("to-implies-from", "holds"),
            ("from-implies-to", "does_not_hold"),
        ],
    );
    assert_witness_role(&question["steps"][2], "clinician", "billing");
}

fn a_replaced_grant_is_both(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "billing"]);
    for (from, to) in [("clinician", "billing"), ("billing", "clinician")] {
        let question = compare(tools, repository.path(), from, to).listed_question();
        assert_eq!(question["verdict"], "does_not_hold");
        assert_eq!(question["change_impact"], "widened_and_narrowed");
        assert_steps(
            &question,
            &[
                ("equivalent", "does_not_hold"),
                ("to-implies-from", "does_not_hold"),
                ("from-implies-to", "does_not_hold"),
            ],
        );
        assert_witness_role(&question["steps"][1], to, from);
        assert_witness_role(&question["steps"][2], from, to);
    }
}

fn a_failed_check_is_not_a_change(tools: &Tools) {
    let plain = || Bundle::new("alice", "plain.cedarschema");
    let policies = ["alice", "alice-and-template", "broken"];
    let repository = Repository::with_policies("plain.cedarschema", &policies);
    for (from, to, exit) in [("alice", "alice-and-template", 0), ("broken", "alice", 1)] {
        let bundle = plain();
        let question = bundle
            .outcome(&mut command(&bundle, tools, repository.path(), from, to))
            .listed_question();
        assert_eq!(question["verdict"], "analysis_failed", "{question}");
        assert!(question.get("change_impact").is_none());
        assert_steps(&question, &[("equivalent", "analysis_failed")]);
        assert_eq!(question["steps"][0]["exit_code"], exit);
    }
}

/// The later policy grants billing access, but no user can have a role under
/// the schema, so Cedar cannot tell the two apart.
fn a_grant_the_schema_cannot_express_is_unchanged(tools: &Tools) {
    let schema = "no-user-roles.cedarschema";
    let repository = Repository::with_policies(schema, &["deny-all", "billing"]);
    let question = compare(tools, repository.path(), "deny-all", "billing").listed_question();
    assert_eq!(question["change_impact"], "unchanged");
}

fn an_environment_the_schema_does_not_admit_is_refused(tools: &Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "billing"]);
    let bundle =
        Bundle::new("clinician", ROLES).in_environment("resource_type", "ClinicApp::Documnet");
    let message = bundle
        .outcome(&mut command(
            &bundle,
            tools,
            repository.path(),
            "clinician",
            "billing",
        ))
        .refusal("cedar_environment_invalid");
    assert!(message.contains("ClinicApp::Documnet"), "{message}");
}

/// The later policy widens access. With a cvc5 that only Cedar can run, the
/// comparison would still give an answer.
fn a_solver_that_only_cedar_can_run_compares_nothing(tools: Tools) {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let tools = tools.with_unreadable("cvc5");
    compare(
        &tools,
        repository.path(),
        "clinician",
        "clinician-and-billing",
    )
    .assert_unavailable("cvc5", 1);
}

#[trace("FR-116-AC-1", "FR-116-AC-8")]
#[test]
fn replayed_equivalent_policy_is_unchanged() {
    an_equivalent_policy_is_unchanged(&Tools::replay());
}

#[trace("FR-116-AC-1", "FR-116-AC-2")]
#[test]
fn replayed_each_mapped_environment_is_classified() {
    each_mapped_environment_is_classified(&Tools::replay());
}

#[trace("FR-116-AC-2", "FR-116-AC-12", "FR-115-AC-7")]
#[test]
fn replayed_new_grant_is_widened() {
    a_new_grant_is_widened(&Tools::replay());
}

#[trace("FR-116-AC-13")]
#[test]
fn replayed_widening_in_an_unlisted_environment_is_reported() {
    a_widening_in_an_unlisted_environment_is_reported(&Tools::replay());
}

#[trace("FR-116-AC-14")]
#[test]
fn replayed_json_schema_needs_no_translation() {
    let tools = Tools::replay();
    a_json_schema_needs_no_translation(&tools);
    // Only the first guard is recorded for this schema, so neither environment
    // gets an answer and the second one is not compared.
    tools.assert_calls(&[
        "validate",
        "validate",
        "equivalent clinician.cedar clinician-and-billing.cedar",
    ]);
}

/// The translation of the schema `roles`, filled up to `length` bytes.
fn translation_of(length: usize) -> Value {
    let derived = include_str!("fixtures/cedar_analysis/derived.json");
    let derived: Value = serde_json::from_str(derived).expect("derived output");
    let mut answer = derived[TRANSLATION].clone();
    let text = answer["stdout"].as_str().expect("translation");
    answer["stdout"] = json!(format!("{text}{}", " ".repeat(length - text.len())));
    answer
}

#[trace("FR-116-AC-15")]
#[test]
fn a_translation_above_one_mebibyte_is_compared_as_a_small_one() {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let questions = |tools: &Tools| {
        let outcome = compare(
            tools,
            repository.path(),
            "clinician",
            "clinician-and-billing",
        );
        outcome.document()["questions"].clone()
    };
    let large = Tools::replay().with_fault(TRANSLATION, &translation_of(1_200_000));
    let answered = questions(&large);
    assert_eq!(answered[0]["change_impact"], "widened", "{answered}");
    assert_eq!(answered[1]["request_env"], edit_environment(), "{answered}");
    assert_eq!(answered, questions(&Tools::replay()));
}

#[trace("FR-116-AC-15")]
#[test]
fn a_failed_translation_compares_nothing() {
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    for (answer, reason) in [
        (
            json!({"exit": 1, "stdout": "", "stderr": "type is not defined"}),
            "type is not defined",
        ),
        (
            json!({"exit": 0, "stdout": "namespace ClinicApp {}", "stderr": ""}),
            "the schema in JSON format cannot be read",
        ),
        (
            translation_of(8_388_609),
            "the schema that Cedar translated to JSON is larger than 8388608 bytes",
        ),
    ] {
        let tools = Tools::replay().with_fault(TRANSLATION, &answer);
        let outcome = compare(
            &tools,
            repository.path(),
            "clinician",
            "clinician-and-billing",
        );
        // The listed environment widens, but the answer would look complete.
        let question = outcome.question();
        assert_eq!(question["verdict"], "analysis_failed", "{question}");
        assert!(question.get("change_impact").is_none(), "{question}");
        let excerpt = question["steps"][0]["stderr_excerpt"].as_str();
        assert!(excerpt.expect("excerpt").contains(reason), "{question}");
        tools.assert_calls(&["validate", "translate-schema"]);
    }
}

#[trace("FR-116-AC-15")]
#[test]
fn an_added_environment_that_cedar_refuses_does_not_stop_the_others() {
    let guard = "cedar validate --deny-warnings environment-edit.cedar --policy-format cedar \
                 roles.cedarschema --schema-format cedar";
    let refused = json!({"exit": 3, "stdout": "mixed scripts", "stderr": ""});
    let tools = Tools::replay().with_fault(guard, &refused);
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let document = compare(
        &tools,
        repository.path(),
        "clinician",
        "clinician-and-billing",
    )
    .document();
    assert_eq!(document["questions"][0]["change_impact"], "widened");
    let added = &document["questions"][1];
    assert_eq!(added["request_env"], edit_environment());
    assert_eq!(added["verdict"], "analysis_failed");
    assert_eq!(added["steps"][0]["stderr_excerpt"], "mixed scripts");
}

#[trace("FR-116-AC-3")]
#[test]
fn replayed_removed_grant_is_narrowed() {
    a_removed_grant_is_narrowed(&Tools::replay());
}

#[trace("FR-116-AC-3", "FR-116-AC-12")]
#[test]
fn replayed_replaced_grant_is_both() {
    a_replaced_grant_is_both(&Tools::replay());
}

#[trace("FR-116-AC-7", "FR-115-AC-14")]
#[test]
fn replayed_failed_check_is_not_a_change() {
    a_failed_check_is_not_a_change(&Tools::replay());
}

#[trace("FR-117-AC-12")]
#[test]
fn replayed_grant_the_schema_cannot_express_is_unchanged() {
    a_grant_the_schema_cannot_express_is_unchanged(&Tools::replay());
}

#[trace("FR-117-AC-10")]
#[test]
fn replayed_environment_the_schema_does_not_admit_is_refused() {
    an_environment_the_schema_does_not_admit_is_refused(&Tools::replay());
}

#[trace("FR-117-AC-9")]
#[test]
fn a_tool_without_an_established_version_compares_nothing() {
    a_solver_that_only_cedar_can_run_compares_nothing(Tools::replay());
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    for (tools, name, checks) in Tools::without_established_version() {
        let mut bundle = Bundle::new("clinician", ROLES);
        bundle.questions["environments"] = json!([edit_environment(), environment()]);
        bundle
            .outcome(&mut command(
                &bundle,
                &tools,
                repository.path(),
                "clinician",
                "clinician-and-billing",
            ))
            .assert_unavailable(name, 2);
        assert_eq!(tools.calls(), Some(vec!["--version".to_owned(); checks]));
    }
}

#[trace("FR-117-AC-10")]
#[test]
fn a_refused_second_environment_stops_the_first() {
    let tools = Tools::replay();
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let mut bundle = Bundle::new("clinician", ROLES);
    let mut mistyped = environment();
    mistyped["resource_type"] = json!("ClinicApp::Documnet");
    bundle.questions["environments"] = json!([environment(), mistyped]);
    let message = bundle
        .outcome(&mut command(
            &bundle,
            &tools,
            repository.path(),
            "clinician",
            "clinician-and-billing",
        ))
        .refusal("cedar_environment_invalid");
    assert!(message.contains("ClinicApp::Documnet"), "{message}");
    tools.assert_calls(&["validate", "validate"]);
}

#[cfg(feature = "real-tool-tests")]
mod real {
    use std::{collections::BTreeMap, fs, process::Command};

    use engineering_assurance::policy_change_impact::schema_environments;
    use serde_json::{Value, json};

    use super::{Repository, Tools, compare, environment, fixture, trace};

    #[trace("FR-116-AC-13")]
    #[test]
    fn a_widening_in_an_unlisted_environment_is_reported() {
        super::a_widening_in_an_unlisted_environment_is_reported(&Tools::real());
        // Users have no roles under this schema, but staff have.
        let schema = "no-user-roles.cedarschema";
        let repository = Repository::with_policies(schema, &["deny-all", "billing"]);
        let outcome = compare(&Tools::real(), repository.path(), "deny-all", "billing");
        assert_eq!(outcome.listed_question()["change_impact"], "unchanged");
        let mut staff = environment();
        staff["principal_type"] = json!("ClinicApp::Staff");
        let document = outcome.document();
        let questions = document["questions"].as_array().expect("questions");
        assert_eq!(questions.len(), 4, "{document}");
        let staff = questions.iter().find(|asked| asked["request_env"] == staff);
        assert_eq!(staff.expect("staff")["change_impact"], "widened");
    }

    #[trace("FR-116-AC-14")]
    #[test]
    fn a_json_schema_gives_the_same_answers() {
        let document = super::a_json_schema_needs_no_translation(&Tools::real());
        assert_eq!(document["questions"][0]["change_impact"], "widened");
        assert_eq!(document["questions"][1]["change_impact"], "unchanged");
    }

    /// The replayed translations are no recording, so the real ones must name
    /// the same environments.
    #[trace("FR-116-AC-14")]
    #[test]
    fn the_replayed_translations_name_the_environments_of_the_real_ones() {
        let replayed: BTreeMap<String, Value> =
            serde_json::from_str(include_str!("fixtures/cedar_analysis/derived.json"))
                .expect("replayed answers");
        let mut compared = 0;
        for (call, answer) in &replayed {
            let Some(arguments) = call.strip_prefix("cedar translate-schema ") else {
                continue;
            };
            let (options, schema) = arguments.rsplit_once(' ').expect("schema name");
            let directory = tempfile::tempdir().expect("schema directory");
            let path = directory.path().join(schema);
            fs::write(&path, fixture(&format!("schemas/{schema}"))).expect("schema");
            let output = Command::new(Tools::real().cedar)
                .arg("translate-schema")
                .args(options.split(' '))
                .arg("--schema")
                .arg(&path)
                .output()
                .expect("Cedar must start");
            assert!(output.status.success(), "{schema}: {output:?}");
            let printed = answer["stdout"].as_str().expect("stdout");
            assert_eq!(
                schema_environments(&output.stdout).expect("real translation"),
                schema_environments(printed.as_bytes()).expect("replayed translation"),
                "{schema}"
            );
            compared += 1;
        }
        assert_eq!(compared, 3);
    }

    #[trace("FR-117-AC-9")]
    #[test]
    fn a_solver_that_only_cedar_can_run_compares_nothing() {
        super::a_solver_that_only_cedar_can_run_compares_nothing(Tools::real());
    }

    #[trace("FR-116-AC-1")]
    #[test]
    fn an_equivalent_policy_is_unchanged() {
        super::an_equivalent_policy_is_unchanged(&Tools::real());
    }

    #[trace("FR-116-AC-1", "FR-116-AC-2")]
    #[test]
    fn each_mapped_environment_is_classified() {
        super::each_mapped_environment_is_classified(&Tools::real());
    }

    #[trace("FR-116-AC-2", "FR-116-AC-12", "FR-117-AC-4")]
    #[test]
    fn a_new_grant_is_widened() {
        super::a_new_grant_is_widened(&Tools::real());
    }

    #[trace("FR-116-AC-3")]
    #[test]
    fn a_removed_grant_is_narrowed() {
        super::a_removed_grant_is_narrowed(&Tools::real());
    }

    #[trace("FR-116-AC-3", "FR-116-AC-12")]
    #[test]
    fn a_replaced_grant_is_both() {
        super::a_replaced_grant_is_both(&Tools::real());
    }

    #[trace("FR-116-AC-7", "FR-115-AC-14")]
    #[test]
    fn a_failed_check_is_not_a_change() {
        super::a_failed_check_is_not_a_change(&Tools::real());
    }

    #[trace("FR-117-AC-12", "FR-117-AC-10")]
    #[test]
    fn the_schema_bounds_what_a_comparison_sees() {
        super::a_grant_the_schema_cannot_express_is_unchanged(&Tools::real());
        super::an_environment_the_schema_does_not_admit_is_refused(&Tools::real());
    }
}

#[trace("FR-116-AC-4")]
#[test]
fn a_source_that_is_not_a_regular_file_is_refused_before_launch() {
    let tools = Tools::replay();
    let repository = Repository::with_policies(ROLES, &["clinician"]);
    let root = repository.path();
    let policy = root.join(POLICY);
    let schema = root.join(SCHEMA);

    fs::rename(&policy, root.join("authz/moved.cedar")).expect("move policy");
    repository.commit("absent");
    symlink("moved.cedar", &policy).expect("linked policy");
    repository.commit("linked");
    fs::remove_file(&policy).expect("remove link");
    fs::create_dir(&policy).expect("directory");
    fs::write(policy.join("part.cedar"), "").expect("nested file");
    repository.commit("directory");
    git(root, &["rm", "-rq", "--cached", POLICY]);
    fs::remove_dir_all(&policy).expect("remove directory");
    let head = git(root, &["rev-parse", "HEAD"]);
    let entry = format!("160000,{head},{POLICY}");
    git(root, &["update-index", "--add", "--cacheinfo", &entry]);
    git(root, &["commit", "-q", "-m", "Add a submodule entry"]);
    git(root, &["tag", "submodule"]);
    for tag in ["absent", "linked", "directory", "submodule"] {
        let message =
            compare(&tools, root, "clinician", tag).refusal("cedar_analysis_source_invalid");
        assert!(message.contains(tag), "{message}");
        assert!(message.contains(POLICY), "{message}");
    }

    git(root, &["checkout", "-qf", "clinician"]);
    fs::rename(&schema, root.join("authz/moved.cedarschema")).expect("move schema");
    repository.commit("no-schema");
    let message =
        compare(&tools, root, "no-schema", "clinician").refusal("cedar_analysis_source_invalid");
    assert!(message.contains("no-schema") && message.contains(SCHEMA));

    for revision in [
        "no-such-revision",
        "--help",
        "^clinician",
        "clinician^{tree}",
    ] {
        let message = compare(&tools, root, "clinician", revision)
            .refusal("cedar_analysis_revision_unresolved");
        assert!(message.contains(revision) && message.contains(POLICY));
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-116-AC-4")]
#[test]
fn a_changed_schema_is_refused_before_launch() {
    let tools = Tools::replay();
    let repository = Repository::with_policies(ROLES, &["clinician"]);
    let schema = repository.path().join(SCHEMA);
    fs::set_permissions(&schema, fs::Permissions::from_mode(0o755)).expect("mode");
    repository.commit("mode");
    let mut bytes = fixture(&format!("schemas/{ROLES}"));
    bytes.push(b'\n');
    fs::write(&schema, bytes).expect("schema");
    repository.commit("bytes");
    for tag in ["mode", "bytes"] {
        let outcome = compare(&tools, repository.path(), "clinician", tag);
        assert!(outcome.refusal("schema_changed").contains(SCHEMA));
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-116-AC-4")]
#[test]
fn a_set_without_environments_and_a_wrong_repository_are_refused() {
    let tools = Tools::replay();
    let repository = Repository::with_policies(ROLES, &["clinician"]);
    let mut bundle = Bundle::new("clinician", ROLES);
    bundle.questions["environments"] = json!([]);
    // The environment list is read before git runs.
    let absent = Path::new("/opt/absent/repository");
    bundle
        .outcome(&mut command(&bundle, &tools, absent, "a", "b"))
        .refusal("cedar_analysis_no_environments");
    for path in [absent.to_owned(), repository.path().join("authz")] {
        compare(&tools, &path, "clinician", "clinician")
            .refusal("cedar_analysis_repository_invalid");
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}

#[trace("FR-116-AC-5", "FR-116-AC-11", "FR-115-AC-15")]
#[test]
fn a_comparison_carries_only_the_traces_of_its_own_binding() {
    let tools = Tools::replay();
    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-restated"]);
    for bound in [false, true] {
        // The same environment has a never-permits question with a trace.
        let mut bundle = Bundle::new("clinician", ROLES).never_permits("question", "billing");
        let mut binding = environment();
        binding["trace_ids"] = json!(["AC-change"]);
        if bound {
            bundle.questions["change_impact_bindings"] = json!([binding]);
        }
        let question = bundle
            .outcome(&mut command(
                &bundle,
                &tools,
                repository.path(),
                "clinician",
                "clinician-restated",
            ))
            .listed_question();
        let (traces, expected) = if bound {
            (json!(["AC-change"]), binding)
        } else {
            (json!([]), Value::Null)
        };
        assert_eq!(question["traces"], traces);
        assert_eq!(question["trace_binding"], expected);
    }
}

/// Writes an executable that leaves `marker` when it runs.
fn trap(directory: &Path, name: &str) -> (PathBuf, PathBuf) {
    let program = directory.join(name);
    let marker = directory.join(format!("{name}-ran"));
    fs::write(
        &program,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", marker.display()),
    )
    .expect("trap");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("executable bit");
    (program, marker)
}

#[trace("FR-116-AC-9")]
#[test]
fn a_hostile_repository_and_environment_run_nothing_and_change_nothing() {
    let tools = Tools::replay();
    let traps = tempfile::tempdir().expect("trap directory");
    let (ssh, ssh_ran) = trap(traps.path(), "ssh");
    let (textconv, textconv_ran) = trap(traps.path(), "textconv");
    let (helper, helper_ran) = trap(traps.path(), "helper");
    let ran = [&ssh_ran, &textconv_ran, &helper_ran];

    let source = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    fs::write(source.path().join(".gitattributes"), "*.cedar diff=trap\n").expect("attributes");
    source.commit("attributes");
    git(source.path(), &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", source.path().display());
    let clones = tempfile::tempdir().expect("clone directory");
    git(clones.path(), &["clone", "-q", &url, "full"]);
    // Honoured, this ref would make the later policy read as the earlier one.
    let full = clones.path().join("full");
    let blob = |tag: &str| git(&full, &["rev-parse", &format!("{tag}:{POLICY}")]);
    let [earlier, later] = ["clinician", "clinician-and-billing"].map(blob);
    git(&full, &["replace", &later, &earlier]);
    let replaced = git(&full, &["cat-file", "blob", &later]);
    assert_eq!(
        replaced.as_bytes(),
        fixture("policies/clinician.cedar").trim_ascii(),
        "plain git follows the replace ref"
    );
    git(
        clones.path(),
        &["clone", "-q", "--filter=blob:none", &url, "partial"],
    );
    for name in ["full", "partial"] {
        let clone = clones.path().join(name);
        for (key, value) in [
            ("core.sshCommand", ssh.to_str()),
            ("diff.trap.textconv", textconv.to_str()),
            ("credential.helper", helper.to_str()),
            ("remote.origin.url", Some("ssh://example.invalid/policy")),
        ] {
            git(&clone, &["config", key, value.expect("UTF-8 path")]);
        }
    }

    // Plain git runs the configured programs in these clones.
    let partial = clones.path().join("partial");
    let shown = format!("clinician:{POLICY}");
    let _ = git_command(&partial).args(["show", &shown]).output();
    assert!(ssh_ran.exists(), "the partial clone fetches its blob");
    let _ = git_command(&full)
        .args(["show", "--textconv", &shown])
        .output();
    assert!(textconv_ran.exists(), "the attribute selects the driver");
    for marker in ran {
        let _ = fs::remove_file(marker);
    }

    let home = tempfile::tempdir().expect("hostile home");
    fs::write(
        home.path().join(".gitconfig"),
        format!(
            "[url \"ssh://example.invalid/\"]\n\tinsteadOf = file://\n\
             [credential]\n\thelper = {}\n",
            helper.display()
        ),
    )
    .expect("global config");
    let other = Repository::with_policies(ROLES, &["billing"]);
    let hostile = |repository: &Path, to: &str| {
        let bundle = Bundle::new("clinician", ROLES);
        let mut command = command(&bundle, &tools, repository, "clinician", to);
        command
            .env("HOME", home.path())
            .env("GIT_DIR", other.path().join(".git"))
            .env("GIT_SSH_COMMAND", &ssh)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.sshCommand")
            .env("GIT_CONFIG_VALUE_0", &ssh);
        bundle.outcome(&mut command)
    };
    // The stand-in names a policy by its bytes, so this verdict needs the
    // stored bytes of the selected repository.
    let question = hostile(&full, "clinician-and-billing").listed_question();
    assert_eq!(question["change_impact"], "widened");
    let message =
        hostile(&partial, "clinician-and-billing").refusal("cedar_analysis_source_invalid");
    assert!(message.contains("clinician") && message.contains(POLICY));
    for marker in ran {
        assert!(!marker.exists(), "{} ran", marker.display());
    }
}

#[trace("FR-116-AC-9")]
#[test]
fn git_gets_exactly_the_declared_environment() {
    // This `git` records its environment and then runs the real one. The shell
    // adds the names that are left out below.
    let real = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .expect("sh must start");
    let real = String::from_utf8(real.stdout).expect("UTF-8 path");
    let shim = tempfile::tempdir().expect("shim directory");
    let program = shim.path().join("git");
    let log = shim.path().join("environment");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\n{{ /usr/bin/env; echo END; }} >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real.trim()
        ),
    )
    .expect("shim");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("executable bit");

    let repository = Repository::with_policies(ROLES, &["clinician", "clinician-and-billing"]);
    let tools = Tools::replay();
    let bundle = Bundle::new("clinician", ROLES);
    let inherited = std::env::var("PATH").expect("PATH");
    let question = bundle
        .outcome(
            command(
                &bundle,
                &tools,
                repository.path(),
                "clinician",
                "clinician-and-billing",
            )
            .env("PATH", format!("{}:{inherited}", shim.path().display()))
            .env("GIT_TRACE", "1")
            .env("GIT_CONFIG_NOSYSTEM", "0")
            .env("GIT_NO_REPLACE_OBJECTS", "0"),
        )
        .listed_question();
    assert_eq!(question["change_impact"], "widened");

    let log = fs::read_to_string(log).expect("environment log");
    let runs: Vec<_> = log.split_terminator("END\n").collect();
    // One check of the root, two revisions, and a listing and a read of the
    // policy and the schema of each.
    assert_eq!(runs.len(), 11, "{log}");
    for run in runs {
        let mut names: Vec<_> = run
            .lines()
            .filter(|line| {
                !["PWD=", "OLDPWD=", "SHLVL=", "_="]
                    .iter()
                    .any(|name| line.starts_with(name))
            })
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "GIT_ALLOW_PROTOCOL=",
                "GIT_CONFIG_GLOBAL=/dev/null",
                "GIT_CONFIG_NOSYSTEM=1",
                "GIT_NO_LAZY_FETCH=1",
                "GIT_NO_REPLACE_OBJECTS=1",
                "GIT_TERMINAL_PROMPT=0",
            ]
        );
    }
}

#[trace("FR-116-AC-10")]
#[test]
fn concurrent_comparisons_of_one_bundle_do_not_share_files() {
    let policies = ["clinician", "clinician-and-billing", "billing"];
    let repository = Repository::with_policies(ROLES, &policies);
    let bundle = Bundle::new("clinician", ROLES);
    let tools = Tools::replay();
    // Building a command writes the bundle, so all are built before one starts.
    let runs = [
        ("clinician", "clinician-and-billing", "widened"),
        ("clinician-and-billing", "billing", "narrowed"),
        ("clinician", "billing", "widened_and_narrowed"),
    ]
    .map(|(from, to, expected)| {
        let result = bundle.directory.path().join(format!("{expected}.json"));
        let base = command(&bundle, &tools, repository.path(), from, to);
        let kept = bundle.result_path();
        let mut command = Command::new(base.get_program());
        command.args(base.get_args().map(|argument| {
            if argument == kept.as_os_str() {
                result.as_os_str()
            } else {
                argument
            }
        }));
        (command, result, from, to, expected)
    })
    .map(|(mut command, result, from, to, expected)| {
        let child = command.spawn().expect("the Cargo-built CLI must start");
        (child, result, from, to, expected)
    });
    for (mut child, result, from, to, expected) in runs {
        assert!(child.wait().expect("child status").success());
        let document: Value =
            serde_json::from_slice(&fs::read(result).expect("result")).expect("result JSON");
        let question = &document["questions"][0];
        assert_eq!(question["change_impact"], expected);
        assert_eq!(question["inputs"]["from"], from);
        assert_eq!(question["inputs"]["to"], to);
    }
    let mut roots = tools.roots();
    assert_eq!(roots.len(), 3 * 9);
    assert!(roots.iter().all(|root| !Path::new(root).exists()));
    roots.sort();
    roots.dedup();
    assert_eq!(roots.len(), 3 * 9);
}

#[trace("FR-117-AC-13")]
#[test]
fn the_change_impact_options_belong_together() {
    let tools = Tools::replay();
    let bundle = Bundle::new("clinician", ROLES).action_closed("closed");
    for options in [
        vec!["--change-impact"],
        vec!["--change-impact", "--repository", "/", "--from", "a"],
        vec!["--from", "a", "--to", "b"],
        vec!["--repository", "/"],
    ] {
        let outcome = bundle.outcome(bundle.command(&tools).args(&options));
        assert_eq!(outcome.code, Some(2), "{options:?}");
        assert!(outcome.result.is_none());
    }
    assert_eq!(tools.calls(), Some(Vec::new()));
}
