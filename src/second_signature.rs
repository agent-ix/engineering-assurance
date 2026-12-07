// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The carrier of a second signature in a tag message (FR-098).
//!
//! The module is pure. It finds the `Second-Signature` line, checks its value
//! against the format rules, rewraps it as the armored text `ssh-keygen` reads
//! and builds the bytes the second signature covers. The value is never
//! decoded and no signature is parsed; `ssh-keygen` alone judges it.

use ix_trace_rs::implements;

use crate::signature_verify::{TargetKind, object_message};

/// The `ssh-keygen -Y` namespace of a second signature.
pub const SECOND_SIGNATURE_NAMESPACE: &str = "engineering-assurance-second-signature";

/// Trailer key of the line that carries a second signature.
const KEY: &str = "Second-Signature";
/// Shortest and longest carrier value.
const VALUE_LENGTH: std::ops::RangeInclusive<usize> = 4..=16384;
/// Line length of the armored body.
const ARMOR_WIDTH: usize = 70;
const ARMOR_BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const ARMOR_END: &str = "-----END SSH SIGNATURE-----";

/// What the payload of an annotated tag carries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Carrier<'a> {
    /// No line of the message has the carrier's trailer key.
    Absent,
    /// A line has the key and the format rules do not hold.
    Malformed,
    /// The one well-formed carrier.
    WellFormed {
        /// The tag payload without the carrier line: what the second signature
        /// covers.
        signed_payload: &'a [u8],
        /// The carrier value.
        value: &'a str,
    },
}

/// Whether one message line has the carrier's trailer key, in any letter case.
fn has_key(line: &[u8]) -> bool {
    line.iter()
        .position(|byte| *byte == b':')
        .is_some_and(|colon| {
            line[..colon]
                .trim_ascii()
                .eq_ignore_ascii_case(KEY.as_bytes())
        })
}

/// Standard base64 with padding, of a length that is a multiple of four.
fn is_value(value: &str) -> bool {
    let body = value.trim_end_matches('=');
    VALUE_LENGTH.contains(&value.len())
        && value.len().is_multiple_of(4)
        && value.len() - body.len() <= 2
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

/// Whether the message of an annotated tag holds a line whose trailer key is
/// `Second-Signature`, compared ASCII case-insensitively, in any position and
/// any number of times; always false for a commit.
///
/// This decides only that a carrier is present, never that it is well formed.
#[implements("FR-098-AC-7")]
#[must_use]
pub fn carrier_present(target: TargetKind, message: &[u8]) -> bool {
    match target {
        TargetKind::Commit => false,
        TargetKind::Tag => message.split(|byte| *byte == b'\n').any(has_key),
    }
}

/// Reads the carrier of a tag payload (the tag object without its signature
/// block). It is well formed only as the one line with the key, last in the
/// payload, spelled `Second-Signature: <value>` and ended by one LF.
#[implements("FR-098-AC-3")]
#[must_use]
pub fn read_carrier(payload: &[u8]) -> Carrier<'_> {
    let message = object_message(payload);
    let lines = message
        .split(|byte| *byte == b'\n')
        .filter(|line| has_key(line))
        .count();
    if lines == 0 {
        return Carrier::Absent;
    }
    let well_formed = || {
        let body = payload.strip_suffix(b"\n")?;
        let start = body.iter().rposition(|byte| *byte == b'\n')? + 1;
        let value = std::str::from_utf8(&body[start..])
            .ok()?
            .strip_prefix(KEY)?
            .strip_prefix(": ")?;
        // The carrier is a line of the message, not of the headers.
        (start >= payload.len() - message.len() && is_value(value)).then(|| Carrier::WellFormed {
            signed_payload: &payload[..start],
            value,
        })
    };
    (lines == 1)
        .then(well_formed)
        .flatten()
        .unwrap_or(Carrier::Malformed)
}

/// The armored signature of a carrier value: header, lines of 70 characters
/// and footer, each ended by LF.
#[implements("FR-098-AC-9")]
#[must_use]
pub fn armor(value: &str) -> String {
    let mut text = format!("{ARMOR_BEGIN}\n");
    for (position, character) in value.chars().enumerate() {
        if position > 0 && position % ARMOR_WIDTH == 0 {
            text.push('\n');
        }
        text.push(character);
    }
    text.push('\n');
    text.push_str(ARMOR_END);
    text.push('\n');
    text
}

/// The carrier value of an armored signature: its body lines joined. `None`
/// when the text is not armored or the joined body breaks the format rules.
#[implements("FR-098-AC-9")]
#[must_use]
pub fn carrier_value(armored: &str) -> Option<String> {
    let body = armored
        .strip_prefix(ARMOR_BEGIN)?
        .strip_prefix('\n')?
        .trim_end_matches('\n')
        .strip_suffix(ARMOR_END)?;
    let value: String = body.split('\n').collect();
    is_value(&value).then_some(value)
}

/// The payload of an annotated tag as git writes it for these parts: what the
/// second signature covers when `message` has no carrier. `tagger` is the
/// identity git formats, without the `tagger ` word. `None` unless `message`
/// ends in LF.
#[implements("FR-098-AC-11", "FR-098-AC-14")]
#[must_use]
pub fn tag_payload(
    target: &str,
    target_type: &str,
    name: &str,
    tagger: &str,
    message: &str,
) -> Option<String> {
    message.ends_with('\n').then(|| {
        format!("object {target}\ntype {target_type}\ntag {name}\ntagger {tagger}\n\n{message}")
    })
}

/// `message` with the carrier of `value` as its last line. `None` unless
/// `message` ends in LF and `value` obeys the format rules.
#[implements("FR-098-AC-14")]
#[must_use]
pub fn append_carrier(message: &str, value: &str) -> Option<String> {
    (message.ends_with('\n') && is_value(value)).then(|| format!("{message}{KEY}: {value}\n"))
}
