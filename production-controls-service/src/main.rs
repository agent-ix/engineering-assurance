// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Independent command boundary for private production control evidence.

#![forbid(unsafe_code)]

mod host;
mod period;

use std::{
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
};

use clap::{Arg, ArgMatches, Command, value_parser};
use host::ControlsError;
use ix_trace_rs::implements;
use serde_json::json;

const MAX_REQUEST_BYTES: usize = period::MAX_BYTES;

fn request_command(name: &'static str, about: &'static str) -> Command {
    Command::new(name).about(about).arg(
        Arg::new("request")
            .long("request")
            .required(true)
            .value_name("JSON")
            .help("Request document, or - to read it from stdin"),
    )
}

fn command() -> Command {
    Command::new("engineering-assurance-production-controls")
        .about("Record private production deploy and access review control evidence")
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand_required(true)
        .subcommand(request_command(
            "controls-deploy",
            "Link a deployment to its release and assess duties",
        ))
        .subcommand(request_command(
            "controls-access-review",
            "Prepare the system owner's review for signing",
        ))
        .subcommand(
            request_command(
                "controls-access-review-verify",
                "Verify the system owner's signed review",
            )
            .arg(
                Arg::new("approval-verifier")
                    .long("approval-verifier")
                    .required(true)
                    .value_parser(value_parser!(PathBuf))
                    .help(
                        "Absolute path to a trusted same-version Engineering Assurance executable",
                    ),
            ),
        )
        .subcommand(
            request_command("controls-period-report", "Export a private control-period report")
                .arg(
                    Arg::new("control-definition-sha256")
                        .long("control-definition-sha256")
                        .required(true)
                        .value_name("DIGEST")
                        .help("Digest pinned by the trusted launcher for the approved control-period definition"),
                ),
        )
}

#[implements("FR-110-AC-7")]
fn request_bytes(args: &ArgMatches, is_period: bool) -> Result<Vec<u8>, ControlsError> {
    let request = args
        .get_one::<String>("request")
        .ok_or(ControlsError::Request)?;
    if is_period && request != "-" {
        return Err(period::PeriodError::Invalid.into());
    }
    let mut bytes = Vec::new();
    if request == "-" {
        io::stdin()
            .lock()
            .take((MAX_REQUEST_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| ControlsError::Request)?;
    } else {
        bytes.extend_from_slice(request.as_bytes());
    }
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(if is_period {
            period::PeriodError::TooLarge.into()
        } else {
            ControlsError::Request
        });
    }
    Ok(bytes)
}

#[implements("FR-106-AC-7", "FR-106-AC-8", "FR-110-AC-1", "FR-110-AC-7")]
fn execute(operation: &str, args: &ArgMatches) -> Result<Vec<u8>, ControlsError> {
    let input = request_bytes(args, operation == "controls-period-report")?;
    match operation {
        "controls-deploy" => host::deploy(&input),
        "controls-access-review" => host::review(&input),
        "controls-access-review-verify" => host::verify_review(
            &input,
            args.get_one::<PathBuf>("approval-verifier")
                .ok_or(ControlsError::Request)?,
        ),
        "controls-period-report" => Ok(period::report(
            &input,
            args.get_one::<String>("control-definition-sha256")
                .ok_or(ControlsError::Request)?,
        )?),
        _ => Err(ControlsError::Request),
    }
}

fn main() -> ExitCode {
    let matches = command().get_matches();
    let Some((operation, args)) = matches.subcommand() else {
        return ExitCode::from(2);
    };
    let (bytes, status) = match execute(operation, args) {
        Ok(bytes) => (bytes, ExitCode::SUCCESS),
        Err(error) => {
            if operation == "controls-period-report" {
                eprintln!(
                    "{}",
                    json!({
                        "protocol": "engineering-assurance.error/v1", "capability": operation,
                        "code": error.code(), "message": error.to_string(),
                    })
                );
                return ExitCode::from(2);
            }
            eprintln!("{error}");
            let Ok(mut bytes) = serde_json::to_vec(&json!({
                "protocol": "engineering-assurance.error/v1", "capability": operation,
                "code": error.code(), "message": error.to_string(),
            })) else {
                return ExitCode::from(2);
            };
            bytes.push(b'\n');
            (bytes, ExitCode::from(2))
        }
    };
    match ix_cli_kit::streams::write_primary_stdout(&bytes) {
        Ok(()) => status,
        Err(_) => ExitCode::from(2),
    }
}
