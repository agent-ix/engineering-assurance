// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Changes and deployments that a site register records.

use super::*;

const REGISTER: &str = "fictional equipment register";
const SITE: &str = "site-north";
const INVALID: &str = "controls_period_request_invalid";
const MISMATCH: &str = "controls_period_evidence_mismatch";
/// The last second of the period.
const LAST: &str = "2025-03-31T23:59:59Z";
/// Rows of `events` and of `sites` in [`site_fixture`].
const CHANGE_ROW: usize = 3;
const ROLLOUT_ROW: usize = 4;

fn site_facts(items: &[&str]) -> Value {
    json!({"source": REGISTER, "scope": SITE, "items": items})
}

fn site_row(kind: &str, stream: &str, id: &str, at: &str, items: &[&str]) -> Value {
    let mut facts = site_facts(items);
    facts["kind"] = json!(format!("site_{kind}"));
    event(kind, stream, id, at, artifact(id, id.as_bytes()), facts)
}

fn authorized() -> Value {
    json!({"decision":"authorized","evidence":artifact("fictional work approval", b"approved")})
}

fn violation() -> Value {
    json!({"decision":"violation","rule":"work without an approval",
        "evidence":artifact("fictional complete approval read", b"no approval")})
}

/// Bind every acquisition to the edited definition.
fn rebind(request: &mut Value) {
    repin(request);
    let digest = json!(sha(&canonical(&request["definition"])));
    for observation in request["sites"].as_array_mut().unwrap() {
        observation["binding"]["definition_digest"] = digest.clone();
    }
    request["reviews"][0]["binding"] = Value::Null;
}

/// The period fixture with a change register and a rollout register of one
/// site. Both site events are authorized.
fn site_fixture() -> Value {
    let mut request = period_fixture(deployment());
    let streams = ["change", "deployment"].map(|kind| {
        stream(
            &format!("north-{kind}s"),
            json!({"kind":format!("site_{kind}"),"source":REGISTER,"scope":SITE}),
            "checkpoint",
        )
    });
    let rows = [
        site_row("change", "north-changes", "WORK-7", LAST, &["pump-1"]),
        site_row(
            "deployment",
            "north-deployments",
            "ROLLOUT-2",
            ACCESS_AT,
            &["pump-1", "pump-2"],
        ),
    ];
    let policy = artifact("fictional approved site policy", b"effective site policy");
    request["definition"]["site_policy"] = policy.clone();
    request["sites"] = json!([]);
    for (stream, row) in streams.iter().zip(&rows) {
        push(&mut request["definition"]["streams"], stream.clone());
        push(
            &mut request["receipts"],
            receipt(stream, START, END, std::slice::from_ref(row)),
        );
        push(&mut request["events"], row.clone());
        let mut facts = row["facts"].clone();
        facts.as_object_mut().unwrap().remove("kind");
        push(
            &mut request["sites"],
            json!({"binding":binding("", row),"occurred_at":row["occurred_at"],"facts":facts,
                "policy":policy,"decision":authorized()}),
        );
    }
    rebind(&mut request);
    request
}

fn push(list: &mut Value, item: Value) {
    list.as_array_mut().unwrap().push(item);
}

/// The assessment of the event in `row` of the request.
fn assessed<'a>(report: &'a Value, request: &Value, row: usize) -> &'a Value {
    report["assessments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["event"] == request["events"][row]["key"])
        .unwrap()
}

/// `request` with the value at each pointer replaced, bound again.
fn edited(request: &Value, edits: &[(&str, Value)]) -> Value {
    let mut changed = request.clone();
    for (pointer, value) in edits {
        *changed
            .pointer_mut(pointer)
            .unwrap_or_else(|| panic!("no {pointer}")) = value.clone();
    }
    rebind(&mut changed);
    changed
}

#[test]
#[trace("FR-110-AC-15", "FR-110-AC-16", "FR-110-AC-17")]
fn period_takes_authorized_site_events_into_a_complete_population_and_sample() {
    let mut request = site_fixture();
    select(&mut request, &[CHANGE_ROW, ROLLOUT_ROW]);
    accepts(&schema_validator(REQUEST_SCHEMA), &request);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["population"].as_array().unwrap().len(), 5);
    assert_eq!(report["sample"]["verdict"], "pass");
    assert_eq!(report["sample"]["events"].as_array().unwrap().len(), 2);
    assert_eq!(report["deficiencies"], json!([]));
    for row in [CHANGE_ROW, ROLLOUT_ROW] {
        assert_eq!(assessed(&report, &request, row)["status"], "pass");
        assert!(
            report["population"]
                .as_array()
                .unwrap()
                .contains(&request["events"][row])
        );
    }

    request["events"].as_array_mut().unwrap().reverse();
    request["receipts"].as_array_mut().unwrap().reverse();
    request["sites"].as_array_mut().unwrap().reverse();
    assert_eq!(period_run(&request, None), report);
}

