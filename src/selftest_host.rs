// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Lists the shipped tests of the normal suite (FR-118).

use std::process::ExitCode;

use clap::{Arg, ArgAction, ArgMatches, Command};
use ix_trace_rs::implements;

/// Name of the command.
pub(crate) const CAPABILITY: &str = "selftest";

#[allow(dead_code, reason = "listing the tests needs only their ids")]
struct ShippedTest {
    target: &'static str,
    id: &'static str,
    criteria: &'static [&'static str],
    programs: &'static [&'static str],
}

include!(concat!(env!("OUT_DIR"), "/selftest_embedded.rs"));

/// The definition of `selftest`.
pub(crate) fn command() -> Command {
    Command::new(CAPABILITY)
        .about("List the shipped tests of this installed program")
        .arg(
            Arg::new("list")
                .long("list")
                .action(ArgAction::SetTrue)
                .required(true)
                .help("Print the test ids"),
        )
}

/// Runs `selftest` and prints its result.
#[implements("FR-118-AC-1")]
pub(crate) fn run(_arguments: &ArgMatches) -> ExitCode {
    let mut listing = expected_tests().join("\n");
    listing.push('\n');
    if let Err(error) = ix_cli_kit::streams::write_primary_stdout(listing.as_bytes()) {
        eprintln!("failed to write the self-test output: {error}");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}

fn expected_tests() -> Vec<&'static str> {
    SHIPPED_TESTS.iter().map(|test| test.id).collect()
}
