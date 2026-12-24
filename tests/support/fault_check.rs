// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! A fault check for one shipped test (FR-122): a script runs the installed
//! program and alters one thing, so that the test meets the fault.

use std::path::Path;

use ix_cli_kit::evidence_kit::{SeededFault, require_noticed};

/// Require that `test` of this executable passes on `program` and fails with
/// `because` in its report against the altered program, so that a broken script
/// does not count. `script` is a POSIX shell script in which `$REAL` is
/// `program`.
pub fn require_failure(program: &Path, test: &str, because: &str, script: &str) {
    let noticed = require_noticed(&SeededFault {
        program,
        program_variable: "EA_SELFTEST_BINARY",
        test,
        because,
        script,
    });
    assert_eq!(noticed, Ok(()));
}
