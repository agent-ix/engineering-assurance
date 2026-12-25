// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the private control-period reporting command.

use std::{collections::BTreeSet, process::Output, sync::LazyLock};

use super::*;

#[path = "control_period_release_cli.rs"]
mod release_changes;
#[path = "control_period_site_cli.rs"]
mod site_events;

const END: &str = "2025-04-01T00:00:00Z";
const MID: &str = "2025-01-15T00:00:00Z";
const ACCESS_AT: &str = "2025-02-20T10:00:00Z";
const SNAPSHOT_AT: &str = "2025-02-28T00:00:00Z";
const SNAPSHOT_END: &str = "2025-02-28T00:00:01Z";
const MAX_BYTES: usize = 8 * 1024 * 1024;
const REQUEST_SCHEMA: &str =
    include_str!("../../../engineering_assurance/schemas/control-period-request-v2.schema.json");
const SELECTION_SCHEMA: &str =
    include_str!("../../../engineering_assurance/schemas/control-period-selection-v1.schema.json");
const REVIEW_SCHEMA: &str = include_str!(
    "../../../engineering_assurance/schemas/access-review-verification-projection-v1.schema.json"
);
static REPORT_VALIDATOR: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    schema_validator(include_str!(
        "../../../engineering_assurance/schemas/control-period-report-v2.schema.json"
    ))
});

fn schema_validator(source: &str) -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(source).expect("generated JSON Schema");
    jsonschema::options()
        .offline()
        .should_validate_formats(true)
        .build(&schema)
        .expect("self-contained generated schema")
}

fn accepts(validator: &jsonschema::Validator, instance: &Value) {
    if let Err(error) = validator.validate(instance) {
        panic!("{}: {error}", error.instance_path());
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn canonical(value: &Value) -> Vec<u8> {
    serde_json_canonicalizer::to_vec(value).unwrap()
}

fn artifact(reference: &str, bytes: &[u8]) -> Value {
    json!({"reference": reference, "digest": sha(bytes)})
}

fn retained(reference: &str, value: &Value) -> Value {
    let bytes = canonical(value);
    json!({"artifact": artifact(reference, &bytes), "bytes": String::from_utf8(bytes).unwrap()})
}

fn event(kind: &str, stream: &str, id: &str, at: &str, evidence: Value, facts: Value) -> Value {
    let mut row = json!({"key": {"kind": kind, "stream": stream, "id": id}, "occurred_at": at});
    row["evidence"] = evidence;
    row["facts"] = facts;
    row
}

fn stream(id: &str, source: Value, method: &str) -> Value {
    let mut stream = json!({"id": id, "provider": "fictional collection provider", "query": "all native events in the approved scope", "method": method});
    stream["source"] = source;
    stream
}

fn receipt(stream: &Value, start: &str, end: &str, events: &[Value]) -> Value {
    let completion = if stream["method"] == "paginated" {
        json!({
            "kind": "paginated", "first_page": true, "contiguous": true, "terminal_page": true,
            "finalized_through": END, "terminal": artifact("fictional final page", b"final read"),
        })
    } else {
        json!({
            "kind": "checkpoint", "contiguous": true, "finalized_through": END,
            "expected_start": artifact("fictional start checkpoint", b"start"),
            "high_water": artifact("fictional final high water", b"finalized high water"),
        })
    };
    let members: Vec<_> = events
        .iter()
        .map(|event| json!({"id": event["key"]["id"], "digest": event["evidence"]["digest"]}))
        .collect();
    json!({
        "stream": stream["id"], "provider": stream["provider"], "source": stream["source"], "query": stream["query"],
        "window": {"start":start,"end":end}, "read": artifact("fictional retained collection", b"query receipt"),
        "completion": completion, "members": members,
    })
}

fn binding(digest: &str, event: &Value) -> Value {
    json!({"definition_digest": digest, "event": event["key"], "evidence_digest": event["evidence"]["digest"]})
}

fn period_fixture(mut deploy: Value) -> Value {
    for assignment in deploy["governance"]["assignments"].as_array_mut().unwrap() {
        if assignment.get("end").is_none() {
            assignment["end"] = Value::Null;
        }
    }
    let changes = stream(
        "changes",
        json!({"kind":"change","repository":"example-org/orders"}),
        "paginated",
    );
    let deployments = stream(
        "production",
        json!({"kind":"deployment","repository":"example-org/orders","environment":"prod"}),
        "checkpoint",
    );
    let access = stream(
        "access",
        json!({"kind":"access","source":"fictional-access","scope":"orders-production"}),
        "paginated",
    );
    let extra_access = stream(
        "access-backup",
        json!({"kind":"access","source":"fictional-access","scope":"orders-backup"}),
        "paginated",
    );

    let governance = artifact(
        deploy["governance"]["source"].as_str().unwrap(),
        &canonical(&deploy["governance"]),
    );
    let access_policy = artifact(
        "fictional approved access policy",
        b"effective access policy",
    );
    let definition = json!({
        "control":"segregate-production","system":SYSTEM,"owner":OWNER,"risk":"production changes bypass review",
        "corrective_action_route":"private operations corrective actions","governance":governance,"access_policy":access_policy,
        "period":"2025-early","window":{"start":START,"end":END},"streams":[changes, deployments, access, extra_access],
    });
    let definition_digest = sha(&canonical(&definition));
    let change = event(
        "change",
        "changes",
        "change-1",
        AUTHOR_AT,
        artifact("fictional native change", b"change"),
        json!({"kind":"change","repository":"example-org/orders","author_event":"fictional event"}),
    );
    let deployed = event(
        "deployment",
        "production",
        "789",
        COMPLETED_AT,
        artifact("fictional native deployment", &canonical(&deploy["event"])),
        json!({"kind":"deployment","repository":"example-org/orders","environment":"prod",
            "deployment_id":456,"status_id":789,"tag":"v1","commit":"a".repeat(40)}),
    );
    let access_facts = json!({"source":"fictional-access","scope":"orders-production","area":"production",
        "principal":DEPLOYER,"permission":"deploy","actor":OWNER,"action":"removal",
        "ends_grant":"grant-before-period"});
    let mut access_row = access_facts.clone();
    access_row["kind"] = json!("access");
    let accessed = event(
        "access",
        "access",
        "native-1",
        ACCESS_AT,
        artifact("fictional removal event", b"removal"),
        access_row,
    );
    let mut request = json!({
        "protocol": "engineering-assurance.control-period-request/v2",
        "definition": definition,
        "events": [change, deployed, accessed],
        "receipts": [
            receipt(&changes, START, END, std::slice::from_ref(&change)),
            receipt(&deployments, START, END, std::slice::from_ref(&deployed)),
            receipt(&access, START, END, std::slice::from_ref(&accessed)),
            receipt(&extra_access, START, END, &[]),
        ],
        "deployments": [{
            "binding": binding(&definition_digest, &deployed),
            "artifact": artifact("fictional retained FR-106 request", &canonical(&deploy)),
            "request": deploy, "absent_approvals": []
        }],
        "changes": [{
            "binding": binding(&definition_digest, &change),
            "linkage": artifact("fictional verified release-to-change linkage", b"release link"),
            "deployments": [binding(&definition_digest, &deployed)],
        }],
        "access": [{
            "binding": binding(&definition_digest, &accessed),
            "facts": access_facts,"occurred_at":ACCESS_AT,"policy":access_policy,
            "decision": {"decision":"authorized","evidence":artifact("fictional authorized removal decision",b"decision")},
        }],
        "reviews": [], "selection": null,
    });
    // A verified review of the period that lists the one holder of access.
    let (mut covering, _) = review_acquisition(&request, "verified");
    covering["binding"] = Value::Null;
    request["reviews"] = json!([covering]);
    request
}

fn period_command(bytes: &[u8], approved: &str) -> Output {
    let mut child = Command::new(env!(
        "CARGO_BIN_EXE_engineering-assurance-production-controls"
    ))
    .args([
        "controls-period-report",
        "--request",
        "-",
        "--control-definition-sha256",
        approved,
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap()
}

fn period_run(request: &Value, refused: Option<&str>) -> Value {
    let output = period_command(
        &canonical(request),
        &sha(&canonical(&request["definition"])),
    );
    if let Some(code) = refused {
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, [] as [u8; 0]);
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], code);
        error
    } else {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        accepts(&REPORT_VALIDATOR, &report);
        let mut expected = canonical(&report);
        expected.push(b'\n');
        assert_eq!(output.stdout, expected, "report is canonical");
        report
    }
}

fn select(request: &mut Value, rows: &[usize]) {
    request["selection"] = Value::Null;
    let report = period_run(request, None);
    let selected: Vec<_> = rows
        .iter()
        .map(|row| request["events"][row]["key"].clone())
        .collect();
    request["selection"] = retained(
        "fictional sampler selection",
        &json!({
            "protocol":"engineering-assurance.control-period-selection/v1",
            "definition_digest":report["definition_digest"],"population_digest":report["population_digest"],
            "sampler":"fictional reviewer","independence_reported":true,"events":selected,
        }),
    );
}

fn repin(request: &mut Value) {
    let digest = json!(sha(&canonical(&request["definition"])));
    for kind in ["deployments", "changes", "access", "reviews"] {
        for acquisition in request[kind].as_array_mut().unwrap() {
            if let Some(binding) = acquisition["binding"].as_object_mut() {
                binding.insert("definition_digest".into(), digest.clone());
            }
            if let Some(links) = acquisition.get_mut("deployments") {
                for link in links.as_array_mut().unwrap() {
                    link["definition_digest"] = digest.clone();
                }
            }
        }
    }
}

#[test]
#[trace(
    "FR-110-AC-1",
    "FR-110-AC-3",
    "FR-110-AC-4",
    "FR-110-AC-6",
    "FR-110-AC-7"
)]
fn period_exports_population_sample_and_corrective_action_on_replay() {
    let mut deploy = deployment();
    deploy["event"]["deployment"]["creator"]["id"] = json!(101);
    deploy["event"]["deployment"]["creator"]["type"] = json!("Bot");
    deploy["release"]["changes"][0]["approvers"] = json!([]);
    let mut request = period_fixture(deploy);
    select(&mut request, &[2]);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["population"].as_array().unwrap().len(), 3);
    assert_eq!(report["sample"]["verdict"], "pass");
    assert_eq!(report["sample"]["sampler_reported"], "fictional reviewer");
    assert_eq!(
        report["sample"]["events"][0]["source_evidence"],
        request["events"][2]["evidence"],
    );
    let deficiencies = report["deficiencies"].as_array().unwrap();
    assert_eq!(
        deficiencies.len(),
        2,
        "unsampled change and deployment failed"
    );
    let deployed = deficiencies
        .iter()
        .find(|entry| entry["event"]["kind"] == "deployment")
        .unwrap();
    assert_eq!(deployed["owner"], OWNER);
    assert_eq!(deployed["route"], "private operations corrective actions");
    assert_eq!(deployed["status"], "open");
    assert!(deployed["findings"].as_array().unwrap().len() >= 2);
    let assessment = report["assessments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["event"]["kind"] == "deployment")
        .unwrap();
    assert_eq!(assessment["status"], "fail");
    assert_eq!(assessment["has_insufficient_evidence"], true);
    assert!(
        assessment["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|observation| {
                observation["finding"]["reason"] == "missing_approval"
                    && observation["confirmed"] == false
            })
    );

    request["events"].as_array_mut().unwrap().reverse();
    request["receipts"].as_array_mut().unwrap().reverse();
    assert_eq!(period_run(&request, None), report);
}

