// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! FR-014: every capability feature compiles alone with default features off.
//!
//! Needs `make` and `jq` on `PATH` (the Makefile derives the list with
//! the latter). Covers `--lib` only, as `make rust-features` does.

use std::{
    collections::BTreeSet,
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use ix_trace_rs::trace;
use serde_json::Value;

/// Generous ceiling for the nested cold-cache `cargo check` runs.
const MAKE_TIMEOUT: Duration = Duration::from_mins(30);

/// The package's `[features]` table per `cargo metadata`.
fn feature_table(root: &Path) -> Value {
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1", "--locked"])
        .current_dir(root)
        .output()
        .expect("cargo metadata must launch");
    assert!(out.status.success(), "cargo metadata failed");
    let meta: Value = serde_json::from_slice(&out.stdout).expect("metadata JSON");
    meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|p| p["name"] == "engineering-assurance")
        .expect("engineering-assurance package")["features"]
        .clone()
}

/// The capability features per `cargo metadata`: the crate's features minus
/// `default` and the `full` umbrella. Implicit optional-dependency features
/// appear here too, and the manifest syntax (quoting, comments, tabs) is
/// cargo's problem, not a hand parser's.
fn metadata_features(root: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let table = feature_table(root);
    let features = table.as_object().expect("features table");
    let capability: BTreeSet<String> = features
        .keys()
        .filter(|k| !matches!(k.as_str(), "default" | "full"))
        .cloned()
        .collect();
    // Plain feature names `full` turns on (not `dep:x` or `pkg/feat`).
    let full_members: BTreeSet<String> = features["full"]
        .as_array()
        .expect("full members")
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|m| !m.contains(':') && !m.contains('/'))
        .map(str::to_owned)
        .collect();
    (capability, full_members)
}

/// Runs `make <args>` in `root`, killing it at `MAKE_TIMEOUT`; returns
/// success and the child's stderr.
fn run_make(root: &Path, args: &[&str]) -> (bool, String) {
    let stderr_file = tempfile::tempfile().expect("stderr capture");
    let mut child = Command::new("make")
        .args(args)
        .current_dir(root)
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr_file.try_clone().expect("clone stderr")))
        .spawn()
        .expect("make must launch");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait on make") {
            break Some(status);
        }
        if start.elapsed() > MAKE_TIMEOUT {
            child.kill().expect("kill timed-out make");
            child.wait().expect("reap make");
            break None;
        }
        sleep(Duration::from_millis(200));
    };
    // The clone handed to the child shares this offset; rewind before reading.
    let mut stderr_file = stderr_file;
    let mut text = String::new();
    stderr_file.seek(SeekFrom::Start(0)).expect("rewind stderr");
    stderr_file.read_to_string(&mut text).ok();
    (status.is_some_and(|s| s.success()), text)
}

/// The Makefile's feature list equals the metadata-derived capability set, that
/// set covers everything `full` enables, and `make rust-features` compiles the
/// library with no default features and with each capability feature alone; it
/// fails if any of them stops compiling alone.
///
/// The nested make shares this build's target dir, so a stale artifact is
/// only a hazard for the binaries `CARGO_MANIFEST_DIR` runs, not for `check`.
#[test]
#[trace("FR-014-AC-7")]
fn tc_190_each_capability_feature_compiles_alone() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (declared, full_members) = metadata_features(root);
    assert!(
        full_members.is_subset(&declared),
        "`full` enables features the matrix does not check: {:?}",
        full_members.difference(&declared).collect::<Vec<_>>()
    );

    let listed = Command::new("make")
        .args(["--no-print-directory", "-s", "rust-feature-list"])
        .current_dir(root)
        .output()
        .expect("make rust-feature-list must launch");
    assert!(listed.status.success(), "rust-feature-list failed");
    let listed: BTreeSet<String> = String::from_utf8(listed.stdout)
        .expect("utf-8 feature list")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        listed, declared,
        "Makefile feature list drifted from Cargo.toml"
    );

    let (ok, stderr) = run_make(root, &["rust-features"]);
    assert!(
        ok,
        "a capability feature no longer compiles alone (or make timed out):\n{stderr}"
    );
}

/// An empty or failed derivation is an error rather than a vacuous pass, and
/// `make -n` prints one check per feature without running any.
#[test]
#[trace("FR-014-AC-7")]
fn tc_190_an_empty_derivation_fails_and_dry_run_lists_every_feature() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (ok, stderr) = run_make(root, &["rust-features", "EA_FEATURES="]);
    assert!(!ok, "an empty feature list must fail rust-features");
    assert!(
        stderr.contains("could not derive the feature list"),
        "missing diagnostic: {stderr}"
    );

    let dry = Command::new("make")
        .args(["-n", "rust-features"])
        .current_dir(root)
        .output()
        .expect("make -n must launch");
    assert!(dry.status.success(), "make -n rust-features failed");
    let dry = String::from_utf8(dry.stdout).expect("utf-8 dry run");
    let (declared, _) = metadata_features(root);
    for feature in &declared {
        assert!(dry.contains(feature.as_str()), "dry run omits {feature}");
    }
}

