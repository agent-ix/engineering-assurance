// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Moves a fixture tag after Git supplies the release record, then delegates
//! every Git operation to the real executable.

use std::{env, ffi::OsStr, fs, os::unix::process::CommandExt, process::Command};

fn main() {
    let exe = env::current_exe().expect("fixture executable");
    let directory = exe.parent().expect("fixture directory");
    let real_git = fs::read_to_string(directory.join("real-git")).expect("real Git path");
    let record = fs::read_to_string(directory.join("record-object")).expect("record object");
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let read_record = ["cat-file", "blob", &record].map(OsStr::new);
    if arguments.ends_with(&read_record.map(OsStr::to_os_string)) {
        let moved = Command::new(&real_git)
            .args(["update-ref", "refs/tags/shipment", "refs/tags/replacement"])
            .status()
            .expect("move fixture tag");
        assert!(moved.success(), "{moved}");
    }
    let error = Command::new(real_git).args(arguments).exec();
    panic!("could not run real Git: {error}");
}
