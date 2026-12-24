// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Identity of the executable producing a command result.

use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Build identity and host-clock observation for one command invocation.
#[derive(Clone, Serialize)]
pub(crate) struct ProducerIdentity {
    ea_version: &'static str,
    ea_source_revision: Option<&'static str>,
    generated_at: String,
    generated_at_source: &'static str,
    /// The sample as Unix seconds, for the evaluation instant of FR-097.
    #[serde(skip)]
    generated_seconds: u64,
}

impl ProducerIdentity {
    /// Samples the producer build identity and UTC host clock once.
    pub(crate) fn sample() -> Option<Self> {
        let now = OffsetDateTime::now_utc();
        let generated_at = utc_text(now.unix_timestamp())?;
        Some(Self {
            ea_version: env!("CARGO_PKG_VERSION"),
            ea_source_revision: option_env!("EA_SOURCE_REVISION").filter(|value| !value.is_empty()),
            generated_at,
            generated_at_source: "host_clock",
            generated_seconds: u64::try_from(now.unix_timestamp()).ok()?,
        })
    }

    /// The one clock sample, in Unix seconds.
    pub(crate) const fn generated_seconds(&self) -> u64 {
        self.generated_seconds
    }

    /// The UTC host-clock sample embedded in the result.
    pub(crate) fn generated_at(&self) -> &str {
        &self.generated_at
    }

    /// The UTC time `seconds` after the clock sample.
    pub(crate) fn time_after(&self, seconds: u32) -> Option<String> {
        let sample = i64::try_from(self.generated_seconds).ok()?;
        utc_text(sample.checked_add(i64::from(seconds))?)
    }
}

fn utc_text(unix_seconds: i64) -> Option<String> {
    let time = OffsetDateTime::from_unix_timestamp(unix_seconds).ok()?;
    time.format(&Rfc3339).ok()
}
