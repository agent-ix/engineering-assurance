// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The refusal of a Quoin release that lacks a command this program runs
//! (FR-094, FR-099).

use ix_trace_rs::implements;
use thiserror::Error;

use crate::process_host::CompletedProcess;

/// The exit status of Quoin for a command it does not have.
const COMMAND_NOT_FOUND: i32 = 2;

/// The named program does not have the Quoin command it was started with.
#[derive(Debug, Error)]
#[error(
    "{program} has no `{command}` command; the last Quoin release that has it is 0.46.0: \
     npm install @agent-ix/quoin@0.46.0"
)]
pub(crate) struct MissingCommand {
    program: String,
    command: &'static str,
}

impl MissingCommand {
    /// The refusal when `output` is Quoin's report that it does not have
    /// `command`, and none for any other outcome.
    #[implements("FR-094-AC-11", "FR-099-AC-25")]
    pub(crate) fn from_output(
        program: impl Into<String>,
        command: &'static str,
        output: &CompletedProcess,
    ) -> Option<Self> {
        // Quoin joins the words of a command with colons in this report.
        let report = format!("command {} not found", command.replace(' ', ":"));
        (output.status.code() == Some(COMMAND_NOT_FOUND)
            && String::from_utf8_lossy(&output.stderr).contains(&report))
        .then(|| Self {
            program: program.into(),
            command,
        })
    }
}
