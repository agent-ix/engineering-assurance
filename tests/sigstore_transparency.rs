// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What the production bundle verifier asks of each transparency requirement,
//! checked with real Sigstore material.
//!
//! No signature material is committed here. The bundles are read, at test time,
//! from the test data published inside the Apache-2.0 `sigstore-verify` crate of
//! the sigstore-rust project that this build resolves, and the trusted roots are
//! the ones that dependency ships.

use std::{collections::BTreeSet, fs, path::PathBuf, process::Command, sync::OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use engineering_assurance::attestation_signing::{
    BundleVerifier, ExpectedSubject, SigstoreBundleVerifier, SubjectKind, TransparencyRequirement,
    VerificationFailure, VerificationStatus, WorkflowIdentityPolicy, verify_statement,
};
use ix_trace_rs::trace;
use serde_json::Value;
use sigstore_verify::trust_root::{
    SIGSTORE_GITHUB_TRUSTED_ROOT, SIGSTORE_PRODUCTION_TRUSTED_ROOT, SIGSTORE_STAGING_TRUSTED_ROOT,
    TrustedRoot,
};

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const BOTH: [TransparencyRequirement; 2] = [
    TransparencyRequirement::PublicLog,
    TransparencyRequirement::TimestampOnly,
];

/// A file from the test data of the resolved `sigstore-verify` package.
fn dependency_file(relative: &str) -> String {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    let root = ROOT.get_or_init(|| {
        let output = |program: &str, arguments: &[&str]| {
            let output = Command::new(program)
                .args(arguments)
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .output()
                .expect("toolchain command runs");
            assert!(output.status.success(), "{program} {arguments:?} failed");
            String::from_utf8(output.stdout).expect("toolchain output is UTF-8")
        };
        let version = output("rustc", &["-vV"]);
        let host = version
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .expect("rustc names its host");
        let metadata: Value = serde_json::from_str(&output(
            env!("CARGO"),
            &[
                "metadata",
                "--format-version=1",
                "--locked",
                "--offline",
                "--features=full",
                "--filter-platform",
                host,
            ],
        ))
        .expect("cargo metadata is JSON");
        let manifest = metadata["packages"]
            .as_array()
            .expect("packages are listed")
            .iter()
            .find(|package| package["name"] == "sigstore-verify")
            .and_then(|package| package["manifest_path"].as_str())
            .expect("sigstore-verify is resolved");
        PathBuf::from(manifest)
            .parent()
            .expect("manifest has a directory")
            .join("test_data")
    });
    fs::read_to_string(root.join(relative)).expect("dependency test data is readable")
}

fn root(json: &str) -> TrustedRoot {
    TrustedRoot::from_json(json).expect("trusted root parses")
}

fn verifier(root: &TrustedRoot) -> SigstoreBundleVerifier {
    SigstoreBundleVerifier::new(root).expect("verifier accepts the trusted root")
}

/// The signed payload of a DSSE bundle.
fn payload(bundle: &str) -> Vec<u8> {
    let bundle: Value = serde_json::from_str(bundle).expect("bundle is JSON");
    let encoded = bundle["dsseEnvelope"]["payload"]
        .as_str()
        .expect("bundle carries a DSSE payload");
    STANDARD.decode(encoded).expect("payload is base64")
}

fn edited(bundle: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut bundle: Value = serde_json::from_str(bundle).expect("bundle is JSON");
    edit(&mut bundle);
    bundle.to_string()
}

/// Change one bit near the end of a base64 member.
fn flip(member: &mut Value) {
    let mut bytes = STANDARD
        .decode(member.as_str().expect("member is a string"))
        .expect("member is base64");
    let index = bytes.len() - 8;
    bytes[index] ^= 1;
    *member = Value::String(STANDARD.encode(bytes));
}

fn altered_signature(bundle: &str) -> String {
    edited(bundle, |bundle| {
        flip(&mut bundle["dsseEnvelope"]["signatures"][0]["sig"]);
    })
}

/// The bundle and its payload with the same one change in both, so that only the
/// signature can tell.
fn altered_payload(bundle: &str) -> (Vec<u8>, String) {
    let mut bytes = payload(bundle);
    bytes.push(b' ');
    let altered = edited(bundle, |bundle| {
        bundle["dsseEnvelope"]["payload"] = Value::String(STANDARD.encode(&bytes));
    });
    (bytes, altered)
}

fn policy(
    repository: &str,
    workflow_path: &str,
    reference: &str,
    transparency: TransparencyRequirement,
) -> WorkflowIdentityPolicy {
    WorkflowIdentityPolicy {
        repository: repository.to_owned(),
        workflow_path: workflow_path.to_owned(),
        references: [reference.to_owned()].into(),
        reference_prefixes: BTreeSet::new(),
        issuer: ISSUER.to_owned(),
        transparency,
    }
}

/// A GitHub-instance certificate carries no certificate-transparency timestamp
/// and its bundle no log entry. Under `timestamp_only` the bundle passes every
/// signature check and is refused only on identity: this published bundle is a
/// release attestation, whose certificate names no CI workflow.
#[test]
#[trace("FR-064-AC-32", "FR-064-AC-33")]
fn a_github_instance_bundle_passes_the_signature_checks_under_timestamp_only() {
    let bundle = dependency_file("bundles/github-private-attestation.sigstore.json");
    let trusted_root = root(SIGSTORE_GITHUB_TRUSTED_ROOT);
    assert!(trusted_root.ctlogs.is_empty());
    let verifier = verifier(&trusted_root);
    let signed = payload(&bundle);
    let timestamp_only = policy(
        "example/repository",
        ".github/workflows/release.yml",
        "refs/heads/main",
        TransparencyRequirement::TimestampOnly,
    );
    let check = |payload: &[u8], bundle: &str| verifier.verify(payload, bundle, &timestamp_only);

    assert_eq!(
        check(&signed, &bundle),
        Err(VerificationFailure::UntrustedSigner)
    );

    let invalid = Err(VerificationFailure::InvalidSignature);
    assert_eq!(check(&signed, &altered_signature(&bundle)), invalid);
    let (changed, changed_bundle) = altered_payload(&bundle);
    assert_eq!(check(&changed, &changed_bundle), invalid);
    assert_eq!(check(&changed, &bundle), invalid);
    let untimed = edited(&bundle, |bundle| {
        bundle["verificationMaterial"]
            .as_object_mut()
            .expect("verification material")
            .remove("timestampVerificationData");
    });
    assert_eq!(check(&signed, &untimed), invalid);
    let forged_time = edited(&bundle, |bundle| {
        let material = &mut bundle["verificationMaterial"]["timestampVerificationData"];
        flip(&mut material["rfc3161Timestamps"][0]["signedTimestamp"]);
    });
    assert_eq!(check(&signed, &forged_time), invalid);

    // The excuse follows the certificate's issuer, not the root: one file that
    // also holds an instance with certificate-transparency logs changes nothing.
    let mut merged = root(SIGSTORE_PRODUCTION_TRUSTED_ROOT);
    merged
        .certificate_authorities
        .extend(trusted_root.certificate_authorities.clone());
    merged
        .timestamp_authorities
        .extend(trusted_root.timestamp_authorities.clone());
    assert!(!merged.ctlogs.is_empty());
    assert_eq!(
        self::verifier(&merged).verify(&signed, &bundle, &timestamp_only),
        Err(VerificationFailure::UntrustedSigner)
    );

    // Another instance's root does not vouch for this certificate.
    let other = self::verifier(&root(SIGSTORE_PRODUCTION_TRUSTED_ROOT));
    assert_eq!(other.verify(&signed, &bundle, &timestamp_only), invalid);

    let public_log = WorkflowIdentityPolicy {
        transparency: TransparencyRequirement::PublicLog,
        ..timestamp_only.clone()
    };
    assert_eq!(verifier.verify(&signed, &bundle, &public_log), invalid);
}

/// A public-good workflow bundle with a Rekor entry.
struct Workflow {
    bundle: String,
    payload: Vec<u8>,
    subject: String,
}

impl Workflow {
    fn load() -> Self {
        let bundle = dependency_file("bundles/conda-attestation.sigstore.json");
        let payload = payload(&bundle);
        let statement: Value = serde_json::from_slice(&payload).expect("statement is JSON");
        let subject = statement["subject"][0]["digest"]["sha256"]
            .as_str()
            .expect("statement names a SHA-256 subject")
            .to_owned();
        Self {
            bundle,
            payload,
            subject,
        }
    }

    fn policy(transparency: TransparencyRequirement) -> WorkflowIdentityPolicy {
        policy(
            "prefix-dev/sigstore-example",
            ".github/workflows/action.yaml",
            "refs/heads/main",
            transparency,
        )
    }

    fn check(
        &self,
        verifier: &SigstoreBundleVerifier,
        policy: &WorkflowIdentityPolicy,
        subject: &str,
    ) -> Result<VerificationStatus, VerificationFailure> {
        verify_statement(
            verifier,
            &self.payload,
            &self.bundle,
            policy,
            ExpectedSubject {
                kind: SubjectKind::Sha256,
                value: subject,
            },
        )
    }
}

#[test]
#[trace("FR-064-AC-32", "FR-064-AC-33")]
fn a_logged_workflow_bundle_verifies_and_keeps_every_refusal_under_both_requirements() {
    let workflow = Workflow::load();
    let verifier = verifier(&root(SIGSTORE_PRODUCTION_TRUSTED_ROOT));
    for transparency in BOTH {
        let listed = Workflow::policy(transparency);
        assert_eq!(
            workflow.check(&verifier, &listed, &workflow.subject),
            Ok(VerificationStatus::Verified)
        );
        assert_eq!(
            workflow.check(&verifier, &listed, &"0".repeat(64)),
            Err(VerificationFailure::WrongSubject)
        );
        for unlisted in [
            WorkflowIdentityPolicy {
                repository: "example/repository".to_owned(),
                ..listed.clone()
            },
            WorkflowIdentityPolicy {
                workflow_path: ".github/workflows/other.yml".to_owned(),
                ..listed.clone()
            },
            WorkflowIdentityPolicy {
                references: ["refs/heads/other".to_owned()].into(),
                ..listed.clone()
            },
            WorkflowIdentityPolicy {
                issuer: "https://issuer.example".to_owned(),
                ..listed.clone()
            },
        ] {
            assert_eq!(
                workflow.check(&verifier, &unlisted, &workflow.subject),
                Err(VerificationFailure::UntrustedSigner)
            );
        }
        let invalid = Err(VerificationFailure::InvalidSignature);
        assert_eq!(
            verifier.verify(
                &workflow.payload,
                &altered_signature(&workflow.bundle),
                &listed
            ),
            invalid
        );
        let (changed, changed_bundle) = altered_payload(&workflow.bundle);
        assert_eq!(verifier.verify(&changed, &changed_bundle, &listed), invalid);
        let unlogged = edited(&workflow.bundle, |bundle| {
            bundle["verificationMaterial"]["tlogEntries"] = Value::Array(Vec::new());
        });
        assert_eq!(
            verifier.verify(&workflow.payload, &unlogged, &listed),
            invalid
        );
    }
}

/// Only GitHub's instance is excused the signed certificate timestamp. With no
/// certificate-transparency log to check it against, a certificate of another
/// instance is refused under both requirements, and so under `timestamp_only`
/// it is never accepted with neither a log entry nor a checked timestamp.
#[test]
#[trace("FR-064-AC-32", "FR-064-AC-33")]
fn another_instances_certificate_needs_its_timestamp_under_both_requirements() {
    let workflow = Workflow::load();
    let mut trusted_root = root(SIGSTORE_PRODUCTION_TRUSTED_ROOT);
    trusted_root.ctlogs.clear();
    let public_good = verifier(&trusted_root);
    for transparency in BOTH {
        assert_eq!(
            workflow.check(
                &public_good,
                &Workflow::policy(transparency),
                &workflow.subject
            ),
            Err(VerificationFailure::InvalidSignature)
        );
    }

    let bundle = dependency_file("bundles/conda-attestation-rekor2.sigstore.json");
    let unlogged = edited(&bundle, |bundle| {
        bundle["verificationMaterial"]["tlogEntries"] = Value::Array(Vec::new());
    });
    let mut trusted_root = root(SIGSTORE_STAGING_TRUSTED_ROOT);
    trusted_root.ctlogs.clear();
    assert_eq!(
        verifier(&trusted_root).verify(
            &payload(&bundle),
            &unlogged,
            &Workflow::policy(TransparencyRequirement::TimestampOnly)
        ),
        Err(VerificationFailure::InvalidSignature)
    );
}

/// A bundle with a signed timestamp beside its log entry isolates the log
/// requirement: without the entry the time is still proven. Its signer is a
/// person, so a bundle that passes the signature checks is `untrusted_signer`.
#[test]
#[trace("FR-064-AC-33")]
fn only_public_log_requires_a_log_entry() {
    let bundle = dependency_file("bundles/conda-attestation-rekor2.sigstore.json");
    let signed = payload(&bundle);
    let verifier = verifier(&root(SIGSTORE_STAGING_TRUSTED_ROOT));
    let unlogged = edited(&bundle, |bundle| {
        bundle["verificationMaterial"]["tlogEntries"] = Value::Array(Vec::new());
    });
    let [public_log, timestamp_only] = BOTH.map(Workflow::policy);

    assert_eq!(
        verifier.verify(&signed, &bundle, &public_log),
        Err(VerificationFailure::UntrustedSigner)
    );
    assert_eq!(
        verifier.verify(&signed, &unlogged, &public_log),
        Err(VerificationFailure::InvalidSignature)
    );
    assert_eq!(
        verifier.verify(&signed, &unlogged, &timestamp_only),
        Err(VerificationFailure::UntrustedSigner)
    );
}
