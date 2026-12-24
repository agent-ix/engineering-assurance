// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Kani proof of the length arithmetic of the SSH wire reader (FR-114).

use super::ssh_string;

/// Longest input of the proof: a length and four bytes, twice.
const BOUND: usize = 16;

/// For every input of up to 16 bytes, whatever length it declares, the reader
/// returns exactly the declared bytes and the rest, or nothing when fewer bytes
/// follow. It says nothing about longer inputs or about the signature inside.
#[kani::proof]
#[kani::unwind(18)]
fn an_ssh_string_is_the_declared_bytes_or_nothing() {
    let buffer: [u8; BOUND] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= BOUND);
    let input = &buffer[..length];
    let declared = (length >= 4).then(|| {
        input[..4]
            .iter()
            .fold(0_u64, |value, byte| value * 256 + u64::from(*byte))
    });
    let available = declared.filter(|declared| *declared <= length as u64 - 4);
    match ssh_string(input) {
        Some((value, rest)) => {
            assert!(available == Some(value.len() as u64));
            assert!(value.len() + rest.len() + 4 == length);
            assert!(value == &input[4..4 + value.len()]);
            kani::cover!(
                value.is_empty() && !rest.is_empty(),
                "an empty string first"
            );
            kani::cover!(rest.is_empty() && value.len() == 12, "the whole input");
        }
        None => {
            assert!(available.is_none());
            kani::cover!(length == BOUND && declared == Some(13), "one byte short");
            kani::cover!(declared == Some(u64::from(u32::MAX)), "the largest length");
        }
    }
}