#[test]
#[trace("FR-110-AC-15", "FR-110-AC-16")]
fn period_takes_its_changes_and_deployments_from_site_registers_alone() {
    let mut request = site_fixture();
    // The first two rows of each list are the repository streams.
    for list in ["/definition/streams", "/events", "/receipts"] {
        let rows = request.pointer_mut(list).unwrap().as_array_mut().unwrap();
        rows.drain(..2);
    }
    request["changes"] = json!([]);
    request["deployments"] = json!([]);
    rebind(&mut request);
    let kinds: Vec<_> = request["definition"]["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stream| stream["source"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["access", "access", "site_change", "site_deployment"]
    );

    select(&mut request, &[1, 2]);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["sample"]["verdict"], "pass");
    for row in [1, 2] {
        let assessment = assessed(&report, &request, row);
        assert_eq!(assessment["status"], "pass");
        assert_eq!(
            assessment["assessment_evidence"],
            json!([authorized()["evidence"]])
        );
    }

    request["sites"][0]["decision"] = violation();
    let report = period_run(&request, None);
    assert_eq!(report["sample"]["verdict"], "fail");
    assert_eq!(report["deficiencies"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["deficiencies"][0]["event"],
        request["events"][1]["key"]
    );
}

#[test]
#[trace("FR-110-AC-16")]
fn period_site_violation_is_one_deficiency_inside_and_outside_the_sample() {
    for (site, row) in [(0, CHANGE_ROW), (1, ROLLOUT_ROW)] {
        let mut request = site_fixture();
        request["sites"][site]["decision"] = violation();
        let mut found = Vec::new();
        for (sampled, verdict) in [(2, "pass"), (row, "fail")] {
            select(&mut request, &[sampled]);
            let report = period_run(&request, None);
            assert_eq!(report["completeness"], "complete");
            assert_eq!(report["sample"]["verdict"], verdict);
            assert_eq!(assessed(&report, &request, row)["status"], "fail");
            found.push(report["deficiencies"].clone());
        }
        assert_eq!(found[0], found[1], "the sample does not change it");
        let [deficiency] = found[0].as_array().unwrap().as_slice() else {
            panic!("one deficiency in {}", found[0]);
        };
        assert_eq!(deficiency["event"], request["events"][row]["key"]);
        assert_eq!(deficiency["status"], "open");
        assert_eq!(deficiency["owner"], OWNER);
        assert_eq!(
            deficiency["findings"],
            json!([{"reason":"work without an approval","confirmed":true,
                "evidence":violation()["evidence"]}])
        );
    }
}

#[test]
#[trace("FR-110-AC-16")]
fn period_unknown_or_missing_site_decision_neither_passes_nor_fails() {
    for (reason, decided) in [
        ("site_decision_unknown", true),
        ("event_assessment_missing", false),
    ] {
        let mut request = site_fixture();
        if decided {
            for site in request["sites"].as_array_mut().unwrap() {
                site["decision"] = json!({"decision":"unknown"});
            }
        } else {
            request.as_object_mut().unwrap().remove("sites");
        }
        for row in [CHANGE_ROW, ROLLOUT_ROW] {
            select(&mut request, &[row]);
            let report = period_run(&request, None);
            assert_eq!(report["sample"]["verdict"], "insufficient_evidence");
            assert_eq!(report["deficiencies"], json!([]));
            let assessment = assessed(&report, &request, row);
            assert_eq!(assessment["status"], "insufficient_evidence");
            assert_eq!(
                assessment["findings"],
                json!([{"reason":reason,"confirmed":false}])
            );
        }
    }
}

