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
