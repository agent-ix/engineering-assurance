// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The `gitlab-release-verify` command of the installed program (FR-111).

use std::process::Command;

use ix_trace_rs::trace;
use serde_json::{Value, json};

#[trace("FR-111-AC-16")]
#[test]
fn a_set_that_cannot_be_read_is_refused_with_the_command_error_code() {
    let directory = tempfile::tempdir().expect("directory");
    let request = json!({
        "protocol": "engineering-assurance.gitlab-release-verify-request/v1",
        "set_path": directory.path().join("absent.json"),
        "run_policy": {
            "issuer": "issuer", "audience": "audience", "project_id": "1",
            "project_path": "group/project", "protected_ref": "refs/tags/v1.0.0",
            "config_uri": "config", "config_sha": "sha", "jwks_json": "{}"
        },
        "allowed_signers_path": directory.path().join("allowed-signers"),
        "principal": "provider:1:2:3",
        "commit_sha": "0123456789012345678901234567890123456789",
        "artifact_root": directory.path(),
    });
    let output = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["gitlab-release-verify", "--request", &request.to_string()])
        .output()
        .expect("program runs");
    assert!(!output.status.success());
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8(text).expect("UTF-8 output");
    let line = text.lines().next().expect("a machine error line");
    let error: Value = serde_json::from_str(line).expect("one machine error");
    assert!(
        error.to_string().contains("gitlab_release_set_refused"),
        "{error}"
    );
}
