// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Command-line boundary of the independently deployable client service (FR-107).

#![forbid(unsafe_code)]

use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use clap::{Arg, ArgMatches, Command, value_parser};
use engineering_assurance::{
    attestation_signing::{SigstoreBundleVerifier, SigstoreSigner},
    record_sink::sink::Status,
};
use engineering_assurance_client_evidence::{
    publisher::{StoreConfig, publish_record},
    view::{EvidenceViewConfig, serve},
};
use ix_trace_rs::implements;
use sigstore_verify::trust_root::TrustedRoot;

const MAX_CONFIG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REQUEST_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
enum CommandError {
    #[error("service input missing, unreadable or too large")]
    Input,
    #[error("service trust root invalid")]
    Trust,
    #[error(transparent)]
    Publish(#[from] engineering_assurance_client_evidence::publisher::PublishError),
    #[error(transparent)]
    View(#[from] engineering_assurance_client_evidence::view::EvidenceViewError),
    #[error("failed to write the publication result")]
    Output,
}

fn command() -> Command {
    let config = || {
        Arg::new("config")
            .long("config")
            .required(true)
            .value_parser(value_parser!(PathBuf))
    };
    let trust = || {
        Arg::new("trusted-root")
            .long("trusted-root")
            .required(true)
            .value_parser(value_parser!(PathBuf))
    };
    Command::new("engineering-assurance-client-evidence")
        .about("Publish private customer evidence and serve authenticated read-only views")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("publish")
                .about("Publish a record in the authorized customer workload")
                .arg(config())
                .arg(trust())
                .arg(
                    Arg::new("request")
                        .long("request")
                        .required(true)
                        .value_parser(value_parser!(PathBuf)),
                ),
        )
        .subcommand(
            Command::new("serve")
                .about("Run the authenticated loopback evidence view")
                .arg(config())
                .arg(trust()),
        )
}

fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>, CommandError> {
    let file = File::open(path).map_err(|_| CommandError::Input)?;
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| CommandError::Input)?;
    if u64::try_from(bytes.len()).map_or(true, |size| size > max) {
        return Err(CommandError::Input);
    }
    Ok(bytes)
}

fn file_argument(arguments: &ArgMatches, name: &str) -> Result<PathBuf, CommandError> {
    arguments
        .get_one::<PathBuf>(name)
        .cloned()
        .ok_or(CommandError::Input)
}

fn verifier(path: &Path) -> Result<SigstoreBundleVerifier, CommandError> {
    let bytes = read_bounded(path, MAX_CONFIG_BYTES)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| CommandError::Trust)?;
    let trust = TrustedRoot::from_json(text).map_err(|_| CommandError::Trust)?;
    SigstoreBundleVerifier::new(&trust).map_err(|_| CommandError::Trust)
}

#[implements("FR-107-AC-1", "FR-107-AC-3", "FR-107-AC-5")]
fn execute(arguments: &ArgMatches) -> Result<ExitCode, CommandError> {
    let (operation, args) = arguments.subcommand().ok_or(CommandError::Input)?;
    let config = read_bounded(&file_argument(args, "config")?, MAX_CONFIG_BYTES)?;
    let verifier = verifier(&file_argument(args, "trusted-root")?)?;
    match operation {
        "publish" => {
            let config = StoreConfig::parse(&config)?;
            let request = read_bounded(&file_argument(args, "request")?, MAX_REQUEST_BYTES)?;
            let result = publish_record(&config, &request, &SigstoreSigner::new(), &verifier)?;
            let mut output = io::stdout().lock();
            serde_json::to_writer(&mut output, &result).map_err(|_| CommandError::Output)?;
            output.write_all(b"\n").map_err(|_| CommandError::Output)?;
            Ok(if result.status == Status::Published {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "serve" => {
            serve(EvidenceViewConfig::parse(&config)?, Arc::new(verifier))?;
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(CommandError::Input),
    }
}

fn main() -> ExitCode {
    // The service uses both the shared Sigstore stack and provider HTTP clients.
    // Select the same AWS-LC provider consistently before constructing either.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    match execute(&command().get_matches()) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
