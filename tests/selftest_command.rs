// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The installed program and its list of shipped tests (FR-118).
//!
//! `selftest-tests.txt` ships these tests to users, so the target links no
//! library code and reads no source path.

use std::process::Command;

use ix_trace_rs::trace;

#[cfg(unix)]
#[path = "support/fault_check.rs"]
mod fault_check;
#[path = "support/installed_program.rs"]
mod installed_program;

/// Standard output of the program under test, which must exit 0.
fn output(arguments: &[&str]) -> String {
    let output = Command::new(installed_program::path())
        .args(arguments)
        .output()
        .expect("the program under test must start");
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).expect("utf-8")
}

#[test]
#[trace("FR-118-AC-22")]
fn the_program_under_test_is_the_release_this_test_was_built_for() {
    assert_eq!(
        output(&["--version"]),
        concat!("engineering-assurance ", env!("CARGO_PKG_VERSION"), "\n")
    );
}

#[test]
#[trace("FR-118-AC-1")]
fn the_program_under_test_lists_its_shipped_tests() {
    let shipped = include_str!("../selftest-tests.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split_whitespace().nth(1).expect("test name"))
        .collect::<Vec<_>>();
    assert_ne!(shipped, [] as [&str; 0]);
    assert_eq!(
        output(&["selftest", "--list"]).lines().collect::<Vec<_>>(),
        shipped
    );
}

#[cfg(unix)]
#[test]
#[trace("FR-122-AC-5")]
fn a_list_that_drops_tests_fails_the_self_test_check() {
    fault_check::require_failure(
        &installed_program::path(),
        "the_program_under_test_lists_its_shipped_tests",
        concat!(
            r#"left: ["the_program_under_test_is_the_release_this_test_was_built_for", "#,
            r#""the_program_under_test_lists_its_shipped_tests"]"#
        ),
        r#"if [ "$1 $2" = "selftest --list" ]; then
  "$REAL" "$@" | head -n 2
else
  exec "$REAL" "$@"
fi"#,
    );
}
