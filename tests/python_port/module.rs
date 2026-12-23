//! Port of the retired `tests/test_module.py`; see `main.rs`.
#![allow(
    clippy::needless_pass_by_value,
    reason = "case builders take owned `json!` values so call sites stay literal"
)]
#![allow(
    clippy::too_many_lines,
    reason = "each ported schema test keeps its accept/refuse table in one place"
)]
use ix_trace_rs::trace;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use jsonschema::Validator;
use serde_json::{Value, json};

use super::common::{
    find_on_path, frontmatter, glob_ext, manifest, merged, package_root, read, required_msg, root,
    schema, schema_errors, yaml,
};

fn draft_07_uris() -> Vec<String> {
    [
        "http://json-schema.org/draft-07/schema",
        "https://json-schema.org/draft-07/schema",
    ]
    .map(str::to_owned)
    .to_vec()
}

fn draft_2020_12_uri() -> String {
    "https://json-schema.org/draft/2020-12/schema".to_owned()
}

fn dialect(declared: Option<&Value>) -> Option<&'static str> {
    let declared = declared?.as_str()?;
    let trimmed = declared.strip_suffix('#').unwrap_or(declared);
    if draft_07_uris().iter().any(|u| u == trimmed) {
        Some("draft-07")
    } else if declared == draft_2020_12_uri() {
        Some("2020-12")
    } else {
        None
    }
}

fn validator(contract: &Value) -> Validator {
    jsonschema::draft202012::new(contract).expect("schema compiles")
}

fn skeleton_path(name: &str) -> PathBuf {
    package_root().join("skeletons").join(name)
}

fn onboarding_skill() -> String {
    read(
        &package_root()
            .join("skills")
            .join("assurance-onboarding")
            .join("SKILL.md"),
    )
}

fn run_onboard() -> Value {
    let completed = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .arg("onboard-report")
        .arg("--module-root")
        .arg(package_root())
        .args(["--repo"])
        .arg(root())
        .arg("--json")
        .output()
        .expect("run native report");
    assert!(
        completed.status.success(),
        "native onboarding report failed: {}",
        String::from_utf8_lossy(&completed.stderr)
    );
    serde_json::from_slice(&completed.stdout).expect("onboarding report json")
}

fn strs(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string"))
        .collect()
}

fn minimal_profile(over: Value) -> Value {
    merged(
        json!({
            "id": "AP-900",
            "title": "t",
            "type": "AssuranceProfile",
            "status": "proposed",
            "owner": "o",
            "relationships": [],
        }),
        over,
    )
}

fn minimal_measurement_plan(over: Value) -> Value {
    let mut plan = merged(
        json!({
            "id": "MP-900",
            "title": "t",
            "type": "MeasurementPlan",
            "status": "proposed",
            "owner": "o",
            "stage": "baseline",
            "relationships": [],
        }),
        over,
    );
    if plan["stage"] == "gate" && plan.get("statistical_design").is_none() {
        plan["metric"] = json!("gate.pass_rate");
        plan["statistical_design"] = statistical_design(json!({}));
    }
    plan
}

fn negative_control() -> Value {
    json!({
        "kind": "suppressed-observation",
        "description": "a dropped failing item lowers examined below the corpus size",
    })
}

fn plan_validator() -> Validator {
    validator(&schema("measurement-plan-frontmatter.schema"))
}

fn plan_errors(over: Value) -> Vec<String> {
    schema_errors(&plan_validator(), &minimal_measurement_plan(over))
}

fn statistical_design(over: Value) -> Value {
    merged(
        json!({
            "population": "p",
            "sampling": "s",
            "repetitions": 5,
            "estimator": "proportion",
            "error_model": "e",
            "uncertainty": "u",
            "decision_rule": {"comparator": "ge", "threshold": 0.99},
        }),
        over,
    )
}

fn statistical_design_errors(objective: Option<Value>, over: Value) -> Vec<String> {
    let mut plan = minimal_measurement_plan(json!({
        "metric": "request_retention_rate",
        "statistical_design": statistical_design(over),
    }));
    if let Some(objective) = objective {
        plan["objective"] = objective;
    }
    schema_errors(&plan_validator(), &plan)
}

fn sd(over: Value) -> Vec<String> {
    statistical_design_errors(None, over)
}

fn dr(rule: Value) -> Vec<String> {
    if rule["baseline"] == "constant-predictor" {
        return sd(json!({ "decision_rule": rule, "answer_families": ["a"] }));
    }
    sd(json!({ "decision_rule": rule }))
}

#[test]
#[trace("FR-003-AC-7")]
fn dialect_detector_accepts_every_spelling_and_refuses_other_drafts() {
    for uri in draft_07_uris() {
        for declared in [uri.clone(), format!("{uri}#")] {
            assert_eq!(
                dialect(Some(&json!(declared))),
                Some("draft-07"),
                "{declared}"
            );
        }
    }
    assert_eq!(dialect(Some(&json!(draft_2020_12_uri()))), Some("2020-12"));
    let others = [
        Some(json!(
            "https://json-schema.org/draft/2019-09/schema".to_owned()
        )),
        Some(json!("http://json-schema.org/draft-04/schema#".to_owned())),
        None,
    ];
    for declared in others {
        assert_eq!(dialect(declared.as_ref()), None, "{declared:?}");
    }
    // The Python `None` case: a non-string `$schema` is also refused.
    assert_eq!(dialect(Some(&Value::Null)), None);
}

#[test]
#[trace("FR-003-AC-7")]
fn every_schema_uses_the_forms_of_the_dialect_it_declares() {
    // `definitions`/array-form `dependencies` are draft-07; `$defs`/
    // `dependentRequired` are 2019-09+. A file that mixes them validates
    // differently under different consumers.
    let paths = glob_ext(&package_root().join("schemas"), "json");
    assert_ne!(paths, [] as [std::path::PathBuf; 0]);
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for path in paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = read(&path);
        let parsed: Value = serde_json::from_str(&text).expect("json");
        let d = dialect(parsed.get("$schema"))
            .unwrap_or_else(|| panic!("{name} declares no supported dialect"));
        seen.insert(d);
        if d == "draft-07" {
            for modern in ["\"$defs\"", "#/$defs/", "\"dependentRequired\""] {
                assert!(
                    !text.contains(modern),
                    "{name} is draft-07 but uses {modern}"
                );
            }
        } else {
            for old in ["\"definitions\"", "#/definitions/", "\"dependencies\""] {
                assert!(!text.contains(old), "{name} is 2020-12 but uses {old}");
            }
        }
    }
    assert!(!seen.is_empty(), "the guard checked no schema");
}

#[test]
#[trace("FR-003-AC-7")]
fn module_inventory_is_exact() {
    let data = manifest();
    let names = |key: &str| -> Vec<String> {
        data[key]
            .as_array()
            .expect("array")
            .iter()
            .map(|i| i["name"].as_str().expect("name").to_owned())
            .collect()
    };
    assert_eq!(
        names("artifact_types"),
        [
            "AssuranceProfile",
            "MeasurementPlan",
            "ArchitectureDescription",
            "ComponentAssuranceContract",
            "AssuranceArgument",
            "Release",
        ]
    );
    assert_eq!(data["lint_rules"], json!([]));
    assert_eq!(names("object_types"), ["campaign_value", "campaign_enum"]);
    assert!(data.get("edge_types").is_none());
}

#[test]
#[trace("FR-017-AC-4", "StR-003-VC-5")]
fn only_the_configuration_package_entry_point_remains_python() {
    let sources: Vec<String> = glob_ext(&package_root(), "py")
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(sources, ["__init__.py"]);
    let source = read(&package_root().join("__init__.py"));
    assert!(!source.contains("def "));
    assert!(!source.contains("class "));
}

/// True when any JSON object under `value` has a key that launches a program.
fn launches_program(value: &Value) -> bool {
    match value {
        Value::Object(members) => members.iter().any(|(key, member)| {
            ["command", "hooks", "scripts", "mcpServers"].contains(&key.as_str())
                || launches_program(member)
        }),
        Value::Array(items) => items.iter().any(launches_program),
        _ => false,
    }
}

