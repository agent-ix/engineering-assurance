// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The refusal of a Quoin release that lacks a command this program runs
//! (FR-094, FR-099).

use ix_trace_rs::implements;
use thiserror::Error;

use crate::process_host::CompletedProcess;

/// The exit status of Quoin for a command it does not have.
const COMMAND_NOT_FOUND: i32 = 2;

/// Where the printed line installs Quoin, as `docs/how-to-release.md` does. It is
/// outside the release repository, which must stay clean. The path has no quotes,
/// because the JSON result would print them escaped.
const INSTALL_DIRECTORY: &str = "$HOME/.local/share/quoin-0.46.0";

/// A command this program runs that Quoin 0.46.0 is the last release to have.
#[derive(Clone, Copy, Debug)]
pub(crate) enum QuoinCommand {
    /// Run by `release`.
    AnomalyReport,
    /// Run by `assurance-package prepare`.
    AssuranceReport,
}

impl QuoinCommand {
    const fn words(self) -> &'static str {
        match self {
            Self::AnomalyReport => "anomaly report",
            Self::AssuranceReport => "dossier assurance-report",
        }
    }

    /// How the caller of this command is pointed at the installed Quoin.
    #[implements("FR-094-AC-11", "FR-099-AC-25")]
    fn use_of_install(self) -> String {
        match self {
            Self::AnomalyReport => {
                format!("run `release` with `--quoin {INSTALL_DIRECTORY}/node_modules/.bin/quoin`")
            }
            Self::AssuranceReport => format!(
                "set `rendererExecutable` in the request to the absolute path of \
                 `{INSTALL_DIRECTORY}/node_modules/@agent-ix/quoin-<platform>/bin/quoin` \
                 and `rendererSha256` to its SHA-256"
            ),
        }
    }
}

/// The named program does not have the Quoin command it was started with.
#[derive(Debug, Error)]
#[error(
    "{program} has no `{}` command; the last Quoin release that has it is 0.46.0. \
     Install it outside the release repository with \
     `npm install --prefix {INSTALL_DIRECTORY} @agent-ix/quoin@0.46.0`, then {}",
    .command.words(),
    .command.use_of_install()
)]
pub(crate) struct MissingCommand {
    program: String,
    command: QuoinCommand,
}

/// Whether `output` is the report of a program that it does not have the command
/// of these `words`.
#[implements("FR-094-AC-11", "FR-099-AC-25", "FR-099-AC-32")]
pub(crate) fn reports_missing(output: &CompletedProcess, words: &[&str]) -> bool {
    // Quoin joins the words of a command with colons in this report.
    let report = format!("command {} not found", words.join(":"));
    output.status.code() == Some(COMMAND_NOT_FOUND)
        && String::from_utf8_lossy(&output.stderr).contains(&report)
}

impl MissingCommand {
    /// The refusal when `output` is Quoin's report that it does not have
    /// `command`, and none for any other outcome.
    #[implements("FR-094-AC-11", "FR-099-AC-25")]
    pub(crate) fn from_output(
        program: impl Into<String>,
        command: QuoinCommand,
        output: &CompletedProcess,
    ) -> Option<Self> {
        let words: Vec<_> = command.words().split(' ').collect();
        reports_missing(output, &words).then(|| Self {
            program: program.into(),
            command,
        })
    }
}