#[test]
#[trace("FR-110-AC-15")]
fn period_reports_a_hole_of_a_site_register_until_the_late_read_closes_it() {
    let mut whole = site_fixture();
    whole["sites"][0]["decision"] = violation();
    let closed = period_run(&whole, None);
    assert_eq!(closed["completeness"], "complete");

    let mut holed = whole.clone();
    holed["receipts"][4]["window"]["start"] = json!(MID);
    let report = period_run(&holed, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(
        report["collection"]["issues"],
        json!([{"stream":"north-changes","reason":"missing_interval",
            "window":{"start":START,"end":MID}}])
    );
    assert_eq!(report["deficiencies"], closed["deficiencies"]);
    let late = receipt(&whole["definition"]["streams"][4], START, MID, &[]);
    push(&mut holed["receipts"], late);
    let report = period_run(&holed, None);
    assert_eq!(report["completeness"], "complete");
    assert_eq!(report["deficiencies"], closed["deficiencies"]);

    // The receipt lists an event that the period does not hold.
    let mut dropped = whole.clone();
    dropped["events"].as_array_mut().unwrap().remove(CHANGE_ROW);
    dropped["sites"].as_array_mut().unwrap().remove(0);
    let report = period_run(&dropped, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(
        report["collection"]["issues"][0]["reason"],
        "membership_mismatch"
    );

    let mut repeated = whole.clone();
    let row = repeated["events"][CHANGE_ROW].clone();
    push(&mut repeated["events"], row);
    period_run(&repeated, Some(INVALID));

    let after = edited(
        &whole,
        &[
            ("/events/3/occurred_at", json!(END)),
            ("/sites/0/occurred_at", json!(END)),
        ],
    );
    period_run(&after, Some(INVALID));
}

#[test]
#[trace("FR-110-AC-1", "FR-110-AC-15")]
fn period_refuses_a_site_event_outside_its_approved_scope() {
    let valid = site_fixture();
    period_run(&valid, None);

    // Each event takes the stream of the other form of its kind. The key and
    // the receipts follow, so only the approved scope refuses it.
    for (site_row, site_stream, repository_row, repository_stream) in [
        (CHANGE_ROW, "north-changes", 0, "changes"),
        (ROLLOUT_ROW, "north-deployments", 1, "production"),
    ] {
        for (row, stream) in [(site_row, repository_stream), (repository_row, site_stream)] {
            let mut moved = valid.clone();
            let from = moved["events"][row]["key"]["stream"].clone();
            moved["events"][row]["key"]["stream"] = json!(stream);
            let member = json!({"id":moved["events"][row]["key"]["id"],
                "digest":moved["events"][row]["evidence"]["digest"]});
            for receipt in moved["receipts"].as_array_mut().unwrap() {
                if receipt["stream"] == from {
                    receipt["members"] = json!([]);
                } else if receipt["stream"] == stream {
                    push(&mut receipt["members"], member.clone());
                }
            }
            for list in ["sites", "changes", "deployments"] {
                moved[list] = json!([]);
            }
            period_run(&moved, Some(INVALID));
        }
    }

    for facts in [
        json!({"source":"another register"}),
        json!({"scope":"site-south"}),
        json!({"items":[]}),
        json!({"items":[" "]}),
        json!({"items":["pump-1","pump-1"]}),
    ] {
        let mut wrong = valid.clone();
        for (name, value) in facts.as_object().unwrap() {
            wrong["events"][CHANGE_ROW]["facts"][name] = value.clone();
            wrong["sites"][0]["facts"][name] = value.clone();
        }
        period_run(&wrong, Some(INVALID));
    }

    let mut unapproved = valid.clone();
    unapproved["definition"]
        .as_object_mut()
        .unwrap()
        .remove("site_policy");
    rebind(&mut unapproved);
    period_run(&unapproved, Some(INVALID));

    let mut unused = period_fixture(deployment());
    unused["definition"]["site_policy"] = valid["definition"]["site_policy"].clone();
    unused["sites"] = json!([]);
    rebind(&mut unused);
    period_run(&unused, Some(INVALID));
}

#[test]
#[trace("FR-110-AC-3", "FR-110-AC-16")]
fn period_refuses_an_assessment_that_is_not_of_the_site_event() {
    let valid = site_fixture();
    let repository = binding("", &valid["events"][0]);
    let access = binding("", &valid["events"][2]);
    let change = binding("", &valid["events"][CHANGE_ROW]);
    let rollout = binding("", &valid["events"][ROLLOUT_ROW]);
    for edits in [
        [("/sites/0/facts/items", json!(["pump-2"]))],
        [("/sites/0/occurred_at", json!(ACCESS_AT))],
        [(
            "/sites/0/policy",
            valid["definition"]["access_policy"].clone(),
        )],
        [(
            "/sites/0/binding/evidence_digest",
            json!(sha(b"another record")),
        )],
        [("/sites/0/decision/evidence/digest", json!("unproved"))],
        [(
            "/sites/0/decision",
            json!({"decision":"violation","rule":" ","evidence":violation()["evidence"]}),
        )],
        [("/sites/0/binding", rollout.clone())],
        [("/sites/0/binding", repository)],
        [("/sites/0/binding", access)],
        [("/changes/0/binding", change)],
        [("/changes/0/deployments/0", rollout.clone())],
        [("/deployments/0/binding", rollout)],
    ] {
        period_run(&edited(&valid, &edits), Some(MISMATCH));
    }
    let mut repeated = valid.clone();
    let site = repeated["sites"][0].clone();
    push(&mut repeated["sites"], site);
    period_run(&repeated, Some(MISMATCH));
}

#[test]
#[trace("FR-110-AC-17")]
fn period_request_without_site_members_keeps_its_report_bytes() {
    let mut deploy = deployment();
    deploy["event"]["deployment"]["creator"]["id"] = json!(101);
    deploy["event"]["deployment"]["creator"]["type"] = json!("Bot");
    deploy["release"]["changes"][0]["approvers"] = json!([]);
    let mut request = period_fixture(deploy);
    select(&mut request, &[0, 1, 2]);
    accepts(&schema_validator(REQUEST_SCHEMA), &request);
    let bytes = canonical(&request);
    let output = period_command(&bytes, &sha(&canonical(&request["definition"])));
    assert!(output.status.success());
    // The report digest was taken from the program without the site members.
    assert_eq!(
        [sha(&bytes), sha(&output.stdout)],
        [
            "sha256:16ceff3296c94de817cdc4aa0cb3fb7a97840c97ae0c2ed7e63ac9cd2829ef5b",
            "sha256:cd922e69d9506acda63766df8138ac2279b6b4b5aa9c5f93ee3d928bd6f84ffd"
        ]
    );
}
