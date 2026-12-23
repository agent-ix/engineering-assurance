// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The raw tag object (FR-036, FR-098): the split loses no byte, the carrier
//! is the last line of what the first signature covers, and a carrier value
//! survives its armor.

#![no_main]

use engineering_assurance::{
    second_signature::{Carrier, armor, carrier_value, read_carrier},
    signature_verify::{commit_signature_format, names_tag, split_tag_object, tagger_signed_at},
};
use engineering_assurance_fuzz::edited;
use libfuzzer_sys::fuzz_target;

const TARGET: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TAG: &[u8] = b"object aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
type commit
tag v1
tagger Fixture <fixture@example.invalid> 1767225600 +0000

Fictional release

Approved-Record-Id: REC-1
Second-Signature: AAAA
-----BEGIN SSH SIGNATURE-----
AAAA
-----END SSH SIGNATURE-----
";

fuzz_target!(|input: &[u8]| {
    let object = edited(TAG, input);
    let _ = commit_signature_format(&object);
    let payload = match split_tag_object(&object) {
        Some(split) => {
            assert_eq!([split.payload, split.signature].concat(), object);
            split.payload
        }
        None => &object,
    };
    if names_tag(payload, TARGET, "v1") {
        assert!(payload.starts_with(b"object "));
        assert!(!names_tag(payload, TARGET, "v2"));
    }
    if tagger_signed_at(payload).is_some() {
        assert!(payload.windows(7).any(|word| word == b"tagger "));
    }
    if let Carrier::WellFormed {
        signed_payload,
        value,
    } = read_carrier(payload)
    {
        let line = format!("Second-Signature: {value}\n");
        assert_eq!([signed_payload, line.as_bytes()].concat(), payload);
        assert_eq!(read_carrier(signed_payload), Carrier::Absent);
        assert_eq!(carrier_value(&armor(value)).as_deref(), Some(value));
    }
});
