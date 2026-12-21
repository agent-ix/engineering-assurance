// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Run the Windows process contract without Unix-only library test fixtures.
#![cfg(all(feature = "full", windows))]

mod __private {
    pub use engineering_assurance::producer_execution::__private::{
        CompletedProcess, ProcessError, ProcessLimits,
    };
}

#[path = "../src/producer_execution/windows_host.rs"]
mod windows_host;