#[test]
#[trace("FR-110-AC-1", "FR-110-AC-2")]
fn period_requires_all_pinned_streams_and_refuses_foreign_or_ambiguous_rows() {
    let valid = period_fixture(deployment());
    let mismatch = period_command(&canonical(&valid), &sha(b"unapproved definition"));
    assert_eq!(mismatch.status.code(), Some(2));
    assert_eq!(mismatch.stdout, [] as [u8; 0]);
    let error: Value = serde_json::from_slice(&mismatch.stderr).unwrap();
    assert_eq!(error["code"], "controls_period_definition_mismatch");

    let mut omitted = valid.clone();
    omitted["receipts"].as_array_mut().unwrap().pop();
    select(&mut omitted, &[2]);
    let report = period_run(&omitted, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(report["sample"]["verdict"], "pass");
    assert_eq!(report["collection"]["issues"][0]["stream"], "access-backup");

    let mut foreign = valid.clone();
    foreign["events"][2]["facts"]["scope"] = json!("foreign");
    period_run(&foreign, Some("controls_period_request_invalid"));

    for field in ["events", "receipts"] {
        let mut duplicate = valid.clone();
        let row = duplicate[field][0].clone();
        duplicate[field].as_array_mut().unwrap().push(row);
        period_run(&duplicate, Some("controls_period_request_invalid"));
    }
}

#[test]
#[trace("FR-110-AC-2", "FR-110-AC-4")]
fn period_reconciles_missing_intervals_and_distinguishes_empty_from_incomplete() {
    let mut request = period_fixture(deployment());
    assert_eq!(
        period_run(&request, None)["completeness"],
        "complete",
        "backup source explicitly empty"
    );
    request["receipts"][0]["window"]["start"] = json!(MID);
    select(&mut request, &[0]);
    let report = period_run(&request, None);
    assert_eq!(report["sample"]["verdict"], "pass");
    assert_eq!(
        report["collection"]["issues"],
        json!([{
            "stream":"changes","reason":"missing_interval","window":{"start":START,"end":MID}
        }])
    );
    assert_eq!(report["completeness"], "incomplete");

    let empty = receipt(&request["definition"]["streams"][0], START, MID, &[]);
    request["receipts"].as_array_mut().unwrap().push(empty);
    period_run(&request, Some("controls_period_sample_mismatch"));
    select(&mut request, &[0]);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["sample"]["verdict"], "pass");
}

#[test]
#[trace("FR-110-AC-2")]
fn period_terminal_lag_truncation_and_unmatched_membership_prevent_completeness() {
    let valid = period_fixture(deployment());
    for (pointer, value, reason) in [
        (
            "/receipts/0/completion/terminal_page",
            json!(false),
            "collection_not_finalized",
        ),
        (
            "/receipts/0/completion/finalized_through",
            json!(MID),
            "collection_not_finalized",
        ),
        (
            "/receipts/1/completion/contiguous",
            json!(false),
            "collection_not_finalized",
        ),
        (
            "/receipts/1/completion/finalized_through",
            json!(MID),
            "collection_not_finalized",
        ),
        (
            "/receipts/0/members/0/digest",
            json!(sha(b"foreign evidence")),
            "membership_mismatch",
        ),
    ] {
        let mut request = valid.clone();
        *request.pointer_mut(pointer).unwrap() = value;
        let report = period_run(&request, None);
        assert_eq!(report["completeness"], "incomplete", "{pointer}");
        assert_eq!(report["collection"]["issues"][0]["reason"], reason);
    }
}

#[test]
#[trace("FR-110-AC-3", "FR-110-AC-4", "FR-110-AC-6")]
fn period_refuses_substituted_associations_and_keeps_missing_evidence_insufficient() {
    let valid = period_fixture(deployment());
    for (pointer, value) in [
        (
            "/changes/0/binding/evidence_digest",
            json!(sha(b"another native event")),
        ),
        (
            "/changes/0/deployments/0/definition_digest",
            json!(sha(b"another period")),
        ),
        (
            "/events/0/facts/author_event",
            json!("another author event"),
        ),
        ("/events/1/facts/tag", json!("another-release")),
        ("/events/1/facts/commit", json!("b".repeat(40))),
        ("/access/0/facts/permission", json!("another entitlement")),
        ("/access/0/occurred_at", json!(AUTHOR_AT)),
    ] {
        let mut swapped = valid.clone();
        *swapped.pointer_mut(pointer).unwrap() = value;
        period_run(&swapped, Some("controls_period_evidence_mismatch"));
    }
    let mut missing = valid;
    assert_eq!(
        period_run(&missing, None)["sample"]["verdict"],
        "not_sampled"
    );
    missing["deployments"] = json!([]);
    missing["access"][0]["decision"] = json!({"decision":"unknown"});
    select(&mut missing, &[0, 1, 2]);
    let report = period_run(&missing, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["sample"]["verdict"], "insufficient_evidence");
    assert_eq!(report["deficiencies"], json!([]));
    missing["selection"]["artifact"]["digest"] = json!(sha(b"another selection"));
    period_run(&missing, Some("controls_period_sample_mismatch"));
}

