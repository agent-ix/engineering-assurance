// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! OpenSSH 8.9 behavior stand-in for UTC verify-time contract tests.

use std::{env, fs::OpenOptions, io::Write, path::PathBuf, process::Command};

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let verify_time = arguments.iter().find_map(|argument| {
        argument
            .to_str()
            .and_then(|value| value.strip_prefix("verify-time="))
    });
    if let Some(verify_time) = verify_time {
        if verify_time.ends_with('Z') || env::var("TZ").as_deref() != Ok("UTC") {
            std::process::exit(91);
        }
    }
    let log = env::var_os("HOME").map(|home| PathBuf::from(home).join("openssh89-calls.log"));
    let call = arguments
        .iter()
        .map(|argument| argument.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(log) = &log {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .expect("open verifier call log");
        writeln!(file, "TZ={} {call}", env::var("TZ").unwrap_or_default())
            .expect("write verifier call log");
    }

    let current = env::current_exe()
        .expect("current executable")
        .canonicalize()
        .expect("canonical fixture path");
    let real = env::split_paths(&env::var_os("PATH").expect("PATH"))
        .map(|directory| directory.join("ssh-keygen"))
        .filter(|candidate| candidate.is_file())
        .find(|candidate| candidate.canonicalize().ok().as_ref() != Some(&current))
        .expect("real ssh-keygen on PATH");
    let status = Command::new(real)
        .args(arguments)
        .status()
        .expect("start real ssh-keygen");
    if let Some(log) = log {
        let mut file = OpenOptions::new()
            .append(true)
            .open(log)
            .expect("open verifier call log");
        writeln!(file, "exit={}", status.code().unwrap_or(1)).expect("write verifier call log");
    }
    std::process::exit(status.code().unwrap_or(1));
}
