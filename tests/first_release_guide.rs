// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The first-release guide and the README name one set of tool releases
//! (FR-108). This compares texts only; it installs and runs nothing.

use std::{collections::BTreeSet, fs, path::Path};

use ix_trace_rs::trace;

const GUIDE: &str = include_str!("../docs/first-signed-release.md");
const README: &str = include_str!("../README.md");
const TABLE_HEADER: &str = "| Component | Release | Used for |";
const UNCONFIRMED: &str = "to be confirmed by the run";
const STANDING: &str = "Standing of this table: ";

const ENGINEERING_ASSURANCE: &str = "Engineering Assurance";
const MODULE: &str = "Engineering Assurance module";
const QUOIN: &str = "Quoin";
const QUOIN_RELEASE: &str = "Quoin for the release steps";
const QUIRE: &str = "Quire";
const IX_FLOW: &str = "ix-flow";
const COMPONENTS: [&str; 6] = [
    ENGINEERING_ASSURANCE,
    MODULE,
    QUOIN,
    QUOIN_RELEASE,
    QUIRE,
    IX_FLOW,
];

/// A component and the release that one place names for it.
type Releases = BTreeSet<(String, String)>;

fn named(component: &str, release: &str) -> (String, String) {
    (component.to_owned(), release.to_owned())
}

/// The rows of the version table.
fn table(guide: &str) -> Releases {
    guide
        .lines()
        .skip_while(|line| *line != TABLE_HEADER)
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| {
            let mut cells = line.trim_matches('|').split('|').map(str::trim);
            Some(named(cells.next()?, cells.next()?))
        })
        .collect()
}

/// The section of the README that holds the install commands.
fn install_section(readme: &str) -> &str {
    let start = readme.find("\n## Install\n").expect("an Install section");
    let section = &readme[start + 1..];
    section.find("\n## ").map_or(section, |end| &section[..end])
}

/// Each command of the fenced blocks, with continued lines joined.
fn commands(section: &str) -> Vec<String> {
    let mut fenced = false;
    let mut commands: Vec<String> = Vec::new();
    let mut continued = false;
    for line in section.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
            continued = false;
        } else if fenced && !line.trim_start().starts_with('#') {
            let text = line.trim_end_matches('\\').trim();
            match commands.last_mut().filter(|_| continued) {
                Some(command) => {
                    command.push(' ');
                    command.push_str(text);
                }
                None => commands.push(text.to_owned()),
            }
            continued = line.ends_with('\\');
        }
    }
    commands
}

/// The releases that the install commands name. A component without an exact
/// release is listed as `unversioned`.
fn installed(readme: &str) -> Releases {
    const UNVERSIONED: &str = "unversioned";
    let mut releases = Releases::new();
    for command in commands(install_section(readme)) {
        let words: Vec<&str> = command.split_whitespace().collect();
        if command.starts_with("cargo install ") {
            let tag = words
                .iter()
                .position(|word| *word == "--tag")
                .and_then(|at| words.get(at + 1))
                .and_then(|tag| tag.strip_prefix('v'));
            releases.insert(named(ENGINEERING_ASSURANCE, tag.unwrap_or(UNVERSIONED)));
        }
        if command.starts_with("quoin module install ") {
            for word in &words {
                if let Some((_, module)) = word.split_once("//engineering_assurance") {
                    let tag = module.strip_prefix("@v").unwrap_or(UNVERSIONED);
                    releases.insert(named(MODULE, tag));
                }
            }
        }
        if command.starts_with("npm install ") {
            let beside = words.contains(&"--prefix");
            for package in words
                .iter()
                .filter_map(|word| word.strip_prefix("@agent-ix/"))
            {
                let (name, release) = package.split_once('@').unwrap_or((package, UNVERSIONED));
                let component = match (name, beside) {
                    ("quoin", true) => QUOIN_RELEASE,
                    ("quoin", false) => QUOIN,
                    ("quire-cli", _) => QUIRE,
                    ("ix-flow", _) => IX_FLOW,
                    (other, _) => other,
                };
                releases.insert(named(component, release));
            }
        }
    }
    releases
}

/// Every difference between the table and the install commands.
fn differences(guide: &str, readme: &str) -> Vec<String> {
    let (table, installed) = (table(guide), installed(readme));
    let mut differences: Vec<String> = table
        .symmetric_difference(&installed)
        .map(|(component, release)| format!("{component} {release}"))
        .collect();
    for component in COMPONENTS {
        if table.iter().filter(|(name, _)| name == component).count() != 1 {
            differences.push(format!("{component} is not one row of the table"));
        }
    }
    differences
}

#[test]
#[trace("FR-108-AC-9")]
fn the_install_commands_name_the_releases_of_the_version_table() {
    assert_eq!(differences(GUIDE, README), [] as [String; 0]);
    assert_eq!(table(GUIDE).len(), COMPONENTS.len());
}

