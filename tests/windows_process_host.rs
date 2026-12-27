// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Run the Windows process contract without Unix-only library test fixtures.
//!
//! The process host is compiled into this test from its source file. Its
//! parent module is this crate, so the crate supplies the names that the host
//! takes from there: the library's own types, and stand-ins for private ones.
#![cfg(all(feature = "full", windows))]

use engineering_assurance::producer_execution::{
    CapturedStream, ExecutionBudget, ExecutionFailure, ProcessEvidence, TerminalStatus,
};

mod __private {
    pub use engineering_assurance::producer_execution::__private::{
        CompletedProcess, ProcessError, ProcessLimits,
    };
}

/// Stands in for the library's private capture outcome.
struct CapturedProcessOutcome {
    conclusion: ProcessConclusion,
    evidence: Option<ProcessEvidence>,
}

/// Stands in for the library's private conclusion, with its Windows members.
enum ProcessConclusion {
    Failed(ExecutionFailure),
    TimedOut,
    ContainmentFailure,
    Terminal(TerminalStatus),
}

mod native {
    use std::fmt;

    /// Stands in for the library's private refusal before launch.
    pub struct PrelaunchFailure {
        cause: &'static str,
        diagnostic: &'static str,
    }

    impl PrelaunchFailure {
        pub const fn unavailable(diagnostic: &'static str) -> Self {
            Self {
                cause: "unavailable",
                diagnostic,
            }
        }

        pub const fn containment(diagnostic: &'static str) -> Self {
            Self {
                cause: "containment",
                diagnostic,
            }
        }

        pub const fn timed_out(diagnostic: &'static str) -> Self {
            Self {
                cause: "timed out",
                diagnostic,
            }
        }
    }

    impl fmt::Debug for PrelaunchFailure {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "{}: {}", self.cause, self.diagnostic)
        }
    }
}

#[path = "../src/producer_execution/windows_host.rs"]
mod windows_host;
