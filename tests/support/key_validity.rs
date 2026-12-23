// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Validity limits of allowed-signers entries, and the zones to test them in.

#![allow(dead_code, reason = "each test binary uses its own part")]

use std::{ffi::OsString, fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

/// Values of `TZ` at UTC, west and east of it. These POSIX rules need no zone
/// database, without which a named zone would silently be UTC.
pub const ZONES: [&str; 4] = ["UTC0", "PST8", "JST-9", "<+13>-13"];

/// The environments of hosts in different zones. The last one looks up zones in
/// `directory`, where the files `UTC` and `UTC0` hold a zone eight hours west.
pub fn hosts(directory: &Path) -> Vec<(&'static str, OsString)> {
    let counts = [0_u32, 0, 0, 0, 1, 4];
    let mut zone = b"TZif".to_vec();
    zone.extend([0; 16]);
    zone.extend(counts.iter().flat_map(|count| count.to_be_bytes()));
    zone.extend((-8 * 3600_i32).to_be_bytes());
    zone.extend([0, 0]);
    zone.extend(b"PST\0");
    for name in ["UTC", "UTC0"] {
        fs::write(directory.join(name), &zone).expect("zone file");
    }
    ZONES
        .iter()
        .map(|zone| ("TZ", OsString::from(zone)))
        .chain([("TZDIR", directory.as_os_str().to_owned())])
        .collect()
}

/// The ways to write a limit that is in UTC: with no zone and with `Z`.
pub const UTC_SUFFIXES: [&str; 2] = ["", "Z"];

/// The time `hours` from now in UTC, as an allowed-signers entry holds it.
pub fn hours_from_now(hours: i64) -> String {
    minutes_from_now(60 * hours)
}

/// As [`hours_from_now`], in minutes.
pub fn minutes_from_now(minutes: i64) -> String {
    let limit = time::OffsetDateTime::now_utc() + time::Duration::minutes(minutes);
    let (date, time) = (limit.date(), limit.time());
    format!(
        "{:04}{:02}{:02}{:02}{:02}{:02}",
        date.year(),
        u8::from(date.month()),
        date.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// A `PATH` whose `ssh-keygen` is a stand-in in `directory` for the real one.
/// With `claimed`, a `-Y verify` run for another time than that one ends without
/// an exit status.
pub fn keygen_path(directory: &Path, claimed: Option<&str>) -> OsString {
    let inherited = std::env::var_os("PATH").expect("PATH");
    let real = std::env::split_paths(&inherited)
        .map(|folder| folder.join("ssh-keygen"))
        .find(|path| path.is_file())
        .expect("ssh-keygen on PATH");
    let fault = claimed.map_or_else(String::new, |time| {
        format!(
            "case \"$*\" in\n  *verify-time={time}*) ;;\n  *'-Y verify'*) kill -9 $$ ;;\nesac\n"
        )
    });
    fs::create_dir_all(directory).expect("stand-in directory");
    let program = directory.join("ssh-keygen");
    fs::write(
        &program,
        format!("#!/bin/sh\n{fault}exec '{}' \"$@\"\n", real.display()),
    )
    .expect("stand-in");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    std::env::join_paths(
        std::iter::once(directory.to_owned()).chain(std::env::split_paths(&inherited)),
    )
    .expect("PATH with the stand-in")
}

/// Whether the host git judges a key at the date an object claims (git 2.35 and
/// later); an earlier git judges it at the time of the run.
pub fn git_judges_at_claimed_date() -> bool {
    let output = Command::new("git")
        .arg("--version")
        .output()
        .expect("git launches");
    let text = String::from_utf8(output.stdout).expect("git version");
    let mut parts = text
        .trim_start_matches("git version ")
        .split(|c: char| !c.is_ascii_digit())
        .map(|part| part.parse::<u32>().expect("version number"));
    let judges = (parts.next(), parts.next()) >= (Some(2), Some(35));
    if !judges {
        eprintln!("skipped: {text:?} judges key validity at the time of the run");
    }
    judges
}