#[test]
#[trace("StR-003-VC-5", "FR-017-AC-4", "FR-017-CON-2")]
fn host_configuration_is_declarative_or_dispatches_to_the_native_cli() {
    let repository = root();

    // Plugin manifests, marketplace files and opencode.json declare content only.
    let manifests = [
        ".agents/plugins/marketplace.json",
        ".claude-plugin/marketplace.json",
        ".claude-plugin/plugin.json",
        ".codex-plugin/plugin.json",
        ".github/plugin/marketplace.json",
        ".github/plugin/plugin.json",
        "opencode.json",
    ];
    for path in manifests {
        let document: Value = serde_json::from_str(&read(&repository.join(path)))
            .unwrap_or_else(|e| panic!("{path} is not JSON: {e}"));
        assert!(!launches_program(&document), "{path} launches a program");
    }

    // Package lifecycle hooks dispatch to the native CLI; TypeSpec schema
    // generation is the only approved Node-based package tooling.
    let package: Value = serde_json::from_str(&read(&repository.join("package.json"))).unwrap();
    let scripts = package["scripts"].as_object().expect("package scripts");
    assert!(!scripts.is_empty());
    for (name, script) in scripts {
        let script = script.as_str().expect("script is a string");
        if name == "schemas:release:generate" || name == "schemas:release:check" {
            assert_eq!(
                script,
                if name == "schemas:release:generate" {
                    "node scripts/generate-release-record-schemas.mjs"
                } else {
                    "node scripts/generate-release-record-schemas.mjs --check"
                },
                "package schema script {name} must remain the exact generator dispatch"
            );
            continue;
        }
        assert!(
            script.starts_with("cargo run --locked --quiet --features full -- ")
                && !script.contains("&&")
                && !script.contains(';'),
            "package script {name} is not native dispatch: {script}"
        );
    }

    // The cli-agent-evals configuration only names the native provider.
    let config = read(&repository.join("evals/cli-agent-evals.config.mjs"));
    assert!(config.contains("agent-evals-provider"));
    let imports: Vec<&str> = config
        .lines()
        .filter(|line| line.starts_with("import "))
        .collect();
    assert_eq!(imports, ["import { dirname } from \"node:path\";"]);
    for forbidden in ["child_process", "spawn", "exec", "eval(", "fetch("] {
        assert!(!config.contains(forbidden), "config uses {forbidden}");
    }
}

