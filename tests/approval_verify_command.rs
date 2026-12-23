// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Accepted and refused approvals through the `approval-verify` command.
//!
//! `selftest-tests.txt` ships tests of this target to users (FR-118), so the
//! target links no library code, reads no source path and needs only `git` and
//! `ssh-keygen`. The other tests of the command are in `approval_verify_cli`.

use ix_trace_rs::trace;
use serde_json::json;

#[path = "support/approval_fixture.rs"]
mod approval_fixture;

use approval_fixture::{
    ALICE, DIGEST, RECORD_ID, approval, fixture, good_message, rewrite_tag, signed_tag, status,
};

#[test]
#[trace("FR-041-AC-1", "FR-041-CON-1", "FR-041-AC-11")]
fn tc_316_a_bound_signed_tag_with_a_meaning_is_approved() {
    let fixture = fixture();
    let message = approval(&[
        &format!("Approved-Record-Id: {RECORD_ID}"),
        &format!("Approved-Record-Digest: {DIGEST}"),
        "Signed-off-meaning: reviewed",
        "Signed-off-meaning: approved for release",
    ]);
    signed_tag(&fixture, "a", "v-approved", &message);
    for name in ["v-approved", "refs/tags/v-approved"] {
        let approved = status(&fixture, name);
        assert_eq!(approved["status"], "approved", "{approved}");
        assert_eq!(approved["approver"], ALICE);
        assert_eq!(
            approved["meaning"],
            json!(["reviewed", "approved for release"])
        );
        assert_eq!(approved["signature_kind"], "ssh");
        assert_eq!(approved["tag"], "v-approved");
        assert_eq!(approved["record_id"], RECORD_ID);
        assert_eq!(approved["record_digest"], DIGEST);
        assert_eq!(
            approved["binding"],
            json!({"record_id": "match", "record_digest": "match"})
        );
        assert_eq!(approved["signature"]["status"], "signed_valid");
        assert!(approved["signature"].get("protocol").is_none());
        assert!(approved.get("reason").is_none());
    }
}

#[test]
#[trace("FR-041-AC-2")]
fn tc_318_a_digest_differing_by_one_character_is_the_wrong_record() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "a",
        "v-digest",
        &good_message().replace(DIGEST, "sha256:0123456789abcdee"),
    );
    let wrong = status(&fixture, "v-digest");
    assert_eq!(wrong["status"], "wrong_record");
    assert_eq!(
        wrong["binding"],
        json!({"record_id": "match", "record_digest": "mismatch"})
    );
    assert!(wrong.get("approver").is_none());
    assert!(wrong.get("meaning").is_none());
    assert!(wrong.get("signature_kind").is_none());
    // A tag edited after signing is not the signed tag.
    signed_tag(&fixture, "a", "v-tampered", &good_message());
    rewrite_tag(&fixture, "v-tampered", |o| o.replace(DIGEST, "sha256:0"));
    let tampered = status(&fixture, "v-tampered");
    assert_eq!(tampered["status"], "signed_bad", "{tampered}");
    assert_eq!(tampered["binding"]["record_digest"], "mismatch");
    assert!(tampered.get("approver").is_none(), "{tampered}");
    assert!(tampered.get("meaning").is_none(), "{tampered}");
    assert!(tampered.get("signature_kind").is_none(), "{tampered}");
}

#[test]
#[trace("FR-041-AC-4")]
fn tc_320_a_good_signature_by_an_unlisted_key_is_an_untrusted_signer() {
    let fixture = fixture();
    signed_tag(
        &fixture,
        "b",
        "v-untrusted",
        &format!("{}\nSigning-Gesture: agent_confirm", good_message()),
    );
    let untrusted = status(&fixture, "v-untrusted");
    assert_eq!(untrusted["status"], "untrusted_signer", "{untrusted}");
    assert!(untrusted.get("gesture").is_none(), "{untrusted}");
    assert!(untrusted.get("approver").is_none());
    assert_eq!(untrusted["signature"]["status"], "signed_untrusted");
    assert_eq!(untrusted["signature"]["signer"]["mapping"], "unmapped");
    assert_eq!(
        untrusted["binding"],
        json!({"record_id": "match", "record_digest": "match"})
    );
}
