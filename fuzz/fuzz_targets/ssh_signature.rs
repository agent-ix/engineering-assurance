// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The OpenSSH signature envelope (FR-114): no envelope but the one its key
//! made is a valid signature of the payload.

#![no_main]

use std::sync::LazyLock;

use base64::{Engine, engine::general_purpose::STANDARD};
use engineering_assurance::second_signature::{armor, carrier_value};
use engineering_assurance_fuzz::edited;
use libfuzzer_sys::fuzz_target;

#[path = "../../src/offline_ssh.rs"]
#[allow(dead_code)]
mod offline_ssh;
#[path = "../../tests/support/offline_ssh_key.rs"]
#[allow(dead_code)]
mod offline_ssh_key;

use offline_ssh_key::TestKey;

const PAYLOAD: &[u8] = b"fictional payload";

/// The envelopes of a plain key and of a FIDO key. Ed25519 has one signature
/// for a message, so the comparison below is exact.
static ENVELOPES: LazyLock<[Vec<u8>; 2]> = LazyLock::new(|| {
    [TestKey::ed25519(1), TestKey::ed25519(2).fido(5)].map(|key| {
        let value = carrier_value(&key.sign("git", PAYLOAD)).expect("armored");
        STANDARD.decode(value).expect("base64")
    })
});

fuzz_target!(|input: &[u8]| {
    let Some((key, input)) = input.split_first() else {
        return;
    };
    let genuine = &ENVELOPES[usize::from(key % 2)];
    let envelope = edited(genuine, input);
    let armored = armor(&STANDARD.encode(&envelope));
    let valid = |namespace, payload| {
        offline_ssh::check_signature(armored.as_bytes(), namespace, payload)
            .is_some_and(|checked| checked.valid)
    };
    // The version is outside the signed data, and `ssh-keygen` reads version 0
    // as it reads version 1; it is the last byte of the four after the magic.
    let mut as_version_one = envelope.clone();
    if let Some(version @ 0) = as_version_one.get_mut(9) {
        *version = 1;
    }
    let known = ENVELOPES.contains(&as_version_one);
    assert_eq!(valid("git", PAYLOAD), known);
    assert!(!valid("file", PAYLOAD));
    assert!(!valid("git", b"another payload"));
    let _ = offline_ssh::check_signature(input, "git", PAYLOAD);
});
