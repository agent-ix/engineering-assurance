// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Gives the programs and self-test files that the native release workflow
//! built their release names and writes `SHA256SUMS` (FR-106, FR-122). It
//! creates no release.

use std::{path::PathBuf, process::ExitCode};

use clap::{Arg, value_parser};

mod assets;

fn main() -> ExitCode {
    let path = |name: &'static str, help: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("PATH")
            .value_parser(value_parser!(PathBuf))
            .required(true)
            .help(help)
    };
    let arguments = clap::Command::new("package_release_assets")
        .about("Name the built release files and write their checksums")
        .arg(path(
            "artifacts",
            "Folder with one folder for each workflow artifact",
        ))
        .arg(path("output", "Folder for the release assets"))
        .get_matches();
    let get = |name| arguments.get_one::<PathBuf>(name).expect("required");
    match assets::package(get("artifacts"), get("output")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("package_release_assets: {error}");
            ExitCode::FAILURE
        }
    }
}
