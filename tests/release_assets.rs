// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The programs of a release and their checksum file (FR-106-AC-9).

use std::{fmt::Write as _, fs, path::Path};

use ix_trace_rs::trace;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[path = "../examples/package_release_assets/assets.rs"]
mod assets;

/// Artifact, file in it, release name.
const PROGRAMS: [(&str, &str, &str); 6] = [
    (
        "offline-verifier-ubuntu-24.04",
        "engineering-assurance",
        "engineering-assurance",
    ),
    (
        "offline-verifier-macos-15",
        "engineering-assurance",
        "engineering-assurance-macos-arm64",
    ),
    (
        "offline-verifier-windows-2025",
        "engineering-assurance.exe",
        "engineering-assurance-windows-x86_64.exe",
    ),
    (
        "production-controls-ubuntu-24.04",
        "engineering-assurance-production-controls",
        "engineering-assurance-production-controls",
    ),
    (
        "production-controls-macos-15",
        "engineering-assurance-production-controls",
        "engineering-assurance-production-controls-macos-arm64",
    ),
    (
        "production-controls-windows-2025",
        "engineering-assurance-production-controls.exe",
        "engineering-assurance-production-controls-windows-x86_64.exe",
    ),
];

fn downloaded(root: &Path) {
    for (artifact, file, release) in PROGRAMS {
        fs::create_dir_all(root.join(artifact)).expect("artifact folder");
        fs::write(root.join(artifact).join(file), release).expect("fictional program");
    }
}

#[trace("FR-106-AC-9")]
#[test]
fn the_release_set_holds_both_programs_for_each_system_with_their_checksums() {
    let root = tempfile::tempdir().expect("folder");
    let (input, output) = (root.path().join("in"), root.path().join("out"));
    downloaded(&input);

    assets::package(&input, &output).expect("a complete set");

    let mut expected = String::new();
    for (_, _, release) in PROGRAMS {
        assert_eq!(
            fs::read_to_string(output.join(release)).expect("asset"),
            release
        );
        writeln!(expected, "{:x}  {release}", Sha256::digest(release)).expect("line");
    }
    assert_eq!(
        fs::read_to_string(output.join("SHA256SUMS")).expect("checksums"),
        expected
    );
}

#[trace("FR-106-AC-9")]
#[test]
fn a_set_without_one_program_is_refused_by_its_name() {
    for (artifact, file, _) in PROGRAMS {
        let root = tempfile::tempdir().expect("folder");
        let (input, output) = (root.path().join("in"), root.path().join("out"));
        downloaded(&input);
        fs::remove_file(input.join(artifact).join(file)).expect("remove");

        let message = assets::package(&input, &output).expect_err("incomplete");

        assert!(message.contains(&format!("{artifact}/{file}")), "{message}");
        assert!(!output.join("SHA256SUMS").exists());
    }
}

#[trace("FR-106-AC-9")]
#[test]
fn the_native_release_workflow_builds_and_hands_over_both_programs() {
    let workflow: Value = yaml_serde::from_str(include_str!(
        "../.github/workflows/native-release-check.yml"
    ))
    .expect("workflow YAML");
    let steps = |job: &str| {
        workflow["jobs"][job]["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("job {job}"))
            .clone()
    };
    assert_eq!(
        workflow["jobs"]["offline"]["strategy"]["matrix"]["platform"],
        serde_json::json!(["macos-15", "ubuntu-24.04", "windows-2025"])
    );
    let offline = steps("offline");
    let runs = |job: &[Value], text: &str| {
        job.iter()
            .any(|step| step["run"].as_str().is_some_and(|run| run.contains(text)))
    };
    assert!(runs(
        &offline,
        "cargo build --release --locked -j 4 --manifest-path production-controls-service/Cargo.toml --bin engineering-assurance-production-controls"
    ));
    let uploaded = offline
        .iter()
        .filter_map(|step| {
            Some((
                step["with"]["name"].as_str()?,
                step["with"]["path"].as_str()?,
            ))
        })
        .collect::<Vec<_>>();
    for (artifact, file, _) in PROGRAMS {
        let (prefix, directory) = if artifact.starts_with("offline-verifier-") {
            ("offline-verifier-", "target/release")
        } else {
            (
                "production-controls-",
                "production-controls-service/target/release",
            )
        };
        let name = format!("{prefix}${{{{ matrix.platform }}}}");
        assert!(
            uploaded.iter().any(|(uploaded, paths)| *uploaded == name
                && paths
                    .lines()
                    .any(|path| path == format!("{directory}/{file}"))),
            "{name} does not hand over {directory}/{file}"
        );
    }
    let packaging = steps("release-assets");
    assert_eq!(
        workflow["jobs"]["release-assets"]["needs"].as_str(),
        Some("offline")
    );
    assert!(packaging.iter().any(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/download-artifact@"))
            && step["with"] == serde_json::json!({ "path": "downloaded" })
    }));
    assert!(runs(
        &packaging,
        "--example package_release_assets -- --artifacts downloaded --output release-assets"
    ));
}
