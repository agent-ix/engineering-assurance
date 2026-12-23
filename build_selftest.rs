// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Reads the list of the tests that `selftest` ships (FR-118).
//!
//! The build script embeds the result. The tests of the command and the
//! packaging of the runner files read the same list through this file.

use std::collections::BTreeSet;

/// One line of `selftest-tests.txt`, with the criteria its test traces.
#[derive(Debug, PartialEq, Eq)]
pub struct ListedTest {
    /// Test target, a file under `tests/`.
    pub target: String,
    /// Name of the test, which is its id.
    pub id: String,
    /// Criteria of its `#[trace(...)]` attributes.
    pub criteria: Vec<String>,
    /// External programs the test needs.
    pub programs: Vec<String>,
}

/// Reads the list. `source` returns the text of a test target.
///
/// # Errors
///
/// Names the first entry that is not a traced test that runs, or that occurs
/// twice, and refuses a list without an entry.
pub fn listed_tests(
    list: &str,
    source: impl Fn(&str) -> Result<String, String>,
) -> Result<Vec<ListedTest>, String> {
    let mut names = BTreeSet::new();
    let mut tests = Vec::new();
    for line in list.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace().map(str::to_owned);
        let (Some(target), Some(id)) = (words.next(), words.next()) else {
            return Err(format!(
                "self-test entry {line:?} is not `<target> <test> [program ...]`"
            ));
        };
        let attributes = test_attributes(&source(&target)?, &id)
            .ok_or_else(|| format!("self-test {id} is not a test of {target}"))?;
        if attributes.contains("#[ignore") {
            return Err(format!("self-test {id} is ignored in {target}"));
        }
        let criteria = traced_ids(&attributes);
        if criteria.is_empty() {
            return Err(format!("self-test {id} has no trace in {target}"));
        }
        if let Some(other) = criteria.iter().find(|id| !is_criterion_id(id)) {
            return Err(format!(
                "self-test {id} traces {other}, which is not a criterion"
            ));
        }
        if !names.insert(id.clone()) {
            return Err(format!("self-test {id} is listed twice"));
        }
        tests.push(ListedTest {
            target,
            id,
            criteria,
            programs: words.collect(),
        });
    }
    if tests.is_empty() {
        return Err("the self-test list has no entry".to_owned());
    }
    Ok(tests)
}

/// The attributes of the top-level `#[test]` function `name`, or `None` when
/// the source has no such test.
fn test_attributes(source: &str, name: &str) -> Option<String> {
    let (before, _) = source.split_once(&format!("\nfn {name}("))?;
    // Going up from the function, a line at the left margin that starts
    // neither an attribute nor a comment, nor ends an attribute, is another item.
    let mut lines = before
        .lines()
        .rev()
        .take_while(|line| {
            line.is_empty()
                || ["#[", "//", ")]", " "]
                    .iter()
                    .any(|start| line.starts_with(start))
        })
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>();
    lines.reverse();
    let attributes = lines.join("\n");
    attributes.contains("#[test]").then_some(attributes)
}

fn traced_ids(attributes: &str) -> Vec<String> {
    attributes
        .split("#[trace(")
        .skip(1)
        .filter_map(|rest| rest.split_once(")]"))
        .flat_map(|(ids, _)| ids.split(','))
        .map(|id| id.trim().trim_matches('"').to_owned())
        .filter(|id| !id.is_empty())
        .collect()
}

/// Whether `id` has the form `<FR|NFR|StR>-<n>-<AC|CON|M>-<n>`.
fn is_criterion_id(id: &str) -> bool {
    let number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    matches!(
        id.split('-').collect::<Vec<_>>().as_slice(),
        ["FR" | "NFR" | "StR", requirement, "AC" | "CON" | "M", item]
            if number(requirement) && number(item)
    )
}