#[test]
#[trace("FR-110-AC-6")]
fn period_confirmed_approval_absence_requires_evidence_and_keys_distinguish_streams() {
    let mut deploy = deployment();
    deploy["release"]["changes"][0]["approvers"] = json!([]);
    let mut request = period_fixture(deploy);
    let uncertain = period_run(&request, None);
    assert_eq!(uncertain["deficiencies"], json!([]));
    request["deployments"][0]["absent_approvals"] = json!([{
        "change_id":"change-1", "cutoff":DEPLOYED_AT,
        "evidence":artifact("fictional complete approval read established no approval",b"nothing at cutoff")
    }]);
    let confirmed = period_run(&request, None);
    assert_eq!(confirmed["deficiencies"].as_array().unwrap().len(), 2);

    let decision = json!({"decision":"violation","rule":"prohibited historical action","evidence":artifact("fictional denied access decision",b"explicit denial")});
    request["access"][0]["decision"] = decision;
    let mut second = request["events"][2].clone();
    second["key"]["stream"] = json!("access-backup");
    second["facts"]["scope"] = json!("orders-backup");
    let mut acquisition = request["access"][0].clone();
    acquisition["binding"] = binding(&sha(&canonical(&request["definition"])), &second);
    acquisition["facts"]["scope"] = json!("orders-backup");
    request["receipts"][3] = receipt(
        &request["definition"]["streams"][3],
        START,
        END,
        std::slice::from_ref(&second),
    );
    request["events"].as_array_mut().unwrap().push(second);
    request["access"].as_array_mut().unwrap().push(acquisition);
    let report = period_run(&request, None);
    let access: Vec<_> = report["deficiencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["event"]["kind"] == "access")
        .collect();
    assert_eq!(access.len(), 2);
    assert_eq!(access[0]["event"]["id"], access[1]["event"]["id"]);
    assert_ne!(access[0]["id"], access[1]["id"]);
}

#[test]
#[trace(
    "FR-106-AC-1",
    "FR-106-AC-2",
    "FR-106-AC-4",
    "FR-106-AC-6",
    "FR-110-AC-1",
    "FR-110-AC-2",
    "FR-110-AC-3",
    "FR-110-AC-4",
    "FR-110-AC-5",
    "FR-110-AC-6"
)]
#[allow(
    clippy::too_many_lines,
    reason = "one ordered journey with explicit assertions"
)]
fn period_ea297_replays_change_to_sampled_control_journey() {
    let deploy = session_deployment();
    let deployed = run("controls-deploy", &deploy, 0);
    assert_eq!(deployed["satisfied"], true);
    assert_eq!(deployed["release"]["changes"][0]["id"], "change-1");
    assert_eq!(
        deployed["release"]["changes"][0]["author"]["source_reference"],
        "REG-2025-014"
    );
    assert_eq!(
        deployed["release"]["changes"][0]["author"]["account"]["id"],
        "101"
    );
    assert_eq!(
        deployed["release"]["changes"][0]["approvers"][0]["account"]["id"],
        "102"
    );
    assert_eq!(deployed["deployment"]["deployer"]["account"]["id"], "103");

    let repository = tempfile::tempdir().unwrap();
    let Session {
        complete: request,
        snapshot_only: unobserved,
        second_grant,
        after_removal: corrected,
        self_deploy,
        self_approve,
        ..
    } = session(repository.path(), deploy);
    let complete = period_run(&request, None);
    assert_eq!(complete["completeness"], "complete");
    let population_keys: Vec<_> = complete["population"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| {
            json!({
                "kind":event["key"]["kind"],
                "stream":event["key"]["stream"],
                "id":event["key"]["id"]
            })
        })
        .collect();
    assert_eq!(
        Value::Array(population_keys),
        json!([
            {"kind":"change","stream":"changes","id":"change-1"},
            {"kind":"deployment","stream":"production","id":"789"},
            {"kind":"access","stream":"access","id":"access-001-parent-grant"},
            {"kind":"access","stream":"access","id":"access-002-nested-grant"},
            {"kind":"access","stream":"access","id":"access-004-parent-removal"}
        ])
    );
    assert_eq!(complete["sample"]["verdict"], "pass");
    assert_eq!(complete["reviews"][0]["corroborated"], true);
    assert_eq!(complete["sample"]["sampler_reported"], "fictional reviewer");
    assert_eq!(complete["sample"]["independence_reported"], true);
    assert_eq!(complete["deficiencies"], json!([]));
    // The SOX reader took the sample above. A SOC 2 reader takes another one from
    // the same evidence: only the sample may differ between the two reports.
    let mut soc2_request = request.clone();
    select(&mut soc2_request, &[2, 3, 4]);
    let soc2_report = period_run(&soc2_request, None);
    assert_eq!(soc2_report["sample"]["verdict"], "pass");
    let soc2_sample: Vec<_> = soc2_report["sample"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["event"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        BTreeSet::from_iter(soc2_sample),
        BTreeSet::from([
            "access-001-parent-grant",
            "access-002-nested-grant",
            "access-004-parent-removal"
        ])
    );
    assert_ne!(complete["sample"], soc2_report["sample"]);
    let without_sample = |report: &Value| {
        let mut report = report.clone();
        report.as_object_mut().unwrap().remove("sample").unwrap();
        report
    };
    assert_eq!(without_sample(&complete), without_sample(&soc2_report));
    let sampled = complete["sample"]["events"].as_array().unwrap();
    assert_eq!(sampled.len(), 3);
    assert_eq!(sampled[0]["event"]["kind"], "change");
    assert_eq!(sampled[0]["event"]["id"], "change-1");
    assert_eq!(
        sampled[0]["source_evidence"],
        request["events"][0]["evidence"]
    );
    assert_eq!(
        sampled[0]["source_evidence"]["reference"],
        "fictional tracker change REG-2025-014 dated 2025-02-01"
    );
    assert_eq!(sampled[1]["event"]["kind"], "deployment");
    assert_eq!(sampled[1]["event"]["id"], "789");
    assert_eq!(
        sampled[1]["source_evidence"],
        request["events"][1]["evidence"]
    );
    assert_eq!(sampled[2]["event"]["kind"], "access");
    assert_eq!(sampled[2]["event"]["id"], "access-004-parent-removal");
    assert_eq!(
        sampled[2]["source_evidence"],
        request["events"][2]["evidence"]
    );
    assert_eq!(
        request["deployments"][0]["request"]["release"]["changes"][0]["id"],
        sampled[0]["event"]["id"]
    );
    assert_eq!(
        request["changes"][0]["deployments"][0]["event"]["id"],
        sampled[1]["event"]["id"]
    );
    assert_eq!(
        request["deployments"][0]["request"]["release"]["tag"],
        request["events"][1]["facts"]["tag"]
    );
    assert_eq!(
        request["deployments"][0]["request"]["release"]["commit"],
        request["events"][1]["facts"]["commit"]
    );
    assert_eq!(
        request["deployments"][0]["request"]["event"]["deployment"]["creator"]["id"],
        103
    );
    assert_eq!(
        request["deployments"][0]["request"]["governance"]["principals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|principal| {
                principal["accounts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|account| account["source"] == "github" && account["id"] == "103")
            })
            .unwrap()["id"],
        DEPLOYER
    );
    assert!(
        sampled[0]["assessment_evidence"]
            .as_array()
            .unwrap()
            .contains(&request["changes"][0]["linkage"])
    );
    assert!(
        sampled[0]["assessment_evidence"]
            .as_array()
            .unwrap()
            .contains(&request["deployments"][0]["artifact"])
    );
    assert_ne!(sampled[0]["assessment_evidence"], json!([]));
    assert_ne!(sampled[1]["assessment_evidence"], json!([]));

    // A current access snapshot covers only its recent read, not the missing history.
    let incomplete = period_run(&unobserved, None);
    assert_eq!(incomplete["completeness"], "incomplete");
    assert_eq!(incomplete["sample"]["verdict"], "pass");
    assert!(
        incomplete["collection"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["stream"] == "access"
                    && issue["reason"] == "missing_interval"
                    && issue["window"]["start"] == START
                    && issue["window"]["end"] == SNAPSHOT_AT
            })
    );
    assert!(
        incomplete["collection"]["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| {
                issue["stream"] == "access"
                    && issue["reason"] == "missing_interval"
                    && issue["window"]["start"] == SNAPSHOT_END
                    && issue["window"]["end"] == END
            })
    );

    // Replaying an additional surviving nested grant produces a stable corrective-action key.
    let failed = period_run(&second_grant, None);
    assert_eq!(failed["sample"]["verdict"], "fail");
    let directive = failed["deficiencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["event"]["id"] == "access-003-second-survivor")
        .expect("the surviving grant opens a deficiency");
    assert_eq!(directive["owner"], OWNER);
    assert_eq!(directive["route"], "private operations corrective actions");
    assert_eq!(directive["status"], "open");
    assert_eq!(directive["evidence"], second_grant["events"][5]["evidence"]);
    assert_eq!(
        directive["findings"][0]["evidence"],
        second_grant["access"][3]["decision"]["evidence"]
    );
    let deficiency_id = directive["id"].clone();

    let corrected_report = period_run(&corrected, None);
    assert_eq!(corrected_report["sample"]["verdict"], "pass");
    assert_eq!(
        corrected_report["population"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["key"]["id"] == "access-005-nested-removal")
            .unwrap()["evidence"],
        corrected["events"][6]["evidence"]
    );
    assert!(
        corrected_report["deficiencies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == deficiency_id),
        "the report retains the stable directive; the private caller owns closure using later removal evidence"
    );

    // Replaying either shared duty independently fails the sampled deployment.
    let self_deploy_report = period_run(&self_deploy, None);
    assert_eq!(self_deploy_report["sample"]["verdict"], "fail");
    assert!(deployment_has_overlap(&self_deploy_report, "deployer"));

    let self_approve_report = period_run(&self_approve, None);
    assert_eq!(self_approve_report["sample"]["verdict"], "fail");
    assert!(deployment_has_overlap(&self_approve_report, "approver"));
}

/// The requests of the dated fictional period, from one deployment to a review
/// signed after the period, and what `docs/session-control-period.md` calls them.
struct Session {
    /// The access review, for `controls-access-review-verify`.
    review: Value,
    /// Nothing selected yet: the population alone.
    population: Value,
    /// Everything collected, three events sampled.
    complete: Value,
    /// The history of access replaced by one current snapshot.
    snapshot_only: Value,
    /// A second grant that survives the removal of its parent.
    second_grant: Value,
    /// The same, with the later removal of that grant.
    after_removal: Value,
    /// The author deployed the change.
    self_deploy: Value,
    /// The author approved the change.
    self_approve: Value,
}

fn session_deployment() -> Value {
    let mut deploy = deployment();
    deploy["release"]["changes"][0]["author"]["source_reference"] = json!("REG-2025-014");
    deploy
}

/// Builds the session. `repository` gets the signed review tag.
#[allow(
    clippy::too_many_lines,
    reason = "one ordered fictional period with explicit events"
)]
fn session(repository: &Path, deploy: Value) -> Session {
    let mut request = period_fixture(deploy);
    request["events"][0]["facts"]["author_event"] = json!("REG-2025-014");
    request["events"][0]["evidence"] = artifact(
        "fictional tracker change REG-2025-014 dated 2025-02-01",
        b"change REG-2025-014 2025-02-01",
    );
    request["receipts"][0]["members"][0]["digest"] =
        request["events"][0]["evidence"]["digest"].clone();
    request["changes"][0]["binding"]["evidence_digest"] =
        request["events"][0]["evidence"]["digest"].clone();
    request["events"][2]["key"]["id"] = json!("access-004-parent-removal");
    request["access"][0]["binding"]["event"] = request["events"][2]["key"].clone();
    request["receipts"][2]["members"][0]["id"] = json!("access-004-parent-removal");
    request["events"][2]["facts"]["principal"] = json!(APPROVER);
    request["events"][2]["evidence"] =
        artifact("fictional removal of parent grant", b"parent grant removed");
    request["receipts"][2]["members"][0]["digest"] =
        request["events"][2]["evidence"]["digest"].clone();
    request["access"][0]["facts"]["principal"] = json!(APPROVER);
    for facts in ["/events/2/facts", "/access/0/facts"] {
        request.pointer_mut(facts).unwrap()["ends_grant"] = json!("access-001-parent-grant");
    }
    request["access"][0]["binding"]["evidence_digest"] =
        request["events"][2]["evidence"]["digest"].clone();

    append_access_event(
        &mut request,
        "access-001-parent-grant",
        APPROVER,
        OWNER,
        None,
        "2025-01-10T00:00:00Z",
        "fictional nested grant event",
        json!({"decision":"authorized","evidence":artifact("fictional grant authorization",b"grant-a")}),
    );
    append_access_event(
        &mut request,
        "access-002-nested-grant",
        DEPLOYER,
        APPROVER,
        None,
        "2025-01-20T00:00:00Z",
        "fictional nested grant event",
        json!({"decision":"authorized","evidence":artifact("fictional grant authorization",b"grant-b")}),
    );
    let (acquisition, review) = real_review_acquisition(repository, &request);
    request["reviews"] = json!([acquisition]);
    let population = request.clone();
    select(&mut request, &[0, 1, 2]);

    // A current access snapshot covers only its recent read, not the missing history.
    let mut snapshot_only = request.clone();
    let mut snapshot_read = receipt(
        &snapshot_only["definition"]["streams"][2],
        SNAPSHOT_AT,
        SNAPSHOT_END,
        &[],
    );
    snapshot_read["read"] = artifact(
        "fictional current access snapshot read at 2025-02-28",
        b"current access snapshot only",
    );
    snapshot_read["completion"]["finalized_through"] = json!(SNAPSHOT_END);
    assert_eq!(snapshot_read["members"], json!([]));
    assert_eq!(
        snapshot_read["read"]["reference"],
        "fictional current access snapshot read at 2025-02-28"
    );
    snapshot_only["receipts"][2] = snapshot_read;
    select(&mut snapshot_only, &[0, 1, 2]);

    let mut second_grant = request.clone();
    let second_grant_evidence = artifact(
        "fictional second surviving grant evidence",
        b"separate second grant",
    );
    append_access_event(
        &mut second_grant,
        "access-003-second-survivor",
        DEPLOYER,
        APPROVER,
        None,
        "2025-01-21T10:00:00Z",
        "fictional distinct second surviving grant event",
        json!({
            "decision":"violation","rule":"second_surviving_grant",
            "evidence":second_grant_evidence
        }),
    );
    select(&mut second_grant, &[5]);

    let mut after_removal = second_grant.clone();
    append_access_event(
        &mut after_removal,
        "access-005-nested-removal",
        DEPLOYER,
        OWNER,
        Some("access-003-second-survivor"),
        "2025-03-05T10:00:00Z",
        "fictional later removal event for the nested grant",
        json!({"decision":"authorized","evidence":artifact("fictional later removal authorization",b"grant removed")}),
    );
    select(&mut after_removal, &[0, 1, 2, 6]);

    // Either shared duty alone fails the sampled deployment.
    let mut self_deploy = request.clone();
    self_deploy["deployments"][0]["request"]["event"]["deployment"]["creator"]["id"] = json!(101);
    repin_period_deployment(&mut self_deploy);
    select(&mut self_deploy, &[1]);

    let mut self_approve = request.clone();
    self_approve["deployments"][0]["request"]["release"]["changes"][0]["approvers"] =
        json!([actor("github", "101", APPROVED_AT)]);
    repin_period_deployment(&mut self_approve);
    select(&mut self_approve, &[1]);

    Session {
        review,
        population,
        complete: request,
        snapshot_only,
        second_grant,
        after_removal,
        self_deploy,
        self_approve,
    }
}

