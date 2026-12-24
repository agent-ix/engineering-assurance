// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The in-toto statement: a statement with a digest keeps it however its JSON
//! is written, and a tag receipt that is read keeps its closed schema.

#![no_main]

use std::sync::LazyLock;

use engineering_assurance::{
    attestation_verify::{TEST_RESULT_PREDICATE, canonical_digest},
    tag_receipt::parse_statement,
};
use engineering_assurance_fuzz::{edited, statement, unsigned_bundle};
use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

static STATEMENT: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let predicate = json!({ "result": "PASSED", "failedTests": [], "count": 12, "ratio": 0.5 });
    statement(TEST_RESULT_PREDICATE, &predicate)
        .to_string()
        .into_bytes()
});

fn digest(payload: &[u8]) -> Option<String> {
    canonical_digest(payload, |bytes| Ok(format!("{:x}", Sha256::digest(bytes)))).ok()
}

fuzz_target!(|input: &[u8]| {
    let payload = edited(&STATEMENT, input);
    if let Some(digest_as_written) = digest(&payload) {
        let value: Value = serde_json::from_slice(&payload).expect("a read statement is JSON");
        let pretty = serde_json::to_vec_pretty(&value).expect("JSON");
        assert_eq!(digest(&pretty), Some(digest_as_written));
    }
    let _ = parse_statement(&unsigned_bundle(&payload));
    if let Ok(bundle) = serde_json::from_slice::<Value>(&payload) {
        let _ = parse_statement(&bundle);
    }
});
