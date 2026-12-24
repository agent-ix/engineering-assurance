// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Embeds the source commit used to build Engineering Assurance, the target it
//! is built for, and the list and documents of its self-test (FR-118).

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
    embed_statements(root, &tests, &mut generated)?;
    for (name, folder) in [
        ("VALIDATION_INPUTS", "spec/validation"),
        ("ANOMALIES", "spec/anomalies"),
    ] {
        writeln!(
            generated,
            "static {name}: Option<&[(&str, &str)]> = {};",
            embedded_documents(&root.join(folder))?
        )?;
    }
    fs::write(
        Path::new(&env::var("OUT_DIR")?).join("selftest_embedded.rs"),
        generated,
    )?;
    Ok(())
}

/// The statement of each traced criterion, which the tool evidence kit prints
/// (FR-122).
#[cfg(feature = "full")]
fn embed_statements(
    root: &Path,
    tests: &[build_selftest::ListedTest],
    generated: &mut String,
) -> Result<(), Box<dyn Error>> {
    let traced = tests
        .iter()
        .flat_map(|test| test.criteria.iter().cloned())
        .collect();
    let statements = ix_cli_kit::evidence_kit::criterion_statements(&root.join("spec"), &traced)?;
    generated.push_str("static CRITERION_STATEMENTS: &[(&str, &str)] = &[\n");
    for (id, statement) in &statements {
        writeln!(generated, "({id:?}, {statement:?}),")?;
    }
    generated.push_str("];\n");
    Ok(())
}

/// Without `full` there is no program to carry them.
#[cfg(not(feature = "full"))]
#[allow(clippy::unnecessary_wraps, reason = "the signature is that of `full`")]
fn embed_statements(
    _: &Path,
    _: &[build_selftest::ListedTest],
    _: &mut String,
) -> Result<(), Box<dyn Error>> {
    Ok(())
}

/// The Markdown files directly in `folder` as a Rust expression, `None` when
/// the folder does not exist.
fn embedded_documents(folder: &Path) -> Result<String, Box<dyn Error>> {
    println!("cargo:rerun-if-changed={}", folder.display());
    if !folder.is_dir() {
        return Ok("None".to_owned());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("embedded document name {} is not UTF-8", name.display()))?;
        if entry.file_type()?.is_file()
            && Path::new(&name)
                .extension()
                .is_some_and(|extension| extension == "md")
        {
            names.push(name);
        }
    }
    names.sort();
    let mut expression = String::from("Some(&[\n");
    for name in names {
        let path = folder.join(&name);
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(
            expression,
            "({name:?}, include_str!({:?})),",
            path.display().to_string()
        )?;
    }
    expression.push_str("])");
    Ok(expression)
}
