// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The policy files a verdict rests on: a policy that is read is read the same
//! way however its JSON is written.

#![no_main]

use std::sync::LazyLock;

use engineering_assurance::{
    approval_gate::parse_policy,
    attestation_signing::WorkflowIdentityDocument,
    change_gate::Policy,
    signature_grade::{PolicyDocument, VerifierPolicy},
    tag_receipt::TagReceiptPolicy,
};
use engineering_assurance_fuzz::edited;
use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};

static POLICIES: LazyLock<[Vec<u8>; 5]> = LazyLock::new(|| {
    [
        json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": { "alice": [{ "source": "github", "id": "123" }] },
            "roles": { "engineer": ["alice"] },
            "agents": []
        }),
        json!({
            "protocol": "engineering-assurance.workflow-identities/v1",
            "identities": [{
                "role": "execution_observer",
                "issuer": engineering_assurance::identifiers::GITHUB_ACTIONS_ISSUER,
                "repository": "fictional/product",
                "workflow_path": ".github/workflows/observe.yml",
                "ref": "refs/heads/main"
            }]
        }),
        json!({ "rules": [{ "prefix": "src/", "check": "fictional", "app_id": 7 }] }),
        json!({
            "protocol": "engineering-assurance.verifier-policy/v1",
            "default_rule": {
                "accepted_key_types": ["ed25519"],
                "minimum_tier": "classical_256",
                "require_post_quantum": false
            }
        }),
        json!({ "tag_receipts": { "prefixes": ["a-"], "accepted_tags": [] } }),
    ]
    .map(|policy| policy.to_string().into_bytes())
});

/// Reads `policy` as written and as reformatted JSON; both reads must agree.
fn check<T: PartialEq + std::fmt::Debug>(policy: &[u8], read: impl Fn(&[u8]) -> Option<T>) {
    if let Some(as_written) = read(policy) {
        let value: Value = serde_json::from_slice(policy).expect("a read policy is JSON");
        let pretty = serde_json::to_vec_pretty(&value).expect("JSON");
        assert_eq!(read(&pretty), Some(as_written));
    }
}

fuzz_target!(|input: &[u8]| {
    let Some((which, input)) = input.split_first() else {
        return;
    };
    let policy = edited(&POLICIES[usize::from(*which) % POLICIES.len()], input);
    check(&policy, |bytes| parse_policy(bytes).ok());
    check(&policy, |bytes| WorkflowIdentityDocument::parse(bytes).ok());
    check(&policy, |bytes| {
        TagReceiptPolicy::from_receipt_policy(bytes).ok()
    });
    check(&policy, |bytes| Policy::parse(bytes).ok().map(|_| ()));
    check(&policy, |bytes| {
        let document: PolicyDocument = serde_json::from_slice(bytes).ok()?;
        VerifierPolicy::try_from_document(document, String::new()).ok()
    });
});
