// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Opt-in public-good Sigstore verification run by the manual CI workflow.

use std::{env, fs};

use engineering_assurance::{
    approval_gate::parse_policy,
    approval_statement::{
        ApprovalStatementLookup, ApprovalStatementPublishOutcome, ApprovalStatementReadError,
        ApprovalStatementStatus, RetainedApprovalStatement, verify_approval_statements,
    },
    attestation_signing::{
        BundleVerifier, ExpectedSubject, SigstoreBundleVerifier, SubjectKind,
        TransparencyRequirement, VerificationFailure, VerificationStatus, WorkflowIdentityPolicy,
        git_object_sha256, verify_statement,
    },
    record_sink::sink::ApprovalStatementReader,
};
use ix_trace_rs::trace;

/// This live test is run only by `.github/workflows/ea-106-live.yml` after a
/// separate OIDC-enabled job signs the fixture through the public-good service.
#[tokio::test]
#[trace("FR-066-AC-8")]
#[ignore = "manual workflow_dispatch public-good Sigstore integration"]
async fn verifies_public_good_sigstore_bundle_and_artifact_digest() {
    let payload_path = env::var("EA_LIVE_PAYLOAD_PATH").expect("payload path is configured");
    let bundle_path = env::var("EA_LIVE_BUNDLE_PATH").expect("bundle path is configured");
    let expected_digest =
        env::var("EA_LIVE_SHA256").expect("expected artifact digest is configured");
    let payload = fs::read(payload_path).expect("signed statement payload is available");
    let bundle = fs::read_to_string(bundle_path).expect("public-good bundle is available");
    let trusted_root = sigstore_verify::trust_root::TrustedRoot::production()
        .await
        .expect("public-good trusted root is available");
    let verifier = SigstoreBundleVerifier::new(&trusted_root)
        .expect("Sigstore verifier accepts the public-good root");
    let policy = WorkflowIdentityPolicy {
        repository: "agent-ix/engineering-assurance".to_owned(),
        workflow_path: ".github/workflows/ea-106-live.yml".to_owned(),
        references: ["refs/heads/main".to_owned()].into(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: "https://token.actions.githubusercontent.com".to_owned(),
        transparency: TransparencyRequirement::PublicLog,
    };

    assert_eq!(
        verify_statement(
            &verifier,
            &payload,
            &bundle,
            &policy,
            ExpectedSubject {
                kind: SubjectKind::Sha256,
                value: &expected_digest,
            },
        ),
        Ok(VerificationStatus::Verified)
    );
    assert_eq!(
        verify_statement(
            &verifier,
            &payload,
            &bundle,
            &policy,
            ExpectedSubject {
                kind: SubjectKind::Sha256,
                value: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            },
        ),
        Err(engineering_assurance::attestation_signing::VerificationFailure::WrongSubject)
    );
}

/// A real DSSE in-toto bundle, as `actions/attest` and the delegated signer
/// write it, verifies through the production verifier. The bundle is read from
/// the paths and identity the caller names; none is committed here.
#[test]
#[trace("FR-064-AC-1", "FR-064-AC-3")]
#[ignore = "needs a real DSSE bundle named by EA_DSSE_BUNDLE_PATH"]
fn verifies_a_real_dsse_bundle_and_refuses_changed_payload_bytes() {
    let variable = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is configured"));
    let bundle =
        fs::read_to_string(variable("EA_DSSE_BUNDLE_PATH")).expect("DSSE bundle is readable");
    let parsed = sigstore_types::Bundle::from_json(&bundle).expect("bundle parses");
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = parsed.content else {
        panic!("EA_DSSE_BUNDLE_PATH must name a DSSE bundle");
    };
    let payload = envelope.payload.as_ref().to_vec();
    let trusted_root = sigstore_verify::trust_root::TrustedRoot::from_json(
        sigstore_verify::trust_root::SIGSTORE_PRODUCTION_TRUSTED_ROOT,
    )
    .expect("embedded public-good root parses");
    let verifier = SigstoreBundleVerifier::new(&trusted_root).expect("verifier builds");
    let policy = WorkflowIdentityPolicy {
        repository: variable("EA_DSSE_REPOSITORY"),
        workflow_path: variable("EA_DSSE_WORKFLOW_PATH"),
        references: [variable("EA_DSSE_REF")].into(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: "https://token.actions.githubusercontent.com".to_owned(),
        transparency: TransparencyRequirement::PublicLog,
    };

    assert_eq!(verifier.verify(&payload, &bundle, &policy), Ok(()));
    let mut changed = payload.clone();
    changed.push(b' ');
    assert_eq!(
        verifier.verify(&changed, &bundle, &policy),
        Err(VerificationFailure::InvalidSignature)
    );
    let other_workflow = WorkflowIdentityPolicy {
        workflow_path: ".github/workflows/other.yml".to_owned(),
        ..policy
    };
    assert_eq!(
        verifier.verify(&payload, &bundle, &other_workflow),
        Err(VerificationFailure::UntrustedSigner)
    );
}

struct OneStatement(RetainedApprovalStatement);

impl ApprovalStatementReader for OneStatement {
    fn lookup_approval_statements(
        &self,
        _destination: &str,
        _lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        Ok(vec![self.0.clone()])
    }
}

/// An approval statement signed by the statement writer verifies through the
/// production verifier against the raw commit object it names. The bundle, the
/// commit object and the signer are the caller's; none is committed here.
#[test]
#[trace("FR-064-AC-1", "FR-064-AC-3")]
#[ignore = "needs a real approval bundle named by EA_APPROVAL_BUNDLE_PATH"]
fn verifies_a_real_approval_statement_bundle_against_its_commit_object() {
    let variable = |name: &str| env::var(name).unwrap_or_else(|_| panic!("{name} is configured"));
    let bundle = fs::read_to_string(variable("EA_APPROVAL_BUNDLE_PATH")).expect("bundle");
    let parsed = sigstore_types::Bundle::from_json(&bundle).expect("bundle parses");
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = parsed.content else {
        panic!("EA_APPROVAL_BUNDLE_PATH must name a DSSE bundle");
    };
    let commit_object =
        fs::read(variable("EA_APPROVAL_COMMIT_OBJECT_PATH")).expect("raw commit object");
    let commit_sha256 = git_object_sha256(&commit_object);
    let (transparency, root) = if variable("EA_APPROVAL_TRANSPARENCY") == "timestamp_only" {
        let config = sigstore_verify::trust_root::TufConfig::github().without_cache();
        (
            TransparencyRequirement::TimestampOnly,
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(sigstore_verify::trust_root::TrustedRoot::from_tuf(config))
                .expect("GitHub trusted root"),
        )
    } else {
        (
            TransparencyRequirement::PublicLog,
            sigstore_verify::trust_root::TrustedRoot::from_json(
                sigstore_verify::trust_root::SIGSTORE_PRODUCTION_TRUSTED_ROOT,
            )
            .expect("root parses"),
        )
    };
    let verifier = SigstoreBundleVerifier::new(&root).expect("verifier builds");
    let policy = WorkflowIdentityPolicy {
        repository: variable("EA_APPROVAL_SIGNER_REPOSITORY"),
        workflow_path: variable("EA_APPROVAL_SIGNER_WORKFLOW_PATH"),
        references: [variable("EA_APPROVAL_SIGNER_REF")].into(),
        reference_prefixes: std::collections::BTreeSet::new(),
        issuer: "https://token.actions.githubusercontent.com".to_owned(),
        transparency,
    };
    let roles = parse_policy(
        br#"{"protocol":"engineering-assurance.approval-policy/v1",
             "required_roles":["developer"],"individuals":{},"roles":{"developer":[]}}"#,
    )
    .expect("role policy");
    let reader = OneStatement(RetainedApprovalStatement {
        statement_bytes: envelope.payload.as_ref().to_vec(),
        signature_bundle: bundle,
        publish_outcome: ApprovalStatementPublishOutcome::Published,
    });
    let (repository, pull_request, commit) = (
        variable("EA_APPROVAL_REPOSITORY"),
        variable("EA_APPROVAL_PULL_REQUEST"),
        variable("EA_APPROVAL_COMMIT"),
    );
    let status = |digest: &str| {
        verify_approval_statements(
            &reader,
            "unused",
            ApprovalStatementLookup {
                repository: &repository,
                merged_pull_request: &pull_request,
                merged_commit: &commit,
                merged_commit_sha256: digest,
            },
            &policy,
            &roles,
            &verifier,
        )
        .status
    };

    assert_eq!(status(&commit_sha256), ApprovalStatementStatus::Verified);
    assert_eq!(
        status(&"0".repeat(64)),
        ApprovalStatementStatus::WrongSubject
    );
}
