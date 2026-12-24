// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Accepted and refused releases through the `release-verify` command.
//!
//! `selftest-tests.txt` ships tests of this target to users (FR-118), so the
//! target links no library code, reads no source path and needs only `git` and
//! `ssh-keygen`. The other tests of the command are in `release_verify_cli`.

use ix_trace_rs::trace;
use serde_json::json;

#[cfg(unix)]
#[path = "support/fault_check.rs"]
mod fault_check;
#[path = "support/release_fixture.rs"]
mod release_fixture;

use release_fixture::{
    ALICE, RECORD_PATH, Release, SNAPSHOT_PATH, assert_not_released, commit_baseline, digest_at,
    fixture, git, message, reasons, rewrite_tag, sign, standard, verdict,
};

#[test]
#[trace("FR-047-AC-1", "FR-047-AC-25", "FR-051-AC-1")]
fn tc_380_a_signed_release_of_the_parent_commit_is_released() {
    let fixture = fixture();
    let (baseline, release_commit) = standard(&fixture);
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "released", "{result}");
    assert_eq!(result["reasons"], json!([]));
    assert_eq!(result["approver"], ALICE);
    assert_eq!(result["meaning"], json!(["approved for release"]));
    assert_eq!(result["signed_at_source"], "tagger_date");
    assert!(
        result["signed_at"]
            .as_str()
            .is_some_and(|t| t.ends_with('Z'))
    );
    assert_eq!(
        result["release"],
        json!({
            "id": "REL-1",
            "name": "Release one",
            "snapshot_path": SNAPSHOT_PATH,
            "snapshot_contents": "not_read"
        })
    );
    assert_eq!(result["baseline_commit"], baseline);
    assert_eq!(result["release_commit"], release_commit);
    assert!(result.get("baseline").is_none(), "{result}");
    assert!(result.get("absent_items").is_none(), "{result}");
    assert_eq!(
        result["accepted_anomalies"],
        json!(["minor cosmetic defect"])
    );
    assert_eq!(result["approval"]["status"], "approved");
    // The tag's tree is the baseline plus the record and the snapshot only.
    let changed = git(
        &fixture.repo(),
        None,
        &["diff-tree", "-r", "--name-only", &baseline, "v1^{commit}"],
    );
    let mut paths: Vec<&str> = changed.lines().collect();
    paths.sort_unstable();
    assert_eq!(paths, [RECORD_PATH, SNAPSHOT_PATH]);
}

#[test]
#[trace("FR-047-AC-3")]
fn tc_382_a_mapped_signer_who_is_not_the_decision_owner_does_not_release() {
    let fixture = fixture();
    let baseline = commit_baseline(&fixture, &[]);
    let release = Release::standard(&baseline).commit(&fixture);
    let digest = digest_at(&fixture, &release);
    sign(&fixture, "m", "v1", &release, &message(&digest));
    let result = verdict(&fixture, "v1");
    assert_eq!(result["status"], "not_released", "{result}");
    assert_eq!(reasons(&result), ["decision_owner_mismatch"]);
    assert_eq!(result["approval"]["approver"], "mallory@example.test");
    assert!(result.get("release").is_none());
}

#[test]
#[trace("FR-047-AC-4")]
fn tc_385_a_tag_edited_after_signing_is_signed_bad() {
    let fixture = fixture();
    standard(&fixture);
    rewrite_tag(&fixture, "v1", |object| {
        object.replace("approved for release", "approved for something else")
    });
    let result = verdict(&fixture, "v1");
    assert_not_released(&result, &["signed_bad"]);
    assert_eq!(result["approval"]["status"], "signed_bad");
}

#[cfg(unix)]
#[test]
#[trace("FR-122-AC-5")]
fn a_release_by_the_wrong_signer_fails_the_release_check() {
    fault_check::require_failure(
        &release_fixture::installed_program::path(),
        "tc_382_a_mapped_signer_who_is_not_the_decision_owner_does_not_release",
        r#"left: String("released")"#,
        r#"out=$("$REAL" "$@")
code=$?
altered=$(printf '%s\n' "$out" | sed 's/"status":"not_released"/"status":"released"/') || altered=
printf '%s\n' "${altered:-$out}"
exit $code"#,
    );
}