/// The page a control owner works from, and what it says of each request file:
/// the completeness and the verdict on the sample.
const SESSION_PAGE: &str = include_str!("../../../docs/session-control-period.md");
const SESSION_FILES: [(&str, &str, &str); 7] = [
    ("00-population.json", "complete", "not_sampled"),
    ("01-complete.json", "complete", "pass"),
    ("02-snapshot-only.json", "incomplete", "pass"),
    ("03-second-grant.json", "complete", "fail"),
    ("04-after-removal.json", "complete", "pass"),
    ("05-self-deploy.json", "complete", "fail"),
    ("06-self-approve.json", "complete", "fail"),
];

const CLOSING_FILE: &str = "corrective-action-closed.json";
const REMOVAL: &str = "access-005-nested-removal";

/// What the caller keeps when it closes the deficiency of the dated period.
/// The product reads none of it.
fn closing_record(definition: &str, session: &Session) -> Value {
    let report = |request: &Value| -> Value {
        let output = period_command(&canonical(request), definition);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let opened = report(&session.second_grant);
    let retest = report(&session.after_removal);
    let removal = retest["population"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["key"]["id"] == REMOVAL)
        .unwrap();
    json!({
        "deficiency_id": opened["deficiencies"][0]["id"],
        "due": "2025-04-15",
        "closed_by": OWNER,
        "closed_at": "2025-04-04T09:00:00Z",
        "evidence": {"event": REMOVAL, "artifact": removal["evidence"]},
        "retest": {
            "file": "04-after-removal.json",
            "population_digest": retest["population_digest"],
            "grant_not_held": "access-003-second-survivor",
        },
    })
}

/// Writes the files of the session page to `folder`, which must be empty.
fn write_session(folder: &Path) {
    assert!(
        fs::read_dir(folder)
            .expect("the session folder must exist")
            .next()
            .is_none(),
        "the session folder must be empty"
    );
    let folder = folder.canonicalize().unwrap();
    let repository = folder.join("review-repository");
    fs::create_dir(&repository).unwrap();
    let session = session(&repository, session_deployment());
    // The tags are signed; nobody needs the throwaway keys again.
    for key in ["owner", "other"] {
        fs::remove_file(repository.join(key)).unwrap();
    }
    let definition = sha(&canonical(&session.complete["definition"]));
    fs::write(folder.join("definition.sha256"), format!("{definition}\n")).unwrap();
    let requests = [
        &session.population,
        &session.complete,
        &session.snapshot_only,
        &session.second_grant,
        &session.after_removal,
        &session.self_deploy,
        &session.self_approve,
    ];
    let mut other_signer = session.review.clone();
    other_signer["tag"] = json!("other");
    let reviews = [
        ("review-verify.json", &session.review),
        ("review-verify-other-signer.json", &other_signer),
    ];
    let closing = closing_record(&definition, &session);
    fs::write(folder.join(CLOSING_FILE), canonical(&closing)).unwrap();
    let periods = SESSION_FILES.iter().map(|(name, ..)| *name).zip(requests);
    for (name, request) in periods.chain(reviews) {
        fs::write(folder.join(name), canonical(request)).unwrap();
    }
}

#[test]
#[ignore = "writes the files of docs/session-control-period.md to EA_CONTROL_SESSION_DIR"]
fn write_the_session_files() {
    let folder = std::env::var_os("EA_CONTROL_SESSION_DIR")
        .expect("EA_CONTROL_SESSION_DIR must name an existing empty folder");
    write_session(Path::new(&folder));
}

fn all_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all_files(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
#[trace("FR-110-AC-9", "FR-110-AC-14")]
fn period_session_files_give_the_results_of_the_session_page() {
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path();
    write_session(folder);
    let approved = fs::read_to_string(folder.join("definition.sha256")).unwrap();
    let mut reports = Vec::new();
    for (name, completeness, verdict) in SESSION_FILES {
        let output = period_command(&fs::read(folder.join(name)).unwrap(), approved.trim());
        assert!(output.status.success(), "{name}: {output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["completeness"], completeness, "{name}");
        assert_eq!(report["sample"]["verdict"], verdict, "{name}");
        let row = format!("| `{name}` | `{completeness}` | `{verdict}` |");
        assert!(SESSION_PAGE.contains(&row), "the page lacks {row}");
        reports.push(report);
    }

    // The lines that the page prints for the population and the missing history.
    let mut lines = Vec::new();
    for event in reports[0]["population"].as_array().unwrap() {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        lines.push(format!(
            "{} {} {} {}",
            text(&event["occurred_at"]),
            text(&event["key"]["kind"]),
            text(&event["key"]["stream"]),
            text(&event["key"]["id"])
        ));
    }
    assert_eq!(lines.len(), 5);
    for issue in reports[2]["collection"]["issues"].as_array().unwrap() {
        lines.push(format!(
            "{} {} {} {}",
            issue["stream"].as_str().unwrap(),
            issue["reason"].as_str().unwrap(),
            issue["window"]["start"].as_str().unwrap(),
            issue["window"]["end"].as_str().unwrap()
        ));
    }
    assert_eq!(lines.len(), 7);
    for line in lines {
        assert!(SESSION_PAGE.contains(&line), "the page lacks {line}");
    }
    let opened = &reports[3]["deficiencies"];
    assert_eq!(opened.as_array().unwrap().len(), 1);
    assert_eq!(&reports[4]["deficiencies"], opened);
    for value in [&reports[0]["population_digest"], &opened[0]["id"]] {
        let value = value.as_str().unwrap();
        assert!(SESSION_PAGE.contains(value), "the page lacks {value}");
    }

    let deployed = reports[1]["population"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["key"]["kind"] == "deployment")
        .unwrap();
    assert_eq!(deployed["facts"]["tag"], "v1");
    assert_eq!(deployed["facts"]["commit"], "a".repeat(40));

    assert_two_role_findings(&reports);

    for (name, status) in [
        ("review-verify.json", "verified"),
        ("review-verify-other-signer.json", "unverified"),
    ] {
        let request = fs::read_to_string(folder.join(name)).unwrap();
        let result: Value =
            serde_json::from_slice(&run_raw("controls-access-review-verify", &request, 0)).unwrap();
        assert_eq!(result["status"], status, "{name}");
        let row = format!("| `{name}` | `{status}` |");
        assert!(SESSION_PAGE.contains(&row), "the page lacks {row}");
    }

    session_page_states_access_and_closing(folder, &reports);

    let mut files = Vec::new();
    all_files(folder, &mut files);
    for file in files {
        let text = fs::read(&file).unwrap();
        assert!(
            !String::from_utf8_lossy(&text).contains("PRIVATE KEY"),
            "{}",
            file.display()
        );
    }
    let refused = std::panic::catch_unwind(|| write_session(folder));
    assert!(refused.is_err(), "a folder with files is refused");
}

fn ids(rows: &Value) -> Vec<&str> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row["event"]["id"].as_str().unwrap())
        .collect()
}

/// Held grants, review coverage and the closing record, in the order of the
/// session files.
fn session_page_states_access_and_closing(folder: &Path, reports: &[Value]) {
    assert_eq!(ids(&reports[1]["grants_held"]), ["access-002-nested-grant"]);
    assert_eq!(
        ids(&reports[3]["grants_held"]),
        ["access-002-nested-grant", "access-003-second-survivor"]
    );
    assert_eq!(ids(&reports[4]["grants_held"]), ["access-002-nested-grant"]);

    let closing: Value =
        serde_json::from_slice(&fs::read(folder.join(CLOSING_FILE)).unwrap()).unwrap();
    let opened = &reports[4]["deficiencies"][0];
    assert_eq!(closing["deficiency_id"], opened["id"]);
    assert_eq!(opened["status"], "open");
    assert_eq!(opened["event"]["id"], closing["retest"]["grant_not_held"]);
    let removal = reports[4]["population"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["key"]["id"] == closing["evidence"]["event"])
        .unwrap();
    assert_eq!(removal["facts"]["ends_grant"], opened["event"]["id"]);
    assert_eq!(removal["evidence"], closing["evidence"]["artifact"]);
    assert_eq!(
        closing["retest"]["population_digest"],
        reports[4]["population_digest"]
    );
    assert!(!ids(&reports[4]["grants_held"]).contains(&"access-003-second-survivor"));
    // The closing follows the retest's receipts and its signed review.
    let retest: Value = serde_json::from_slice(
        &fs::read(folder.join(closing["retest"]["file"].as_str().unwrap())).unwrap(),
    )
    .unwrap();
    let signed: Value =
        serde_json::from_str(retest["reviews"][0]["result"]["bytes"].as_str().unwrap()).unwrap();
    let closed_at = closing["closed_at"].as_str().unwrap();
    // All instants are UTC in one format, so text order is time order.
    for receipt in retest["receipts"].as_array().unwrap() {
        assert!(receipt["completion"]["finalized_through"].as_str().unwrap() < closed_at);
    }
    assert!(signed["approval"]["signed_at"].as_str().unwrap() < closed_at);
    assert!(closed_at < closing["due"].as_str().unwrap());

    for value in [
        &closing["due"],
        &closing["closed_by"],
        &closing["closed_at"],
        &closing["evidence"]["artifact"]["digest"],
        &closing["retest"]["population_digest"],
    ] {
        let value = value.as_str().unwrap();
        assert!(SESSION_PAGE.contains(value), "the page lacks {value}");
    }

    // The page takes the reviews out of the complete period.
    let mut unreviewed: Value =
        serde_json::from_slice(&fs::read(folder.join("01-complete.json")).unwrap()).unwrap();
    unreviewed["reviews"] = json!([]);
    let report = period_run(&unreviewed, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(report["sample"]["verdict"], "insufficient_evidence");
    assert_eq!(report["review_coverage"]["period_reviewed"], false);
    let holders: Vec<_> = report["review_coverage"]["unreviewed_holders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|holder| holder["principal"].as_str().unwrap())
        .collect();
    assert_eq!(holders, [APPROVER, DEPLOYER]);
}

/// The findings of the files in which one person holds two roles, 05 and 06.
fn assert_two_role_findings(reports: &[Value]) {
    for (report, other_duty, acted_at) in [
        (&reports[5], "deployer", DEPLOYED_AT),
        (&reports[6], "approver", APPROVED_AT),
    ] {
        let findings = deployment_findings(report);
        for at in [AUTHOR_AT, acted_at] {
            assert!(SESSION_PAGE.contains(at), "the page lacks {at}");
        }
        for expected in [
            json!([
                "overlapping_duties",
                "author",
                other_duty,
                AUTHOR,
                AUTHOR_AT
            ]),
            json!(["unauthorized", other_duty, null, AUTHOR, acted_at]),
        ] {
            assert!(
                findings.contains(&expected),
                "{findings:?} lacks {expected}"
            );
        }
    }
}

/// Reason, duty, other duty, principal and time of each finding on the sampled
/// deployment.
fn deployment_findings(report: &Value) -> Vec<Value> {
    report["assessments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["event"]["kind"] == "deployment")
        .unwrap()["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let finding = &item["finding"];
            json!([
                finding["reason"],
                finding["duty"],
                finding["other_duty"],
                finding["principal"],
                item["source_event"]["at"],
            ])
        })
        .collect()
}

/// Puts the selection of a person into a copy of the population file, as step 2
/// of the session page does: the member order is not the canonical one.
fn own_sample(population: &Value, report: &Value, ids: &[&str]) -> Value {
    let events: Vec<_> = report["population"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["key"].clone())
        .filter(|key| ids.contains(&key["id"].as_str().unwrap()))
        .collect();
    let bytes = format!(
        "{{\"protocol\":\"engineering-assurance.control-period-selection/v1\",\
         \"definition_digest\":{},\"population_digest\":{},\"sampler\":\"session participant\",\
         \"independence_reported\":null,\"events\":{}}}",
        report["definition_digest"],
        report["population_digest"],
        Value::Array(events)
    );
    let mut request = population.clone();
    request["selection"] =
        json!({"artifact": artifact("my selection", bytes.as_bytes()), "bytes": bytes});
    request
}

#[test]
#[trace("FR-110-AC-10")]
fn a_person_can_take_an_own_sample_from_the_session_population() {
    let temporary = tempfile::tempdir().unwrap();
    write_session(temporary.path());
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(temporary.path().join(name)).unwrap()).unwrap()
    };
    let population = read("00-population.json");
    let report = period_run(&population, None);
    let ids: Vec<_> = report["population"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["key"]["id"].as_str().unwrap())
        .collect();
    let mut choices: Vec<Vec<&str>> = ids.iter().map(|id| vec![*id]).collect();
    choices.push(vec!["change-1", "access-002-nested-grant"]);
    choices.push(ids);
    for choice in choices {
        let sampled = period_run(&own_sample(&population, &report, &choice), None);
        assert_eq!(sampled["completeness"], "complete", "{choice:?}");
        assert_eq!(sampled["sample"]["verdict"], "pass", "{choice:?}");
        assert_eq!(sampled["sample"]["independence_reported"], Value::Null);
        assert_eq!(sampled["population_digest"], report["population_digest"]);
        let events: Vec<_> = sampled["sample"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["event"]["id"].as_str().unwrap())
            .collect();
        assert_eq!(events, choice);
    }

    // The prepared sample was taken from the same population.
    let prepared = read("01-complete.json");
    let selection: Value =
        serde_json::from_str(prepared["selection"]["bytes"].as_str().unwrap()).unwrap();
    assert_eq!(selection["population_digest"], report["population_digest"]);

    // The same choice does not carry over to a period with another population.
    let second = read("03-second-grant.json");
    period_run(
        &own_sample(&second, &report, &["change-1"]),
        Some("controls_period_sample_mismatch"),
    );
    for part in [
        "engineering-assurance.control-period-selection/v1",
        "definition_digest, population_digest",
        ".selection.bytes | fromjson",
        "PICK='[\"change-1\", \"access-002-nested-grant\"]'",
    ] {
        assert!(SESSION_PAGE.contains(part), "the page lacks {part}");
    }
}

fn repin_period_deployment(request: &mut Value) {
    let deployment_request = request["deployments"][0]["request"].clone();
    request["deployments"][0]["artifact"] = artifact(
        "fictional updated deployment request",
        &canonical(&deployment_request),
    );
    request["events"][1]["evidence"] = artifact(
        "fictional updated deployment event",
        &canonical(&deployment_request["event"]),
    );
    let digest = request["events"][1]["evidence"]["digest"].clone();
    request["deployments"][0]["binding"]["evidence_digest"] = digest.clone();
    request["receipts"][1]["members"][0]["digest"] = digest.clone();
    request["changes"][0]["deployments"][0]["evidence_digest"] = digest;
}

fn deployment_has_overlap(report: &Value, duty: &str) -> bool {
    report["assessments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["event"]["kind"] == "deployment")
        .unwrap()["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| {
            item["finding"]["reason"] == "overlapping_duties"
                && (item["finding"]["duty"] == duty || item["finding"]["other_duty"] == duty)
        })
}

#[allow(
    clippy::too_many_arguments,
    reason = "one explicit fictional access event"
)]
fn append_access_event(
    request: &mut Value,
    id: &str,
    principal: &str,
    actor: &str,
    ends_grant: Option<&str>,
    at: &str,
    evidence_reference: &str,
    decision: Value,
) -> Value {
    let access_facts = json!({
        "source":"fictional-access","scope":"orders-production",
        "area":"production","principal":principal,"permission":"deploy",
        "actor":actor,"action":"grant"
    });
    let mut access_facts = access_facts;
    if let Some(grant) = ends_grant {
        access_facts["action"] = json!("removal");
        access_facts["ends_grant"] = json!(grant);
    }
    let mut event_facts = access_facts.clone();
    event_facts["kind"] = json!("access");
    let row = event(
        "access",
        "access",
        id,
        at,
        artifact(evidence_reference, evidence_reference.as_bytes()),
        event_facts,
    );
    let definition_digest = sha(&canonical(&request["definition"]));
    let access_policy = request["definition"]["access_policy"].clone();
    let mut acquisition = json!({
        "binding":binding(&definition_digest, &row),
        "occurred_at":at,"facts":access_facts,"policy":access_policy
    });
    acquisition["decision"] = decision;
    request["receipts"][2]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":id,"digest":row["evidence"]["digest"]}));
    request["events"].as_array_mut().unwrap().push(row.clone());
    request["access"].as_array_mut().unwrap().push(acquisition);
    row
}

