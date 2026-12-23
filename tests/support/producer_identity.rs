// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

use std::process::Command;

use serde_json::{Value, json};

#[path = "producer_shape.rs"]
mod producer_shape;

pub fn assert_producer(result: &Value) {
    producer_shape::assert_producer_shape(result);
    assert_eq!(result["ea_source_revision"], expected_source_revision());
}

fn expected_source_revision() -> Value {
    let Some(status) = git(&["status", "--porcelain", "--untracked-files=normal"]) else {
        return Value::Null;
    };
    if !status.is_empty() {
        return Value::Null;
    }

    let Some(revision) = git(&["rev-parse", "HEAD"]) else {
        return Value::Null;
    };
    assert!(
        matches!(revision.len(), 40 | 64)
            && revision
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "invalid Git HEAD revision: {revision:?}"
    );
    json!(revision)
}

fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()
        .map(|value| value.trim().to_owned())
}
