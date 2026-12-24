// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A control-period population that leaves out a released change.

use super::*;

/// The period fixture whose release also lists a second change, authored at
/// `authored`, that no change event or receipt carries.
fn omitted_change(authored: &str) -> Value {
    let mut deploy = deployment();
    let mut second = deploy["release"]["changes"][0].clone();
    second["id"] = json!("change-2");
    second["author"]["at"] = json!(authored);
    deploy["release"]["changes"]
        .as_array_mut()
        .unwrap()
        .push(second);
    period_fixture(deploy)
}

#[test]
#[trace("FR-110-AC-2")]
fn period_names_a_released_change_that_the_population_omits() {
    let mut request = omitted_change(AUTHOR_AT);
    select(&mut request, &[0, 1, 2]);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(report["sample"]["verdict"], "pass");
    assert_eq!(
        report["collection"]["issues"],
        json!([{
            "stream":"changes","reason":"release_change_missing","change":"change-2",
            "window":{"start":START,"end":END},
        }])
    );
    assert_eq!(
        report["population_digest"],
        sha(&canonical(&json!([
            "engineering-assurance.control-period-population/v1",
            report["definition_digest"],
            report["population"],
            report["collection"],
        ])))
    );
}

#[test]
#[trace("FR-110-AC-2")]
fn period_does_not_require_a_released_change_authored_before_it() {
    let report = period_run(&omitted_change("2024-12-31T23:59:59Z"), None);
    assert_eq!(report["completeness"], "complete");
}

/// Bind the request to its edited definition; the review names no event.
fn rebind(request: &mut Value) {
    repin(request);
    request["reviews"][0]["binding"] = Value::Null;
}

#[test]
#[trace("FR-110-AC-2")]
fn period_does_not_take_a_change_of_another_repository_for_a_released_one() {
    let mut request = omitted_change(AUTHOR_AT);
    let other = stream(
        "changes-other",
        json!({"kind":"change","repository":"example-org/other"}),
        "paginated",
    );
    let change = event(
        "change",
        "changes-other",
        "change-2",
        AUTHOR_AT,
        artifact("fictional native change", b"other change"),
        json!({"kind":"change","repository":"example-org/other","author_event":"fictional event"}),
    );
    request["receipts"].as_array_mut().unwrap().push(receipt(
        &other,
        START,
        END,
        std::slice::from_ref(&change),
    ));
    request["definition"]["streams"]
        .as_array_mut()
        .unwrap()
        .push(other);
    request["events"].as_array_mut().unwrap().push(change);
    rebind(&mut request);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(
        report["collection"]["issues"],
        json!([{
            "stream":"changes","reason":"release_change_missing","change":"change-2",
            "window":{"start":START,"end":END},
        }])
    );
}

#[test]
#[trace("FR-110-AC-2")]
fn period_reports_on_the_deployment_stream_without_a_change_stream_for_the_repository() {
    let mut request = period_fixture(deployment());
    request["definition"]["streams"][0]["source"]["repository"] = json!("example-org/other");
    request["events"][0]["facts"]["repository"] = json!("example-org/other");
    request["receipts"][0] = receipt(
        &request["definition"]["streams"][0],
        START,
        END,
        std::slice::from_ref(&request["events"][0]),
    );
    request["changes"] = json!([]);
    rebind(&mut request);
    let report = period_run(&request, None);
    assert_eq!(report["completeness"], "incomplete");
    assert_eq!(
        report["collection"]["issues"],
        json!([{
            "stream":"production","reason":"release_change_missing","change":"change-1",
            "window":{"start":START,"end":END},
        }])
    );
}
