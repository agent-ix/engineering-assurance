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
#[cfg(unix)]
#[path = "support/fault_check.rs"]
mod fault_check;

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

#[cfg(unix)]
#[test]
#[trace("FR-122-AC-5")]
fn an_approval_of_the_wrong_record_fails_the_approval_check() {
    fault_check::require_failure(
        &approval_fixture::installed_program::path(),
        "tc_318_a_digest_differing_by_one_character_is_the_wrong_record",
        r#"left: String("approved")"#,
        r#"out=$("$REAL" "$@")
code=$?
altered=$(printf '%s\n' "$out" | sed 's/"status":"wrong_record"/"status":"approved"/') || altered=
printf '%s\n' "${altered:-$out}"
exit $code"#,
    );
}

/// Installs this test executable as a runner and lets the program run one of
/// the tests above, as it does for a user.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[trace("FR-118-AC-4", "FR-118-AC-13")]
fn selftest_runs_a_listed_test_of_this_target_against_the_started_program() {
    use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

    use approval_fixture::installed_program;
    use serde_json::Value;

    const TEST: &str = "tc_316_a_bound_signed_tag_with_a_meaning_is_approved";
    let program = installed_program::path();
    let runner = env::current_exe().expect("this test executable");
    // Beside the executable, so that a hard link can install it.
    let folder = tempfile::tempdir_in(runner.parent().expect("folder")).expect("folder");
    let version = Command::new(&program)
        .arg("--version")
        .output()
        .expect("the program under test starts");
    let version = String::from_utf8(version.stdout).expect("utf-8");
    let version = version.strip_suffix('\n').expect("one line");
    let release = version.rsplit(' ').next().expect("version number");
    let runners = folder.path().join(format!(
        "cache/engineering-assurance/selftest/v{release}/x86_64-unknown-linux-gnu"
    ));
    fs::create_dir_all(&runners).expect("runner folder");
    fs::hard_link(&runner, runners.join("approval_verify_command")).expect("install the runner");

    // Another program of the same name is first on PATH.
    let other = folder.path().join("other");
    fs::create_dir(&other).expect("folder");
    let started = folder.path().join("other-program-started");
    let decoy = other.join("engineering-assurance");
    fs::write(
        &decoy,
        format!("#!/bin/sh\n: > '{}'\nexit 9\n", started.display()),
    )
    .expect("other program");
    fs::set_permissions(&decoy, fs::Permissions::from_mode(0o755)).expect("mode");
    let search = env::join_paths(
        [other]
            .into_iter()
            .chain(env::split_paths(&env::var_os("PATH").expect("PATH"))),
    )
    .expect("PATH");

    let record = folder.path().join("record.json");
    let output = Command::new(&program)
        .args(["selftest", "--run", "--case", TEST, "--out"])
        .arg(&record)
        .current_dir(folder.path())
        .env("PATH", search)
        .env("EA_SELFTEST_CACHE_DIR", folder.path().join("cache"))
        .output()
        .expect("the program under test starts");
    let written = fs::read(&record).unwrap_or_else(|error| panic!("{error}: {output:?}"));
    let record: Value = serde_json::from_slice(&written).expect("record");
    assert_eq!(output.status.code(), Some(0), "{record}");
    assert_eq!(record["toolVersion"], version);
    assert_eq!(record["results"][0]["id"], TEST);
    assert_eq!(record["results"][0]["status"], "pass", "{record}");
    assert_eq!(
        record["results"][0]["criteria"],
        json!(["FR-041-AC-1", "FR-041-CON-1", "FR-041-AC-11"])
    );
    assert_eq!(record["results"].as_array().map(Vec::len), Some(1));
    assert!(!started.exists(), "another program was tested");
}
