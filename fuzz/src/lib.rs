// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Input shapes shared by the fuzz targets.

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

/// The bytes to read for a fuzz input: the input itself, or a valid document
/// with the edits the input names, so that a run also starts from accepted
/// documents. An edit is a position, a kind and a byte.
#[must_use]
pub fn edited(valid: &[u8], input: &[u8]) -> Vec<u8> {
    let Some((mode, edits)) = input.split_first() else {
        return Vec::new();
    };
    if mode % 2 == 0 {
        return edits.to_vec();
    }
    let mut bytes = valid.to_vec();
    for edit in edits.chunks_exact(4) {
        let position = usize::from(u16::from_be_bytes([edit[0], edit[1]])) % (bytes.len() + 1);
        match (edit[2] % 3, bytes.get_mut(position)) {
            (0, Some(byte)) => *byte = edit[3],
            (1, Some(_)) => {
                bytes.remove(position);
            }
            _ => bytes.insert(position, edit[3]),
        }
    }
    bytes
}

/// A Sigstore bundle with this statement and a signature nobody made.
#[must_use]
pub fn unsigned_bundle(statement: &[u8]) -> Value {
    json!({
        "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
        "verificationMaterial": {
            "certificate": { "rawBytes": "AA==" },
            "tlogEntries": []
        },
        "dsseEnvelope": {
            "payload": STANDARD.encode(statement),
            "payloadType": "application/vnd.in-toto+json",
            "signatures": [{ "sig": "AA==" }]
        }
    })
}

/// An in-toto statement about one fictional commit.
#[must_use]
pub fn statement(predicate_type: &str, predicate: &Value) -> Value {
    json!({
        "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
        "subject": [{
            "name": "fictional/project",
            "digest": { "gitCommit": "a".repeat(40), "sha256": "b".repeat(64) }
        }],
        "predicateType": predicate_type,
        "predicate": predicate
    })
}
