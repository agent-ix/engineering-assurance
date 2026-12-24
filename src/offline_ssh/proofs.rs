// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Kani proof of the length arithmetic of the SSH wire reader (FR-114).

use super::{ssh_string, window_holds};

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

/// For every pair of optional ends and every instant, the window holds exactly
/// when the instant is not before the first end and not after the last one.
/// The proof takes the ends as read; it says nothing about their parsing.
#[kani::proof]
fn a_window_holds_exactly_between_its_ends() {
    let after: Option<i64> = kani::any();
    let before: Option<i64> = kani::any();
    let at: i64 = kani::any();
    let holds = window_holds(after, before, at);
    let early = matches!(after, Some(after) if at < after);
    let late = matches!(before, Some(before) if at > before);
    assert!(holds == (!early && !late));
    kani::cover!(holds && after == Some(at), "the first instant");
    kani::cover!(holds && before == Some(at), "the last instant");
    kani::cover!(late, "after the window");
}
