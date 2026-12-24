// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Accepted and refused signatures through the `signature-verify` command.
//!
//! `selftest-tests.txt` ships tests of this target to users (FR-118), so the
//! target links no library code, reads no source path and needs only `git` and
//! `ssh-keygen`. The other tests of the command are in `signature_verify_cli`.

use ix_trace_rs::trace;

#[cfg(unix)]
#[path = "support/fault_check.rs"]
mod fault_check;
#[path = "support/signature_fixture.rs"]
mod signature_fixture;

use signature_fixture::{fixture, git, plain_commit, rewrite, signed_commit, signed_tag, status};

#[test]
#[trace("FR-036-AC-1", "FR-036-AC-15", "FR-036-CON-1")]
fn tc_250_valid_commit_and_tag_are_signed_valid() {
    let fixture = fixture();
    let id = signed_commit(&fixture, "a", "signed by a");
    signed_tag(&fixture, "a", "v-valid");
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "signed_valid");
    assert_eq!(commit["kind"], "commit");
    assert_eq!(commit["verified_commit_id"], id);
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("a"));
    assert!(commit.get("reason").is_none());
    let tag = status(&fixture, "v-valid", "tag");
    assert_eq!(tag["status"], "signed_valid");
    assert_eq!(tag["kind"], "tag");
    assert!(tag.get("key_fingerprint").is_none());
    // A branch name resolves like an id.
    assert_eq!(status(&fixture, "main", "commit")["status"], "signed_valid");
}

#[test]
#[trace("FR-036-AC-2")]
fn tc_251_unsigned_commit_and_tag_are_unsigned() {
    let fixture = fixture();
    let id = plain_commit(&fixture, "plain");
    git(
        &fixture.repo(),
        None,
        &["tag", "-a", "-m", "plain tag", "v-plain"],
    );
    let commit = status(&fixture, &id, "commit");
    assert_eq!(commit["status"], "unsigned");
    assert!(commit.get("reason").is_none());
    assert!(commit.get("key_fingerprint").is_none());
    let tag = status(&fixture, "v-plain", "tag");
    assert_eq!(tag["status"], "unsigned");
    assert!(tag.get("reason").is_none());
}

#[test]
#[trace("FR-036-AC-3", "FR-036-AC-15")]
fn tc_252_unlisted_key_is_untrusted_and_altered_objects_are_bad() {
    let fixture = fixture();
    let untrusted = signed_commit(&fixture, "b", "signed by b");
    signed_tag(&fixture, "b", "v-untrusted");
    let commit = status(&fixture, &untrusted, "commit");
    assert_eq!(commit["status"], "signed_untrusted");
    assert_eq!(commit["verified_commit_id"], untrusted);
    assert_eq!(commit["key_fingerprint"], fixture.fingerprint("b"));
    assert_eq!(
        status(&fixture, "v-untrusted", "tag")["status"],
        "signed_untrusted"
    );

    let good = signed_commit(&fixture, "a", "signed by a");
    let altered = rewrite(&fixture, "commit", &good, |o| {
        o.replace("signed by a", "signed by x")
    });
    let bad_commit = status(&fixture, &altered, "commit");
    assert_eq!(bad_commit["status"], "signed_bad");
    assert_eq!(bad_commit["verified_commit_id"], altered);
    signed_tag(&fixture, "a", "v-altered");
    let altered_tag = rewrite(&fixture, "tag", "v-altered", |o| {
        o.replace("tag message", "tag messagf")
    });
    assert_eq!(
        status(&fixture, &altered_tag, "tag")["status"],
        "signed_bad"
    );
}

#[cfg(unix)]
#[test]
#[trace("FR-122-AC-5")]
fn a_signed_verdict_on_an_unsigned_commit_fails_the_signature_check() {
    fault_check::require_failure(
        &signature_fixture::installed_program::path(),
        "tc_251_unsigned_commit_and_tag_are_unsigned",
        r#"left: String("signed_valid")"#,
        r#"out=$("$REAL" "$@")
code=$?
altered=$(printf '%s\n' "$out" | sed 's/"status":"unsigned"/"status":"signed_valid"/') || altered=
printf '%s\n' "${altered:-$out}"
exit $code"#,
    );
}
