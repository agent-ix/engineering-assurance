// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The `ix assurance` module: its manifest and its packaging.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

use ix_module::manifest::{DispatchMode, ModuleManifest};
use ix_trace_rs::trace;

const MANIFEST: &str = include_str!("../module/ix-module.toml");

#[trace("FR-123-AC-1")]
#[test]
fn the_manifest_claims_assurance_and_passes_everything_through() {
    let manifest = ModuleManifest::parse(MANIFEST).expect("module manifest");
    assert_eq!(manifest.id.to_string(), "agent-ix/assurance");
    let [command] = manifest.commands.as_slice() else {
        panic!("one command");
    };
    let [route] = command.routes.as_slice() else {
        panic!("one route");
    };
    assert_eq!(command.root, "assurance");
    assert_eq!(route.path, [] as [String; 0]);
    assert_eq!(route.executable.entrypoint, "bin/engineering-assurance");
    assert_eq!(route.executable.mode, DispatchMode::Passthrough);
    let platforms: Vec<_> = manifest
        .compatibility
        .platforms
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        platforms,
        ["linux/x86_64", "linux/aarch64", "macos/x86_64", "macos/aarch64"]
    );
}

/// `make module-package` with `arguments`, printed and not run.
fn module_package(arguments: &[&str]) -> std::process::Output {
    Command::new("make")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
        .env_remove("MAKEFLAGS")
        .args(["--no-print-directory", "module-package"])
        .args(["CARGO=cargo", "MODULE_TOOLS=tools"])
        .args(arguments)
        .output()
        .expect("make")
}

#[trace("FR-123-AC-2")]
#[test]
fn module_package_packages_each_platform_with_the_pinned_tool() {
    let printed = module_package(&["--dry-run", "VERSION=1.2.3"]);
    assert!(printed.status.success());
    let printed = String::from_utf8(printed.stdout).expect("UTF-8");
    let revision = printed
        .split_once(" --rev ")
        .and_then(|(_, rest)| rest.split(' ').next())
        .expect("a pinned tool");
    assert!(
        revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{revision} is not a full commit"
    );
    let (_, package) = printed
        .split_once("tools/bin/ix-module-release package ")
        .expect("the package command");
    let arguments: Vec<_> = package
        .split_whitespace()
        .filter(|word| *word != "\\")
        .collect();
    let expected = [
        "--version",
        "\"1.2.3\"",
        "--module",
        "module",
        "--out",
        "dist/ix-module",
        "linux/x86_64=dist/bin/x86_64-unknown-linux-gnu/engineering-assurance",
        "linux/aarch64=dist/bin/aarch64-unknown-linux-gnu/engineering-assurance",
        "macos/x86_64=dist/bin/x86_64-apple-darwin/engineering-assurance",
        "macos/aarch64=dist/bin/aarch64-apple-darwin/engineering-assurance",
    ];
    assert_eq!(arguments, expected);
}

#[trace("FR-123-AC-2")]
#[test]
fn module_package_stops_without_a_version() {
    let refused = module_package(&["VERSION="]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stdout);
    assert!(said.contains("name the version"), "{said}");
    assert!(!said.contains("ix-module-release"), "{said}");
}

#[trace("FR-123-AC-3")]
#[test]
fn the_release_assets_hold_the_module_of_the_built_programs() {
    let workflow = include_str!("../.github/workflows/native-release-check.yml");
    let (_, job) = workflow
        .split_once("\n  release-assets:\n")
        .expect("the job");
    let mut rest = job;
    // In this order: the asset set is written first, because it creates SHA256SUMS.
    for step in [
        "--example package_release_assets -- --artifacts downloaded --output release-assets",
        "ubuntu-24.04=x86_64-unknown-linux-gnu ubuntu-24.04-arm=aarch64-unknown-linux-gnu macos-15-intel=x86_64-apple-darwin macos-15=aarch64-apple-darwin",
        "make module-package VERSION=\"$version\"",
        "sha256sum -- *.tar ix-index.json) >> release-assets/SHA256SUMS",
        "cp dist/ix-module/*.tar dist/ix-module/ix-index.json release-assets/",
        "actions/upload-artifact@",
    ] {
        let (_, after) = rest
            .split_once(step)
            .unwrap_or_else(|| panic!("`{step}` is missing or out of order"));
        rest = after;
    }
}
