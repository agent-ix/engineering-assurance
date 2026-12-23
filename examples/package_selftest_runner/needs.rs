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
    /// Reads the output of `readelf --dynamic --version-info`. The libraries are
    /// the `NEEDED` entries: the version section leaves out a library that
    /// gives no symbol versions.
    pub fn read(text: &str) -> Self {
        let mut needs = Self::default();
        let mut in_version_needs = false;
        for line in text.lines() {
            in_version_needs |= line.starts_with("Version needs section");
            let library = line
                .split_once("(NEEDED)")
                .and_then(|(_, rest)| rest.split_once('['))
                .and_then(|(_, rest)| rest.split_once(']'))
                .map(|(name, _)| name);
            // The loader itself is part of every dynamically linked program.
            if let Some(library) = library.filter(|name| !name.starts_with("ld-linux")) {
                needs.libraries.insert(library.to_owned());
            }
            if in_version_needs
                && let Some(version) = line
                    .split_once("Name: ")
                    .and_then(|(_, rest)| rest.split_whitespace().next())
            {
                needs.versions.insert(version.to_owned());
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
                .filter(|((family, _), _)| numbered(version).is_some_and(|(own, _)| own == *family))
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
