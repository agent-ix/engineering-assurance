// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

use std::{env, fs, os::unix::fs::symlink, path::Path};

pub fn install(directory: &Path) {
    let path = directory.join("ssh-keygen");
    if path.exists() {
        fs::remove_file(&path).expect("remove existing ssh-keygen stand-in");
    }
    symlink(env!("CARGO_BIN_EXE_openssh89-fixture"), path).expect("install OpenSSH fixture");
}

pub fn with_system_path(directory: &Path) -> std::ffi::OsString {
    let mut entries = vec![directory.to_path_buf()];
    entries.extend(env::split_paths(&env::var_os("PATH").expect("PATH")));
    env::join_paths(entries).expect("join test PATH")
}

pub fn assert_timed_principal_lookup(home: &Path, expected_time: &str) {
    let calls = fs::read_to_string(home.join("openssh89-calls.log"))
        .expect("timed ssh-keygen principal lookup");
    let expected_principals = format!("TZ=UTC0 -Y find-principals -O verify-time={expected_time} ");
    let expected_verify = format!("TZ=UTC0 -Y verify -vv -O verify-time={expected_time} ");
    assert!(
        calls
            .lines()
            .any(|line| line.starts_with(&expected_principals)),
        "no exact UTC principal lookup for {expected_time}: {calls}"
    );
    assert!(
        calls.lines().any(|line| line.starts_with(&expected_verify)),
        "no exact UTC signature verification for {expected_time}: {calls}"
    );
}
