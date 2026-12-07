// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Contract tests for the pure carrier of a second signature (FR-098).

use engineering_assurance::second_signature::{
    Carrier, append_carrier, armor, carrier_present, carrier_value, read_carrier, tag_payload,
};
use engineering_assurance::signature_verify::TargetKind;
use ix_trace_rs::trace;

const HEADERS: &str = "object 0000000000000000000000000000000000000000\ntype commit\ntag v1\ntagger Fixture <fixture@example.invalid> 1 +0000\n\n";

fn payload(message: &str) -> String {
    format!("{HEADERS}{message}")
}

#[test]
#[trace("FR-098-AC-7")]
fn any_second_signature_line_of_a_tag_message_is_a_carrier() {
    for message in [
        "Second-Signature: AAAA\n",
        "second-signature: AAAA\n",
        "SECOND-SIGNATURE:AAAA",
        "Second-Signature : AAAA\n",
        "  Second-Signature: AAAA\n",
        "Second-Signature: AAAA\r\n",
        "Second-Signature:\n",
        "Second-Signature: AAAA\nSigned-off-meaning: reviewed\n",
        "subject\n\nSecond-Signature: not base64!\n\nmore text\n",
        "Second-Signature: AAAA\nSecond-Signature: BBBB\n",
    ] {
        assert!(
            carrier_present(TargetKind::Tag, message.as_bytes()),
            "{message:?}"
        );
        assert!(
            !carrier_present(TargetKind::Commit, message.as_bytes()),
            "{message:?}"
        );
    }
    for message in [
        "",
        "Second-Signature AAAA\n",
        "Second-Signatures: AAAA\n",
        "A Second-Signature: AAAA\n",
        "Signed-off-meaning: reviewed\n",
    ] {
        assert!(
            !carrier_present(TargetKind::Tag, message.as_bytes()),
            "{message:?}"
        );
        assert_eq!(
            read_carrier(payload(message).as_bytes()),
            Carrier::Absent,
            "{message:?}"
        );
    }
}

#[test]
#[trace("FR-098-AC-3")]
fn only_the_one_exactly_spelled_final_line_is_well_formed() {
    let longest = "A".repeat(16384);
    for value in ["AAAA", "AA==", "AAA=", "ab+/09AZ", longest.as_str()] {
        let message = format!("subject\n\nKey: v\nSecond-Signature: {value}\n");
        let payload = payload(&message);
        let signed = format!("{HEADERS}subject\n\nKey: v\n");
        assert_eq!(
            read_carrier(payload.as_bytes()),
            Carrier::WellFormed {
                signed_payload: signed.as_bytes(),
                value,
            }
        );
    }
    let too_long = format!("Second-Signature: {}\n", "A".repeat(16388));
    for message in [
        // Position and repetition.
        "Second-Signature: AAAA\nKey: v\n",
        "Second-Signature: AAAA\n\n",
        "Second-Signature: AAAA\nSecond-Signature: AAAA\n",
        "second-signature: AAAA\nSecond-Signature: AAAA\n",
        // Spelling and the final LF.
        "second-signature: AAAA\n",
        "Second-signature: AAAA\n",
        "Second-Signature:AAAA\n",
        "Second-Signature : AAAA\n",
        " Second-Signature: AAAA\n",
        "Second-Signature: AAAA",
        "Second-Signature: AAAA\r\n",
        // The value.
        "Second-Signature:  AAAA\n",
        "Second-Signature: AAAA \n",
        "Second-Signature: AA AA\n",
        "Second-Signature: AA\tA\n",
        "Second-Signature: AAAAA\n",
        "Second-Signature: AAA\n",
        "Second-Signature: A===\n",
        "Second-Signature: AA=A\n",
        "Second-Signature: AA-_\n",
        "Second-Signature: \n",
        too_long.as_str(),
    ] {
        assert_eq!(
            read_carrier(payload(message).as_bytes()),
            Carrier::Malformed,
            "{message:.60?}"
        );
    }
}

#[test]
#[trace("FR-098-AC-9")]
fn a_value_is_rewrapped_at_seventy_columns_and_back() {
    let value = "ABCD".repeat(40);
    let armored = armor(&value);
    let lines: Vec<&str> = armored.lines().collect();
    assert_eq!(lines.first(), Some(&"-----BEGIN SSH SIGNATURE-----"));
    assert_eq!(lines.last(), Some(&"-----END SSH SIGNATURE-----"));
    let widths: Vec<usize> = lines[1..lines.len() - 1].iter().map(|l| l.len()).collect();
    assert_eq!(widths, [70, 70, 20]);
    assert!(armored.ends_with('\n') && !armored.contains('\r'));
    assert_eq!(carrier_value(&armored), Some(value));
    assert_eq!(armor(&"A".repeat(140)).lines().count(), 4);
    for text in [
        "AAAA\n",
        "-----BEGIN SSH SIGNATURE-----\nAAAA\n",
        "-----BEGIN SSH SIGNATURE-----\nAA A\n-----END SSH SIGNATURE-----\n",
    ] {
        assert_eq!(carrier_value(text), None, "{text:?}");
    }
}

#[test]
#[trace("FR-098-AC-14", "FR-098-AC-11")]
fn a_payload_and_a_carrier_need_a_message_that_ends_in_lf() {
    for message in ["subject", ""] {
        assert_eq!(tag_payload("0", "commit", "v1", "T", message), None);
        assert_eq!(append_carrier(message, "AAAA"), None);
    }
    assert_eq!(append_carrier("subject\n", "not a value"), None);
    let message = "subject\n\nKey: v\n";
    let carried = append_carrier(message, "AAAA").expect("carrier");
    let signed = tag_payload("0", "commit", "v1", "T", message).expect("payload");
    let written = tag_payload("0", "commit", "v1", "T", &carried).expect("payload");
    assert_eq!(
        signed,
        "object 0\ntype commit\ntag v1\ntagger T\n\nsubject\n\nKey: v\n"
    );
    assert_eq!(
        read_carrier(written.as_bytes()),
        Carrier::WellFormed {
            signed_payload: signed.as_bytes(),
            value: "AAAA",
        }
    );
}