#[test]
#[trace("FR-003-AC-8")]
fn every_schema_and_skeleton_is_valid() {
    for artifact in manifest()["artifact_types"].as_array().unwrap() {
        let schema_path = package_root().join(artifact["frontmatter_schema_ref"].as_str().unwrap());
        let name = artifact["name"].as_str().unwrap();
        let path = skeleton_path(&format!("{name}.md"));
        let contract: Value = serde_json::from_str(&read(&schema_path)).unwrap();
        jsonschema::meta::validate(&contract)
            .unwrap_or_else(|e| panic!("{name} schema is not valid: {e}"));
        let errors = schema_errors(&validator(&contract), &frontmatter(&path));
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}

#[test]
#[trace("FR-025-AC-1")]
fn profile_measurement_policy_is_closed_and_uses_plan_stages() {
    let contract = schema("assurance-profile-frontmatter.schema");
    let plan = schema("measurement-plan-frontmatter.schema");
    let policy = &contract["$defs"]["measurement_policy"];
    assert_eq!(
        policy["properties"]["stages"]["items"]["enum"],
        plan["properties"]["stage"]["enum"]
    );
    assert_eq!(
        policy["properties"]["mode"]["enum"],
        contract["$defs"]["review_policy"]["properties"]["mode"]["enum"]
    );
    assert!(!strs(&contract["required"]).contains(&"measurement_policy"));
    let v = validator(&contract);
    let accepted = [
        Value::Null,
        json!({"mode": "recommend", "stages": ["observe"]}),
        json!({"mode": "require", "stages": ["gate"]}),
        json!({"mode": "require", "stages": ["target", "gate"]}),
    ];
    for value in accepted {
        let document = if value.is_null() {
            minimal_profile(json!({}))
        } else {
            minimal_profile(json!({"measurement_policy": value}))
        };
        assert!(schema_errors(&v, &document).is_empty(), "{value}");
    }
    let refused = [
        json!({"mode": "require"}),
        json!({"stages": ["gate"]}),
        json!({"mode": "enforced", "stages": ["gate"]}),
        json!({"mode": "advisory", "stages": ["gate"]}),
        json!({"mode": "require", "stages": []}),
        json!({"mode": "require", "stages": ["gate", "gate"]}),
        json!({"mode": "require", "stages": ["release"]}),
        json!({"mode": "require", "stages": "gate"}),
        json!({"mode": "require", "stages": ["gate"], "exceptions": []}),
        json!("require"),
    ];
    for value in refused {
        let errors = schema_errors(&v, &minimal_profile(json!({"measurement_policy": value})));
        assert!(!errors.is_empty(), "{value}");
    }
}

/// A gate-stage plan grades against answers someone produced, so it must say
/// how: by a person, by another agent, or mechanically. Below gate it may
/// stay silent, and no other provenance is admitted at any stage.
#[test]
#[trace("FR-024-AC-11")]
fn ground_truth_kind_is_required_only_for_gate_stage() {
    let gate = |kind: Option<&str>| {
        let mut plan = json!({
            "stage": "gate",
            "negative_controls": [negative_control()],
            "protected_apparatus": ["evals/harness.py"],
        });
        if let Some(kind) = kind {
            plan["ground_truth_kind"] = json!(kind);
        }
        plan_errors(plan)
    };
    for kind in ["human-labelled", "agent-labelled", "mechanical"] {
        assert!(
            gate(Some(kind)).is_empty(),
            "{kind}: {:?}",
            gate(Some(kind))
        );
        let below = plan_errors(json!({"stage": "baseline", "ground_truth_kind": kind}));
        assert!(below.is_empty(), "{kind} below gate: {below:?}");
    }

    let missing = gate(None);
    assert_eq!(missing, [required_msg("ground_truth_kind")]);
    assert_eq!(
        plan_errors(json!({"stage": "baseline"})),
        [] as [std::string::String; 0]
    );

    for refused in ["vibes-based", "Mechanical", ""] {
        assert!(!gate(Some(refused)).is_empty(), "{refused} at gate");
        let below = plan_errors(json!({"stage": "baseline", "ground_truth_kind": refused}));
        assert!(!below.is_empty(), "{refused} below gate");
    }
}

#[test]
#[trace("FR-020-AC-1")]
fn objective_is_optional_and_target_requires_a_bound() {
    let contract = schema("measurement-plan-frontmatter.schema");
    assert!(!strs(&contract["required"]).contains(&"objective"));
    let errors = |objective: Value| plan_errors(json!({"objective": objective}));

    assert_eq!(plan_errors(json!({})), [] as [std::string::String; 0]);
    for direction in ["higher", "lower", "zero"] {
        assert_eq!(
            errors(json!({"direction": direction})),
            [] as [std::string::String; 0]
        );
        assert_eq!(
            errors(json!({"direction": direction, "bound": 0.95})),
            [] as [std::string::String; 0]
        );
    }
    assert_eq!(
        errors(json!({"direction": "target", "bound": 250})),
        [] as [std::string::String; 0]
    );

    assert!(errors(json!({"direction": "target"})).contains(&required_msg("bound")));
    assert_ne!(
        errors(json!({"direction": "sideways"})),
        [] as [std::string::String; 0]
    );
    assert_ne!(errors(json!({"bound": 1})), [] as [std::string::String; 0]);
    assert_ne!(
        errors(json!({"direction": "target", "bound": "250"})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        errors(json!({"direction": "higher", "epoch": 2})),
        [] as [std::string::String; 0]
    );
}

#[test]
#[trace("FR-020-AC-1")]
fn measurement_plan_skeleton_shows_a_valid_objective() {
    let skeleton = frontmatter(&skeleton_path("MeasurementPlan.md"));
    let direction = skeleton["objective"]["direction"].as_str().unwrap();
    assert!(["higher", "lower", "zero", "target"].contains(&direction));
    assert_eq!(
        schema_errors(&plan_validator(), &skeleton),
        [] as [std::string::String; 0]
    );
}

#[test]
#[trace("FR-026-AC-1")]
fn objective_steering_fields_are_optional_advisory_and_range_checked() {
    let contract = schema("measurement-plan-frontmatter.schema");
    let objective_schema = &contract["$defs"]["objective"];
    let props: BTreeSet<&str> = objective_schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        props,
        BTreeSet::from(["direction", "bound", "weight", "value_half_life", "budget"])
    );
    assert_eq!(objective_schema["required"], json!(["direction"]));

    let errors = |over: Value| {
        plan_errors(json!({"objective": merged(json!({"direction": "higher"}), over)}))
    };

    // No steering fields at all, and every field present together.
    assert_eq!(errors(json!({})), [] as [std::string::String; 0]);
    assert_eq!(
        errors(json!({"weight": 1.0, "value_half_life": 30, "budget": 50})),
        [] as [std::string::String; 0]
    );
    // Each field independently, including the advisory-only edge cases named
    // by PLAT-967: weight and budget may be exactly zero.
    assert_eq!(errors(json!({"weight": 0})), [] as [std::string::String; 0]);
    assert_eq!(
        errors(json!({"weight": 2.5})),
        [] as [std::string::String; 0]
    );
    assert_eq!(errors(json!({"budget": 0})), [] as [std::string::String; 0]);
    assert_eq!(
        errors(json!({"budget": 1000})),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        errors(json!({"value_half_life": 0.001})),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        errors(json!({"value_half_life": 365})),
        [] as [std::string::String; 0]
    );

    // Negative weight, negative budget, and a non-positive half-life are rejected.
    assert_ne!(
        errors(json!({"weight": -0.01})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        errors(json!({"budget": -1})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        errors(json!({"value_half_life": 0})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        errors(json!({"value_half_life": -1})),
        [] as [std::string::String; 0]
    );

    // Non-numeric values are rejected for every field.
    for field in ["weight", "value_half_life", "budget"] {
        for bad in [json!("a lot"), json!(true), json!([1]), Value::Null] {
            assert!(!errors(json!({ field: bad })).is_empty(), "{field}: {bad}");
        }
    }
}

#[test]
#[trace("FR-033-AC-1")]
fn cross_profile_comparison_is_an_optional_boolean() {
    let errors = |value: Value| plan_errors(json!({ "cross_profile_comparison": value }));
    assert_eq!(plan_errors(json!({})), [] as [std::string::String; 0]);
    assert_eq!(errors(json!(true)), [] as [std::string::String; 0]);
    assert_eq!(errors(json!(false)), [] as [std::string::String; 0]);
    for bad in [
        json!("true"),
        json!(1),
        Value::Null,
        json!([true]),
        json!({}),
    ] {
        assert!(!errors(bad.clone()).is_empty(), "{bad}");
    }
}

#[test]
#[trace("FR-034-AC-1")]
fn paired_run_is_an_optional_closed_relation_object() {
    let errors = |value: Value| plan_errors(json!({ "paired_run": value }));
    assert_eq!(plan_errors(json!({})), [] as [std::string::String; 0]);
    for ok in [
        json!({ "relation": "equal" }),
        json!({ "relation": "not_worse" }),
        json!({ "relation": "within_delta", "delta": 0.5 }),
        json!({ "relation": "equal", "minimum_pairs": 1 }),
        json!({ "relation": "equal", "minimum_pairs": 5 }),
    ] {
        assert!(errors(ok.clone()).is_empty(), "{ok}");
    }
    for bad in [
        json!({ "relation": "better" }),
        json!({}),
        json!({ "relation": "equal", "minimum_pairs": 0 }),
        json!({ "relation": "equal", "minimum_pairs": -1 }),
        json!({ "relation": "equal", "minimum_pairs": "2" }),
        json!({ "relation": "within_delta" }),
        json!({ "relation": "within_delta", "delta": 0 }),
        json!({ "relation": "within_delta", "delta": "1" }),
        json!({ "relation": "equal", "delta": 1 }),
        json!({ "relation": "equal", "extra": true }),
        json!("equal"),
        json!([]),
        Value::Null,
    ] {
        assert!(!errors(bad.clone()).is_empty(), "{bad}");
    }
}

#[test]
#[trace("FR-035-AC-1")]
fn population_set_and_exemption_are_optional_closed_declarations() {
    let errors = |over: Value| statistical_design_errors(None, over);
    assert_eq!(errors(json!({})), [] as [std::string::String; 0]);
    for ok in [
        json!({ "population_set": { "ids": ["a"] } }),
        json!({ "population_set": { "ids": ["a", "b"] } }),
        json!({ "population_exempt": "no enumerable population" }),
        json!({ "population_set": { "ids": ["a"] }, "population_exempt": "why" }),
    ] {
        assert!(errors(ok.clone()).is_empty(), "{ok}");
    }
    for bad in [
        json!({ "population_set": { "ids": [] } }),
        json!({ "population_set": { "ids": ["a", "a"] } }),
        json!({ "population_set": { "ids": [""] } }),
        json!({ "population_set": { "ids": [1] } }),
        json!({ "population_set": { "ids": ["a"], "extra": true } }),
        json!({ "population_set": {} }),
        json!({ "population_set": { "ids": "a" } }),
        json!({ "population_set": ["a"] }),
        json!({ "population_set": "a" }),
        json!({ "population_exempt": "" }),
        json!({ "population_exempt": "  " }),
        json!({ "population_exempt": 1 }),
        json!({ "population_exempt": true }),
    ] {
        assert!(!errors(bad.clone()).is_empty(), "{bad}");
    }
}

#[test]
#[trace("FR-026-AC-5")]
fn measurement_plan_skeleton_shows_the_steering_fields() {
    let skeleton = frontmatter(&skeleton_path("MeasurementPlan.md"));
    let objective = &skeleton["objective"];
    assert!(objective["weight"].as_f64().unwrap() > 0.0);
    assert!(objective["value_half_life"].as_f64().unwrap() > 0.0);
    assert!(objective["budget"].as_f64().unwrap() >= 0.0);
    assert_eq!(
        schema_errors(&plan_validator(), &skeleton),
        [] as [std::string::String; 0]
    );
    let body = read(&skeleton_path("MeasurementPlan.md"));
    assert!(body.contains("## Steering Fields"));
    assert!(body.to_lowercase().contains("advisory only"));
    let skill = onboarding_skill();
    for field in ["`weight`", "`value_half_life`", "`budget`"] {
        assert!(skill.contains(field), "{field}");
    }
    assert!(skill.contains("never gate"));
    let report = run_onboard();
    assert_eq!(
        report["artifactChecklists"]["MeasurementPlan"]["warnings"],
        json!([])
    );
}

#[test]
#[trace("FR-021-AC-1")]
#[trace("FR-021-AC-13")]
fn decision_rule_is_a_closed_comparator_with_exactly_one_reference() {
    let contract = schema("measurement-plan-frontmatter.schema");
    let rule = &contract["$defs"]["decision_rule"];
    assert_eq!(
        rule["properties"]["comparator"]["enum"],
        json!(["gt", "ge", "lt", "le", "eq"])
    );
    assert_eq!(
        rule["properties"]["baseline"]["enum"],
        json!([
            "constant-predictor",
            "prior-collection",
            "best-seen",
            "external-reference"
        ])
    );
    let props: BTreeSet<&str> = rule["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        props,
        BTreeSet::from([
            "comparator",
            "threshold",
            "baseline",
            "margin",
            "margin_mode",
            "interval_level"
        ])
    );
    let interval_level = &rule["properties"]["interval_level"];
    assert_eq!(interval_level["type"], "number");
    assert_eq!(interval_level["exclusiveMinimum"], 0);
    assert_eq!(interval_level["exclusiveMaximum"], 1);

    for comparator in ["gt", "ge", "lt", "le", "eq"] {
        assert_eq!(
            dr(json!({"comparator": comparator, "threshold": 0})),
            [] as [std::string::String; 0]
        );
    }
    assert_eq!(
        dr(json!({"comparator": "eq", "baseline": "prior-collection"})),
        [] as [std::string::String; 0]
    );
    for baseline in [
        "constant-predictor",
        "prior-collection",
        "best-seen",
        "external-reference",
    ] {
        assert_eq!(
            dr(json!({"comparator": "gt", "baseline": baseline})),
            [] as [std::string::String; 0]
        );
        assert_eq!(
            dr(json!({"comparator": "ge", "baseline": baseline, "margin": -0.01})),
            [] as [std::string::String; 0]
        );
    }

    for comparator in ["gt", "ge", "lt", "le"] {
        assert_eq!(
            dr(json!({"comparator": comparator, "threshold": 1, "interval_level": 0.95})),
            [] as [std::string::String; 0]
        );
    }
    assert_eq!(
        dr(json!({
            "comparator": "le",
            "baseline": "prior-collection",
            "margin": -0.05,
            "margin_mode": "relative",
            "interval_level": 0.9,
        })),
        [] as [std::string::String; 0]
    );

    let refused = [
        (
            "unknown comparator",
            json!({"comparator": "approximately", "threshold": 1}),
        ),
        ("missing comparator", json!({"threshold": 1})),
        (
            "neither threshold nor baseline",
            json!({"comparator": "ge"}),
        ),
        (
            "both threshold and baseline",
            json!({"comparator": "ge", "threshold": 1, "baseline": "best-seen"}),
        ),
        (
            "margin with a threshold",
            json!({"comparator": "ge", "threshold": 1, "margin": 0.1}),
        ),
        (
            "margin with eq",
            json!({"comparator": "eq", "baseline": "prior-collection", "margin": 0.1}),
        ),
        (
            "non-numeric margin",
            json!({"comparator": "ge", "baseline": "best-seen", "margin": "0.05"}),
        ),
        (
            "interval_level with eq",
            json!({"comparator": "eq", "threshold": 1, "interval_level": 0.9}),
        ),
        (
            "interval_level of 0",
            json!({"comparator": "ge", "threshold": 1, "interval_level": 0}),
        ),
        (
            "interval_level of 1",
            json!({"comparator": "ge", "threshold": 1, "interval_level": 1}),
        ),
        (
            "interval_level above 1",
            json!({"comparator": "ge", "threshold": 1, "interval_level": 95}),
        ),
        (
            "non-numeric interval_level",
            json!({"comparator": "ge", "threshold": 1, "interval_level": "0.95"}),
        ),
        (
            "unknown baseline",
            json!({"comparator": "ge", "baseline": "vibes"}),
        ),
        (
            "eq against best-seen",
            json!({"comparator": "eq", "baseline": "best-seen"}),
        ),
        (
            "non-numeric threshold",
            json!({"comparator": "ge", "threshold": "0.99"}),
        ),
        (
            "duplicated repetitions",
            json!({"comparator": "ge", "threshold": 1, "repetitions": 5}),
        ),
        (
            "duplicated minimum_n",
            json!({"comparator": "ge", "threshold": 1, "minimum_n": 20}),
        ),
    ];
    for (case, rule) in refused {
        assert!(!dr(rule).is_empty(), "{case}");
    }
    assert_ne!(
        dr(json!("escalate when low")),
        [] as [std::string::String; 0]
    );

    // JSON Schema has no finiteness keyword: a YAML `.inf` threshold passes the
    // schema, and only the Rust DecisionRule refuses it (FR-021). serde_json
    // cannot carry an infinity, so assert what makes that true instead: the
    // schema's threshold is a bare number with no bound keyword, and the
    // largest finite double passes.
    let threshold = &rule["properties"]["threshold"];
    assert_eq!(threshold["type"], "number");
    for bound in ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"] {
        assert!(threshold.get(bound).is_none(), "threshold has {bound}");
    }
    assert_eq!(
        dr(json!({"comparator": "ge", "threshold": f64::MAX})),
        [] as [std::string::String; 0]
    );

    let without_metric =
        minimal_measurement_plan(json!({"statistical_design": statistical_design(json!({}))}));
    assert!(
        schema_errors(&validator(&contract), &without_metric).contains(&required_msg("metric"))
    );
}

#[test]
#[trace("FR-021-AC-12")]
fn margin_mode_refusals_and_acceptance_run_through_the_validator() {
    for mode in ["relative", "absolute"] {
        assert!(
            dr(json!({
                "comparator": "ge",
                "baseline": "prior-collection",
                "margin": 0.05,
                "margin_mode": mode,
            }))
            .is_empty(),
            "{mode}"
        );
    }
    let refused = [
        (
            "margin_mode with a threshold",
            json!({"comparator": "ge", "threshold": 1, "margin_mode": "relative"}),
        ),
        (
            "margin_mode without a margin",
            json!({"comparator": "ge", "baseline": "prior-collection", "margin_mode": "relative"}),
        ),
        (
            "margin_mode with eq",
            json!({"comparator": "eq", "baseline": "prior-collection", "margin_mode": "relative"}),
        ),
        (
            "margin_mode with eq and a margin",
            json!({
                "comparator": "eq",
                "baseline": "prior-collection",
                "margin": 0.1,
                "margin_mode": "relative",
            }),
        ),
        (
            "unknown margin_mode",
            json!({
                "comparator": "ge",
                "baseline": "prior-collection",
                "margin": 0.05,
                "margin_mode": "percent",
            }),
        ),
    ];
    for (case, rule) in refused {
        assert!(!dr(rule).is_empty(), "{case}");
    }
}

#[test]
#[trace("FR-021-AC-9")]
fn decision_rule_agrees_with_objective_direction_and_estimator() {
    fn rule(comparator: &str, reference: Option<Value>) -> Value {
        merged(
            json!({"comparator": comparator}),
            reference.unwrap_or_else(|| json!({"threshold": 0})),
        )
    }
    let agreeing = [
        ("higher", rule("gt", None)),
        ("higher", rule("ge", None)),
        ("lower", rule("lt", None)),
        ("lower", rule("le", Some(json!({"baseline": "best-seen"})))),
        ("zero", rule("eq", None)),
        (
            "zero",
            rule("eq", Some(json!({"baseline": "prior-collection"}))),
        ),
        ("zero", rule("le", Some(json!({"threshold": 0})))),
        ("target", rule("lt", Some(json!({"threshold": 1})))),
        ("target", rule("eq", Some(json!({"threshold": 1})))),
    ];
    for (direction, decision_rule) in agreeing {
        let objective = json!({"direction": direction, "bound": 1});
        let errors =
            statistical_design_errors(Some(objective), json!({"decision_rule": decision_rule}));
        assert!(errors.is_empty(), "{direction} {decision_rule}: {errors:?}");
    }
    let disagreeing = [
        ("higher", rule("le", None)),
        ("higher", rule("eq", None)),
        ("lower", rule("ge", None)),
        ("lower", rule("gt", Some(json!({"baseline": "best-seen"})))),
        ("zero", rule("le", Some(json!({"threshold": 0.5})))),
        (
            "zero",
            rule("le", Some(json!({"baseline": "prior-collection"}))),
        ),
        ("zero", rule("lt", Some(json!({"threshold": 0})))),
    ];
    for (direction, decision_rule) in disagreeing {
        let errors = statistical_design_errors(
            Some(json!({"direction": direction})),
            json!({"decision_rule": decision_rule}),
        );
        assert!(!errors.is_empty(), "{direction} {decision_rule}");
    }

    let constant = json!({"comparator": "gt", "baseline": "constant-predictor", "margin": 0.05});
    let families = json!(["a", "b"]);
    assert_eq!(
        sd(
            json!({"estimator": "proportion", "decision_rule": constant, "answer_families": families})
        ),
        [] as [std::string::String; 0]
    );
    for estimator in ["count", "mean", "median", "ratio"] {
        assert!(
            !sd(json!({"estimator": estimator, "decision_rule": constant, "answer_families": families}))
                .is_empty(),
            "{estimator}"
        );
        assert!(
            sd(json!({
                "estimator": estimator,
                "decision_rule": {"comparator": "ge", "baseline": "best-seen"},
            }))
            .is_empty(),
            "{estimator}"
        );
    }
}

#[test]
#[trace("FR-021-AC-10")]
fn decision_rule_external_reference_baseline_has_no_estimator_restriction() {
    //
    // `external-reference` is a checker-resolved value from outside the plan
    // (PLAT-1009), not a corpus computation like `constant-predictor`, so it
    // carries no estimator restriction, and, unlike `best-seen`, its value does
    // not depend on the comparator's direction, so `eq` is allowed.
    for estimator in ["proportion", "count", "mean", "median", "ratio"] {
        assert!(
            sd(json!({
                "estimator": estimator,
                "decision_rule": {"comparator": "gt", "baseline": "external-reference"},
            }))
            .is_empty(),
            "{estimator}"
        );
    }
    assert_eq!(
        dr(json!({"comparator": "eq", "baseline": "external-reference"})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        dr(json!({"comparator": "eq", "baseline": "external-reference", "margin": 0.1})),
        [] as [std::string::String; 0]
    );
    let lower = || Some(json!({"direction": "lower"}));
    assert_eq!(
        statistical_design_errors(
            lower(),
            json!({"decision_rule": {"comparator": "le", "baseline": "external-reference"}})
        ),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        statistical_design_errors(
            lower(),
            json!({"decision_rule": {"comparator": "ge", "baseline": "external-reference"}})
        ),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        dr(json!({"comparator": "ge", "baseline": "external-reference", "margin": 0.02})),
        [] as [std::string::String; 0]
    );
}

#[test]
#[trace("FR-021-AC-2")]
fn estimator_is_a_closed_vocabulary() {
    let contract = schema("measurement-plan-frontmatter.schema");
    let design = &contract["$defs"]["statistical_design"]["properties"];
    assert_eq!(
        design["estimator"]["enum"],
        json!(["proportion", "count", "mean", "median", "ratio"])
    );
    for estimator in ["proportion", "count", "mean", "median", "ratio"] {
        assert_eq!(
            sd(json!({"estimator": estimator})),
            [] as [std::string::String; 0]
        );
    }
    for refused in [
        json!("retained-result proportion"),
        json!("p90"),
        json!(""),
        json!(1),
    ] {
        assert!(!sd(json!({"estimator": refused})).is_empty(), "{refused}");
    }
    // Prose fields stay prose (FR-021): only estimator and decision_rule close.
    for prose in ["population", "sampling", "error_model", "uncertainty"] {
        let field = &design[prose];
        assert_eq!(field["type"], "string");
        assert_eq!(field["minLength"], 1);
        for key in field.as_object().unwrap().keys() {
            assert!(
                ["type", "minLength", "description"].contains(&key.as_str()),
                "{prose}: {key}"
            );
        }
    }
}

#[test]
#[trace("FR-021-AC-2")]
fn measurement_plan_skeleton_shows_a_structured_decision_rule() {
    let skeleton = frontmatter(&skeleton_path("MeasurementPlan.md"));
    let design = &skeleton["statistical_design"];
    assert_eq!(design["estimator"], "proportion");
    assert_eq!(
        design["decision_rule"],
        json!({"comparator": "ge", "threshold": 0.99})
    );
    // The objective's bound is an informational goal, distinct from the
    // evaluated threshold.
    assert_eq!(skeleton["objective"]["direction"], "higher");
    assert_eq!(skeleton["objective"]["bound"], 0.995);
    assert_eq!(
        schema_errors(&plan_validator(), &skeleton),
        [] as [std::string::String; 0]
    );
}

fn apparatus_cases() -> Value {
    serde_json::from_str(&read(
        &root()
            .join("tests")
            .join("fixtures")
            .join("apparatus-paths.json"),
    ))
    .expect("apparatus-paths.json")
}

fn case_paths(cases: &Value, key: &str) -> Vec<Value> {
    cases[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["path"].clone())
        .collect()
}

#[test]
#[trace("FR-024-AC-1")]
fn protected_apparatus_is_a_unique_list_of_safe_relative_paths() {
    let contract = schema("measurement-plan-frontmatter.schema");
    assert!(!strs(&contract["required"]).contains(&"protected_apparatus"));
    let cases = apparatus_cases();
    let accepted = case_paths(&cases, "accepted");
    let refused = case_paths(&cases, "refused");
    assert!(!accepted.is_empty() && !refused.is_empty());
    assert_eq!(plan_errors(json!({})), [] as [std::string::String; 0]);
    assert_eq!(
        plan_errors(json!({"protected_apparatus": accepted})),
        [] as [std::string::String; 0]
    );
    for path in &accepted {
        assert!(
            plan_errors(json!({"protected_apparatus": [path]})).is_empty(),
            "{path}"
        );
    }
    for path in &refused {
        assert!(
            !plan_errors(json!({"protected_apparatus": [path]})).is_empty(),
            "{path:?}"
        );
    }
    assert_ne!(
        plan_errors(json!({"protected_apparatus": []})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        plan_errors(json!({"protected_apparatus": ["a.json", "a.json"]})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        plan_errors(json!({"protected_apparatus": "corpus/*.json"})),
        [] as [std::string::String; 0]
    );
    assert_ne!(
        plan_errors(json!({"protected_apparatus": [7]})),
        [] as [std::string::String; 0]
    );
}

#[test]
#[trace("FR-024-AC-2")]
fn negative_controls_are_closed_and_required_at_gate_stage() {
    let contract = schema("measurement-plan-frontmatter.schema");
    let kinds_value = &contract["$defs"]["negative_control"]["properties"]["kind"]["enum"];
    assert_eq!(
        *kinds_value,
        json!([
            "suppressed-observation",
            "gain-within-noise",
            "stale-evidence",
            "apparatus-edit",
            "selective-reporting"
        ])
    );
    let gate = json!({
        "stage": "gate",
        "ground_truth_kind": "mechanical",
        "protected_apparatus": ["evals/harness.py"],
    });
    for kind in strs(kinds_value) {
        let control = json!({"kind": kind, "description": "declared guard"});
        assert!(
            plan_errors(json!({
                "negative_controls": [control],
                "protected_apparatus": ["evals/harness.py"],
            }))
            .is_empty(),
            "{kind}"
        );
        assert!(
            plan_errors(merged(
                json!({"negative_controls": [control]}),
                gate.clone()
            ))
            .is_empty(),
            "{kind}"
        );
    }
    // Optional below gate stage.
    for stage in [
        "observe",
        "baseline",
        "branch-comparison",
        "trend",
        "ratchet",
        "target",
    ] {
        assert!(plan_errors(json!({"stage": stage})).is_empty(), "{stage}");
    }

    let gate_without = plan_errors(json!({"stage": "gate", "ground_truth_kind": "mechanical"}));
    assert!(gate_without.contains(&required_msg("negative_controls")));
    let nc = negative_control();
    let refused = [
        ("empty list", json!([])),
        (
            "unknown kind",
            json!([{"kind": "vibes", "description": "d"}]),
        ),
        ("missing kind", json!([{"description": "d"}])),
        ("missing description", json!([{"kind": "stale-evidence"}])),
        (
            "empty description",
            json!([{"kind": "stale-evidence", "description": ""}]),
        ),
        (
            "extra key",
            json!([merged(nc.clone(), json!({"severity": "high"}))]),
        ),
        ("duplicate", json!([nc.clone(), nc])),
        ("bare kind", json!(["stale-evidence"])),
    ];
    for (case, controls) in refused {
        assert!(
            !plan_errors(merged(json!({"negative_controls": controls}), gate.clone())).is_empty(),
            "{case}"
        );
    }
}

#[test]
#[trace("FR-024-AC-8")]
fn procedure_and_apparatus_edit_plans_require_protected_apparatus() {
    let control = json!({"kind": "suppressed-observation", "description": "d"});
    let edit = json!({"kind": "apparatus-edit", "description": "d"});
    let gate = json!({"stage": "gate", "ground_truth_kind": "mechanical"});
    let missing = required_msg("protected_apparatus");

    assert_eq!(
        plan_errors(merged(
            json!({"negative_controls": [control]}),
            gate.clone()
        )),
        [] as [std::string::String; 0]
    );
    assert!(
        plan_errors(merged(
            json!({"negative_controls": [control], "execution_procedure": "evals/run.json"}),
            gate.clone()
        ))
        .contains(&missing)
    );
    assert_eq!(
        plan_errors(merged(
            json!({"negative_controls": [control], "protected_apparatus": ["evals/**"]}),
            gate.clone()
        )),
        [] as [std::string::String; 0]
    );
    // An apparatus-edit control needs a protected list at every stage.
    for stage in ["observe", "baseline", "trend", "gate"] {
        let extra = if stage == "gate" {
            gate.clone()
        } else {
            json!({"stage": stage})
        };
        assert!(
            plan_errors(merged(
                json!({"negative_controls": [control, edit]}),
                extra.clone()
            ))
            .contains(&missing),
            "{stage}"
        );
        assert!(
            plan_errors(merged(
                json!({
                    "negative_controls": [control, edit],
                    "protected_apparatus": ["evals/harness.py"],
                }),
                extra
            ))
            .is_empty(),
            "{stage}"
        );
    }
    // Other kinds below gate stage do not require it.
    assert_eq!(
        plan_errors(json!({"negative_controls": [control]})),
        [] as [std::string::String; 0]
    );
}

#[test]
#[trace("FR-024-AC-6")]
fn measurement_plan_skeleton_shows_apparatus_and_negative_controls() {
    let skeleton = frontmatter(&skeleton_path("MeasurementPlan.md"));
    assert!(
        skeleton["protected_apparatus"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
    );
    let controls = skeleton["negative_controls"]
        .as_array()
        .expect("negative_controls");
    assert_ne!(controls.as_slice(), [] as [Value; 0]);
    let mut kinds: BTreeSet<&str> = controls
        .iter()
        .map(|c| c["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains("apparatus-edit"));
    assert_eq!(
        schema_errors(&plan_validator(), &skeleton),
        [] as [std::string::String; 0]
    );
    let body = read(&skeleton_path("MeasurementPlan.md"));
    assert!(body.contains("## Protected Apparatus"));
    assert!(body.contains("## Negative Controls"));
    let skill = onboarding_skill();
    assert!(skill.contains("`protected_apparatus`"));
    assert!(skill.contains("`negative_controls`"));
    kinds.extend(["gain-within-noise", "stale-evidence", "selective-reporting"]);
    for kind in kinds {
        assert!(skill.contains(&format!("`{kind}`")), "{kind}");
    }
}

fn argument_with_top_claim(over: Value) -> Value {
    let mut argument = frontmatter(&skeleton_path("AssuranceArgument.md"));
    let mut claim = argument["top_claim"]
        .as_object()
        .expect("top_claim")
        .clone();
    claim.remove("evidence_refs");
    claim.extend(over.as_object().expect("object").clone());
    argument["top_claim"] = Value::Object(claim);
    argument
}

#[test]
#[trace("FR-023-AC-1", "FR-023-AC-2", "FR-023-AC-3")]
fn supported_claim_must_reference_evidence() {
    let v = validator(&schema("assurance-argument-frontmatter.schema"));
    let evidence = "ix://example/juniper/evidence/request-loss-run";

    let without = schema_errors(&v, &argument_with_top_claim(json!({"status": "supported"})));
    assert!(
        without.contains(&required_msg("evidence_refs")),
        "{without:?}"
    );

    let with = argument_with_top_claim(json!({"status": "supported", "evidence_refs": [evidence]}));
    assert_eq!(schema_errors(&v, &with), [] as [std::string::String; 0]);

    for status in ["open", "challenged", "rejected"] {
        assert_eq!(
            schema_errors(&v, &argument_with_top_claim(json!({"status": status}))),
            [] as [std::string::String; 0]
        );
        let with_refs =
            argument_with_top_claim(json!({"status": status, "evidence_refs": [evidence]}));
        assert_eq!(
            schema_errors(&v, &with_refs),
            [] as [std::string::String; 0]
        );
    }

    let bad_refs = [
        json!([]),
        json!([evidence, evidence]),
        json!(["evidence/request-loss-run"]),
        json!([""]),
        json!(["ix:foo"]),
    ];
    for refs in bad_refs {
        let malformed =
            argument_with_top_claim(json!({"status": "supported", "evidence_refs": refs}));
        let errors: Vec<_> = v.iter_errors(&malformed).collect();
        assert!(!errors.is_empty(), "{refs}");
        assert!(
            errors
                .iter()
                .any(|e| e.instance_path().to_string().contains("top_claim")),
            "{refs}"
        );
    }
}

#[test]
#[trace("FR-023-AC-1")]
fn onboarding_checklist_reports_the_nested_evidence_refs_condition() {
    //
    // `onboard-report` derives conditional requirements from a schema's `allOf`.
    // The claim's `evidence_refs` requirement sits inside `$defs/claim`,
    // reached only through `top_claim`'s `$ref`. Assert the checklist walks
    // that `$ref` and surfaces the condition.
    let report = run_onboard();
    let checklist = &report["artifactChecklists"]["AssuranceArgument"];
    assert_eq!(checklist["warnings"], json!([]));
    let found = checklist["conditionalRequired"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| {
            entry["when"] == "top_claim.status = supported"
                && entry["required"] == json!(["top_claim.evidence_refs"])
        });
    assert!(found, "{checklist}");
}

#[test]
#[trace("NFR-003-AC-4")]
fn the_wheel_declares_no_runtime_dependency() {
    let repo = root();
    assert!(!read(&repo.join("setup.cfg")).contains("install_requires"));
    for file in glob_ext(&repo.join("engineering_assurance"), "py") {
        let text = read(&file);
        assert!(
            !text.contains("import yaml") && !text.contains("jsonschema"),
            "{} imports a package that the wheel does not declare",
            file.display()
        );
    }
}

#[test]
#[trace("FR-017-AC-4", "FR-070-AC-19")]
fn packages_are_private_and_have_no_release_configuration() {
    let repo = root();
    let npm: Value = serde_json::from_str(&read(&repo.join("package.json"))).unwrap();
    assert_eq!(npm["private"], json!(true));
    assert!(npm.get("publishConfig").is_none());
    assert!(npm["scripts"].get("prepublishOnly").is_some());
    assert!(read(&repo.join("setup.cfg")).contains("Private :: Do Not Upload"));
    let workflows = glob_ext(&repo.join(".github").join("workflows"), "yml");
    let mut artifact_transfer_workflows = Vec::new();
    for path in workflows {
        let text = read(&path);
        let relative_path = path
            .strip_prefix(&repo)
            .expect("workflow is under repository root")
            .to_string_lossy();
        assert!(
            tc112_workflow_violations(&relative_path, &text).is_empty(),
            "{} has package publication or release configuration: {:?}",
            path.display(),
            tc112_workflow_violations(&relative_path, &text)
        );
        if text.to_lowercase().contains("actions/upload-artifact") {
            artifact_transfer_workflows.push(
                path.file_name()
                    .expect("workflow path has a filename")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    assert_eq!(
        artifact_transfer_workflows,
        [
            "agent-step.yml",
            "change-receipt.yml",
            "ea-106-live.yml",
            "native-release-check.yml",
            "real-tool-checks.yml",
            "release-attestation.yml",
            "selftest-runner.yml",
            "tag-receipt.yml"
        ]
    );
}

fn tc112_workflow_violations(path: &str, text: &str) -> BTreeSet<&'static str> {
    let mut violations = BTreeSet::new();
    let workflow = yaml(text);
    let manual_only = workflow["on"]
        .as_object()
        .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("workflow_dispatch"));
    let reusable_attestation = path == ".github/workflows/release-attestation.yml"
        && workflow["on"]
            .as_object()
            .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("workflow_call"));
    let reusable_agent_workflow = matches!(
        path,
        ".github/workflows/agent-step.yml" | ".github/workflows/record-events.yml"
    ) && workflow["on"]
        .as_object()
        .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("workflow_call"));
    let guarded_review_gate = path == ".github/workflows/review-gate.yml"
        && workflow["jobs"]["review-gate"]["if"].as_str()
            == Some(
                "${{ vars.EA_REVIEW_GATE_ENABLED == 'true' || vars.EA_MANAGED_SIGNERS_ENABLED == 'true' || vars.EA_CHANGE_GATE_ENABLED == 'true' }}",
            );
    let receipt_workflow = match path {
        ".github/workflows/change-receipt.yml" => workflow["on"]
            .as_object()
            .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("workflow_call")),
        ".github/workflows/receipt.yml" => workflow["on"]
            .as_object()
            .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("push")),
        ".github/workflows/tag-receipt.yml" => workflow["on"]
            .as_object()
            .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("workflow_call")),
        ".github/workflows/tag-receipt-push.yml" => workflow["on"]
            .as_object()
            .is_some_and(|triggers| triggers.len() == 1 && triggers.contains_key("push")),
        _ => false,
    };
    if !manual_only
        && !guarded_review_gate
        && !reusable_attestation
        && !reusable_agent_workflow
        && !receipt_workflow
    {
        violations.insert("non_manual_trigger");
    }

    let normalized = text.to_lowercase();
    let package_publish = if reusable_attestation || receipt_workflow {
        let package_publish_action = normalized.lines().any(|line| {
            let line = line.trim_start();
            let action = line.strip_prefix("- ").unwrap_or(line);
            action.starts_with("uses:") && action.contains("publish")
        });
        let package_publish_command = [
            "npm publish",
            "npm run publish",
            "pnpm publish",
            "yarn publish",
            "cargo publish",
            "twine upload",
            "python -m twine upload",
            "poetry publish",
            "flit publish",
            "uv publish",
            "gem push",
            "mvn deploy",
            "gradle publish",
            "dotnet nuget push",
        ]
        .iter()
        .any(|command| normalized.contains(command));
        package_publish_action || package_publish_command
    } else {
        normalized.contains("publish")
    };
    if package_publish {
        violations.insert("package_publish");
    }
    if reusable_attestation {
        violations.extend(tc112_attestation_handoff_violations(&workflow));
    }
    let invokes_release_publisher = normalized
        .lines()
        .any(|line| line.trim_start().contains("uses:") && line.contains("release"))
        || ["gh release create", "gh release upload", "gh release edit"]
            .iter()
            .any(|command| normalized.contains(command));
    if invokes_release_publisher {
        violations.insert("release_publish");
    }
    violations
}

const WINDOWS_SBOM_ARTIFACT: &str = "windows-release-sbom";

fn tc112_attestation_handoff_violations(workflow: &Value) -> BTreeSet<&'static str> {
    let Some(jobs) = workflow["jobs"].as_object() else {
        return BTreeSet::from(["artifact_handoff"]);
    };
    let verify = &workflow["jobs"]["verify"];
    let attest = &workflow["jobs"]["attest"];
    let package = &workflow["jobs"]["package"];
    let verify_uploads = verify["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/upload-artifact@"))
        })
        .collect::<Vec<_>>();
    let package_uploads = package["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/upload-artifact@"))
        })
        .collect::<Vec<_>>();
    let package_handoff_downloads = package["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/download-artifact@"))
                && step["with"]["name"] == "${{ needs.verify.outputs.attestation_inputs_artifact }}"
        })
        .collect::<Vec<_>>();
    let attest_handoff_downloads = attest["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/download-artifact@"))
                && step["with"]["name"] == "${{ needs.verify.outputs.attestation_inputs_artifact }}"
        })
        .collect::<Vec<_>>();
    // The Windows job hands its one SBOM to the signing job (FR-111-AC-3).
    let has_windows_sbom = jobs.contains_key("windows-sbom");
    let attest_needs_are_allowed = if has_windows_sbom {
        attest["needs"] == json!(["verify", "package", "windows-sbom"])
    } else {
        attest["needs"] == "verify" || attest["needs"] == json!(["verify", "package"])
    };
    let artifact_names = |job: &Value, action: &str| {
        job["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with(action))
            })
            .map(|step| step["with"]["name"].clone())
            .collect::<Vec<_>>()
    };
    let verify_handoff_name = verify_uploads.first().map(|step| &step["with"]["name"]);
    let package_handoff_name = package_uploads.first().map(|step| &step["with"]["name"]);
    let mut violations = BTreeSet::new();
    if verify_uploads.len() != 1
        || verify_handoff_name
            != Some(&json!(
                "${{ steps.attestation-artifact-name.outputs.name }}"
            ))
        || verify["outputs"]["attestation_inputs_artifact"]
            != "${{ steps.attestation-artifact-name.outputs.name }}"
        || !attest_needs_are_allowed
        || attest_handoff_downloads.len() != 1
    {
        violations.insert("artifact_handoff");
    }
    if jobs.contains_key("package")
        && (package_uploads.len() != 1
            || package_handoff_name != Some(&json!("${{ steps.seal-package.outputs.name }}"))
            || package["needs"] != "verify"
            || package_handoff_downloads.len() != 1
            || workflow["on"]["workflow_call"]["outputs"]["assurance_package_artifact"]["value"]
                != "${{ jobs.package.outputs.assurance_package_artifact }}")
    {
        violations.insert("artifact_handoff");
    }
    if has_windows_sbom {
        let windows = &workflow["jobs"]["windows-sbom"];
        let attest_sbom_downloads = artifact_names(attest, "actions/download-artifact@")
            .into_iter()
            .filter(|name| name == WINDOWS_SBOM_ARTIFACT)
            .count();
        if artifact_names(windows, "actions/upload-artifact@") != [json!(WINDOWS_SBOM_ARTIFACT)]
            || artifact_names(windows, "actions/download-artifact@")
                != [json!("${{ inputs.artifact_name }}")]
            || attest_sbom_downloads != 1
        {
            violations.insert("artifact_handoff");
        }
    }
    for (job_name, job) in jobs {
        let steps = job["steps"].as_array().into_iter().flatten();
        for step in steps {
            let Some(uses) = step["uses"].as_str() else {
                continue;
            };
            if uses.starts_with("actions/upload-artifact@")
                && job_name != "verify"
                && job_name != "package"
                && job_name != "windows-sbom"
            {
                violations.insert("artifact_handoff");
            }
            if uses.starts_with("actions/download-artifact@")
                && job_name != "verify"
                && job_name != "attest"
                && job_name != "package"
                && job_name != "windows-sbom"
            {
                violations.insert("artifact_handoff");
            }
            if uses.starts_with("actions/download-artifact@")
                && step["with"]["name"] == WINDOWS_SBOM_ARTIFACT
                && job_name != "attest"
            {
                violations.insert("artifact_handoff");
            }
            if uses.starts_with("actions/download-artifact@")
                && step["with"]["name"] == "${{ needs.verify.outputs.attestation_inputs_artifact }}"
                && job_name != "attest"
                && job_name != "package"
            {
                violations.insert("artifact_handoff");
            }
        }
    }
    violations
}

