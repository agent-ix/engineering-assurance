// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The first-release guide and the README name one set of tool releases
//! (FR-108). This compares texts only; it installs and runs nothing.

#[path = "support/version_table.rs"]
mod version_table;

use std::{fs, path::Path};

use ix_trace_rs::trace;
use version_table::{
    COMPONENTS, ENGINEERING_ASSURANCE, GUIDE, IX_FLOW, MODULE, QUIRE, QUOIN, QUOIN_RELEASE,
    Releases, TABLE_HEADER, is_exact, named, not_installed, record_faults, table,
};

const README: &str = include_str!("../README.md");
const RELEASE_PAGE: &str = include_str!("../docs/how-to-release.md");
const UNCONFIRMED: &str = "to be confirmed by the run";
const STANDING: &str = "Standing of this table: ";
/// What the guide says of a table that no run has confirmed.
const NOT_RUN: &str = "No run has gone through this guide";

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

/// The releases that the page on how to release names for the same tools: its
/// install command, and its row for the commands of the current Quoin.
fn release_page_releases(page: &str) -> Releases {
    const ROW: &str = "| `module` and `evidence` commands | ";
    let install = commands(page)
        .iter()
        .filter(|command| command.starts_with("npm install "))
        .flat_map(|command| command.split_whitespace())
        .filter_map(|word| word.strip_prefix("@agent-ix/quoin"))
        .map(|release| {
            named(
                QUOIN_RELEASE,
                release.strip_prefix('@').unwrap_or("unversioned"),
            )
        })
        .collect::<Vec<_>>();
    let row = page
        .lines()
        .filter_map(|line| line.strip_prefix(ROW))
        .map(|cell| named(QUOIN, cell.trim_end_matches([' ', '|'])));
    install.into_iter().chain(row).collect()
}

/// Every difference between the version table and the page on how to release.
fn release_page_differences(guide: &str, page: &str) -> Vec<String> {
    let listed: Releases = table(guide)
        .into_iter()
        .filter(|(component, _)| [QUOIN, QUOIN_RELEASE].contains(&component.as_str()))
        .collect();
    listed
        .symmetric_difference(&release_page_releases(page))
        .map(|(component, release)| format!("{component} {release}"))
        .collect()
}

/// Every difference between the table and the install commands.
fn differences(guide: &str, readme: &str) -> Vec<String> {
    let (table, installed) = (table(guide), installed(readme));
    let mut differences: Vec<String> = table
        .symmetric_difference(&installed)
        .map(|(component, release)| format!("{component} {release}"))
        .collect();
    for (component, release) in table.iter().filter(|(_, release)| !is_exact(release)) {
        differences.push(format!("{component} {release} names no single release"));
    }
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
    // Both places can agree on a release that is not one.
    for floating in ["latest", "^2.0.0", "2.0"] {
        let table = table.replace("| Quoin | 2.0.0 |", &format!("| Quoin | {floating} |"));
        let readme = readme.replace("quoin@2.0.0", &format!("quoin@{floating}"));
        assert_eq!(
            differences(&table, &readme),
            [format!("Quoin {floating} names no single release")]
        );
    }
    let moved = table.replace("| Quoin | 2.0.0 |", "| Quoin | 2.1.0 |");
    assert!(differences(&moved, readme).contains(&"Quoin 2.1.0".to_owned()));
    let removed = table.replace("| ix-flow | 4.0.0 | x |\n", "");
    assert!(
        differences(&removed, readme).contains(&"ix-flow is not one row of the table".to_owned())
    );
}