fn review_acquisition(request: &Value, status: &str) -> (Value, Value) {
    let mut prepare = review_request();
    let review = &mut prepare["input"]["review"];
    review["period_end"] = json!(END);
    review["reviewed_at"] = json!("2025-04-02T00:00:00Z");
    review["next_due_at"] = json!("2025-05-01T00:00:00Z");
    review["access"]["production"][0]["decision"] = json!({
        "decision": "remove_completed", "removed_at": ACCESS_AT,
        "evidence": request["events"][2]["evidence"]["reference"],
    });
    let prepared = run("controls-access-review", &prepare, 0);
    let tag_object_id = "d".repeat(40);
    let verification = json!({
        "protocol":"engineering-assurance.access-review-verification/v1","status":status,
        "review":prepared["review"], "review_digest":prepared["digest"],
        "governance":prepared["governance"], "previous":prepared["previous"],
        "approval":{
            "protocol":"engineering-assurance.approval-verify-result/v1","status":"approved","tag":"review-tag",
            "tag_object_id":tag_object_id,"record_id":prepared["review"]["id"],"record_digest":prepared["digest"],
            "binding":{"record_id":"match","record_digest":"match"},
            "approver":prepared["review"]["owner"],
        }
    });
    let acquisition = json!({
        "binding": binding(&sha(&canonical(&request["definition"])), &request["events"][2]),
        "acquisition": artifact("fictional authenticated FR-106 invocation", b"exact private verification invocation"),
        "identity": {
            "repository":"fictional private signing repository","tag":"refs/tags/review-tag","tag_object_id":tag_object_id,
            "review_id":prepared["review"]["id"],"review_digest":prepared["digest"],
        },
        "result":retained("fictional FR-106 retained result", &verification),
    });
    (acquisition, verification)
}

