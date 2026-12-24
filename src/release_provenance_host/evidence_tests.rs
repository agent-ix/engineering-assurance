// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The signed role and test evidence of a GitLab release (FR-111) counts only
//! as its pinned principal signed it. The project, people and keys are
//! fictional.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "in a test, a panic IS the failure report; the production lints stand"
)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use engineering_assurance::{
    approval_gate::{AccountRef, POLICY_PROTOCOL, RolePolicy},
    attestation_signing::{STATEMENT_V1_TYPE, SubjectV1},
    attestation_verify::TEST_RESULT_PREDICATE,
    release_provenance::ProviderRunAssertion,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

use super::{OfflineReleaseExpectations, verify_gitlab_role_evidence, verify_gitlab_test_evidence};

const PRINCIPAL: &str = "alice";
const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ROLE_NAMESPACE: &str = "provider-role-approval-v1";
const TEST_NAMESPACE: &str = "provider-test-evidence-v1";

/// Two keys, of which the allowed-signers file lists the first.
struct Keys {
    directory: tempfile::TempDir,
    allowed_signers: PathBuf,
}

impl Keys {
    fn new() -> Self {
        let directory = tempfile::tempdir().expect("temporary directory");
        for name in ["listed", "other"] {
            let output = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(directory.path().join(name))
                .output()
                .expect("ssh-keygen starts");
            assert!(output.status.success(), "{output:?}");
        }
        let public = fs::read_to_string(directory.path().join("listed.pub")).expect("public key");
        let allowed_signers = directory.path().join("allowed-signers");
        fs::write(&allowed_signers, format!("{PRINCIPAL} {public}")).expect("allowed signers");
        Self {
            directory,
            allowed_signers,
        }
    }

    fn sign(&self, key: &str, namespace: &str, record: &Value) -> String {
        let payload = self.write(record);
        let output = Command::new("ssh-keygen")
            .args(["-Y", "sign", "-n", namespace, "-f"])
            .arg(self.directory.path().join(key))
            .arg(&payload)
            .output()
            .expect("ssh-keygen starts");
        assert!(output.status.success(), "{output:?}");
        let signature = payload.with_extension("json.sig");
        let text = fs::read_to_string(&signature).expect("signature");
        fs::remove_file(signature).expect("the next signature has the same path");
        text
    }

    /// Writes the RFC 8785 bytes of `record`.
    fn write(&self, record: &Value) -> PathBuf {
        let path = self.directory.path().join("record.json");
        let bytes = serde_json_canonicalizer::to_vec(record).expect("canonical JSON");
        fs::write(&path, bytes).expect("record file");
        path
    }
}

fn run() -> ProviderRunAssertion {
    ProviderRunAssertion {
        issuer: "fictional-issuer".to_owned(),
        audience: "fictional-audience".to_owned(),
        project_id: "42".to_owned(),
        project_path: "fictional/project".to_owned(),
        commit_sha: COMMIT.to_owned(),
        ref_path: "refs/tags/v1.0.0".to_owned(),
        ref_protected: true,
        pipeline_id: "501".to_owned(),
        job_id: "7001".to_owned(),
        jti: "fictional-token".to_owned(),
        config_uri: "fictional-configuration".to_owned(),
        config_sha: COMMIT.to_owned(),
        issued_at: 1,
        admitted_at: 1,
    }
}

/// The members that bind a record of this protocol to the run.
fn bound(protocol: &str) -> Value {
    json!({
        "protocol": protocol,
        "project_id": "42",
        "project_path": "fictional/project",
        "commit_sha": COMMIT,
        "pipeline_id": "501",
        "job_id": "7001",
        "jti": "fictional-token"
    })
}

fn role_evidence_is_taken(
    keys: &Keys,
    key: &str,
    namespace: &str,
    change: impl Fn(&mut Value),
) -> bool {
    let mut approval = json!({
        "principal": PRINCIPAL,
        "role": "release",
        "meaning": "approved",
        "timestamp": "2026-01-01T00:00:00Z",
        "change_reference": "fictional-change-1"
    });
    let mut signed = bound("provider-role-evidence/v1");
    signed["approval"] = approval.clone();
    approval["signature"] = json!(keys.sign(key, namespace, &signed));
    change(&mut approval);
    let mut record = bound("provider-role-evidence/v1");
    record["approvals"] = json!([approval]);
    let policy = RolePolicy {
        protocol: POLICY_PROTOCOL.to_owned(),
        required_roles: vec!["release".to_owned()],
        individuals: [(
            "alice".to_owned(),
            vec![AccountRef {
                source: "provider-local".to_owned(),
                id: PRINCIPAL.to_owned(),
            }],
        )]
        .into(),
        roles: [("release".to_owned(), vec!["alice".to_owned()])].into(),
        agents: vec![],
    };
    let approving = [(
        "release".to_owned(),
        vec!["approved".to_owned()].try_into().expect("one meaning"),
    )]
    .into();
    verify_gitlab_role_evidence(
        &keys.write(&record),
        &keys.allowed_signers,
        &policy,
        &approving,
        &run(),
    )
    .is_ok()
}

fn test_evidence_is_taken(
    keys: &Keys,
    key: &str,
    namespace: &str,
    change: impl Fn(&mut Value),
) -> bool {
    let digest = "b".repeat(64);
    let mut record = bound("provider-test-evidence/v1");
    record["principal"] = json!(PRINCIPAL);
    record["statement"] = json!({
        "_type": STATEMENT_V1_TYPE,
        "subject": [{ "name": "one.tar.gz", "digest": { "sha256": digest } }],
        "predicateType": TEST_RESULT_PREDICATE,
        "predicate": { "result": "PASSED", "failedTests": [], "warnedTests": [] }
    });
    record["signature"] = json!(keys.sign(key, namespace, &record));
    change(&mut record);
    let expected = OfflineReleaseExpectations {
        commit_sha: COMMIT.to_owned(),
        artifact_subjects: vec![SubjectV1 {
            name: "one.tar.gz".to_owned(),
            digest: [("sha256".to_owned(), digest)].into(),
        }],
    };
    let path = keys.write(&record);
    let signers: &Path = &keys.allowed_signers;
    verify_gitlab_test_evidence(&path, signers, PRINCIPAL, &run(), &expected).is_ok()
}

#[test]
#[trace("FR-111-AC-4")]
fn role_evidence_counts_only_as_its_principal_signed_it() {
    let keys = Keys::new();
    let taken = |key, namespace, change: fn(&mut Value)| {
        role_evidence_is_taken(&keys, key, namespace, change)
    };
    assert!(taken("listed", ROLE_NAMESPACE, |_| {}));
    assert!(!taken("other", ROLE_NAMESPACE, |_| {}), "another key");
    assert!(!taken("listed", TEST_NAMESPACE, |_| {}), "another purpose");
    assert!(
        !taken("listed", ROLE_NAMESPACE, |approval| {
            approval["change_reference"] = json!("fictional-change-2");
        }),
        "a member changed after signing"
    );
}

#[test]
#[trace("FR-111-AC-4")]
fn test_evidence_counts_only_as_its_principal_signed_it() {
    let keys = Keys::new();
    let taken = |key, namespace, change: fn(&mut Value)| {
        test_evidence_is_taken(&keys, key, namespace, change)
    };
    assert!(taken("listed", TEST_NAMESPACE, |_| {}));
    assert!(!taken("other", TEST_NAMESPACE, |_| {}), "another key");
    assert!(!taken("listed", ROLE_NAMESPACE, |_| {}), "another purpose");
    assert!(
        !taken("listed", TEST_NAMESPACE, |record| {
            record["statement"]["predicate"]["passedTests"] = json!(["fictional"]);
        }),
        "a member changed after signing"
    );
}
