// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The decisions of the container rehearsal (FR-118-AC-23).

#[path = "../examples/verify_selftest_container/checks.rs"]
mod checks;

use checks::{failed_tests, require_noticed, seed};
use ix_trace_rs::trace;
use serde_json::json;

#[test]
#[trace("FR-118-AC-23")]
fn a_fault_is_seeded_only_where_the_program_holds_the_text() {
    let mut bytes = *b"xx abc abc";
    assert_eq!(seed(&mut bytes, "abc", "abd"), Ok(2));
    assert_eq!(&bytes, b"xx abd abd");
    assert!(seed(&mut bytes, "abc", "abd").is_err());
    assert!(seed(&mut bytes, "abd", "ab").is_err());
}

#[test]
#[trace("FR-118-AC-23")]
fn a_record_that_leaves_out_a_test_is_refused() {
    let record = json!({"toolVersion": "p 1.2.3\n", "results": [
        {"id": "a", "status": "pass"}, {"id": "b", "status": "fail"}]});
    assert_eq!(
        failed_tests(&record, "p 1.2.3", &["a", "b"]),
        Ok(vec!["b".to_owned()])
    );
    assert!(failed_tests(&record, "p 1.2.3", &["a", "b", "c"]).is_err());
    assert!(failed_tests(&record, "p 1.2.4", &["a", "b"]).is_err());
}

#[test]
#[trace("FR-118-AC-23")]
fn only_a_failed_test_that_states_the_seeded_text_has_noticed() {
    let record = |status: &str, detail: &str, stderr: &str| {
        json!({"results": [
            {"id": "a", "status": status, "detail": detail, "stderr": stderr}]})
    };
    assert_eq!(
        require_noticed(&record("fail", "abd", ""), "a", "abd"),
        Ok(())
    );
    assert_eq!(
        require_noticed(&record("fail", "", "abd"), "a", "abd"),
        Ok(())
    );
    for status in ["error", "not-executed", "pass"] {
        assert!(require_noticed(&record(status, "abd", "abd"), "a", "abd").is_err());
    }
    assert!(require_noticed(&record("fail", "abc", "abc"), "a", "abd").is_err());
    assert!(require_noticed(&record("fail", "abd", ""), "b", "abd").is_err());
}