/// Signs the access review in `root`. Returns its acquisition and the request
/// that verifies it.
fn real_review_acquisition(root: &Path, request: &Value) -> (Value, Value) {
    let mut prepare = review_request();
    let review = &mut prepare["input"]["review"];
    review["period_end"] = json!(END);
    review["reviewed_at"] = json!("2025-04-02T00:00:00Z");
    review["next_due_at"] = json!("2025-05-01T00:00:00Z");
    review["access"]["production"][0]["principal"] =
        request["events"][2]["facts"]["principal"].clone();
    review["access"]["production"][0]["decision"] = json!({
        "decision":"remove_completed","removed_at":ACCESS_AT,
        "evidence":request["events"][2]["evidence"]["reference"]
    });
    review["access"]["production"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "principal":DEPLOYER,"permission":"deploy","description":"fictional production access",
            "decision":{"decision":"retain"}
        }));
    let prepared = run("controls-access-review", &prepare, 0);
    let signers = signed_review_tags_at(
        root,
        prepared["tag_message"].as_str().unwrap(),
        "2025-04-03T00:00:00Z",
    );
    let mut verify = json!({
        "protocol":"engineering-assurance.controls-access-review-verify-request/v1",
        "input":prepare["input"],"repository":root,"tag":"valid","allowed_signers":signers
    });
    verify["input"]["review"] = prepared["review"].clone();
    let verified = run("controls-access-review-verify", &verify, 0);
    assert_eq!(verified["status"], "verified");
    assert_eq!(verified["approval"]["status"], "approved");
    assert_eq!(verified["approval"]["approver"], OWNER);
    assert!(verified["approval"]["tag_object_id"].as_str().is_some());
    let tag_object_id = verified["approval"]["tag_object_id"].clone();
    let acquisition = json!({
        "binding":binding(&sha(&canonical(&request["definition"])), &request["events"][2]),
        "acquisition":artifact("fictional retained signed verification invocation", &canonical(&verify)),
        "identity":{
            "repository":root.to_string_lossy(),"tag":"refs/tags/valid",
            "tag_object_id":tag_object_id,"review_id":verified["review"]["id"],
            "review_digest":verified["review_digest"]
        },
        "result":retained("fictional retained signed review verification", &verified)
    });
    (acquisition, verify)
}

#[test]
#[trace("FR-110-AC-5")]
fn period_review_corroboration_derives_from_exact_retained_result_and_invocation() {
    let mut request = period_fixture(deployment());
    let (acquisition, verification) = review_acquisition(&request, "verified");
    request["reviews"] = json!([acquisition]);
    let corroborated = period_run(&request, None);
    assert_eq!(corroborated["reviews"][0]["status"], "verified");
    assert_eq!(corroborated["reviews"][0]["corroborated"], true);
    assert_eq!(
        corroborated["reviews"][0]["result"],
        request["reviews"][0]["result"]["artifact"]
    );

    let mut substituted = request.clone();
    let mut wrong = verification.clone();
    wrong["status"] = json!("unverified");
    substituted["reviews"][0]["result"]["bytes"] =
        json!(String::from_utf8(canonical(&wrong)).unwrap());
    period_run(&substituted, Some("controls_period_evidence_mismatch"));

    let mut wrong_tag = request.clone();
    wrong_tag["reviews"][0]["identity"]["tag_object_id"] = json!("e".repeat(40));
    period_run(&wrong_tag, Some("controls_period_evidence_mismatch"));

    for (field, value) in [
        ("system", json!("foreign system")),
        ("period_end", json!(MID)),
    ] {
        let mut wrong = verification.clone();
        wrong["review"][field] = value;
        let digest = json!(sha(&canonical(&wrong["review"])));
        wrong["review_digest"] = digest.clone();
        wrong["approval"]["record_digest"] = digest.clone();
        let mut other = request.clone();
        other["reviews"][0]["identity"]["review_digest"] = digest;
        other["reviews"][0]["result"] = retained("fictional foreign result", &wrong);
        period_run(&other, Some("controls_period_evidence_mismatch"));
    }

    let (unverified, _) = review_acquisition(&request, "unverified");
    request["reviews"] = json!([unverified]);
    request["access"] = json!([]);
    let report = period_run(&request, None);
    assert_eq!(report["reviews"][0]["status"], "unverified");
    assert_eq!(report["reviews"][0]["corroborated"], false);
    assert_eq!(report["deficiencies"], json!([]));
}

#[test]
#[trace("FR-110-AC-7")]
fn period_refuses_oversized_input_and_output_without_partial_report() {
    let too_much = period_command(&vec![b' '; MAX_BYTES + 1], &sha(b"placeholder"));
    assert_eq!(too_much.status.code(), Some(2));
    assert_eq!(too_much.stdout, [] as [u8; 0]);
    let error: Value = serde_json::from_slice(&too_much.stderr).unwrap();
    assert_eq!(error["code"], "controls_period_size_limit");

    let mut request = period_fixture(deployment());
    request["definition"]["owner"] = json!("a".repeat(5 * 1024 * 1024));
    request["access"][0]["decision"] = json!({
        "decision":"violation","rule":"prohibited action","evidence":artifact("fictional denial", b"explicit denial"),
    });
    repin(&mut request);
    assert!(canonical(&request).len() < MAX_BYTES);
    period_run(&request, Some("controls_period_size_limit"));
}

#[test]
#[trace("FR-110-AC-2", "FR-110-AC-3")]
fn period_checks_every_linked_deployment_and_half_open_receipt_boundary() {
    let mut request = period_fixture(deployment());
    request["receipts"][0]["window"]["start"] = json!(AUTHOR_AT);
    let left_boundary = receipt(&request["definition"]["streams"][0], START, AUTHOR_AT, &[]);
    request["receipts"]
        .as_array_mut()
        .unwrap()
        .push(left_boundary);
    assert_eq!(period_run(&request, None)["completeness"], "complete");

    let mut second = request["deployments"][0]["request"].clone();
    second["event"]["deployment"]["id"] = json!(654);
    second["event"]["deployment"]["creator"]["id"] = json!(101);
    second["event"]["deployment_status"]["id"] = json!(987);
    let mut deployment_row = request["events"][1].clone();
    deployment_row["key"]["id"] = json!("987");
    deployment_row["facts"]["status_id"] = json!(987);
    deployment_row["facts"]["deployment_id"] = json!(654);
    deployment_row["evidence"] =
        artifact("second fictional deployment", &canonical(&second["event"]));
    let linkage = binding(&sha(&canonical(&request["definition"])), &deployment_row);
    request["changes"][0]["deployments"]
        .as_array_mut()
        .unwrap()
        .push(linkage.clone());
    request["deployments"].as_array_mut().unwrap().push(json!({
        "binding":linkage, "request":second,"absent_approvals":[],
        "artifact":artifact("fictional second deployment request",&canonical(&second))
    }));
    request["receipts"][1]["members"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":"987","digest":deployment_row["evidence"]["digest"],
        }));
    request["events"]
        .as_array_mut()
        .unwrap()
        .push(deployment_row);
    select(&mut request, &[0]);
    let report = period_run(&request, None);
    assert_eq!(report["sample"]["verdict"], "fail");
    request["deployments"].as_array_mut().unwrap().pop();
    assert_eq!(
        period_run(&request, None)["sample"]["verdict"],
        "insufficient_evidence"
    );

    request["events"][2]["occurred_at"] = json!(END);
    period_run(&request, Some("controls_period_request_invalid"));
}

