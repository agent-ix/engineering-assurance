// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Cooperative but deliberately nonterminating approval-verifier test fixture.

use serde_json::Value;
use std::{fs, io, path::Path, thread};

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    assert_eq!(
        arguments,
        [
            "approval-verify",
            "--inherit-process-group",
            "--request",
            "-"
        ]
    );
    let bytes = io::read_to_string(io::stdin()).expect("retained request on stdin");
    let request: Value = serde_json::from_str(&bytes).expect("exact JSON request");
    assert_eq!(
        request["protocol"],
        "engineering-assurance.approval-verify-request/v1"
    );
    assert_eq!(request["record_id"], "fictional-review");
    assert_eq!(request["tag"], "fictional-tag");
    let repository = Path::new(request["repository"].as_str().expect("fixture repository"));
    fs::write(
        repository.join("fixture-started"),
        format!("{}:private request received", std::process::id()),
    )
    .expect("marker");
    loop {
        thread::park();
    }
}
