// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Direct command coverage for the Rust integration-evidence host.

use std::{fs, process::Command};

use ix_trace_rs::trace;
use tempfile::TempDir;

fn fixture_root() -> TempDir {
    TempDir::new().expect("fixture root must be available")
}

const COMPLETE: &str = r#"{"totals":{"backed":92,"total":92},"unbacked_rows":[],"status_lies":[],"untracked_symbols":[],"diagnostics":[]}"#;
/// What a Quire that knows each fault says about the repository it is tried on.
const TOLD: &str = r#"{"totals":{"backed":0,"total":3},"unread_documents":[{"path":"spec/empty.md","reason":"criteria-not-read"}],"diagnostics":[{"reason":"repeated-document-id","path":"spec/one.md"},{"reason":"repeated-row-id","path":"spec/other.md"}]}"#;

/// A program that answers `repository`, and `probe` when it is given a module.
fn quire_fixture(root: &TempDir, repository: &str, probe: &str) -> std::path::PathBuf {
    let quire = root.path().join("quire-fixture.sh");
    let text = format!(
        "#!/bin/sh\ncase \"$*\" in\n*--module*) printf '%s\\n' '{probe}' ;;\n*) printf '%s\\n' '{repository}' ;;\nesac\n"
    );
    fs::write(&quire, text).expect("quire fixture must be writable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&quire, fs::Permissions::from_mode(0o755))
            .expect("quire fixture must be executable");
    }
    quire
}

fn evidence(root: &TempDir, quire: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["integration-evidence", "--root"])
        .arg(root.path())
        .arg("--quire")
        .arg(quire)
        .output()
        .expect("integration-evidence command must terminate")
}

/// Tracked by PLAT-3567: a Quire that cannot name a fault said nothing about
/// it, and that read as complete.
#[test]
#[trace("FR-017-AC-17")]
fn a_quire_that_cannot_name_a_fault_proves_nothing() {
    let root = fixture_root();
    for (member, faults) in [
        ("nothing", 3),
        ("\"unread_documents\"", 1),
        ("repeated-document-id", 1),
        ("repeated-row-id", 1),
    ] {
        let probe = match member {
            "nothing" => COMPLETE.to_owned(),
            member => TOLD.replace(member, &member.replace('e', "x")),
        };
        let output = evidence(&root, &quire_fixture(&root, COMPLETE, &probe));
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{member}: {error}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("passed"));
        let code = "integration_evidence_quire_cannot_tell";
        assert!(error.contains(code), "{error}");
        let named = [
            "a requirement without a criterion",
            "one number for two requirements",
            "one criterion number in two requirements",
        ]
        .into_iter()
        .filter(|fault| error.contains(fault))
        .count();
        assert_eq!(named, faults, "{member}: {error}");
    }
}

/// Tracked by PLAT-3582.
#[test]
#[trace("FR-017-AC-18")]
fn an_unread_file_that_names_no_requirement_is_said_and_passes() {
    let root = fixture_root();
    let answer = COMPLETE.replace(
        "\"diagnostics\"",
        r#""minted_targets":[{"id":"FR-002-AC-1"}],"unread_sources":[{"path":"a.sh","reason":"unreadable"}],"diagnostics""#,
    );
    let quire = quire_fixture(&root, &answer, TOLD);
    for (text, passes) in [("ask 1 2", true), ("# FR-002-AC-1", false)] {
        fs::write(root.path().join("a.sh"), text).expect("a file");
        let output = evidence(&root, &quire);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), passes, "{text}: {error}");
        assert!(error.contains("a.sh unreadable"), "{text}: {error}");
    }
}

#[test]
#[trace("FR-017-AC-3")]
fn tc_111_cli_accepts_typed_complete_traceability_only_evidence() {
    let root = fixture_root();
    let output = evidence(&root, &quire_fixture(&root, COMPLETE, TOLD));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("stdout must be UTF-8"),
        "integration evidence passed: traceability complete\n"
    );
}
