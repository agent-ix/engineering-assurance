// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The decisions of the container rehearsal (FR-118-AC-23).

use std::collections::BTreeSet;

use ix_trace_rs::implements;
use serde_json::Value;

/// The tests a record does not report as passed. A record of another version,
/// or without exactly one result for each shipped test, is refused.
#[implements("FR-118-AC-23")]
pub fn failed_tests(
    record: &Value,
    stated: &str,
    expected: &[&str],
) -> Result<Vec<String>, String> {
    if record["toolVersion"].as_str().map(str::trim) != Some(stated) {
        return Err(format!(
            "the record names version {}",
            record["toolVersion"]
        ));
    }
    let results = record["results"]
        .as_array()
        .ok_or("the record has no results")?;
    let named = results
        .iter()
        .filter_map(|result| result["id"].as_str())
        .collect::<BTreeSet<_>>();
    if results.len() != expected.len() || named != expected.iter().copied().collect() {
        return Err("the record does not hold one result for each shipped test".to_owned());
    }
    Ok(results
        .iter()
        .filter(|result| result["status"] != "pass")
        .filter_map(|result| result["id"].as_str().map(str::to_owned))
        .collect())
}

/// Overwrites every `needle` in `bytes` with a `replacement` of the same
/// length. Returns the number of places; none is refused, so a fault is never
/// assumed.
#[implements("FR-118-AC-23")]
pub fn seed(bytes: &mut [u8], needle: &str, replacement: &str) -> Result<usize, String> {
    if needle.len() != replacement.len() || needle.is_empty() || needle == replacement {
        return Err("a fault replaces text with other text of the same length".to_owned());
    }
    let mut places = 0;
    let mut at = 0;
    while let Some(window) = bytes.get_mut(at..at + needle.len()) {
        if window == needle.as_bytes() {
            window.copy_from_slice(replacement.as_bytes());
            places += 1;
            at += needle.len();
        } else {
            at += 1;
        }
    }
    if places == 0 {
        return Err(format!("the program does not hold {needle:?}"));
    }
    Ok(places)
}

/// Requires that `test` ran, failed and reported the `seeded` text. A timeout or
/// a runner that did not start shows nothing about the fault.
#[implements("FR-118-AC-23")]
pub fn require_noticed(record: &Value, test: &str, seeded: &str) -> Result<(), String> {
    let result = record["results"]
        .as_array()
        .and_then(|results| results.iter().find(|result| result["id"] == test))
        .ok_or_else(|| format!("the record has no result for {test}"))?;
    if result["status"] != "fail" {
        return Err(format!(
            "{test} did not fail on the seeded fault: its status is {}",
            result["status"]
        ));
    }
    let stated = ["detail", "stderr"].iter().any(|field| {
        result[*field]
            .as_str()
            .is_some_and(|text| text.contains(seeded))
    });
    if !stated {
        return Err(format!("{test} failed without stating {seeded:?}"));
    }
    Ok(())
}
