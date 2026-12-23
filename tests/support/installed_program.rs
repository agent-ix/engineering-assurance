// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The `engineering-assurance` program under test (FR-118).

use std::{env, path::PathBuf};

/// The program that `selftest --run` names, else the one Cargo built for this
/// test run. Both are read at run time, so a shipped runner holds no path of
/// the machine that built it.
pub fn path() -> PathBuf {
    env::var_os("EA_SELFTEST_BINARY")
        .or_else(|| env::var_os("CARGO_BIN_EXE_engineering-assurance"))
        .map(PathBuf::from)
        .expect("the program under test: run `selftest --run` or `cargo test`")
}