#[test]
#[trace("FR-017-AC-4")]
fn package_and_release_publication_or_automatic_workflow_triggers_are_refused() {
    let reusable_attestation = concat!(
        "on:\n  workflow_call:\n    inputs:\n      tag: {type: string}\n",
        "jobs:\n  verify:\n    outputs:\n",
        "      attestation_inputs_artifact: ${{ steps.attestation-artifact-name.outputs.name }}\n",
        "    steps:\n      - uses: actions/upload-artifact@v4\n",
        "        with:\n          name: ${{ steps.attestation-artifact-name.outputs.name }}\n",
        "  attest:\n    needs: verify\n    steps:\n",
        "      - uses: actions/download-artifact@v4\n",
        "        with:\n          name: ${{ needs.verify.outputs.attestation_inputs_artifact }}\n"
    );
    assert!(
        tc112_workflow_violations(
            ".github/workflows/release-attestation.yml",
            reusable_attestation
        )
        .is_empty()
    );

    let receipt_tool_download = concat!(
        "on:\n  workflow_call:\njobs:\n  record:\n    steps:\n",
        "      - name: Download published tooling\n",
        "        run: gh release download v0.10.0\n"
    );
    assert!(
        tc112_workflow_violations(
            ".github/workflows/change-receipt.yml",
            receipt_tool_download
        )
        .is_empty()
    );

    for publisher in [
        "      - run: npm publish\n",
        "      - uses: pypa/gh-action-pypi-publish@v1\n",
    ] {
        let receipt_publisher =
            format!("on:\n  workflow_call:\njobs:\n  record:\n    steps:\n{publisher}");
        assert_eq!(
            tc112_workflow_violations(".github/workflows/change-receipt.yml", &receipt_publisher),
            BTreeSet::from(["package_publish"]),
            "receipt workflows must still reject package publishers: {publisher:?}"
        );
    }

    let handoff_through_third_job = concat!(
        "on:\n  workflow_call:\njobs:\n",
        "  verify:\n    outputs:\n      attestation_inputs_artifact: ${{ steps.name.outputs.name }}\n",
        "    steps:\n      - uses: actions/upload-artifact@v4\n",
        "        with:\n          name: ${{ steps.name.outputs.name }}\n",
        "  relay:\n    needs: verify\n    steps:\n",
        "      - uses: actions/download-artifact@v4\n",
        "        with:\n          name: ${{ needs.verify.outputs.attestation_inputs_artifact }}\n",
        "      - uses: actions/upload-artifact@v4\n        with:\n          name: relayed\n",
        "  attest:\n    needs: relay\n    steps:\n",
        "      - uses: actions/download-artifact@v4\n",
        "        with:\n          name: ${{ needs.verify.outputs.attestation_inputs_artifact }}\n"
    );
    assert_eq!(
        tc112_workflow_violations(
            ".github/workflows/release-attestation.yml",
            handoff_through_third_job
        ),
        BTreeSet::from(["artifact_handoff"])
    );

    let reusable_with_package_publish = concat!(
        "on:\n  workflow_call:\njobs:\n  publish:\n    steps:\n",
        "      - run: npm publish\n"
    );
    assert_eq!(
        tc112_workflow_violations(
            ".github/workflows/release-attestation.yml",
            reusable_with_package_publish
        ),
        BTreeSet::from(["artifact_handoff", "package_publish"])
    );

    let unrelated_workflow_call = "on:\n  workflow_call:\njobs: {}\n";
    assert_eq!(
        tc112_workflow_violations(".github/workflows/other.yml", unrelated_workflow_call),
        BTreeSet::from(["non_manual_trigger"])
    );

    for path in [
        ".github/workflows/agent-step.yml",
        ".github/workflows/record-events.yml",
    ] {
        assert!(tc112_workflow_violations(path, unrelated_workflow_call).is_empty());
        for triggers in [
            "  push:\n",
            "  workflow_call:\n  push:\n",
            "  workflow_call:\n  workflow_dispatch:\n",
            "  workflow_call:\n  schedule: [{cron: '0 0 * * *'}]\n",
        ] {
            assert_eq!(
                tc112_workflow_violations(path, &format!("on:\n{triggers}jobs: {{}}\n")),
                BTreeSet::from(["non_manual_trigger"]),
                "{path} may be started only by a caller: {triggers:?}"
            );
        }
    }

    let package_publisher = "on:\n  workflow_dispatch:\njobs:\n  verify:\n    steps:\n      - uses: pypa/gh-action-pypi-publish@v1\n";
    assert_eq!(
        tc112_workflow_violations("fixture.yml", package_publisher),
        BTreeSet::from(["package_publish"])
    );

    let release_publisher = "on:\n  workflow_dispatch:\njobs:\n  verify:\n    steps:\n      - uses: softprops/action-gh-release@v2\n";
    assert_eq!(
        tc112_workflow_violations("fixture.yml", release_publisher),
        BTreeSet::from(["release_publish"])
    );

    for release_command in [
        "gh release upload v1.2.3 artifact.tar.gz",
        "gh release edit v1.2.3",
    ] {
        let github_cli_release_operation = format!(
            "on:\n  workflow_dispatch:\njobs:\n  verify:\n    steps:\n      - run: {release_command}\n"
        );
        assert_eq!(
            tc112_workflow_violations("fixture.yml", &github_cli_release_operation),
            BTreeSet::from(["release_publish"]),
            "`{release_command}` must be rejected"
        );
    }

    let automatic_trigger =
        "on:\n  push:\njobs:\n  verify:\n    steps:\n      - run: echo verify\n";
    assert_eq!(
        tc112_workflow_violations("fixture.yml", automatic_trigger),
        BTreeSet::from(["non_manual_trigger"])
    );

    let unrelated_release_publisher = concat!(
        "on:\n  push:\n    tags: ['v*']\njobs:\n  release:\n    steps:\n",
        "      - uses: softprops/action-gh-release@v2\n"
    );
    assert_eq!(
        tc112_workflow_violations(".github/workflows/other.yml", unrelated_release_publisher),
        BTreeSet::from(["non_manual_trigger", "release_publish"])
    );
}