#[test]
#[trace("FR-108-AC-9")]
fn each_way_the_two_places_can_differ_is_reported() {
    let table = "| Component | Release | Used for |\n| --- | --- | --- |\n\
        | Engineering Assurance | 1.2.3 | x |\n| Engineering Assurance module | 1.2.3 | x |\n\
        | Quoin | 2.0.0 | x |\n| Quoin for the release steps | 1.9.0 | x |\n\
        | Quire | 3.0.0 | x |\n| ix-flow | 4.0.0 | x |\n";
    let readme = "# T\n\n## Install\n\n```bash\nnpm install --global \\\n  @agent-ix/quire-cli@3.0.0 \\\n  \
        @agent-ix/quoin@2.0.0 \\\n  @agent-ix/ix-flow@4.0.0\n```\n\n```bash\n\
        npm install --prefix \"$HOME/q\" @agent-ix/quoin@1.9.0\n```\n\n```bash\n\
        cargo install \\\n  --git fixture \\\n  --tag v1.2.3 \\\n  --locked\n\
        quoin module install \\\n  github:x/y//engineering_assurance@v1.2.3\n```\n\n## Next\n\n\
        ```bash\nnpm install @agent-ix/quoin\n```\n";
    assert_eq!(differences(table, readme), [] as [String; 0]);

    for (from, to, reported) in [
        ("quire-cli@3.0.0", "quire-cli@3.0.1", "Quire 3.0.1"),
        ("quire-cli@3.0.0", "quire-cli", "Quire unversioned"),
        (
            "quoin@1.9.0",
            "quoin@2.0.0",
            "Quoin for the release steps 2.0.0",
        ),
        (
            "--tag v1.2.3",
            "--branch main",
            "Engineering Assurance unversioned",
        ),
        (
            "engineering_assurance@v1.2.3",
            "engineering_assurance",
            "Engineering Assurance module unversioned",
        ),
        ("  @agent-ix/ix-flow@4.0.0", "  other", "ix-flow 4.0.0"),
        (
            "@agent-ix/ix-flow@4.0.0",
            "@agent-ix/ix-flow@4.0.0 @agent-ix/extra@1.0.0",
            "extra 1.0.0",
        ),
    ] {
        assert!(readme.contains(from), "{from}");
        let found = differences(table, &readme.replacen(from, to, 1));
        assert!(
            found.iter().any(|entry| entry == reported),
            "{reported}: {found:?}"
        );
    }
    let moved = table.replace("| Quoin | 2.0.0 |", "| Quoin | 2.1.0 |");
    assert!(differences(&moved, readme).contains(&"Quoin 2.1.0".to_owned()));
    let removed = table.replace("| ix-flow | 4.0.0 | x |\n", "");
    assert!(
        differences(&removed, readme).contains(&"ix-flow is not one row of the table".to_owned())
    );
}

/// Why the standing of the table is not acceptable, if it is not. `record`
/// reads a page beside the guide.
fn standing_fault(guide: &str, record: impl Fn(&str) -> Option<String>) -> Option<String> {
    let Some(standing) = guide.lines().find_map(|line| line.strip_prefix(STANDING)) else {
        return Some("the table states no standing".to_owned());
    };
    let standing = standing.trim_end_matches('.');
    if standing == UNCONFIRMED {
        return None;
    }
    let Some(page) = standing
        .split_once("](")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(page, _)| page)
    else {
        return Some("the standing links no recorded result".to_owned());
    };
    let Some(record) = record(page) else {
        return Some(format!("{page} does not exist"));
    };
    table(guide)
        .into_iter()
        .find(|(component, release)| {
            let row = format!("| {component} | {release} |");
            !record.lines().any(|line| line.starts_with(&row))
        })
        .map(|(component, release)| format!("{page} does not name {component} {release}"))
}

#[test]
#[trace("FR-108-AC-10")]
fn the_version_table_is_unconfirmed_or_links_a_record_of_the_same_releases() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    assert_eq!(
        standing_fault(GUIDE, |page| fs::read_to_string(docs.join(page)).ok()),
        None
    );

    let guide = |standing: &str| {
        format!(
            "{STANDING}{standing}\n\n{TABLE_HEADER}\n| --- | --- | --- |\n| Quoin | 2.0.0 | x |\n"
        )
    };
    let linked = guide("confirmed by [the run](run.md).");
    let page = |text: &'static str| move |_: &str| Some(text.to_owned());
    assert_eq!(standing_fault(&linked, page("| Quoin | 2.0.0 |\n")), None);
    assert!(standing_fault(&linked, page("| Quoin | 1.0.0 |\n")).is_some());
    assert!(standing_fault(&linked, |_| None).is_some());
    assert!(standing_fault(&guide("confirmed."), |_| None).is_some());
    assert!(standing_fault("no standing", |_| None).is_some());
}
