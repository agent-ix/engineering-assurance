// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Who `offline-verify` (FR-114) takes as a signer: the second signature of an
//! approval tag (FR-098) and the enrolled key of a Signet response. Everything
//! is fictional and signed in the test process.

#[path = "support/offline_evidence.rs"]
#[allow(dead_code, reason = "each test binary uses its own part")]
mod offline_evidence;
#[path = "support/offline_fixture.rs"]
#[allow(dead_code, reason = "each test binary uses its own part")]
mod offline_fixture;
#[path = "support/offline_ssh_key.rs"]
#[allow(dead_code, reason = "each test binary uses its own part")]
mod offline_ssh_key;

use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

use engineering_assurance::second_signature::{
    SECOND_SIGNATURE_NAMESPACE, append_carrier, carrier_value,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

use offline_evidence::{Evidence, tag_check};
use offline_fixture::tag_payload;
use offline_ssh_key::TestKey;

/// The exit status of one check and the result in its slot.
fn verify(check: &Value) -> (Option<i32>, Value) {
    let request = json!({ "protocol": "portable-evidence-check/v1", "checks": [check] });
    let mut child = Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["offline-verify", "--request", "-"])
        .env("PATH", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the command starts");
    child
        .stdin
        .take()
        .expect("piped input")
        .write_all(request.to_string().as_bytes())
        .expect("the command reads its request");
    let output = child.wait_with_output().expect("the command ends");
    let line: Value = serde_json::from_slice(&output.stdout).expect("result is JSON");
    let result = line["checks"][0]["outcome"]["result"].clone();
    (output.status.code(), result)
}

/// The status of an approval tag with a second signature that `signer` made
/// over the payload after `change`, checked against these allowed signers.
fn second_status(
    evidence: &Evidence,
    name: &str,
    signer: &TestKey,
    change: impl Fn(&str) -> String,
    allowed_signers: &str,
) -> (Option<i32>, Value) {
    let payload = tag_payload(name, &evidence.base, "REC-1", "sha256:one");
    let signature = signer.sign(SECOND_SIGNATURE_NAMESPACE, change(&payload).as_bytes());
    let value = carrier_value(&signature).expect("carrier value");
    let carried = append_carrier(&payload, &value).expect("payload with its carrier");
    evidence
        .repository
        .tag(name, &evidence.signed_tag(&carried));
    let mut check = tag_check(evidence, "second", name);
    let signers = evidence.write(&format!("{name}-signers"), allowed_signers.as_bytes());
    check["trust"]["allowed_signers_path"] = json!(signers);
    let (code, result) = verify(&check);
    (code, result["status"].clone())
}

#[test]
#[trace("FR-114-AC-2", "FR-098-AC-2", "FR-098-AC-4", "FR-098-AC-5")]
fn a_second_signature_counts_only_as_made_by_another_key_of_the_principal() {
    let evidence = Evidence::new();
    let second = TestKey::ed25519(2);
    let first_line = format!("alice {}\n", evidence.key.public_line());
    let listed = format!("{first_line}alice {}\n", second.public_line());
    let of_another = format!("{first_line}bob {}\n", second.public_line());
    let as_written = str::to_owned;
    let another_date = |payload: &str| payload.replacen(" +0000\n", " +0100\n", 1);
    let bad = (Some(1), json!("second_signature_bad"));

    assert_eq!(
        second_status(&evidence, "listed", &second, as_written, &listed),
        (Some(0), json!("approved"))
    );
    assert_eq!(
        second_status(&evidence, "other-payload", &second, another_date, &listed),
        bad
    );
    assert_eq!(
        second_status(&evidence, "other-person", &second, as_written, &of_another),
        bad
    );
    assert_eq!(
        second_status(&evidence, "not-listed", &second, as_written, &first_line),
        bad
    );
    assert_eq!(
        second_status(&evidence, "same-key", &evidence.key, as_written, &listed),
        bad
    );
}

#[test]
#[trace("FR-114-AC-5")]
fn a_signet_response_is_signed_by_a_key_of_the_allowed_signers_file() {
    let evidence = Evidence::new();
    let check = evidence.response(&evidence.key, &evidence.key);
    let (code, result) = verify(&check);
    assert_eq!((code, &result["grade"]), (Some(0), &json!("approved")));

    // The record still names the fingerprint of the signing key; its signer
    // line, in both policy files, holds another key.
    let policy = evidence.root.join("signet-policy");
    let (key, other) = (
        evidence.key.public_line(),
        TestKey::ed25519(9).public_line(),
    );
    for name in ["allowed-signers", "trusted-signer.json"] {
        let path = policy.join(name);
        let text = fs::read_to_string(&path).expect("policy file");
        assert!(text.contains(&key), "{name}");
        fs::write(&path, text.replace(&key, &other)).expect("changed policy file");
    }
    let (code, result) = verify(&check);
    assert_eq!((code, &result["grade"]), (Some(1), &json!("untrusted")));
}
