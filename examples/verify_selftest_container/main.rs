// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Rehearses `selftest` of this source in a container with no network
//! (FR-118-AC-23): every shipped test must pass there, and the same run must
//! fail when one fault is seeded in the program. It verifies a source build,
//! not a release. Run it through `make verify-selftest-container`.

use std::{
    env,
    error::Error,
    ffi::OsStr,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use flate2::read::GzDecoder;
use serde_json::Value;

#[path = "../../build_selftest.rs"]
#[allow(dead_code, reason = "the rehearsal reads only the names")]
mod build_selftest;
mod checks;

use build_selftest::listed_tests;
use checks::{failed_tests, require_noticed, seed};

type Failure = Box<dyn Error>;

const PROGRAM: &str = "engineering-assurance";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TARGET: &str = "x86_64-unknown-linux-gnu";
/// The seeded fault: the status of a signature by an unlisted key. The text is
/// not part of a test name, which the program also holds.
const NEEDLE: &str = "signed_untrusted";
const REPLACEMENT: &str = "signed_untrusteD";
/// The shipped test that must notice it.
const NOTICED_BY: &str = "tc_252_unlisted_key_is_untrusted_and_altered_objects_are_bad";

fn main() -> ExitCode {
    match build().and_then(|(program, runners)| verify(&program, &runners)) {
        Ok(lines) => {
            println!("{lines}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("verify_selftest_container: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Builds the program and the runner archive of this source. Returns the
/// program Cargo reports and the folder of the archive beside it.
fn build() -> Result<(PathBuf, PathBuf), Failure> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = || {
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        command.current_dir(root);
        command
    };
    let built = cargo()
        .args(["build", "--release", "--locked", "--features", "full"])
        .args([
            "-j",
            "4",
            "--bin",
            PROGRAM,
            "--message-format=json-render-diagnostics",
        ])
        .stderr(Stdio::inherit())
        .output()?;
    if !built.status.success() {
        return Err(format!("the build of {PROGRAM} ended with {}", built.status).into());
    }
    let program = String::from_utf8(built.stdout)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact"
                && message["target"]["name"] == PROGRAM
                && message["target"]["kind"][0] == "bin"
        })
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .ok_or_else(|| format!("Cargo reported no executable {PROGRAM}"))?;
    let runners = program
        .parent()
        .and_then(Path::parent)
        .ok_or("the program has no target folder")?
        .join("selftest-asset");
    status(
        cargo()
            .args([
                "run",
                "--locked",
                "--quiet",
                "--features",
                "full",
                "-j",
                "4",
            ])
            .args(["--example", "package_selftest_runner", "--", "--program"])
            .arg(&program)
            .arg("--output")
            .arg(&runners),
    )?;
    Ok((program, runners))
}

/// Stages the files, builds the image and makes both runs.
fn verify(program: &Path, runners: &Path) -> Result<String, Failure> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tests = listed_tests(
        &fs::read_to_string(root.join("selftest-tests.txt"))?,
        |target| {
            fs::read_to_string(root.join(format!("tests/{target}.rs")))
                .map_err(|error| format!("{target}: {error}"))
        },
    )?;
    let expected = tests
        .iter()
        .map(|test| test.id.as_str())
        .collect::<Vec<_>>();

    // The stage sits beside the build output, which the caller owns.
    let stage = program
        .parent()
        .and_then(Path::parent)
        .ok_or("the program has no target folder")?
        .join("verify-selftest-container");
    if stage.exists() {
        fs::remove_dir_all(&stage)?;
    }
    let cache = stage.join(format!("cache/{PROGRAM}/selftest/v{VERSION}/{TARGET}"));
    fs::create_dir_all(&cache)?;
    let archive = runners.join(format!(
        "{PROGRAM}-selftest-runner-v{VERSION}-{TARGET}.tar.gz"
    ));
    tar::Archive::new(GzDecoder::new(File::open(archive)?)).unpack(&cache)?;
    let installed = stage.join(PROGRAM);
    fs::copy(program, &installed)?;
    let faulted = stage.join(format!("{PROGRAM}-faulted"));
    let mut bytes = fs::read(&installed)?;
    let seeded = seed(&mut bytes, NEEDLE, REPLACEMENT)?;
    // A copy first, so that the faulted file is executable too.
    fs::copy(&installed, &faulted)?;
    fs::write(&faulted, bytes)?;

    let image = format!("ea-selftest-rehearsal:{}", std::process::id());
    status(
        Command::new("docker")
            .args(["build", "--tag", &image, "--file"])
            .arg(root.join("examples/verify_selftest_container/Dockerfile"))
            .arg(&stage),
    )?;
    let verdict = rehearse(&image, &stage, &faulted, &expected);
    let removed = status(Command::new("docker").args(["image", "rm", &image]));
    let failed = verdict?;
    removed?;
    Ok(format!(
        "self-test of {PROGRAM} {VERSION}: {count} of {count} passed\n\
         seeded fault: {NEEDLE:?} -> {REPLACEMENT:?}, {seeded} place(s)\n\
         self-test of the faulted program failed: {failed:?}",
        count = expected.len()
    ))
}

/// Runs the unaltered and the faulted program. Returns the tests the fault
/// failed.
fn rehearse(
    image: &str,
    stage: &Path,
    faulted: &Path,
    expected: &[&str],
) -> Result<Vec<String>, Failure> {
    let stated = format!("{PROGRAM} {VERSION}");
    let (clean, record) = selftest(image, &stage.join("clean"), None)?;
    let failed = failed_tests(&record, &stated, expected)?;
    if !clean || !failed.is_empty() {
        return Err(
            format!("the self-test of the unaltered program did not pass: {failed:?}").into(),
        );
    }
    let (passed, record) = selftest(image, &stage.join("faulted"), Some(faulted))?;
    let failed = failed_tests(&record, &stated, expected)?;
    if passed {
        return Err("the self-test of the faulted program passed".into());
    }
    require_noticed(&record, NOTICED_BY, REPLACEMENT)?;
    Ok(failed)
}

/// Runs `selftest --run` with no network. Returns whether it exited 0, and the
/// run record copied out to `into`.
fn selftest(image: &str, into: &Path, replace: Option<&Path>) -> Result<(bool, Value), Failure> {
    let name = format!("ea-selftest-rehearsal-{}", std::process::id());
    let mut command = Command::new("docker");
    command.args(["run", "--network", "none", "--name", &name]);
    if let Some(program) = replace {
        let mut mount = program.as_os_str().to_owned();
        mount.push(format!(":/usr/local/bin/{PROGRAM}:ro"));
        command.args([OsStr::new("--volume"), &mount]);
    }
    let ran = command
        .args([image, PROGRAM, "selftest", "--run"])
        .args(["--out", "/tmp/record.json", "--kit", "/tmp/kit.md"])
        .stdout(Stdio::null())
        .status()?;
    fs::create_dir_all(into)?;
    let copied = ["record.json", "kit.md"].iter().try_for_each(|file| {
        status(
            Command::new("docker")
                .args(["cp", &format!("{name}:/tmp/{file}")])
                .arg(into.join(file)),
        )
    });
    status(
        Command::new("docker")
            .args(["rm", &name])
            .stdout(Stdio::null()),
    )?;
    copied?;
    let record = serde_json::from_slice(&fs::read(into.join("record.json"))?)?;
    Ok((ran.success(), record))
}

/// Runs a command that must succeed.
fn status(command: &mut Command) -> Result<(), Failure> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} ended with {status}").into());
    }
    Ok(())
}
