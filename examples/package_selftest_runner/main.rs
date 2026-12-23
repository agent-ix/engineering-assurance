// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Makes the release asset that holds the runner files of `selftest` (FR-118).
//!
//! It builds each test target of `selftest-tests.txt`, checks the executables
//! against the released program, and writes one archive. Run it through
//! `make selftest-runner`.

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use clap::{Arg, value_parser};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[path = "../../build_selftest.rs"]
#[allow(dead_code, reason = "the packaging reads only the targets and names")]
mod build_selftest;
mod needs;

use build_selftest::{ListedTest, listed_tests};
use needs::Needs;

type Failure = Box<dyn Error>;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const TARGET: &str = "x86_64-unknown-linux-gnu";

fn main() -> ExitCode {
    let path = |name: &'static str| {
        Arg::new(name)
            .long(name)
            .value_name("PATH")
            .value_parser(value_parser!(PathBuf))
            .required(true)
    };
    let arguments = clap::Command::new("package_selftest_runner")
        .about("Build, check and archive the self-test runners of this version")
        .arg(path("program").help("The program of the same release"))
        .arg(path("output").help("Folder for the archive"))
        .get_matches();
    let get = |name| arguments.get_one::<PathBuf>(name).expect("required");
    match package(get("program"), get("output")) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("package_selftest_runner: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes the archive and returns its line for the checksum file.
fn package(program: &Path, output: &Path) -> Result<String, Failure> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stated = run(Command::new(program).arg("--version"))?;
    if stated.trim_end() != format!("engineering-assurance {VERSION}") {
        return Err(format!(
            "{} is {}, and this source is version {VERSION}",
            program.display(),
            stated.trim_end()
        )
        .into());
    }
    let tests = listed_tests(
        &fs::read_to_string(root.join("selftest-tests.txt"))?,
        |target| {
            fs::read_to_string(root.join(format!("tests/{target}.rs")))
                .map_err(|error| format!("{target}: {error}"))
        },
    )?;
    let targets = tests
        .iter()
        .map(|test| test.target.as_str())
        .collect::<BTreeSet<_>>();
    let program_needs = needs(program)?;
    let mut runners = Vec::new();
    for (target, runner) in build(root, &targets)? {
        check(root, &target, &runner, &tests, &program_needs)?;
        runners.push((target, runner));
    }

    let name = format!("engineering-assurance-selftest-runner-v{VERSION}-{TARGET}.tar.gz");
    fs::create_dir_all(output)?;
    let archive = output.join(&name);
    let mut entries = tar::Builder::new(GzEncoder::new(
        File::create(&archive)?,
        Compression::default(),
    ));
    for (target, runner) in runners {
        let bytes = fs::read(runner)?;
        // No owner, time or path of this machine.
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o755);
        header.set_size(u64::try_from(bytes.len())?);
        entries.append_data(&mut header, target, bytes.as_slice())?;
    }
    entries.into_inner()?.finish()?.sync_all()?;
    let digest = Sha256::digest(fs::read(&archive)?);
    Ok(format!("{digest:x}  {name}"))
}

/// Builds the test targets and returns each with its executable.
fn build(root: &Path, targets: &BTreeSet<&str>) -> Result<Vec<(String, PathBuf)>, Failure> {
    let home = env::var("HOME")?;
    let cargo_home = env::var("CARGO_HOME").unwrap_or_else(|_| format!("{home}/.cargo"));
    // The last match wins, so the home folder comes first.
    let flags = [
        format!("--remap-path-prefix={home}=/build-home"),
        format!("--remap-path-prefix={cargo_home}=/cargo"),
        format!("--remap-path-prefix={}=/source", root.display()),
    ];
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(root)
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\u{1f}"))
        // Other flags than the usual build: a folder of its own keeps both.
        .env("CARGO_TARGET_DIR", root.join("target/selftest-runner"))
        .args(["test", "--release", "--locked", "--features", "full"])
        .args([
            "-j",
            "4",
            "--target",
            TARGET,
            "--no-run",
            "--message-format=json",
        ]);
    for target in targets {
        command.args(["--test", target]);
    }
    let messages = run(&mut command)?;
    let mut runners = Vec::new();
    for line in messages.lines() {
        let message: Value = serde_json::from_str(line)?;
        let Some(name) = message["target"]["name"].as_str() else {
            continue;
        };
        if message["reason"] == "compiler-artifact"
            && targets.contains(name)
            && message["target"]["kind"][0] == "test"
            && let Some(executable) = message["executable"].as_str()
        {
            runners.push((name.to_owned(), PathBuf::from(executable)));
        }
    }
    runners.sort();
    if runners
        .iter()
        .map(|(name, _)| name.as_str())
        .ne(targets.iter().copied())
    {
        return Err(format!("Cargo built {runners:?} for {targets:?}").into());
    }
    Ok(runners)
}

/// Refuses a runner that would not work, or should not go, to a user.
fn check(
    root: &Path,
    target: &str,
    runner: &Path,
    tests: &[ListedTest],
    program: &Needs,
) -> Result<(), Failure> {
    let listing = run(Command::new(runner).args(["--list", "--format", "terse"]))?;
    for test in tests.iter().filter(|test| test.target == target) {
        if !listing
            .lines()
            .any(|line| line == format!("{}: test", test.id))
        {
            return Err(format!("runner {target} has no test {}", test.id).into());
        }
    }
    let beyond = needs(runner)?.beyond(program);
    if !beyond.is_empty() {
        return Err(format!(
            "runner {target} would not start on every system that runs the program:\n  {}\n\
             Build the runners on the system that builds the program.",
            beyond.join("\n  ")
        )
        .into());
    }
    let bytes = fs::read(runner)?;
    let home = env::var("HOME")?;
    for (text, what) in [
        (root.display().to_string(), "the path of the checkout"),
        (home, "the path of the home folder"),
        (
            "engineering_assurance".to_owned(),
            "library code of this repository",
        ),
    ] {
        if bytes
            .windows(text.len())
            .any(|window| window == text.as_bytes())
        {
            return Err(format!("runner {target} holds {what}: {text}").into());
        }
    }
    Ok(())
}

fn needs(executable: &Path) -> Result<Needs, Failure> {
    let text = run(Command::new("readelf")
        .env("LC_ALL", "C")
        .args(["--wide", "--dynamic", "--version-info"])
        .arg(executable))?;
    Ok(Needs::read(&text))
}

/// Standard output of a command that must succeed.
fn run(command: &mut Command) -> Result<String, Failure> {
    let program = command.get_program().display().to_string();
    let output = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot start {program:?}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{program} ended with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}
