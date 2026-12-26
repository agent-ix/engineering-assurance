// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded proofs of byte framing and inclusive time comparisons.

use ix_trace_rs::trace;

use super::{ssh_string, window_holds};

/// For every byte buffer of up to 16 bytes, the reader returns the payload of
/// the first length-prefixed field and the exact remainder, or rejects the
/// buffer if the header or payload is incomplete.
#[trace("FR-114-AC-3")]
#[kani::proof]
#[kani::unwind(18)]
fn ssh_string_splits_at_the_declared_length() {
    const CAPACITY: usize = 16;
    const HEADER: usize = 4;

    let buffer: [u8; CAPACITY] = kani::any();
    let length: usize = kani::any();
    kani::assume(length <= CAPACITY);
    let input = &buffer[..length];
    let declared_end = input.get(..HEADER).map(|prefix| {
        let declared = prefix
            .iter()
            .fold(0_u64, |value, byte| value * 256 + u64::from(*byte));
        declared + HEADER as u64
    });
    let available_end = declared_end.filter(|end| *end <= length as u64);
    match (ssh_string(input), available_end) {
        (Some((value, rest)), Some(end)) => {
            let end = usize::try_from(end).expect("the field ends within the buffer");
            assert_eq!(value, &input[HEADER..end]);
            assert_eq!(rest, &input[end..]);
            kani::cover!(
                value.is_empty() && !rest.is_empty(),
                "empty field with a remainder"
            );
            kani::cover!(
                length == CAPACITY && rest.is_empty(),
                "field consumes the buffer"
            );
        }
        (None, None) => {
            kani::cover!(declared_end.is_none(), "incomplete header");
            kani::cover!(
                declared_end == Some(length as u64 + 1),
                "payload one byte short"
            );
            kani::cover!(
                declared_end == Some(u64::from(u32::MAX) + HEADER as u64),
                "maximum declared length"
            );
        }
        _ => panic!("reader disagreed with the byte framing"),
    }
}

/// For every `i64` instant and every pair of optional `i64` endpoints, the
/// comparison accepts an instant exactly when it is outside neither bound.
#[trace("FR-114-AC-2", "FR-114-AC-3")]
#[kani::proof]
fn validity_window_includes_its_endpoints() {
    let after: Option<i64> = kani::any();
    let before: Option<i64> = kani::any();
    let at: i64 = kani::any();
    let holds = window_holds(after, before, at);
    let early = matches!(after, Some(after) if at < after);
    let late = matches!(before, Some(before) if at > before);
    assert_eq!(holds, !early && !late);
    kani::cover!(holds && after == Some(at), "first included instant");
    kani::cover!(holds && before == Some(at), "last included instant");
    kani::cover!(!holds && early, "before the window");
    kani::cover!(!holds && late, "after the window");
}
