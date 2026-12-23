// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What an executable needs from the system it runs on (FR-118).

use std::collections::BTreeSet;

/// The shared libraries and symbol versions that an executable needs.
#[derive(Debug, Default)]
pub struct Needs {
    libraries: BTreeSet<String>,
    versions: BTreeSet<String>,
}

impl Needs {
    /// Reads the output of `readelf --version-info`.
    pub fn read(text: &str) -> Self {
        let mut needs = Self::default();
        for line in text
            .lines()
            .skip_while(|line| !line.starts_with("Version needs section"))
        {
            let after = |label: &str| {
                line.split_once(label)
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .map(str::to_owned)
            };
            // The loader itself is part of every dynamically linked program.
            if let Some(library) = after("File: ").filter(|name| !name.starts_with("ld-linux")) {
                needs.libraries.insert(library);
            }
            if let Some(version) = after("Name: ") {
                needs.versions.insert(version);
            }
        }
        needs
    }

    /// What this runner needs and `program` does not, one line for each.
    pub fn beyond(&self, program: &Self) -> Vec<String> {
        let libraries = self
            .libraries
            .difference(&program.libraries)
            .map(|library| format!("the runner needs {library}; the program does not"));
        let versions = self.versions.iter().filter_map(|version| {
            let newest = program
                .versions
                .iter()
                .filter_map(|other| Some((numbered(other)?, other)))
                .filter(|((family, _), _)| {
                    numbered(version).is_some_and(|(own, _)| own == *family)
                })
                .max();
            match (numbered(version), newest) {
                (Some(own), Some((most, _))) if own <= most => None,
                (Some(_), Some((_, most))) => Some(format!(
                    "the runner needs {version}; the program needs at most {most}"
                )),
                _ if program.versions.contains(version) => None,
                _ => Some(format!("the runner needs {version}; the program does not")),
            }
        });
        libraries.chain(versions).collect()
    }
}

/// `GLIBC_2.39` as the name `GLIBC` and the numbers 2 and 39, or `None` for a
/// version without numbers.
fn numbered(version: &str) -> Option<(&str, Vec<u32>)> {
    let (family, numbers) = version.rsplit_once('_')?;
    let numbers = numbers
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    Some((family, numbers))
}
