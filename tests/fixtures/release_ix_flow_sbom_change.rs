// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Delegates to ix-flow, then changes the fixture's source once the
//! presentation is stored. The owner-facing tuple must be visible when the
//! writer records its outcome.

use std::{env, ffi::OsStr, fs, process::Command};

fn main() {
    let exe = env::current_exe().expect("fixture executable");
    let directory = exe.parent().expect("fixture directory");
    let real_flow = fs::read_to_string(directory.join("real-ix-flow")).expect("ix-flow path");
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let item = arguments
        .first()
        .filter(|argument| argument.as_os_str() == OsStr::new("add-item"))
        .and_then(|_| arguments.get(2))
        .and_then(|kind| kind.to_str());
    if item == Some("release_outcome") {
        let displayed =
            fs::read_to_string(directory.join("release-stderr")).expect("release diagnostics");
        let expected =
            fs::read_to_string(directory.join("expected-display")).expect("expected tuple");
        assert!(displayed.contains(&expected), "{displayed:?}");
    }
    let result = Command::new(real_flow)
        .args(&arguments)
        .status()
        .expect("run real ix-flow");
    if result.success() && item == Some("release_presentation") {
        fs::write(directory.join("input.json"), "changed after presentation\n")
            .expect("replace the fixture input");
    }
    std::process::exit(result.code().unwrap_or(1));
}
