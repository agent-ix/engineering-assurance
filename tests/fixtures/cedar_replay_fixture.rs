// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Stand-in for the Cedar CLI and cvc5 that replays recorded output.
//!
//! A call is named by its program, subcommand, request environment and the
//! fixture files whose bytes it was given. `cedar_analysis/recorded.json` maps
//! that name to the stdout, stderr and exit code the real program gave for the
//! same call. Of cvc5's version banner it keeps the first line only. Each call
//! is appended to `calls` beside the executable, and the private directory it
//! was given to `roots`. A file `<program>-version.json` beside the executable
//! replaces the recorded answer to `--version`, and a file `faults.json` holds
//! other answers by the name of the call.
//!
//! `cedar_analysis/derived.json` has the same shape and is no recording. Its
//! schema translations and `VERIFIED` lines were written from the source of
//! Cedar 4.14.1 and the fixture files. The `real-tool-tests` run the same calls
//! with the real program.

use std::{env, fs, io::Write as _, path::Path, process::ExitCode};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cedar_analysis");
const RECORDED: &str = include_str!("cedar_analysis/recorded.json");
const DERIVED: &str = include_str!("cedar_analysis/derived.json");

/// The name, less `.txt`, of the fixture file that has the bytes of the file at
/// `path`.
fn fixture_name(directory: &str, path: &str) -> String {
    let bytes = fs::read(path).expect("staged input");
    fs::read_dir(Path::new(FIXTURES).join(directory))
        .expect("fixture directory")
        .map(|entry| entry.expect("fixture entry").path())
        .find(|candidate| fs::read(candidate).expect("fixture file") == bytes)
        .map_or_else(
            || "unknown".to_owned(),
            |found| {
                let name = found.file_name().expect("file name");
                let name = name.to_string_lossy();
                name.strip_suffix(".txt").unwrap_or(&name).to_owned()
            },
        )
}

fn call_name(program: &str, arguments: &[String]) -> String {
    let mut parts = vec![program.to_owned()];
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        match argument.as_str() {
            "--policies" | "--policies1" | "--policies2" => {
                let path = rest.next().expect("policy path");
                parts.push(fixture_name("policies", path));
            }
            "--schema" => {
                let path = rest.next().expect("schema path");
                parts.push(fixture_name("schemas", path));
            }
            "--cvc5-path" => {
                let path = Path::new(rest.next().expect("solver path"));
                parts.push(if path.exists() { "solver" } else { "no-solver" }.to_owned());
            }
            other => parts.push(other.to_owned()),
        }
    }
    parts.join(" ")
}

fn main() -> ExitCode {
    let executable = env::current_exe().expect("executable path");
    let program = executable.file_name().expect("file name").to_string_lossy();
    let arguments: Vec<String> = env::args().skip(1).collect();
    let call = call_name(&program, &arguments);
    let home = env::var("HOME").expect("declared HOME");
    for (log, line) in [("calls", &call), ("roots", &home)] {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(executable.with_file_name(log))
            .expect("call log");
        // One write, so that parallel calls do not split each other's lines.
        file.write_all(format!("{line}\n").as_bytes())
            .expect("call log entry");
    }

    let mut recorded: serde_json::Value = serde_json::from_str(RECORDED).expect("recorded output");
    let fault = executable.with_file_name(format!("{program}-version.json"));
    if let Ok(fault) = fs::read(fault) {
        recorded[format!("{program} --version")] =
            serde_json::from_slice(&fault).expect("version fault");
    }
    let derived: serde_json::Value = serde_json::from_str(DERIVED).expect("derived output");
    let faults = fs::read(executable.with_file_name("faults.json")).map_or_else(
        |_| serde_json::Value::Null,
        |faults| serde_json::from_slice(&faults).expect("faults"),
    );
    let answers = [&faults, &recorded, &derived];
    let Some(output) = answers.iter().find_map(|answers| answers.get(&call)) else {
        eprintln!("no recorded output for: {call}");
        return ExitCode::from(99);
    };
    print!("{}", output["stdout"].as_str().expect("stdout"));
    eprint!("{}", output["stderr"].as_str().expect("stderr"));
    let code = output["exit"].as_u64().expect("exit code");
    ExitCode::from(u8::try_from(code).expect("exit code"))
}