#[test]
#[trace("FR-108-AC-9")]
fn the_page_on_how_to_release_names_the_same_quoin_releases() {
    assert_eq!(
        release_page_differences(GUIDE, RELEASE_PAGE),
        [] as [String; 0]
    );
    let row = "| `module` and `evidence` commands | 0.46.0 or 0.51.0 |";
    let install = "```sh\nnpm install --prefix x @agent-ix/quoin@0.46.0\n```\n";
    assert_eq!(
        release_page_releases(&format!("{install}{row}\n")),
        Releases::from([
            named(QUOIN, "0.46.0 or 0.51.0"),
            named(QUOIN_RELEASE, "0.46.0")
        ])
    );
    let guide = format!(
        "{TABLE_HEADER}\n| --- | --- | --- |\n| Quoin | 0.53.0 | x |\n\
         | Quoin for the release steps | 0.46.0 | x |\n"
    );
    assert_eq!(
        release_page_differences(&guide, &format!("{install}{row}\n")),
        ["Quoin 0.46.0 or 0.51.0", "Quoin 0.53.0"]
    );
    assert_ne!(release_page_differences(&guide, row), [] as [String; 0]);
}

#[test]
#[trace("FR-108-AC-12")]
fn an_installed_tool_that_is_not_the_listed_release_is_reported() {
    let table: Releases = [
        named(QUOIN, "0.53.0"),
        named(MODULE, "0.20.0"),
        named(QUIRE, "0.58.0"),
    ]
    .into();
    let given = |quoin, module, quire| {
        not_installed(&table, &[(QUOIN, quoin), (MODULE, module), (QUIRE, quire)])
    };
    assert_eq!(
        given("0.53.0", "v0.20.0", "quire 0.58.0"),
        [] as [String; 0]
    );
    assert_eq!(given("0.53.01", "main", "").len(), 3);
    assert_eq!(given("0.53.0", "v0.20.0", "quire 0.57.0").len(), 1);
    assert_eq!(not_installed(&table, &[(QUOIN, "0.53.0")]).len(), 2);
}

#[test]
#[trace("FR-108-AC-14")]
fn a_version_record_that_cannot_be_compared_is_reported() {
    let record = |components: &[&str]| {
        let rows: Vec<_> = components
            .iter()
            .map(|component| format!("| {component} | 1.0.0 | run |"))
            .collect();
        format!("{TABLE_HEADER}\n| --- | --- | --- |\n{}\n", rows.join("\n"))
    };
    let whole = record(&COMPONENTS);
    assert_eq!(record_faults(&whole, true), [] as [String; 0]);
    assert_eq!(record_faults(&whole, false).len(), 1);
    assert_eq!(record_faults(&record(&[QUOIN]), true).len(), 5);
    let twice = format!("{whole}| {QUOIN} | 1.0.0 | run |\n");
    assert_eq!(record_faults(&twice, true).len(), 1);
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
    if guide.contains(NOT_RUN) {
        return Some(format!("the guide still says: {NOT_RUN}"));
    }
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
    let stale = format!("{linked}\n{NOT_RUN} with\nthis set yet.\n");
    assert!(standing_fault(&stale, page("| Quoin | 2.0.0 |\n")).is_some());
    assert!(GUIDE.contains(NOT_RUN) || !GUIDE.contains(&format!("{STANDING}{UNCONFIRMED}")));
    assert!(standing_fault(&linked, |_| None).is_some());
    assert!(standing_fault(&guide("confirmed."), |_| None).is_some());
    assert!(standing_fault("no standing", |_| None).is_some());
}

/// The commands of `readme` that install from a repository and name no
/// package. The repository has more than one package with a binary.
fn without_package(readme: &str) -> Vec<String> {
    commands(install_section(readme))
        .into_iter()
        .filter(|command| command.starts_with("cargo install ") && command.contains("--git"))
        .filter(|command| {
            !command.ends_with(" engineering-assurance")
                || command.ends_with("--bin engineering-assurance")
        })
        .collect()
}

#[test]
#[trace("FR-108-AC-13")]
fn the_install_command_names_the_package() {
    assert_eq!(without_package(README), [] as [String; 0]);
    let unnamed = README.replace(
        "  --bin engineering-assurance \\\n  engineering-assurance\n",
        "  --bin engineering-assurance\n",
    );
    assert_eq!(without_package(&unnamed).len(), 1);
}