#[test]
#[trace("FR-017-AC-4")]
fn the_windows_sbom_job_may_only_hand_one_sbom_to_the_signing_job() {
    let path = ".github/workflows/release-attestation.yml";
    let accepted = read(&root().join(path));
    assert_eq!(tc112_workflow_violations(path, &accepted), BTreeSet::new());

    let sbom_upload = "          name: windows-release-sbom\n          path: sbom.cdx.json\n";
    let sbom_download = concat!(
        "          name: windows-release-sbom\n",
        "          path: attestation-inputs\n"
    );
    let windows_job = "  windows-sbom:\n    runs-on: windows-2025\n";
    for (case, from, to) in [
        (
            "the job uploads another artifact",
            sbom_upload,
            "          name: other\n          path: sbom.cdx.json\n",
        ),
        (
            "signing does not read the SBOM",
            sbom_download,
            "          name: other\n          path: attestation-inputs\n",
        ),
        (
            "signing does not wait for the job",
            "      - package\n      - windows-sbom\n",
            "      - package\n",
        ),
        (
            "another job has the handoff",
            windows_job,
            "  relay-sbom:\n    runs-on: windows-2025\n",
        ),
        (
            "a further job reads the SBOM",
            windows_job,
            concat!(
                "  relay:\n    steps:\n      - uses: actions/download-artifact@v4\n",
                "        with:\n          name: windows-release-sbom\n",
                "  windows-sbom:\n    runs-on: windows-2025\n"
            ),
        ),
    ] {
        assert_eq!(accepted.matches(from).count(), 1, "{case}: fixture text");
        assert_eq!(
            tc112_workflow_violations(path, &accepted.replace(from, to)),
            BTreeSet::from(["artifact_handoff"]),
            "{case}"
        );
    }
}

