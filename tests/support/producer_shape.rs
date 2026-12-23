// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What a result says about the program that made it, checked without a source
//! checkout.

use serde_json::Value;

/// The result states the release this test was built for, a source commit or
/// none, and a time of the host clock.
pub fn assert_producer_shape(result: &Value) {
    assert_eq!(result["ea_version"], env!("CARGO_PKG_VERSION"));
    let revision = &result["ea_source_revision"];
    assert!(
        revision.is_null()
            || revision.as_str().is_some_and(|text| {
                matches!(text.len(), 40 | 64)
                    && text
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            }),
        "{revision}"
    );
    assert_eq!(result["generated_at_source"], "host_clock");
    let generated_at = result["generated_at"].as_str().expect("generated_at");
    assert_eq!(generated_at.len(), 20, "{generated_at}");
    assert!(generated_at.ends_with('Z'), "{generated_at}");
    assert!(
        generated_at
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                4 | 7 => byte == b'-',
                10 => byte == b'T',
                13 | 16 => byte == b':',
                19 => byte == b'Z',
                _ => byte.is_ascii_digit(),
            }),
        "{generated_at}"
    );
}
