// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Temporary folders that cannot hold a file, given to a child command only:
//! the test process keeps its own environment.

#![allow(dead_code, reason = "each test target uses the part it needs")]

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::Value;

/// Makes under `root` a path that does not exist, a path that is a file and,
/// where the host enforces it for this user, a folder that cannot be written.
pub fn unusable(root: &Path) -> Vec<PathBuf> {
    let file = root.join("temporary-folder-is-a-file");
    fs::write(&file, b"not a folder").expect("file");
    #[allow(unused_mut, reason = "only Unix adds the read-only folder")]
    let mut folders = vec![root.join("no-such-temporary-folder"), file];
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let read_only = root.join("read-only-temporary-folder");
        fs::create_dir(&read_only).expect("folder");
        fs::set_permissions(&read_only, fs::Permissions::from_mode(0o500)).expect("mode");
        if fs::write(read_only.join("probe"), b"").is_err() {
            folders.push(read_only);
        }
    }
    folders
}

/// Names `folder` as the temporary folder of the command on every host.
pub fn set(command: &mut Command, folder: &Path) {
    for variable in ["TMPDIR", "TMP", "TEMP"] {
        command.env(variable, folder);
    }
}

/// Runs the command in `folder` with `body` on standard input.
pub fn run(command: &mut Command, body: &[u8], folder: &Path) -> Output {
    set(command, folder);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the Cargo-built CLI must start");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(body)
        .expect("request");
    child.wait_with_output().expect("output")
}

/// The command ended with exit status 2 and the machine error `code`.
#[track_caller]
pub fn assert_machine_error(output: &Output, code: &str) {
    assert_eq!(output.status.code(), Some(2), "{code}: {output:?}");
    let error: Value = serde_json::from_slice(&output.stdout).expect("machine error");
    assert_eq!(error["code"], code, "{output:?}");
}
