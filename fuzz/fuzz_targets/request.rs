// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The offline request (FR-114) and the records of an assurance package
//! (FR-096, FR-100): a record that is read is written back to a record that
//! reads the same.

#![no_main]

use std::{collections::BTreeSet, sync::LazyLock};

use engineering_assurance::{offline_verify::Request, release_assurance_contracts as contracts};
use engineering_assurance_fuzz::edited;
use libfuzzer_sys::fuzz_target;
use serde_json::json;

static REQUEST: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let check = |id: &str| {
        json!({
            "id": id,
            "route": "approval-tag",
            "artifact": "/fictional/repository",
            "trust": {
                "tag": "v1",
                "record_id": "REC-1",
                "record_digest": "sha256:one",
                "allowed_signers_path": "/fictional/signers"
            }
        })
    };
    json!({ "protocol": "portable-evidence-check/v1", "checks": [check("a"), check("b")] })
        .to_string()
        .into_bytes()
});

macro_rules! rewritten {
    ($bytes:expr, $($decode:ident),+ $(,)?) => {$(
        if let Ok(record) = contracts::$decode($bytes) {
            let written = serde_json::to_vec(&record).expect("a read record is written");
            assert_eq!(contracts::$decode(&written).as_ref(), Ok(&record));
        }
    )+};
}

fuzz_target!(|input: &[u8]| {
    let request = edited(&REQUEST, input);
    if let Ok(request) = Request::decode(&request) {
        let ids: BTreeSet<&str> = request
            .checks
            .iter()
            .map(|check| check.id.as_str())
            .collect();
        assert_eq!(ids.len(), request.checks.len());
    }
    rewritten!(
        &request,
        decode_evidence_set,
        decode_package_manifest,
        decode_verification_attempt,
        decode_verification_receipt,
        decode_package_custody_plan,
        decode_package_derivative,
    );
});