#[test]
#[trace("FR-017-AC-4")]
fn non_manual_review_gate_workflow_requires_exact_path_and_opt_in_guard() {
    let guarded = concat!(
        "on:\n  pull_request:\njobs:\n  review-gate:\n",
        "    if: ${{ vars.EA_REVIEW_GATE_ENABLED == 'true' || vars.EA_MANAGED_SIGNERS_ENABLED == 'true' || vars.EA_CHANGE_GATE_ENABLED == 'true' }}\n",
        "    steps:\n      - run: echo evaluate\n"
    );
    assert!(tc112_workflow_violations(".github/workflows/review-gate.yml", guarded).is_empty());
    assert_eq!(
        tc112_workflow_violations(".github/workflows/other.yml", guarded),
        BTreeSet::from(["non_manual_trigger"])
    );

    let unguarded = guarded.replace("    if: ${{ vars.EA_REVIEW_GATE_ENABLED == 'true' || vars.EA_MANAGED_SIGNERS_ENABLED == 'true' || vars.EA_CHANGE_GATE_ENABLED == 'true' }}\n", "");
    assert_eq!(
        tc112_workflow_violations(".github/workflows/review-gate.yml", &unguarded),
        BTreeSet::from(["non_manual_trigger"])
    );
}

fn ci_workflow() -> Value {
    yaml(&read(
        &root().join(".github").join("workflows").join("ci.yml"),
    ))
}

