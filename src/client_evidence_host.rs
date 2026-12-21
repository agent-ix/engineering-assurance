// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Command-line boundary of the FR-107 hosted evidence service.

use std::{fs::File, io::Read, path::Path, sync::Arc};

use engineering_assurance::{
    attestation_signing::TransparencyRequirement,
    producer_execution::client_evidence_view::{EvidenceViewConfig, EvidenceViewError, serve},
};
use ix_trace_rs::implements;

const MAX_CONFIG_BYTES: u64 = 2 * 1024 * 1024;

#[implements("FR-107-AC-5")]
pub(crate) fn execute(config: &Path) -> Result<(), EvidenceViewError> {
    let file = File::open(config).map_err(|_| EvidenceViewError::InvalidConfig)?;
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| EvidenceViewError::InvalidConfig)?;
    let config = EvidenceViewConfig::parse(&bytes)?;
    let verifier = crate::receipt_host::sigstore_verifier(TransparencyRequirement::TimestampOnly)
        .map_err(|_| EvidenceViewError::Unavailable)?;
    serve(config, Arc::new(verifier))
}
