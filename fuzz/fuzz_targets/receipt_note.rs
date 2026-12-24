// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The receipt note (FR-076, FR-078): the groups of a note do not depend on
//! the order of its lines, and no line is lost or used twice.

#![no_main]

use std::sync::LazyLock;

use engineering_assurance::{
    attestation_verify::{TEST_RESULT_PREDICATE, VERIFICATION_SUMMARY_PREDICATE, canonical_digest},
    change_record::PREDICATE_TYPE,
    receipt::ReceiptBundleSet,
    tag_receipt::note_lines,
};
use engineering_assurance_fuzz::{edited, statement, unsigned_bundle};
use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Two groups, one line per statement.
static STATEMENTS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let digest = |value: &Value| {
        let digest = canonical_digest(value.to_string().as_bytes(), |bytes| {
            Ok(format!("{:x}", Sha256::digest(bytes)))
        });
        format!("sha256:{}", digest.expect("statement"))
    };
    let mut lines = Vec::new();
    for second in ["01", "02"] {
        let change = statement(PREDICATE_TYPE, &json!({ "record_id": second }));
        let test = statement(TEST_RESULT_PREDICATE, &json!({ "result": second }));
        let summary = statement(
            VERIFICATION_SUMMARY_PREDICATE,
            &json!({
                "verifier": { "id": "fictional" },
                "timeVerified": format!("2026-01-01T00:00:{second}Z"),
                "resourceUri": "fictional",
                "policy": { "uri": "fictional" },
                "inputAttestations": [
                    { "uri": "change", "digest": { "sha256": digest(&change) } },
                    { "uri": "test", "digest": { "sha256": digest(&test) } }
                ],
                "verificationResult": "PASSED",
                "verifiedLevels": []
            }),
        );
        lines.extend([change, test, summary].map(|line| line.to_string()));
    }
    lines.join("\n").into_bytes()
});

fn lines(groups: &[ReceiptBundleSet]) -> Vec<String> {
    let mut lines: Vec<String> = groups
        .iter()
        .flat_map(|group| [&group.change_record, &group.test_result, &group.summary])
        .map(Value::to_string)
        .collect();
    lines.sort();
    lines
}

fn check(note: &[u8]) {
    let _ = note_lines(note);
    let Ok(groups) = ReceiptBundleSet::parse_note_groups(note) else {
        return;
    };
    let mut written: Vec<&[u8]> = note.split(|byte| *byte == b'\n').collect();
    if written.last().is_some_and(|line| line.is_empty()) {
        written.pop();
    }
    assert_eq!(written.len(), groups.len() * 3);
    written.reverse();
    let reversed = ReceiptBundleSet::parse_note_groups(&written.join(&b'\n'))
        .expect("a note is read in any line order");
    assert_eq!(lines(&groups), lines(&reversed));
}

fuzz_target!(|input: &[u8]| {
    check(input);
    let statements = edited(&STATEMENTS, input);
    let bundles: Vec<String> = statements
        .split(|byte| *byte == b'\n')
        .map(|statement| unsigned_bundle(statement).to_string())
        .collect();
    check(bundles.join("\n").as_bytes());
});