#[test]
#[trace("FR-017-AC-4")]
fn hosted_ci_is_manual_only() {
    // Program invariant: opening or updating a PR must not dispatch hosted CI.
    let workflow = ci_workflow();
    let triggers: BTreeSet<&str> = workflow["on"]
        .as_object()
        .expect("on")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(triggers, BTreeSet::from(["workflow_dispatch"]));
}

#[test]
#[trace("FR-001-AC-3")]
fn quire_accepts_every_skeleton_without_diagnostics() {
    let executable = std::env::var_os("QUIRE_BIN")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| find_on_path("quire"));
    let Some(executable) = executable else {
        assert!(
            std::env::var("REQUIRE_QUIRE").as_deref() != Ok("1"),
            "quire is required"
        );
        eprintln!("skipping: quire is not installed (set REQUIRE_QUIRE=1 to require it)");
        return;
    };
    let repo = root();
    let documents: Vec<String> = glob_ext(&package_root().join("skeletons"), "md")
        .iter()
        .map(|p| {
            p.strip_prefix(&repo)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    let completed = Command::new(executable)
        .arg("validate")
        .arg("--module")
        .arg(package_root().strip_prefix(&repo).unwrap())
        .arg("--strict")
        .args(&documents)
        .current_dir(&repo)
        .output()
        .expect("run quire");
    let stderr = String::from_utf8_lossy(&completed.stderr);
    assert!(completed.status.success(), "{stderr}");
    let diagnostics: Vec<&str> = stderr.lines().collect();
    assert_ne!(diagnostics, [] as [&str; 0]);
    assert!(
        diagnostics
            .iter()
            .all(|l| l.starts_with("UnknownEdgeType:")),
        "{stderr}"
    );
}

#[test]
#[trace("FR-003-AC-8")]
fn review_by_date_time_is_enforced_by_the_pattern_alone() {
    //
    // The validator asserts no `format` by default for 2020-12, like quire, so
    // this proves the pattern carries the check.
    let v = validator(&schema("assurance-argument-frontmatter.schema"));
    let mut document = frontmatter(&skeleton_path("AssuranceArgument.md"));
    assert_eq!(schema_errors(&v, &document), [] as [std::string::String; 0]);
    let cases = [
        ("2030-01-01T00:00:00Z", true),
        ("2028-02-29T00:00:00+02:00", true),
        ("2030-02-31T00:00:00Z", false),
        ("2100-02-29T00:00:00Z", false),
        ("2030-01-01T00:00:60Z", false),
        ("next spring", false),
        ("", false),
    ];
    for (value, accepted) in cases {
        document["assumptions"][0]["review_by"] = json!(value);
        assert_eq!(schema_errors(&v, &document).is_empty(), accepted, "{value}");
    }
}
