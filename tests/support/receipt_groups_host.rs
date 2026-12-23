// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The online commands that read a receipt note, over notes that hold more
//! than one receipt. The bundles are signed by a fictional Sigstore instance.

use std::{collections::BTreeSet, fs};

use engineering_assurance::{
    attestation_signing::{SourceWorkflowPolicy, TransparencyRequirement, WorkflowIdentityPolicy},
    receipt::{
        RECEIPT_NOTES_REF, ReceiptBundleSet, ReceiptCheckState, ReceiptStatus, ReceiptVerifyResult,
        RefusedGroup, UnverifiableReason,
    },
};
use ix_trace_rs::trace;
use serde_json::json;

use super::{
    MissingRequest, ReceiptHostError, SetupFailure, VerificationSetup, VerifyRequest, git_output,
    receipt_state_for_commit, store_note_bytes, verify_groups_for_commit,
};
use crate::{
    github_trust_root_host::verifier_from,
    offline_evidence::{Evidence, damaged},
    offline_fixture::ISSUER,
    offline_git::LocalRepository,
    offline_verify_host,
};

const PROJECT: &str = "fictional/project";
const OLDER: &str = "2026-01-01T00:00:00Z";
const NEWER: &str = "2026-01-02T00:00:00Z";

fn setup(evidence: &Evidence) -> VerificationSetup {
    let signer = WorkflowIdentityPolicy {
        repository: "fictional/tooling".to_owned(),
        workflow_path: ".github/workflows/attest.yml".to_owned(),
        references: BTreeSet::from(["refs/tags/v1".to_owned()]),
        reference_prefixes: BTreeSet::new(),
        issuer: ISSUER.to_owned(),
        transparency: TransparencyRequirement::TimestampOnly,
    };
    let root = fs::read_to_string(&evidence.trusted_root).expect("trusted root");
    let verifier = verifier_from(TransparencyRequirement::TimestampOnly, &|| {
        Ok(sigstore_verify::trust_root::TrustedRoot::from_json(&root).expect("root is valid"))
    });
    VerificationSetup {
        receipt_signer: signer.clone(),
        receipt_source: SourceWorkflowPolicy {
            repository: PROJECT.to_owned(),
            workflow_path: ".github/workflows/main.yml".to_owned(),
            event: "push".to_owned(),
            source_ref: Some("refs/heads/main".to_owned()),
            source_ref_prefix: None,
        },
        approval_signer: signer,
        role_policy: serde_json::from_value(json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": {"alice": [{"source": "github", "id": "123"}]},
            "roles": {"engineer": ["alice"]},
            "agents": []
        }))
        .expect("role policy"),
        private_destination: "fictional/records".to_owned(),
        verifier: verifier.expect("verifier"),
    }
}

fn request(evidence: &Evidence) -> VerifyRequest {
    serde_json::from_value(json!({
        "protocol": super::VERIFY_REQUEST_PROTOCOL,
        "repository": evidence.repository.path,
        "github_repository": PROJECT,
        "base_branch": "main",
        "commit": evidence.merged,
        "merged_pull_request": "fictional/project#1",
        "receipt_signer_repository": "fictional/tooling",
        "receipt_signer_workflow_path": ".github/workflows/attest.yml",
        "receipt_signer_ref": "refs/tags/v1",
        "approval_signer_repository": "fictional/tooling",
        "approval_signer_workflow_path": ".github/workflows/attest.yml",
        "approval_signer_ref": "refs/tags/v1"
    }))
    .expect("verify request")
}

fn missing_request(evidence: &Evidence) -> MissingRequest {
    serde_json::from_value(json!({
        "protocol": "unused",
        "repository": evidence.repository.path,
        "github_repository": PROJECT,
        "base_branch": "main",
        "receipt_signer_repository": "fictional/tooling",
        "receipt_signer_workflow_path": ".github/workflows/attest.yml",
        "receipt_signer_ref": "refs/tags/v1",
        "approval_signer_repository": "fictional/tooling",
        "approval_signer_workflow_path": ".github/workflows/attest.yml",
        "approval_signer_ref": "refs/tags/v1",
        "merged_pull_requests": {}
    }))
    .expect("missing request")
}

/// What `receipt-verify`, `receipt-missing` and `receipt-note` say of `lines`
/// as the note of the merged commit.
fn routes(
    evidence: &Evidence,
    lines: &[&str],
) -> (
    ReceiptVerifyResult,
    ReceiptCheckState,
    Result<bool, &'static str>,
) {
    evidence.note_receipts(&evidence.merged, lines);
    let setup = setup(evidence);
    let request = request(evidence);
    let repository = &evidence.repository.path;
    let show = [
        "notes",
        "--ref",
        RECEIPT_NOTES_REF,
        "show",
        &evidence.merged,
    ];
    let Ok(note) = git_output(repository, &show) else {
        panic!("the note is readable");
    };
    let groups = ReceiptBundleSet::parse_note_groups(&note).expect("note is readable");
    let verified = ReceiptVerifyResult::new(verify_groups_for_commit(
        &request,
        &evidence.merged,
        &groups,
        &setup,
    ));
    let stored = store_note_bytes(repository, &evidence.merged, b"another\n", |groups| {
        verify_groups_for_commit(&request, &evidence.merged, groups, &setup)
            .map(|verdict| verdict.status)
            .map_err(|_| None)
    });
    let unchanged = git_output(repository, &show);
    assert!(unchanged.is_ok_and(|after| after == note), "note changed");
    let loaded: Result<VerificationSetup, SetupFailure> = Ok(setup);
    let Ok(state) =
        receipt_state_for_commit(&missing_request(evidence), &evidence.merged, || &loaded)
    else {
        panic!("the state is known");
    };
    (verified, state, stored.map_err(|error| error.code()))
}

