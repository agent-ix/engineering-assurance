// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The version table of the first-release guide, and what differs from it.
//! Each test target uses a part of it.

#![allow(dead_code)]

use std::collections::BTreeSet;

pub const GUIDE: &str = include_str!("../../docs/first-signed-release.md");
pub const TABLE_HEADER: &str = "| Component | Release | Used for |";

pub const ENGINEERING_ASSURANCE: &str = "Engineering Assurance";
pub const MODULE: &str = "Engineering Assurance module";
pub const QUOIN: &str = "Quoin";
pub const QUOIN_RELEASE: &str = "Quoin for the release steps";
pub const QUIRE: &str = "Quire";
pub const IX_FLOW: &str = "ix-flow";
/// Its install command takes no release, so it is not a component to compare.
pub const AGENT_PLUGIN: &str = "Engineering Assurance agent plugin";
pub const COMPONENTS: [&str; 6] = [
    ENGINEERING_ASSURANCE,
    MODULE,
    QUOIN,
    QUOIN_RELEASE,
    QUIRE,
    IX_FLOW,
];

/// A component and the release that one place names for it.
pub type Releases = BTreeSet<(String, String)>;

pub fn named(component: &str, release: &str) -> (String, String) {
    (component.to_owned(), release.to_owned())
}

/// The rows of the version table.
pub fn table(guide: &str) -> Releases {
    rows(guide).collect()
}

/// The rows of the version table in order, repeated rows included.
fn rows(guide: &str) -> impl Iterator<Item = (String, String)> {
    guide
        .lines()
        .skip_while(|line| *line != TABLE_HEADER)
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| {
            let mut cells = line.trim_matches('|').split('|').map(str::trim);
            Some(named(cells.next()?, cells.next()?))
        })
        .filter(|(component, _)| component != AGENT_PLUGIN)
}

/// Why a rehearsal cannot use `record` as the record of its run. Only a run of
/// the installed command compares releases, and the record names each component
/// exactly once.
pub fn record_faults(record: &str, installed_command: bool) -> Vec<String> {
    let mut faults = Vec::new();
    if !installed_command {
        faults.push(
            "EA_TEST_VERSION_RECORD needs EA_TEST_ENGINEERING_ASSURANCE to be set".to_owned(),
        );
    }
    for component in COMPONENTS {
        let count = rows(record).filter(|(name, _)| name == component).count();
        if count != 1 {
            faults.push(format!(
                "the record names {component} {count} times, not once"
            ));
        }
    }
    faults
}

/// Whether `release` is three numbers with dots, and so names one release.
pub fn is_exact(release: &str) -> bool {
    let parts: Vec<_> = release.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Each listed release that is not what the installed tool says of itself.
/// `installed` has the version output of each program and the Git tag from
/// which the module was installed.
pub fn not_installed(table: &Releases, installed: &[(&str, &str)]) -> Vec<String> {
    table
        .iter()
        .filter(|(component, release)| {
            !installed.iter().any(|(name, output)| {
                name == component
                    && output
                        .split_whitespace()
                        .any(|word| word.strip_prefix('v').unwrap_or(word) == release)
            })
        })
        .map(|(component, release)| {
            let given = installed.iter().find(|(name, _)| name == component);
            let given = given.map_or("nothing", |(_, output)| *output);
            format!("{component} is listed as {release} and gives {given:?}")
        })
        .collect()
}