/// The features that build the binary and may resolve its crates. Each one but
/// `full` itself must enable `full` (FR-014-AC-8).
const BINARY_BUILDS: [&str; 2] = ["full", "guided-approval"];
/// Crates only a `BINARY_BUILDS` feature may resolve.
const BINARY_ONLY_CRATES: [&str; 4] = ["cap-std", "clap", "tar", "zip"];
const SIGSTORE_RUNTIME_CRATES: [&str; 2] = ["flate2", "tempfile"];

/// Features whose code needs `serde_json/arbitrary_precision`, measured by
/// running `evidence_parity` and `semantics_parity` with and without it:
/// large integers change classification and `1e309` stops being refused.
/// `evaluation` and `evaluation-reports` reach it through `evidence`. The
/// `exact-numbers` feature is the switch itself; `full` includes it, and
/// `guided-approval` includes `full`.
const EXACT_NUMBERS: [&str; 7] = [
    "evaluation",
    "evaluation-reports",
    "evidence",
    "exact-numbers",
    "full",
    "guided-approval",
    "semantics",
];

/// The resolved crates and the `serde_json` feature set of one feature alone
/// (default features off): `(crate names, serde_json arbitrary_precision on)`.
fn resolved(root: &Path, feature: &str) -> (BTreeSet<String>, bool) {
    let tree = |edges: &[&str]| {
        let out = Command::new(env!("CARGO"))
            .args(["tree", "--no-default-features", "--features", feature])
            .args(edges)
            .args(["--prefix", "none", "--locked"])
            .current_dir(root)
            .output()
            .expect("cargo tree must launch");
        assert!(out.status.success(), "cargo tree failed for {feature}");
        String::from_utf8(out.stdout).expect("utf-8 tree")
    };
    let crates: BTreeSet<String> = tree(&["-e", "normal"])
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect();
    // The inverted feature tree lists who turned `arbitrary_precision` on;
    // the forward tree does not show it. `-i serde_json` errors when the
    // graph has no serde_json, and then it is trivially off.
    let exact = crates.contains("serde_json")
        && tree(&["-e", "features", "-i", "serde_json"])
            .lines()
            .any(|line| line.trim() == "serde_json feature \"arbitrary_precision\"");
    (crates, exact)
}

#[test]
#[trace("FR-014-AC-8")]
fn shared_signature_observation_graph_excludes_product_runtime() {
    let (crates, exact) = resolved(Path::new(env!("CARGO_MANIFEST_DIR")), "signature-verify");
    assert!(
        crates.contains("ix-signet"),
        "shared observer missing: {crates:?}"
    );
    for product_dependency in ["clap", "tempfile", "ratatui", "crossterm", "ix-cli-kit"] {
        assert!(
            !crates.contains(product_dependency),
            "pure signature observations resolve {product_dependency}: {crates:?}"
        );
    }
    assert!(
        !exact,
        "signature observations must not enable exact-numbers"
    );
}

/// For every feature (not just `source-audit`): its normal-dependency graph
/// resolves none of the binary-only or host-runtime crates (only `BINARY_BUILDS`
/// may, and each of those is `full` or enables it); and
/// `serde_json/arbitrary_precision` is on exactly for the features that imply
/// `exact-numbers`, so a stray `dep:zip` or a dropped `exact-numbers` fails
/// here rather than in a consumer's build.
#[test]
#[trace("FR-014-AC-8")]
fn tc_196_every_feature_graph_is_minimal_and_exact_numbers_is_exact() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (declared, _) = metadata_features(root);
    let mut all: BTreeSet<String> = declared;
    all.insert("full".to_owned());
    let table = feature_table(root);
    for host in BINARY_BUILDS.iter().filter(|host| **host != "full") {
        assert!(
            table[*host]
                .as_array()
                .is_some_and(|members| members.iter().any(|member| member == "full")),
            "{host} no longer enables `full`, so it must meet the library graph rule: {:?}",
            table[*host]
        );
    }
    for feature in &all {
        let (crates, exact) = resolved(root, feature);
        if !BINARY_BUILDS.contains(&feature.as_str()) {
            for banned in BINARY_ONLY_CRATES {
                assert!(
                    !crates.contains(banned),
                    "feature {feature} must not resolve {banned}: {crates:?}"
                );
            }
            for dependency in SIGSTORE_RUNTIME_CRATES {
                assert!(
                    !crates.contains(dependency),
                    "feature {feature} must not resolve {dependency}: {crates:?}"
                );
            }
        }
        let want_exact = EXACT_NUMBERS.contains(&feature.as_str());
        assert_eq!(
            exact, want_exact,
            "feature {feature}: serde_json/arbitrary_precision on = {exact}, expected {want_exact}"
        );
    }
    let (audit, _) = resolved(root, "source-audit");
    assert!(
        audit.contains("syn"),
        "source-audit graph lost syn: {audit:?}"
    );
    let (manifest, _) = resolved(root, "manifest");
    assert!(
        manifest.contains("yaml_serde") && manifest.contains("jsonschema"),
        "manifest graph lost a dependency: {manifest:?}"
    );
}