#[trace("FR-078-AC-8", "FR-078-AC-9", "FR-078-AC-12")]
#[test]
fn online_commands_use_the_receipt_the_note_holds() {
    let evidence = Evidence::new();
    let conflict = Err(ReceiptHostError::NoteConflict.code());
    for approved in [false, true] {
        let older = evidence.receipt_lines(&evidence.merged, OLDER, false, approved);
        let newer = evidence.receipt_lines(&evidence.merged, NEWER, false, approved);
        let note: Vec<&str> = older.iter().chain(&newer).map(String::as_str).collect();

        // Both receipts are sound, and these commands stop at the approvals:
        // they have no approval statement to compare.
        let (verified, state, stored) = routes(&evidence, &note);
        if approved {
            assert_eq!(verified.status, ReceiptStatus::ApprovalsMismatch);
            assert_eq!(state, ReceiptCheckState::InvalidReceipt);
        } else {
            let reason = UnverifiableReason::StatementsNotRetained;
            assert_eq!(verified, ReceiptVerifyResult::new(Err(reason)));
            assert_eq!(state, ReceiptCheckState::StatusUnknown);
        }
        assert_eq!(stored, conflict);

        for (line, status, time) in [
            (3, ReceiptStatus::SignatureInvalid, NEWER),
            (4, ReceiptStatus::SignatureInvalid, NEWER),
            (5, ReceiptStatus::UnverifiedGroup, NEWER),
            (2, ReceiptStatus::UnverifiedGroup, OLDER),
        ] {
            let altered = damaged(note[line]);
            let mut lines = note.clone();
            lines[line] = &altered;
            let (verified, state, stored) = routes(&evidence, &lines);
            let [group] = verified.refused_groups.as_slice() else {
                panic!("one refused group: {verified:?}");
            };
            assert_eq!(group.claimed_time.as_deref(), Some(time), "line {line}");
            assert_eq!(group.status, ReceiptStatus::SignatureInvalid, "line {line}");
            assert_eq!(verified.status, status, "line {line}");
            assert_eq!(state, ReceiptCheckState::InvalidReceipt);
            assert_eq!(stored, conflict);
        }
    }
}

/// The status and refused groups that `offline-verify`, which has the approval
/// statement, and `receipt-verify`, which has none, give the note `lines`. Both
/// refuse it in the same way, and `receipt-missing` calls the receipt invalid.
#[track_caller]
fn refused_by_both(evidence: &Evidence, lines: &[&str]) -> (ReceiptStatus, Vec<RefusedGroup>) {
    let trust = serde_json::from_value(evidence.receipt()["trust"].clone()).expect("trust");
    let (online, state, stored) = routes(evidence, lines);
    let Ok(repository) = LocalRepository::open(&evidence.repository.path) else {
        panic!("the repository opens");
    };
    let Ok(offline) = offline_verify_host::receipt(&repository, &trust, &mut Vec::new()) else {
        panic!("the trust inputs are readable");
    };
    assert_eq!(online, offline);
    assert_eq!(state, ReceiptCheckState::InvalidReceipt);
    assert_eq!(stored, Err(ReceiptHostError::NoteConflict.code()));
    (online.status, online.refused_groups)
}

#[trace("FR-078-AC-10", "FR-078-AC-12")]
#[test]
fn online_commands_refuse_one_of_two_receipts_of_one_time() {
    let evidence = Evidence::new();
    for approved in [false, true] {
        let passed = evidence.receipt_lines(&evidence.merged, NEWER, true, approved);
        let failed = evidence.receipt_lines(&evidence.merged, NEWER, false, approved);
        for line in [0, 1] {
            let altered = damaged(&failed[line]);
            let mut failed: Vec<&str> = failed.iter().map(String::as_str).collect();
            failed[line] = &altered;
            let passed: Vec<&str> = passed.iter().map(String::as_str).collect();
            for note in [
                [passed.clone(), failed.clone()].concat(),
                [failed, passed].concat(),
            ] {
                let (status, refused) = refused_by_both(&evidence, &note);
                assert_eq!(status, ReceiptStatus::SignatureInvalid);
                assert_eq!(refused.len(), 1, "{refused:?}");
            }
        }
    }
}

#[trace("FR-078-AC-10", "FR-078-AC-12")]
#[test]
fn online_commands_count_a_damaged_copy_of_a_statement_in_any_order() {
    let evidence = Evidence::new();
    for approved in [false, true] {
        // Both receipts name the same change record and test result.
        let older = evidence.receipt_lines(&evidence.merged, OLDER, true, approved);
        let newer = evidence.receipt_lines(&evidence.merged, NEWER, true, approved);
        for line in [0, 1] {
            let altered = damaged(&older[line]);
            let mut older: Vec<&str> = older.iter().map(String::as_str).collect();
            older[line] = &altered;
            let newer: Vec<&str> = newer.iter().map(String::as_str).collect();
            for note in [
                [older.clone(), newer.clone()].concat(),
                [newer, older].concat(),
            ] {
                let (status, refused) = refused_by_both(&evidence, &note);
                assert_eq!(status, ReceiptStatus::SignatureInvalid);
                let [group] = refused.as_slice() else {
                    panic!("one refused group: {refused:?}");
                };
                assert_eq!(group.claimed_time.as_deref(), Some(NEWER));
            }
        }
    }
}