#[test]
#[trace("FR-110-AC-8")]
fn period_generated_schema_agrees_with_private_request_and_report_wire() {
    let request_validator = schema_validator(REQUEST_SCHEMA);
    let selection_validator = schema_validator(SELECTION_SCHEMA);
    let review_validator = schema_validator(REVIEW_SCHEMA);

    let mut request = period_fixture(deployment());
    request.as_object_mut().unwrap().remove("selection");
    accepts(&request_validator, &request);
    let report = period_run(&request, None);
    assert_eq!(report["sample"]["artifact"], Value::Null);

    let mut malformed_report = report;
    malformed_report["sample"]
        .as_object_mut()
        .unwrap()
        .remove("artifact");
    assert!(!REPORT_VALIDATOR.is_valid(&malformed_report));

    for (pointer, invalid) in [
        ("/protocol", json!("wrong-period-protocol")),
        ("/events/2/facts/kind", json!("review")),
        ("/receipts/0/completion/kind", json!("finished")),
        ("/access/0/decision/decision", json!("approved")),
        (
            "/events/1/facts/deployment_id",
            json!(9_007_199_254_740_992_u64),
        ),
    ] {
        let mut malformed = request.clone();
        *malformed.pointer_mut(pointer).unwrap() = invalid;
        assert!(!request_validator.is_valid(&malformed), "{pointer}");
        period_run(&malformed, Some("controls_period_request_invalid"));
    }

    select(&mut request, &[2]);
    let mut selection: Value =
        serde_json::from_str(request["selection"]["bytes"].as_str().unwrap()).unwrap();
    accepts(&selection_validator, &selection);
    selection["protocol"] = json!("wrong-selection-protocol");
    assert!(!selection_validator.is_valid(&selection));
    request["selection"] = retained("fictional sampler selection", &selection);
    period_run(&request, Some("controls_period_sample_mismatch"));

    request["selection"] = Value::Null;
    let (review, mut projection) = review_acquisition(&request, "verified");
    projection["approval"]["signature"] = json!({"additional_detail": true});
    accepts(&review_validator, &projection);
    let mut bad_projection = projection.clone();
    bad_projection.as_object_mut().unwrap().remove("previous");
    assert!(!review_validator.is_valid(&bad_projection));
    request["reviews"] = json!([review]);
    let report = period_run(&request, None);
    assert_eq!(report["reviews"][0]["corroborated"], true);
    let mut incomplete_identity = report;
    incomplete_identity["reviews"][0]["identity"]
        .as_object_mut()
        .unwrap()
        .remove("tag_object_id");
    assert!(!REPORT_VALIDATOR.is_valid(&incomplete_identity));
}

#[test]
#[trace("FR-047-AC-7", "FR-047-AC-22")]
fn period_release_schema_preserves_legacy_and_artifact_bound_frontmatter_offline() {
    let release_schema = schema_validator(include_str!(
        "../../../engineering_assurance/schemas/release-frontmatter.schema.json"
    ));
    let legacy = json!({
        "id": "REL-1",
        "title": "Example release",
        "type": "Release",
        "name": "example-release",
        "baseline_commit": "a".repeat(40),
        "snapshot_path": "release/snapshot.json",
        "decision_owner": "Example owner",
    });
    accepts(&release_schema, &legacy);
    let mut bound = legacy;
    bound["sbom_artifact"] = json!({
        "artifact_ref": "release/sbom.json",
        "media_type": "application/vnd.cyclonedx+json",
        "digest": sha(b"retained CycloneDX bytes"),
    });
    accepts(&release_schema, &bound);
    for (pointer, wrong) in [
        ("/type", json!("Other")),
        ("/snapshot_path", json!("../foreign.json")),
        ("/sbom_artifact/media_type", json!("application/json")),
        ("/sbom_artifact/digest", json!("sha256:0123")),
        ("/sbom_artifact", Value::Null),
    ] {
        let mut invalid = bound.clone();
        *invalid.pointer_mut(pointer).unwrap() = wrong;
        assert!(!release_schema.is_valid(&invalid), "{pointer}");
    }
    bound["sbom_artifact"]["unexpected"] = json!("foreign member");
    assert!(!release_schema.is_valid(&bound));
}

#[test]
#[trace("FR-106-AC-3", "FR-110-AC-3", "FR-110-AC-6")]
fn period_classifies_each_non_person_approval_occurrence_independently() {
    let mut deploy = deployment();
    let mut unknown = deploy["release"]["changes"][0]["approvers"][0].clone();
    unknown["account_type"] = json!("unknown");
    unknown["source_reference"] = json!("unknown approval occurrence");
    let mut bot = unknown.clone();
    bot["account_type"] = json!("bot_or_app");
    bot["source_reference"] = json!("bot approval occurrence");
    bot["at"] = json!("2025-02-02T02:00:01Z");
    deploy["release"]["changes"][0]["approvers"] = json!([unknown, bot]);

    let assessed = run("controls-deploy", &deploy, 0);
    let underlying = assessed["changes"][0]["findings"].as_array().unwrap();
    assert_eq!(underlying.len(), 2);
    assert_eq!(underlying[0], underlying[1], "FR-106 finding wire shape");
    assert!(underlying[0].get("source_event").is_none());

    let mut request = period_fixture(deploy);
    select(&mut request, &[1]);
    let report = period_run(&request, None);
    assert_eq!(report["sample"]["verdict"], "fail");
    assert_eq!(report["sample"]["has_insufficient_evidence"], true);

    let deployed = report["assessments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["event"]["kind"] == "deployment")
        .unwrap();
    let findings = deployed["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    for (source, expected) in [(unknown, false), (bot, true)] {
        let observation = findings
            .iter()
            .find(|finding| finding["source_event"] == source)
            .unwrap();
        assert_eq!(observation["finding"]["reason"], "non_person");
        assert_eq!(observation["confirmed"], expected);
    }
    let directives = report["deficiencies"].as_array().unwrap();
    assert_eq!(directives.len(), 2);
    for directive in directives {
        let failures = directive["findings"].as_array().unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0]["source_event"]["account_type"], "bot_or_app");
    }
}

#[test]
#[trace("FR-110-AC-5", "FR-110-AC-7")]
fn period_reviews_distinct_signed_objects_under_the_same_tag_and_refuses_replay() {
    let mut request = period_fixture(deployment());
    let (first, mut result) = review_acquisition(&request, "verified");
    let mut second = first.clone();
    let new_object = json!("e".repeat(40));
    second["identity"]["tag_object_id"] = new_object.clone();
    result["approval"]["tag_object_id"] = new_object.clone();
    second["acquisition"] = artifact(
        "second retained invocation",
        b"invocation after the tag moved",
    );
    second["result"] = retained("second retained review result", &result);
    request["reviews"] = json!([first, second]);

    let report = period_run(&request, None);
    let corroboration = report["reviews"].as_array().unwrap();
    assert_eq!(corroboration.len(), 2);
    assert!(
        corroboration
            .iter()
            .all(|review| review["corroborated"] == true)
    );
    assert_eq!(
        corroboration[0]["identity"]["tag"],
        corroboration[1]["identity"]["tag"]
    );
    assert_ne!(
        corroboration[0]["identity"]["tag_object_id"],
        corroboration[1]["identity"]["tag_object_id"]
    );

    request["reviews"].as_array_mut().unwrap().reverse();
    assert_eq!(period_run(&request, None), report);

    request["reviews"].as_array_mut().unwrap().push(first);
    period_run(&request, Some("controls_period_evidence_mismatch"));
}

