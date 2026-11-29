// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Stand-ins shared by the binary's host-adapter unit tests.

use std::{
    ffi::OsStr,
    fmt::Write as _,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::Value;

/// A `gh` that answers `api <endpoint> [...]` from fixed responses and fails
/// for any other call.
pub(crate) fn fake_gh(directory: &Path, responses: &[(&str, Value)]) -> PathBuf {
    let mut script = String::from("#!/bin/sh\n[ \"$1\" = api ] || exit 2\ncase \"$2\" in\n");
    for (index, (endpoint, response)) in responses.iter().enumerate() {
        let path = directory.join(format!("gh-response-{index}.json"));
        fs::write(&path, response.to_string()).expect("fixture response");
        writeln!(script, "'{endpoint}') cat '{}' ;;", path.display()).expect("script line");
    }
    script.push_str("*) exit 1 ;;\nesac\n");
    let executable = directory.join("fake-gh");
    let staged = directory.join("fake-gh.staged");
    fs::write(&staged, script).expect("fake gh");
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)).expect("executable");
    fs::rename(&staged, &executable).expect("install fake gh");
    executable
}

/// Run a fixture program in `directory` without user Git configuration and
/// return what it printed. Child programs go through the one process host.
pub(crate) fn run_in(program: &str, directory: &Path, arguments: &[&str]) -> Vec<u8> {
    let arguments = arguments.iter().map(OsStr::new).collect::<Vec<_>>();
    let output = crate::process_host::run_configured(
        OsStr::new(program),
        &arguments,
        Some(directory),
        &[
            (OsStr::new("GIT_CONFIG_NOSYSTEM"), OsStr::new("1")),
            (OsStr::new("GIT_CONFIG_GLOBAL"), OsStr::new("/dev/null")),
        ],
        &[],
        crate::process_host::ProcessLimits {
            timeout: Duration::from_secs(60),
            max_output_bytes: 8 * 1024 * 1024,
        },
    )
    .expect("fixture program runs");
    assert!(
        output.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}
