// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Run the verifier path contract on the native operating system.
#![cfg(all(feature = "full", any(unix, windows)))]

#[path = "../src/verifier_tools.rs"]
mod verifier_tools;

use std::{env, ffi::OsStr, fs, path::Path, process::Command, time::Duration};

use engineering_assurance::producer_execution::__private::{ProcessError, ProcessLimits};
use ix_trace_rs::trace;
use verifier_tools::{AllowedSignersSource, resolve_program, run_tool};

#[test]
#[trace("FR-037-AC-26")]
fn committed_and_native_paths_remain_distinct() {
    let directory = tempfile::tempdir().expect("tempdir");
    let file = directory.path().join("allowed signers");
    let native = file.to_str().expect("native path");
    assert!(
        matches!(AllowedSignersSource::parse(native), Some(AllowedSignersSource::File(path)) if path == file)
    );
    let Some(AllowedSignersSource::Committed(address)) =
        AllowedSignersSource::parse("refs/heads/main:trust/allowed signers")
    else {
        panic!("expected committed address");
    };
    assert_eq!(address.path(), "trust/allowed signers");
    assert_eq!(address.revision(), "refs/heads/main");
    assert!(AllowedSignersSource::parse("allowed_signers").is_none());
}

#[cfg(windows)]
#[test]
#[trace("FR-037-AC-26")]
fn windows_absolute_paths_are_distinguished_from_incomplete_paths() {
    for value in [
        r"C:\policy folder\signers",
        r"\\host\share\policy folder\signers",
    ] {
        assert!(matches!(
            AllowedSignersSource::parse(value),
            Some(AllowedSignersSource::File(_))
        ));
    }
    for value in [r"C:signers", r"\signers", r"\\host", r"\\.\pipe\signers"] {
        assert!(AllowedSignersSource::parse(value).is_none(), "{value}");
    }
}

const RELATIVE_DIRECTORY: &str = "relative tools";
const PROBE: &str = "native verifier probe";

fn probe_executable() -> String {
    format!("{PROBE}{}", env::consts::EXE_SUFFIX)
}

#[test]
#[trace("FR-040-AC-32")]
fn native_tool_lookup_and_child_environment() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let tools = directory.path().join("absolute tools");
    let relative = directory.path().join(RELATIVE_DIRECTORY);
    fs::create_dir(&tools).expect("absolute tools directory");
    fs::create_dir(&relative).expect("relative tools directory");

    let test = env::current_exe().expect("fixture executable");
    fs::copy(&test, relative.join(probe_executable())).expect("relative executable");
    #[cfg(windows)]
    {
        fs::write(tools.join(PROBE), "not an exe").expect("suffixless fixture");
        fs::write(tools.join(format!("{PROBE}.cmd")), "not an exe").expect("cmd fixture");
    }

    let search = env::join_paths([Path::new(RELATIVE_DIRECTORY), &tools]).expect("fixture PATH");
    let run = |check| {
        let output = Command::new(&test)
            .current_dir(directory.path())
            .env("PATH", &search)
            .env(
                "GIT_CONFIG_GLOBAL",
                directory.path().join("untrusted-config"),
            )
            .env("GIT_DIR", directory.path().join("untrusted-repository"))
            .args(["--exact", check, "--ignored", "--nocapture"])
            .output()
            .expect("fixture launches");
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"));
    };
    run("missing_native_tool_fixture");

    fs::copy(&test, tools.join(probe_executable())).expect("absolute executable");
    fs::write(
        relative.join(probe_executable()),
        "unusable relative executable",
    )
    .expect("shadowed relative executable");
    run("launch_native_tool_fixture");
}

#[test]
#[ignore = "run with a controlled PATH by the outer test"]
fn missing_native_tool_fixture() {
    assert!(matches!(
        resolve_program(PROBE),
        Err(ProcessError::Unavailable { .. })
    ));
}

#[test]
#[ignore = "run with a controlled PATH by the outer test"]
fn launch_native_tool_fixture() {
    let arguments = ["--exact", "inspect_native_tool_environment", "--ignored"].map(OsStr::new);
    let output = run_tool(
        PROBE,
        &arguments,
        &env::current_dir().expect("fixture repository"),
        ProcessLimits {
            timeout: Duration::from_secs(5),
            max_output_bytes: 16_384,
        },
    )
    .expect("native verifier launches");
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"));
}

#[test]
#[ignore = "launched through the production verifier runner"]
fn inspect_native_tool_environment() {
    use std::io::Read;

    #[cfg(windows)]
    const EXPECTED_NULL_DEVICE: &str = "NUL";
    #[cfg(unix)]
    const EXPECTED_NULL_DEVICE: &str = "/dev/null";

    let null_device = env::var("GIT_CONFIG_GLOBAL").expect("isolated git config");
    assert_eq!(null_device, EXPECTED_NULL_DEVICE);
    assert_eq!(
        fs::File::open(null_device)
            .expect("open null device")
            .read(&mut [0])
            .expect("read null device"),
        0
    );
    assert_eq!(env::var("GIT_CONFIG_NOSYSTEM").as_deref(), Ok("1"));
    assert_eq!(env::var_os("GIT_DIR"), None);
    let search = env::var_os("PATH").expect("child PATH");
    let mut paths = env::split_paths(&search);
    let tools = paths.next().expect("absolute tools entry");
    assert_eq!(paths.next(), None);
    assert_eq!(
        fs::canonicalize(tools).expect("child tools directory"),
        fs::canonicalize("absolute tools").expect("fixture tools directory")
    );
}
