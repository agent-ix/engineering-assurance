// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! NFR-011: every job that can ask for a signing identity runs only the decided
//! actions and steps, so no agent harness or model client can join it unseen.
//!
//! A signing job is a job of `.github/workflows` whose permissions, or those of
//! its workflow, grant `id-token: write` or `attestations: write`.

use std::{collections::BTreeSet, fs, path::Path};

use ix_trace_rs::trace;
use serde_json::{Value, json};

/// The actions a signing job may use, without their version.
const ACTIONS: &[&str] = &[
    "actions/attest",
    "actions/download-artifact",
    "actions/upload-artifact",
    "./.github/workflows/tag-receipt.yml",
];

/// The one further action of the one job that signs the fictional fixture of
/// the public-good Sigstore integration run.
const FIXTURE_SIGNER: (&str, &str) = (
    "ea-106-live.yml: sign-public-good",
    "sigstore/gh-action-sigstore-python",
);

/// Names of agent harnesses and model clients that no `run` script names.
const AGENT_CLIENTS: &[&str] = &[
    "claude",
    "codex",
    "opencode",
    "aider",
    "gemini",
    "ollama",
    "openai",
    "anthropic",
];

fn is_signing(permissions: &Value) -> bool {
    permissions == "write-all"
        || permissions["id-token"] == "write"
        || permissions["attestations"] == "write"
}

#[trace("NFR-011-M-1")]
#[test]
fn either_signing_permission_makes_a_signing_job() {
    for permissions in [
        json!("write-all"),
        json!({"id-token": "write"}),
        json!({"attestations": "write"}),
    ] {
        assert!(is_signing(&permissions), "{permissions}");
    }
    assert!(!is_signing(&json!({"contents": "write"})));
}

#[trace("NFR-011-M-1")]
#[test]
fn signing_jobs_use_only_the_decided_actions_and_name_no_agent_client() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut signing_jobs = BTreeSet::new();
    for entry in fs::read_dir(directory).expect("workflow directory") {
        let path = entry.expect("directory entry").path();
        let file = path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();
        let text = fs::read_to_string(&path).expect("workflow text");
        let workflow: Value = yaml_serde::from_str(&text).expect("workflow YAML");
        for (name, job) in workflow["jobs"].as_object().into_iter().flatten() {
            let permissions = if job["permissions"].is_null() {
                &workflow["permissions"]
            } else {
                &job["permissions"]
            };
            if !is_signing(permissions) {
                continue;
            }
            let key = format!("{file}: {name}");
            signing_jobs.insert(key.clone());
            let steps = job["steps"].as_array().into_iter().flatten();
            for step in std::iter::once(job).chain(steps) {
                if let Some(reference) = step["uses"].as_str() {
                    let action = reference.split('@').next().unwrap_or(reference);
                    assert!(
                        ACTIONS.contains(&action) || (key.as_str(), action) == FIXTURE_SIGNER,
                        "{file}: {name} uses an action outside the decided list: {reference}"
                    );
                }
                if let Some(script) = step["run"].as_str() {
                    let script = script.to_ascii_lowercase();
                    for client in AGENT_CLIENTS {
                        assert!(
                            !script.contains(client),
                            "{file}: {name} names an agent client: {client}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(
        signing_jobs.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "change-receipt.yml: record",
            "ea-106-live.yml: sign-public-good",
            "release-attestation.yml: attest",
            "release-attestation.yml: package",
            "tag-receipt-push.yml: receipt",
            "tag-receipt.yml: record",
        ],
        "the signing jobs are not the decided ones"
    );
}
