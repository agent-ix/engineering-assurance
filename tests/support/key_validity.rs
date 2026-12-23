// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Validity limits of allowed-signers entries, and the zones to test them in.

#![allow(dead_code, reason = "each test binary uses its own part")]

use std::process::Command;

/// Values of `TZ` at UTC, west and east of it. These POSIX rules need no zone
/// database, without which a named zone would silently be UTC.
pub const ZONES: [&str; 4] = ["UTC0", "PST8", "JST-9", "<+13>-13"];

/// The ways to write a limit that is in UTC: with no zone and with `Z`.
pub const UTC_SUFFIXES: [&str; 2] = ["", "Z"];

/// The time `hours` from now in UTC, as an allowed-signers entry holds it.
pub fn hours_from_now(hours: i64) -> String {
    let limit = time::OffsetDateTime::now_utc() + time::Duration::hours(hours);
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
