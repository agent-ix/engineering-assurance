// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Select the host's installed `script` implementation for PTY tests.

use std::{ffi::OsStr, path::Path, process::Command};

pub(super) fn quote(argument: &str) -> String {
    format!("'{}'", argument.replace('\'', "'\\''"))
}

pub(super) fn command(executable: &Path, arguments: &[&OsStr]) -> Command {
    let help = Command::new("/usr/bin/script")
        .arg("--help")
        .output()
        .expect("not executed: /usr/bin/script is unavailable");
    let mut command = Command::new("/usr/bin/script");
    let text = String::from_utf8_lossy(&help.stdout);
    if text.contains("--return") && text.contains("--command") {
        let invocation = std::iter::once(executable.as_os_str())
            .chain(arguments.iter().copied())
            .map(|argument| quote(argument.to_str().expect("UTF-8 fixture argument")))
            .collect::<Vec<_>>()
            .join(" ");
        command.args(["-q", "-e", "-c", &invocation, "/dev/null"]);
    } else {
        #[cfg(target_os = "macos")]
        command
            .args(["-q", "/dev/null"])
            .arg(executable)
            .args(arguments);
        #[cfg(not(target_os = "macos"))]
        panic!("not executed: /usr/bin/script must support --return and --command");
    }
    command
}