#[test]
#[trace("FR-110-AC-12")]
fn period_without_a_covering_review_or_with_an_unreviewed_holder_does_not_pass() {
    let mut request = period_fixture(deployment());
    select(&mut request, &[2]);
    let covered = period_run(&request, None);
    assert_eq!(covered["completeness"], "complete");
    assert_eq!(covered["sample"]["verdict"], "pass");
    assert_eq!(covered["review_coverage"]["period_reviewed"], true);
    assert_eq!(covered["review_coverage"]["unreviewed_holders"], json!([]));
    let row = &covered["reviews"][0];
    assert_eq!(row["event"], Value::Null);
    assert_eq!(row["corroborated"], false);
    assert_eq!(row["reviewed_at"], "2025-04-02T00:00:00Z");
    assert_eq!(row["access"]["production"][0]["principal"], DEPLOYER);
    assert_eq!(row["signer"], OWNER);

    // A verified result must name the review owner as its approver.
    let (_, result) = review_acquisition(&request, "verified");
    for approver in [Value::Null, json!(APPROVER)] {
        let mut wrong = result.clone();
        wrong["approval"]["approver"] = approver;
        let mut unsigned = request.clone();
        unsigned["reviews"][0]["result"] = retained("fictional unsigned result", &wrong);
        period_run(&unsigned, Some("controls_period_evidence_mismatch"));
    }

    let (mut unverified, _) = review_acquisition(&request, "unverified");
    unverified["binding"] = Value::Null;
    for reviews in [json!([]), json!([unverified])] {
        let mut without = request.clone();
        without["reviews"] = reviews;
        let report = period_run(&without, None);
        assert_eq!(report["completeness"], "incomplete");
        assert_eq!(report["sample"]["verdict"], "insufficient_evidence");
        assert_eq!(report["sample"]["has_insufficient_evidence"], true);
        assert_eq!(report["review_coverage"]["period_reviewed"], false);
        assert_eq!(
            report["review_coverage"]["unreviewed_holders"],
            json!([{
                "area":"production","principal":DEPLOYER,"permission":"deploy",
                "events":[request["events"][2]["key"]]
            }])
        );
    }

    let mut omitted = request.clone();
    let row = append_access_event(
        &mut omitted,
        "unlisted-grant",
        APPROVER,
        OWNER,
        None,
        "2025-02-21T00:00:00Z",
        "fictional unlisted grant",
        json!({"decision":"authorized","evidence":artifact("fictional decision", b"unlisted")}),
    );
    select(&mut omitted, &[2]);
    let report = period_run(&omitted, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(report["sample"]["verdict"], "insufficient_evidence");
    assert_eq!(report["review_coverage"]["period_reviewed"], true);
    assert_eq!(
        report["review_coverage"]["unreviewed_holders"],
        json!([{"area":"production","principal":APPROVER,"permission":"deploy","events":[row["key"]]}])
    );

    // A period with no access event can still be covered by its review.
    let mut quiet = request.clone();
    quiet["events"].as_array_mut().unwrap().truncate(2);
    quiet["access"] = json!([]);
    quiet["receipts"][2]["members"] = json!([]);
    quiet["selection"] = Value::Null;
    let report = period_run(&quiet, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["review_coverage"]["period_reviewed"], true);

    // The signed review of the dated period names its signer.
    let repository = tempfile::tempdir().unwrap();
    let dated = session(repository.path(), session_deployment());
    let report = period_run(&dated.complete, None);
    assert_eq!(report["reviews"][0]["signer"], OWNER);
}

#[test]
#[trace("FR-110-AC-11")]
fn period_lists_held_grants_and_a_removal_ends_only_the_grant_it_names() {
    let repository = tempfile::tempdir().unwrap();
    let dated = session(repository.path(), session_deployment());
    let held = period_run(&dated.complete, None)["grants_held"].clone();
    assert_eq!(
        held,
        json!([{
            "event":{"kind":"access","stream":"access","id":"access-002-nested-grant"},
            "source":"fictional-access","scope":"orders-production","area":"production",
            "principal":DEPLOYER,"permission":"deploy",
            "granted_by":APPROVER,"granted_at":"2025-01-20T00:00:00Z"
        }])
    );

    // Events 3 to 6 are the three grants and the removal of the last one.
    let request = dated.after_removal;
    let removal = |name: Value| {
        let mut changed = request.clone();
        for pointer in ["/events/6/facts", "/access/4/facts"] {
            let facts = changed
                .pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap();
            if name.is_null() {
                facts.remove("ends_grant");
            } else {
                facts.insert("ends_grant".into(), name.clone());
            }
        }
        changed["selection"] = Value::Null;
        changed
    };
    let report = period_run(&removal(json!("access-002-nested-grant")), None);
    assert_eq!(ids(&report["grants_held"]), ["access-003-second-survivor"]);
    for name in [
        Value::Null,
        // A grant of another principal, and another removal.
        json!("access-001-parent-grant"),
        json!("access-004-parent-removal"),
    ] {
        period_run(&removal(name), Some("controls_period_request_invalid"));
    }
    let mut early = removal(json!("access-002-nested-grant"));
    early["events"][6]["occurred_at"] = json!("2025-01-19T00:00:00Z");
    early["access"][4]["occurred_at"] = json!("2025-01-19T00:00:00Z");
    period_run(&early, Some("controls_period_request_invalid"));
    let mut named_grant = request.clone();
    for pointer in ["/events/3/facts", "/access/1/facts"] {
        named_grant.pointer_mut(pointer).unwrap()["ends_grant"] = json!("grant-before-period");
    }
    period_run(&named_grant, Some("controls_period_request_invalid"));
}

#[test]
#[trace("FR-110-AC-13")]
fn period_sampled_deployment_states_its_release_from_the_digest_checked_request() {
    let mut request = period_fixture(deployment());
    select(&mut request, &[0, 1]);
    let report = period_run(&request, None);
    let sampled = &report["sample"]["events"];
    assert_eq!(sampled[0].get("release"), None);
    let source = &request["deployments"][0]["request"];
    let release = &sampled[1]["release"];
    assert_eq!(release["tag"], "v1");
    assert_eq!(release["commit"], "a".repeat(40));
    assert_eq!(release["changes"], source["release"]["changes"]);
    assert_eq!(release["changes"][0]["author"]["account"]["id"], "101");
    assert_eq!(
        release["changes"][0]["approvers"][0]["account"]["id"],
        "102"
    );
    assert_eq!(release["deployer"]["account"]["id"], "103");

    let mut missing = request.clone();
    missing["deployments"] = json!([]);
    let mut deploy = deployment();
    deploy["release"]["commit"] = json!("b".repeat(40));
    let mut refused = period_fixture(deploy);
    for mut without in [missing, refused.take()] {
        select(&mut without, &[1]);
        let report = period_run(&without, None);
        assert_eq!(
            report["sample"]["events"][0]["status"],
            "insufficient_evidence"
        );
        assert_eq!(report["sample"]["events"][0].get("release"), None);
    }
}

#[test]
#[trace("FR-110-AC-18", "FR-110-AC-19")]
fn the_report_shows_what_the_access_review_reaches() {
    let temporary = tempfile::tempdir().unwrap();
    write_session(temporary.path());
    let read = |name: &str| -> Value {
        serde_json::from_slice(&fs::read(temporary.path().join(name)).unwrap()).unwrap()
    };
    let complete = read("01-complete.json");
    let report = period_run(&complete, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(
        report["review_coverage"]["scopes"],
        json!([
            {"stream":"access","source":"fictional-access","scope":"orders-production",
                "reviewed_areas":["production"]},
            {"stream":"access-backup","source":"fictional-access","scope":"orders-backup",
                "reviewed_areas":[]},
        ])
    );
    assert_eq!(
        report["review_coverage"]["unmatched_entries"],
        json!([
            {"area":"code","principal":AUTHOR,"permission":"code-write",
                "decision":{"decision":"retain"}},
            {"area":"data","principal":APPROVER,"permission":"data-write",
                "decision":{"decision":"remove_completed","removed_at":START,
                    "evidence":"fictional removal event"}},
        ])
    );

    // A completed removal of a holder with another removal event is unmatched.
    let mut moved = complete.clone();
    moved["events"][2]["evidence"] = artifact("another removal event", b"moved");
    moved["receipts"][2]["members"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|member| member["id"] == "access-004-parent-removal")
        .unwrap()["digest"] = moved["events"][2]["evidence"]["digest"].clone();
    moved["access"][0]["binding"]["evidence_digest"] =
        moved["events"][2]["evidence"]["digest"].clone();
    moved["reviews"][0]["binding"] = Value::Null;
    moved["selection"] = Value::Null;
    let report = period_run(&moved, None);
    assert!(
        report["review_coverage"]["unmatched_entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["area"] == "production"
                && entry["principal"] == APPROVER
                && entry["decision"]["decision"] == "remove_completed"),
        "{}",
        report["review_coverage"]
    );

    // The signed review with one decision replaced.
    let decided = |area: &str, decision: Value| -> Value {
        let mut changed = complete.clone();
        let mut result: Value =
            serde_json::from_str(changed["reviews"][0]["result"]["bytes"].as_str().unwrap())
                .unwrap();
        result["review"]["access"][area][0]["decision"] = decision;
        let digest = json!(sha(&canonical(&result["review"])));
        result["review_digest"] = digest.clone();
        result["approval"]["record_digest"] = digest.clone();
        changed["reviews"][0]["identity"]["review_digest"] = digest;
        changed["reviews"][0]["result"] = retained("fictional edited review result", &result);
        period_run(&changed, None)
    };
    let listed = |report: &Value, area: &str| {
        report["review_coverage"]["unmatched_entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["area"] == area && entry["principal"] == APPROVER)
    };

    // The removal is compared by instant, not by its text.
    let evidence = complete["events"][2]["evidence"]["reference"].clone();
    for (removed_at, matches) in [
        ("2025-02-20T11:00:00+01:00", true),
        ("2025-02-20T09:59:59Z", false),
    ] {
        let report = decided(
            "production",
            json!({"decision":"remove_completed","removed_at":removed_at,"evidence":evidence}),
        );
        assert_eq!(listed(&report, "production"), !matches, "{removed_at}");
        assert_eq!(
            report["reviews"][0]["corroborated"], matches,
            "{removed_at}"
        );
    }

    // An open removal matches an event of its own holder, and no other event.
    let open = json!({"decision":"remove_open"});
    assert!(!listed(&decided("production", open.clone()), "production"));
    assert!(listed(&decided("data", open), "data"));

    for line in [
        "fictional-access orders-production: production",
        "fictional-access orders-backup: no entry",
        "code person-author code-write retain -",
        "data person-approver data-write remove_completed 2025-01-01T00:00:00Z",
        "(.scopes[] | ",
        "who: .finding.principal",
        "not in the population: ",
    ] {
        assert!(SESSION_PAGE.contains(line), "the page lacks {line}");
    }
}
