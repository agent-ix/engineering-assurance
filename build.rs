// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Embeds the source commit used to build Engineering Assurance, the target it
//! is built for, and the list of its self-test (FR-118).

mod build_selftest;

use std::{env, error::Error, fmt::Write as _, fs, path::Path, process::Command};

fn main() -> Result<(), Box<dyn Error>> {
    embed_source_revision();
    println!("cargo:rustc-env=EA_TARGET={}", env::var("TARGET")?);
    // Only the program has the self-test, and only `full` builds the program.
    if env::var_os("CARGO_FEATURE_FULL").is_some() {
        embed_selftest()?;
    }
    Ok(())
}

fn embed_source_revision() {
    if let Some(tracked_files) = git_output(&["ls-files"]) {
        for path in tracked_files.lines().filter(|path| !path.is_empty()) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    if let Some(head) = git_output(&["rev-parse", "--git-path", "HEAD"]) {
        println!("cargo:rerun-if-changed={head}");
    }
    if let Some(reference) = git_output(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git_output(&["rev-parse", "--git-path", &reference])
    {
        println!("cargo:rerun-if-changed={path}");
    }
    let clean = git_output(&["status", "--porcelain", "--untracked-files=normal"])
        .is_some_and(|status| status.is_empty());
    let revision = clean
        .then(|| git_output(&["rev-parse", "HEAD"]))
        .flatten()
        .filter(|revision| {
            matches!(revision.len(), 40 | 64)
                && revision
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
        .unwrap_or_default();
    println!("cargo:rustc-env=EA_SOURCE_REVISION={revision}");
}

fn git_output(arguments: &[&str]) -> Option<String> {
    Command::new("git")
        .args(arguments)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|output| output.trim().to_owned())
}

/// Writes the constants that `src/selftest_host.rs` includes.
fn embed_selftest() -> Result<(), Box<dyn Error>> {
    let root = env::var("CARGO_MANIFEST_DIR")?;
    let root = Path::new(&root);
    let list = root.join("selftest-tests.txt");
    println!("cargo:rerun-if-changed={}", list.display());
    let tests = build_selftest::listed_tests(&fs::read_to_string(&list)?, |target| {
        let path = root.join("tests").join(format!("{target}.rs"));
        println!("cargo:rerun-if-changed={}", path.display());
        fs::read_to_string(&path)
            .map_err(|error| format!("self-test target {target} cannot be read: {error}"))
    })?;

    let mut generated = String::from("static SHIPPED_TESTS: &[ShippedTest] = &[\n");
    for test in &tests {
        writeln!(
            generated,
            "ShippedTest {{ target: {:?}, id: {:?}, criteria: &{:?}, programs: &{:?} }},",
            test.target, test.id, test.criteria, test.programs
        )?;
    }
    generated.push_str("];\n");
    fs::write(
        Path::new(&env::var("OUT_DIR")?).join("selftest_embedded.rs"),
        generated,
    )?;
    Ok(())
}
