// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! The published prepare and verify request contracts (FR-099).

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use engineering_assurance::{
    assurance_package::request::{
        ExpectedRelease, ExpectedSoftwareSubject, FixedSubject, MemberDeclaration, PreparePayload,
        PrepareRequest, ReleaseVerifyRequest, RequestError, SignedStatement, SignedSubjectKind,
        SignerPolicy, StatementSubject, Transparency, VerifyPayload, VerifyRequest,
        VerifyStatement, decode_prepare_request, decode_release_verify_request,
        decode_verify_request,
    },
    release_assurance_contracts::{
        AttemptKind, ContentReference, EVIDENCE_SET_PROTOCOL, EvidenceSetManifest,
        PACKAGE_MANIFEST_PROTOCOL, PackageManifest, PackageMember, PackageMemberKind,
        SOFTWARE_SUBJECT_PROTOCOL, Sha256Digest, SoftwareSubject, VERIFICATION_ATTEMPT_PROTOCOL,
        VerificationAttempt, canonical_evidence_set_digest,
    },
};
use ix_trace_rs::trace;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[allow(
    dead_code,
    reason = "these tests use only the Sigstore part of the fixture"
)]
#[path = "support/offline_fixture.rs"]
mod offline_fixture;
#[cfg(feature = "real-tool-tests")]
#[path = "support/quoin_releases.rs"]
mod quoin_releases;

const SHARED_PROTOCOL: &str = "engineering-assurance.assurance-package-request/v1";
/// A trusted root that parses and trusts nothing.
const EMPTY_TRUSTED_ROOT: &str = r#"{"mediaType":"application/vnd.dev.sigstore.trustedroot+json;version=0.1","tlogs":[],"certificateAuthorities":[],"ctlogs":[],"timestampAuthorities":[]}"#;

fn digest_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn signer(repository: &str, workflow_path: &str) -> SignerPolicy {
    SignerPolicy {
        repository: repository.to_owned(),
        workflow_path: workflow_path.to_owned(),
        references: vec!["refs/tags/v1.2.3".to_owned()],
        issuer: "https://token.actions.githubusercontent.com".to_owned(),
        transparency: Transparency::TimestampOnly,
    }
}

fn statement() -> SignedStatement {
    SignedStatement {
        id: "build".to_owned(),
        payload_path: "evidence/build.json".to_owned(),
        bundle_path: "evidence/build.sigstore.json".to_owned(),
        subject_kind: SignedSubjectKind::Commit,
        expected_subject: "a".repeat(40),
        expected_source_revision: None,
        expected_run_invocation_uri: None,
        signer: signer("example/widget", ".github/workflows/build.yml"),
    }
}

fn verify_statement() -> VerifyStatement {
    VerifyStatement {
        id: "build".to_owned(),
        payload_path: "evidence/build.json".to_owned(),
        bundle_path: "evidence/build.sigstore.json".to_owned(),
        predicate_type: "https://slsa.dev/provenance/v1".to_owned(),
        subject: StatementSubject::Fixed(FixedSubject {
            kind: SignedSubjectKind::Commit,
            value: "a".repeat(40),
        }),
        expected_source_revision: None,
        expected_run_invocation_uri: None,
        signer: signer("example/widget", ".github/workflows/build.yml"),
    }
}

/// The verify statement bound to the `widget` software subject.
fn bound_statement() -> VerifyStatement {
    VerifyStatement {
        subject: StatementSubject::SoftwareSubjects(vec!["widget".to_owned()]),
        ..verify_statement()
    }
}

fn prepare_request(workspace: &Path) -> PrepareRequest {
    let reference = ContentReference {
        id: "earlier".to_owned(),
        path: "evidence/earlier.json".to_owned(),
        digest: Sha256Digest::parse("c".repeat(64)).expect("fixture digest"),
    };
    PrepareRequest::new(
        workspace.join("package"),
        PreparePayload {
            evidence_set_path: "evidence/set.json".to_owned(),
            report_request_path: workspace.join("report-request.json"),
            report_request_sha256: "a".repeat(64),
            renderer_executable: workspace.join("renderer"),
            renderer_sha256: "b".repeat(64),
            release_checkout: workspace.join("checkout"),
            trusted_root_path: workspace.join("trusted-root.json"),
            signed_statements: vec![statement()],
            required_statement_ids: vec!["build".to_owned()],
            expected_members: vec![MemberDeclaration {
                path: "evidence/set.json".to_owned(),
                kind: PackageMemberKind::Evidence,
            }],
            attempt: VerificationAttempt {
                protocol: VERIFICATION_ATTEMPT_PROTOCOL.to_owned(),
                version: 1,
                attempt_id: "attempt-1".to_owned(),
                package_id: "widget-1".to_owned(),
                kind: AttemptKind::Initial,
                predecessor: Some(reference.clone()),
                reason: None,
                actor: "example-producer".to_owned(),
                occurred_at: "2026-12-06T00:00:00Z".to_owned(),
                predecessor_receipt: Some(reference),
            },
        },
    )
}

fn verify_request(package_root: PathBuf) -> VerifyRequest {
    VerifyRequest::new(
        package_root,
        VerifyPayload {
            expected_package_id: "widget-1".to_owned(),
            expected_manifest_sha256: "a".repeat(64),
            expected_evidence_set_sha256: "b".repeat(64),
            evidence_set_path: "evidence/set.json".to_owned(),
            trusted_root_path: PathBuf::from("trust-root.json"),
            signer: signer(
                "agent-ix/engineering-assurance",
                ".github/workflows/release-attestation.yml",
            ),
            expected_subjects: vec![ExpectedSoftwareSubject {
                subject_id: "widget".to_owned(),
                name: "widget".to_owned(),
                version: "1.2.3".to_owned(),
                source_revision: None,
                artifact_name: "widget.tar.gz".to_owned(),
                digest: "a".repeat(64),
            }],
            signed_statements: vec![verify_statement()],
            required_statement_ids: vec!["build".to_owned()],
        },
    )
}

fn validator(name: &str) -> jsonschema::Validator {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engineering_assurance/schemas")
        .join(name);
    let schema: Value =
        serde_json::from_slice(&fs::read(path).expect("published schema")).expect("schema is JSON");
    jsonschema::validator_for(&schema).expect("schema compiles")
}

/// JSON pointers of every object in a document, the root included.
fn object_pointers(value: &Value, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(members) => {
            found.push(at.to_owned());
            for (name, member) in members {
                object_pointers(member, &format!("{at}/{name}"), found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                object_pointers(item, &format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

/// The documents that must be refused: another protocol, version or operation,
/// no version, the shared protocol name, and an unknown field in each object.
fn refused_variants(valid: &Value) -> Vec<(String, Value)> {
    let mut variants = Vec::new();
    for (member, replacement) in [
        ("protocol", json!(SHARED_PROTOCOL)),
        ("protocol", json!("example.other-request/v1")),
        ("version", json!(if valid["version"] == 1 { 2 } else { 1 })),
        ("operation", json!("seal")),
    ] {
        let mut changed = valid.clone();
        changed[member] = replacement.clone();
        variants.push((format!("{member}={replacement}"), changed));
    }
    let mut unversioned = valid.clone();
    unversioned
        .as_object_mut()
        .expect("request object")
        .remove("version");
    variants.push(("no version".to_owned(), unversioned));
    let mut pointers = Vec::new();
    object_pointers(valid, "", &mut pointers);
    for pointer in pointers {
        let mut changed = valid.clone();
        changed
            .pointer_mut(&pointer)
            .and_then(Value::as_object_mut)
            .expect("object at pointer")
            .insert("unexpected".to_owned(), json!(true));
        variants.push((format!("unknown field at {pointer:?}"), changed));
    }
    variants
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-10")]
fn prepare_request_type_decoder_and_schema_agree() {
    let request = prepare_request(Path::new("/fictional"));
    let encoded = serde_json::to_vec(&request).expect("encode");
    let value: Value = serde_json::from_slice(&encoded).expect("JSON");
    let schema = validator("assurance-package-prepare-request-v1.schema.json");

    assert_eq!(
        value["protocol"],
        "engineering-assurance.assurance-package-prepare-request/v1"
    );
    assert_eq!(value["version"], 1);
    assert_eq!(decode_prepare_request(&encoded), Ok(request));
    assert!(schema.is_valid(&value));
    for (name, changed) in refused_variants(&value) {
        let bytes = serde_json::to_vec(&changed).expect("encode variant");
        assert!(decode_prepare_request(&bytes).is_err(), "decoder: {name}");
        assert!(!schema.is_valid(&changed), "schema: {name}");
    }
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-10")]
fn verify_request_type_decoder_and_schema_agree() {
    let request = verify_request(PathBuf::from("/fictional/package"));
    let encoded = serde_json::to_vec(&request).expect("encode");
    let value: Value = serde_json::from_slice(&encoded).expect("JSON");
    let schema = validator("assurance-package-verify-request-v2.schema.json");

    assert_eq!(
        value["protocol"],
        "engineering-assurance.assurance-package-verify-request/v2"
    );
    assert_eq!(value["version"], 2);
    assert_eq!(decode_verify_request(&encoded), Ok(request));
    assert!(schema.is_valid(&value));
    for (name, changed) in refused_variants(&value) {
        let bytes = serde_json::to_vec(&changed).expect("encode variant");
        assert!(decode_verify_request(&bytes).is_err(), "decoder: {name}");
        assert!(!schema.is_valid(&changed), "schema: {name}");
    }
}

#[test]
#[trace("FR-099-AC-19")]
fn a_verify_statement_takes_a_predicate_type_and_exactly_one_subject_form() {
    let mut request = verify_request(PathBuf::from("/fictional/package"));
    request.verify.signed_statements = vec![bound_statement()];
    let encoded = serde_json::to_vec(&request).expect("encode");
    let value: Value = serde_json::from_slice(&encoded).expect("JSON");
    let schema = validator("assurance-package-verify-request-v2.schema.json");
    let statement = "/verify/signed_statements/0";
    assert_eq!(
        value.pointer(&format!("{statement}/subject")),
        Some(&json!({"softwareSubjects": ["widget"]}))
    );
    assert_eq!(decode_verify_request(&encoded), Ok(request));
    assert!(schema.is_valid(&value));

    let fixed = json!({"kind": "sha256", "value": "a".repeat(64)});
    let refused = [
        ("neither form", json!({})),
        (
            "both forms",
            json!({"fixed": fixed, "softwareSubjects": ["widget"]}),
        ),
        ("unknown form", json!({"releaseCommit": true})),
        ("bare string", json!("a".repeat(64))),
        (
            "unknown fixed field",
            json!({"fixed": {"kind": "sha256", "value": "a", "unexpected": true}}),
        ),
    ];
    let mut variants: Vec<(&str, Value)> = refused
        .into_iter()
        .map(|(name, subject)| {
            let mut changed = value.clone();
            changed.pointer_mut(statement).expect("statement")["subject"] = subject;
            (name, changed)
        })
        .collect();
    for member in ["subject", "predicateType"] {
        let mut changed = value.clone();
        changed
            .pointer_mut(statement)
            .and_then(Value::as_object_mut)
            .expect("statement")
            .remove(member);
        variants.push((member, changed));
    }
    let mut version_1 = value.clone();
    version_1["protocol"] = json!("engineering-assurance.assurance-package-verify-request/v1");
    version_1["version"] = json!(1);
    variants.push(("version 1", version_1));
    for (name, changed) in variants {
        let bytes = serde_json::to_vec(&changed).expect("encode variant");
        assert!(decode_verify_request(&bytes).is_err(), "decoder: {name}");
        assert!(!schema.is_valid(&changed), "schema: {name}");
    }

    let text = String::from_utf8(encoded).expect("UTF-8");
    let repeated = text.replace(
        r#""softwareSubjects":["widget"]"#,
        r#""softwareSubjects":["widget"],"softwareSubjects":["widget"]"#,
    );
    assert_ne!(repeated, text);
    assert_eq!(
        decode_verify_request(repeated.as_bytes()),
        Err(RequestError::Malformed)
    );
}

#[test]
#[trace("FR-099-AC-21", "FR-099-AC-22")]
fn verify_command_refuses_an_unpinned_or_unresolvable_binding() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    fs::create_dir_all(root.join("package")).expect("package directory");
    let path = root.join("verify.json");
    let code = |statement: VerifyStatement| {
        let mut request = verify_request(root.join("package"));
        request.verify.signed_statements = vec![statement];
        fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");
        error_code(&run("verify", &path))
    };
    let pinned = VerifyStatement {
        expected_source_revision: Some("a".repeat(40)),
        expected_run_invocation_uri: Some(
            "https://git.example.test/example/widget/actions/runs/41/attempts/1".to_owned(),
        ),
        ..bound_statement()
    };

    // The empty package has no manifest: the request itself was accepted.
    assert_eq!(code(pinned.clone()), "assurance_package_invalid");
    // A fixed subject needs no run pins.
    assert_eq!(code(verify_statement()), "assurance_package_invalid");
    for unpinned in [
        VerifyStatement {
            expected_source_revision: None,
            ..pinned.clone()
        },
        VerifyStatement {
            expected_run_invocation_uri: None,
            ..pinned.clone()
        },
        bound_statement(),
    ] {
        assert_eq!(code(unpinned), "assurance_package_request_invalid");
    }
    assert_eq!(
        code(VerifyStatement {
            subject: StatementSubject::SoftwareSubjects(vec!["gadget".to_owned()]),
            ..pinned
        }),
        "assurance_package_request_invalid"
    );
}

#[test]
#[trace("FR-099-AC-10")]
fn decoder_names_why_a_request_was_refused() {
    let mut request = verify_request(PathBuf::from("/fictional/package"));
    request.version = 1;
    let other_version = serde_json::to_vec(&request).expect("encode");
    assert_eq!(
        decode_verify_request(&other_version),
        Err(RequestError::VersionUnsupported)
    );
    assert_eq!(decode_verify_request(b"{}"), Err(RequestError::Malformed));
    assert_eq!(
        decode_verify_request(&vec![b' '; 1_048_577]),
        Err(RequestError::TooLarge)
    );
}

fn run(operation: &str, request: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["assurance-package", operation, "--request"])
        .arg(request)
        .output()
        .expect("CLI starts")
}

fn error_code(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let line: Value = serde_json::from_slice(&output.stdout)
        .or_else(|_| serde_json::from_slice(&output.stderr))
        .expect("machine error");
    line["code"].as_str().expect("error code").to_owned()
}

/// A package workspace whose every input is real up to the statement trust
/// root, which is deliberately not a Sigstore trusted root.
fn prepare_workspace(root: &Path) -> PrepareRequest {
    for directory in ["package/evidence", "package/input", "checkout"] {
        fs::create_dir_all(root.join(directory)).expect("workspace directory");
    }
    let evidence_set = EvidenceSetManifest {
        protocol: EVIDENCE_SET_PROTOCOL.to_owned(),
        version: 1,
        evidence_set_id: "widget-evidence".to_owned(),
        subjects: vec![SoftwareSubject {
            protocol: SOFTWARE_SUBJECT_PROTOCOL.to_owned(),
            schema_version: 1,
            subject_id: "widget".to_owned(),
            name: "widget".to_owned(),
            version: "1.2.3".to_owned(),
            source_revision: None,
            artifact_name: "widget.tar.gz".to_owned(),
            digest: Sha256Digest::parse("a".repeat(64)).expect("fixture digest"),
        }],
        intended_use: None,
        scope: "fictional scope".to_owned(),
        required_population: Vec::new(),
        evidence: Vec::new(),
        producers: Vec::new(),
        policies: Vec::new(),
        created_at: "2026-12-06T00:00:00Z".to_owned(),
    };
    fs::write(
        root.join("package/evidence/set.json"),
        serde_json::to_vec(&evidence_set).expect("encode evidence set"),
    )
    .expect("evidence set");
    let report_request = serde_json::to_vec(&json!({
        "protocol": "quoin.assurance-report-request/v1",
        "schemaVersion": 1,
        "operation": "generate",
        "inputRoot": "package/input",
        "outputDirectory": "package/report"
    }))
    .expect("encode report request");
    fs::write(root.join("report-request.json"), &report_request).expect("report request");
    fs::write(root.join("renderer"), b"fictional renderer").expect("renderer");
    fs::write(root.join("trusted-root.json"), b"{}").expect("trust root");

    let mut request = prepare_request(root);
    request.prepare.report_request_sha256 = digest_hex(&report_request);
    request.prepare.renderer_sha256 = digest_hex(b"fictional renderer");
    request.prepare.attempt.predecessor = None;
    request.prepare.attempt.predecessor_receipt = None;
    request
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-11")]
fn command_accepts_a_prepare_request_built_from_the_public_type() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    let request = prepare_workspace(&root);
    let path = root.join("prepare.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");

    // Reaching the trust root means the request decoded and its paths,
    // digests, evidence set and attempt were all read and accepted.
    assert_eq!(
        error_code(&run("prepare", &path)),
        "assurance_package_trust_policy_invalid"
    );

    // With a trusted root that loads, it goes on to the declared statement
    // files, which this workspace does not have.
    fs::write(root.join("trusted-root.json"), EMPTY_TRUSTED_ROOT).expect("trust root");
    assert_eq!(
        error_code(&run("prepare", &path)),
        "assurance_package_invalid"
    );

    let mut other_version = request;
    other_version.version = 2;
    fs::write(&path, serde_json::to_vec(&other_version).expect("encode")).expect("request");
    assert_eq!(
        error_code(&run("prepare", &path)),
        "assurance_package_request_invalid"
    );
}

#[test]
#[trace("FR-099-AC-27")]
fn prepare_refuses_an_evidence_set_that_lacks_required_evidence() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    let request = prepare_workspace(&root);
    let path = root.join("prepare.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");
    let set_path = root.join("package/evidence/set.json");
    let mut set: Value =
        serde_json::from_slice(&fs::read(&set_path).expect("evidence set")).expect("JSON");
    set["producers"] = json!([
        {"producerId": "runner", "name": "runner", "version": "1", "invocationId": "run-1"}
    ]);
    set["evidence"] = json!([{
        "evidenceId": "unit-tests", "location": "evidence/unit-tests.json",
        "digest": "b".repeat(64), "producerId": "runner",
        "subjects": [{"subjectId": "widget", "digest": "a".repeat(64)}]
    }]);
    // The control stops later, at the trusted root, which does not parse.
    for (required, code) in [
        (
            json!(["unit-tests", "sbom", "penetration-test"]),
            "assurance_package_required_evidence_missing",
        ),
        (
            json!(["unit-tests"]),
            "assurance_package_trust_policy_invalid",
        ),
    ] {
        set["requiredPopulation"] = required.clone();
        fs::write(&set_path, set.to_string()).expect("evidence set");
        let output = run("prepare", &path);
        assert_eq!(error_code(&output), code, "{required}");
        let text = String::from_utf8_lossy(&output.stderr).into_owned()
            + &String::from_utf8_lossy(&output.stdout);
        for name in ["sbom", "penetration-test"] {
            assert_eq!(
                text.contains(name),
                code.ends_with("evidence_missing"),
                "{text}"
            );
        }
        assert!(!text.contains("unit-tests"), "{text}");
    }

    // An item that names no subject does not meet its required name.
    set["evidence"][0]["subjects"] = json!([]);
    set["requiredPopulation"] = json!(["unit-tests"]);
    fs::write(&set_path, set.to_string()).expect("evidence set");
    let output = run("prepare", &path);
    assert_eq!(
        error_code(&output),
        "assurance_package_required_evidence_missing"
    );
    let text = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("unit-tests"), "{text}");
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-10", "FR-099-AC-11")]
fn command_accepts_a_verify_request_built_from_the_public_type() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    fs::create_dir_all(root.join("package")).expect("package directory");
    let request = verify_request(root.join("package"));
    let path = root.join("verify.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");

    // The empty package has no manifest: the request itself was accepted.
    assert_eq!(
        error_code(&run("verify", &path)),
        "assurance_package_invalid"
    );

    let value = serde_json::to_value(&request).expect("encode");
    for (name, changed) in refused_variants(&value) {
        fs::write(&path, serde_json::to_vec(&changed).expect("encode")).expect("request");
        assert_eq!(
            error_code(&run("verify", &path)),
            "assurance_package_request_invalid",
            "{name}"
        );
    }
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-11", "FR-099-AC-21")]
fn release_preflight_accepts_a_policy_built_from_the_public_type() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path();
    let (handoff, base, output) = (root.join("handoff"), root.join("base"), root.join("out"));
    fs::create_dir_all(handoff.join("package")).expect("package directory");
    fs::create_dir_all(&base).expect("protected base");
    fs::write(base.join("trust-root.json"), b"{}").expect("trust root");
    let policy = verify_request(PathBuf::from("/replaced/by/release-seal"));
    fs::write(
        base.join("policy.json"),
        serde_json::to_vec(&policy).expect("encode"),
    )
    .expect("policy");
    let evidence_digest = "b".repeat(64);
    let attempt = prepare_request(root).prepare.attempt;
    let prepare_result = json!({
        "protocol": "engineering-assurance.assurance-package-result/v1",
        "packageId": "widget-1",
        "evidenceSetSha256": evidence_digest,
        "manifest": {
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": "widget-1",
            "evidenceSetDigest": evidence_digest,
            "members": [{
                "path": "widget.tar.gz", "kind": "software_archive",
                "byteLength": 1, "digest": "a".repeat(64)
            }],
            "manifestPath": "manifest.json",
            "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
            "attempt": VerificationAttempt {
                predecessor: None,
                predecessor_receipt: None,
                ..attempt
            }
        }
    });
    fs::write(
        handoff.join("prepare-result.json"),
        serde_json::to_vec(&prepare_result).expect("encode"),
    )
    .expect("prepare result");

    let run_preflight = || {
        Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
            .args(["assurance-package", "release-preflight", "--handoff-dir"])
            .arg(&handoff)
            .arg("--protected-base")
            .arg(&base)
            .arg("--output")
            .arg(&output)
            .args(["--artifact-name", "handoff", "--policy-path", "policy.json"])
            .args(["--tooling-tag", "v1.2.3"])
            .env_remove("GITHUB_OUTPUT")
            .output()
            .expect("CLI starts")
    };
    let write_policy = |statement: VerifyStatement| {
        let mut changed = policy.clone();
        changed.verify.signed_statements = vec![statement];
        fs::write(
            base.join("policy.json"),
            serde_json::to_vec(&changed).expect("encode"),
        )
        .expect("policy");
    };

    // A binding to a subject the policy does not list is refused.
    write_policy(VerifyStatement {
        subject: StatementSubject::SoftwareSubjects(vec!["gadget".to_owned()]),
        ..bound_statement()
    });
    assert_eq!(
        error_code(&run_preflight()),
        "assurance_package_trust_policy_invalid"
    );
    assert!(!output.exists());

    // A policy binds a subject without naming the run: release-seal adds it.
    write_policy(bound_statement());
    let preflight = run_preflight();
    assert!(preflight.status.success(), "{preflight:?}");
    assert_eq!(
        fs::read(output.join("assurance-package-verify-policy.json")).expect("forwarded policy"),
        fs::read(base.join("policy.json")).expect("policy")
    );
}

/// The fenced JSON examples of the usage document.
fn documented_examples() -> Vec<Value> {
    include_str!("../docs/how-to-prepare-a-release-assurance-package.md")
        .split("```json\n")
        .skip(1)
        .map(|block| {
            let (body, _) = block.split_once("\n```").expect("closed code block");
            serde_json::from_str(body).expect("example is JSON")
        })
        .collect()
}

#[test]
#[trace("FR-099-AC-12")]
fn documented_request_examples_are_valid_requests() {
    let examples = documented_examples();
    let find = |protocol: &str| {
        let example = examples
            .iter()
            .find(|example| example["protocol"] == protocol)
            .expect("documented example");
        serde_json::to_vec(example).expect("encode")
    };

    decode_prepare_request(&find(
        "engineering-assurance.assurance-package-prepare-request/v1",
    ))
    .expect("documented prepare request");
    decode_verify_request(&find(
        "engineering-assurance.assurance-package-verify-request/v2",
    ))
    .expect("documented verify policy");
}

/// The two examples describe one package. This checks them against each other
/// only; whether the renderer accepts the report request is not checked here.
#[test]
#[trace("FR-099-AC-12")]
fn documented_report_request_names_members_of_the_documented_package() {
    let examples = documented_examples();
    let find = |protocol: &str| {
        examples
            .iter()
            .find(|example| example["protocol"] == protocol)
            .expect("documented example")
    };
    let prepare = find("engineering-assurance.assurance-package-prepare-request/v1");
    let report = find("quoin.assurance-report-request/v1");
    let text = |value: &Value| value.as_str().expect("string").to_owned();
    let package = PathBuf::from(text(&prepare["package_root"]));
    let request = PathBuf::from(text(&prepare["prepare"]["reportRequestPath"]));
    let base = request.parent().expect("request directory");
    let members: Vec<String> = prepare["prepare"]["expectedMembers"]
        .as_array()
        .expect("members")
        .iter()
        .map(|member| text(&member["path"]))
        .collect();
    let is_member = |path: PathBuf| {
        let relative = path.strip_prefix(&package).expect("inside the package");
        members.iter().any(|member| Path::new(member) == relative)
    };

    let input_root = base.join(text(&report["inputRoot"]));
    let inputs = report["inputs"].as_array().expect("inputs");
    assert_ne!(inputs.as_slice(), [] as [Value; 0]);
    for input in inputs {
        assert!(is_member(input_root.join(text(&input["path"]))));
    }
    let output = base.join(text(&report["outputDirectory"]));
    for name in [
        "index.html",
        "assurance-report.json",
        "assurance-report.md",
        "workflow-summary.md",
        "manifest.json",
    ] {
        assert!(is_member(output.join(name)), "{name}");
    }
}

fn release_verify_request(root: &Path) -> ReleaseVerifyRequest {
    ReleaseVerifyRequest::new(
        root.join("assets"),
        root.join("trusted-root.json"),
        signer(
            "agent-ix/engineering-assurance",
            ".github/workflows/release-attestation.yml",
        ),
        ExpectedRelease {
            repository: "example/widget".to_owned(),
            tag: "v1.2.3".to_owned(),
            commit: "a".repeat(40),
            server_url: "https://git.example.test".to_owned(),
            run_id: Some("41".to_owned()),
            run_attempt: Some("1".to_owned()),
            repository_id: Some("1001".to_owned()),
            policy_sha256: Some("b".repeat(64)),
        },
    )
}

#[test]
#[trace("FR-099-AC-15")]
fn release_verify_request_type_decoder_and_schema_agree() {
    let request = release_verify_request(Path::new("/fictional"));
    let encoded = serde_json::to_vec(&request).expect("encode");
    let value: Value = serde_json::from_slice(&encoded).expect("JSON");
    let schema = validator("assurance-package-release-verify-request-v1.schema.json");

    assert_eq!(decode_release_verify_request(&encoded), Ok(request.clone()));
    assert!(schema.is_valid(&value));
    for (name, changed) in refused_variants(&value) {
        let bytes = serde_json::to_vec(&changed).expect("encode variant");
        assert!(
            decode_release_verify_request(&bytes).is_err(),
            "decoder: {name}"
        );
        assert!(!schema.is_valid(&changed), "schema: {name}");
    }
    for unpaired in ["run_id", "run_attempt"] {
        let mut changed = value.clone();
        changed["expected"][unpaired] = Value::Null;
        let bytes = serde_json::to_vec(&changed).expect("encode variant");
        assert_eq!(
            decode_release_verify_request(&bytes),
            Err(RequestError::Malformed),
            "without {unpaired}"
        );
        assert!(!schema.is_valid(&changed), "schema without {unpaired}");
    }
    let mut unpinned = request;
    unpinned.expected.run_id = None;
    unpinned.expected.run_attempt = None;
    unpinned.expected.repository_id = None;
    unpinned.expected.policy_sha256 = None;
    let bytes = serde_json::to_vec(&unpinned).expect("encode");
    assert_eq!(decode_release_verify_request(&bytes), Ok(unpinned.clone()));
    assert!(schema.is_valid(&serde_json::to_value(&unpinned).expect("encode")));
}

#[test]
#[trace("FR-099-AC-15")]
fn command_reads_a_release_verify_request_built_from_the_public_type() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    fs::write(root.join("trusted-root.json"), b"{}").expect("trust root");
    let request = release_verify_request(&root);
    let path = root.join("verify-release.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");

    // Reaching the trust root means the request itself was accepted.
    assert_eq!(
        error_code(&run("verify-release", &path)),
        "assurance_package_trust_policy_invalid"
    );

    let mut unpaired = request;
    unpaired.expected.run_attempt = None;
    fs::write(&path, serde_json::to_vec(&unpaired).expect("encode")).expect("request");
    assert_eq!(
        error_code(&run("verify-release", &path)),
        "assurance_package_request_invalid"
    );
}

#[test]
#[trace("FR-099-AC-17")]
fn documented_release_check_example_is_a_valid_request() {
    let document = include_str!("../docs/how-to-check-a-released-assurance-package.md");
    let (_, rest) = document.split_once("```json\n").expect("example block");
    let (example, _) = rest.split_once("\n```").expect("closed code block");

    decode_release_verify_request(example.as_bytes()).expect("documented request");
}

/// A sealed fictional package whose every file agrees, with signature files
/// that no verifier accepts. Returns the request that names it.
#[allow(clippy::too_many_lines)]
fn unsigned_package(root: &Path) -> VerifyRequest {
    let package = root.join("package");
    for directory in ["evidence", "attestations", "report"] {
        fs::create_dir_all(package.join(directory)).expect("package directory");
    }
    let mut members = Vec::new();
    let mut member = |path: &str, kind: PackageMemberKind, bytes: &[u8]| {
        fs::write(package.join(path), bytes).expect("package member");
        members.push(PackageMember {
            path: path.to_owned(),
            kind,
            byte_length: bytes.len() as u64,
            digest: Sha256Digest::parse(digest_hex(bytes)).expect("digest"),
        });
        digest_hex(bytes)
    };
    let archive = member(
        "widget.tar.gz",
        PackageMemberKind::SoftwareArchive,
        b"fictional archive",
    );
    let results = member(
        "evidence/unit-tests.json",
        PackageMemberKind::Evidence,
        b"fictional results",
    );
    let evidence_set: EvidenceSetManifest = serde_json::from_value(json!({
        "protocol": EVIDENCE_SET_PROTOCOL, "version": 1,
        "evidenceSetId": "widget-evidence",
        "subjects": [{
            "protocol": SOFTWARE_SUBJECT_PROTOCOL, "schemaVersion": 1,
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "sourceRevision": null, "artifactName": "widget.tar.gz", "digest": archive
        }],
        "intendedUse": null, "scope": "fictional scope", "requiredPopulation": [],
        "evidence": [], "producers": [], "policies": [],
        "createdAt": "2026-12-06T00:00:00Z"
    }))
    .expect("evidence set");
    member(
        "evidence/set.json",
        PackageMemberKind::Evidence,
        &serde_json::to_vec(&evidence_set).expect("encode"),
    );
    member(
        "evidence/build.json",
        PackageMemberKind::Attestation,
        b"fictional statement",
    );
    member(
        "evidence/build.sigstore.json",
        PackageMemberKind::OriginalBundle,
        b"not a bundle",
    );
    let rendered = rendered_files(&archive, None, &results);
    for ((path, kind), bytes) in REPORT_MEMBERS.into_iter().zip(&rendered) {
        member(path, kind, bytes);
    }
    members.sort_by(|left, right| left.path.cmp(&right.path));
    let evidence_digest = canonical_evidence_set_digest(&evidence_set).expect("digest");
    let mut attempt = prepare_request(root).prepare.attempt;
    attempt.predecessor = None;
    attempt.predecessor_receipt = None;
    let manifest = serde_json_canonicalizer::to_vec(&PackageManifest {
        protocol: PACKAGE_MANIFEST_PROTOCOL.to_owned(),
        version: 1,
        package_id: "widget-1".to_owned(),
        evidence_set_digest: evidence_digest.clone(),
        members,
        detached_signature_path: "attestations/package-manifest.sigstore.json".to_owned(),
        manifest_path: "manifest.json".to_owned(),
        attempt,
    })
    .expect("canonical manifest");
    fs::write(package.join("manifest.json"), &manifest).expect("manifest");
    fs::write(
        package.join("attestations/package-manifest.sigstore.json"),
        b"not a bundle",
    )
    .expect("signature");
    fs::write(root.join("trust-root.json"), EMPTY_TRUSTED_ROOT).expect("trust root");

    let mut request = verify_request(package);
    request.verify.expected_manifest_sha256 = digest_hex(&manifest);
    evidence_digest
        .as_str()
        .clone_into(&mut request.verify.expected_evidence_set_sha256);
    request.verify.trusted_root_path = root.join("trust-root.json");
    request.verify.expected_subjects[0].digest = archive;
    request
}

#[test]
#[trace("FR-099-AC-9", "FR-099-AC-11")]
fn command_runs_every_check_for_a_verify_request_built_from_the_public_type() {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    let request = unsigned_package(&root);
    let path = root.join("verify.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");

    let output = run("verify", &path);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let line: Value = serde_json::from_slice(&output.stdout).expect("result line");
    let state = |id: &str| {
        line["receipt"]["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .find(|check| check["checkId"] == id)
            .unwrap_or_else(|| panic!("check {id} in {line}"))["state"]
            .clone()
    };
    for id in [
        "package_inventory",
        "frozen_evidence_set",
        "report_consistency",
        "factual_outcomes",
        "subject_identity",
        "trust_policy",
    ] {
        assert_eq!(state(id), "satisfied", "{id}");
    }
    assert_eq!(state("producer_attestations"), "invalid");
    assert_eq!(state("package_signature"), "invalid");
}

/// The five files Quoin renders, as the preparation guide declares them.
const REPORT_MEMBERS: [(&str, PackageMemberKind); 5] = [
    ("report/index.html", PackageMemberKind::HtmlReport),
    (
        "report/assurance-report.json",
        PackageMemberKind::JsonReport,
    ),
    (
        "report/assurance-report.md",
        PackageMemberKind::MarkdownReport,
    ),
    (
        "report/workflow-summary.md",
        PackageMemberKind::WorkflowSummary,
    ),
    ("report/manifest.json", PackageMemberKind::Evidence),
];

/// What a renderer writes for one passing test result, in the order of
/// [`REPORT_MEMBERS`].
fn rendered_files(archive: &str, commit: Option<&str>, results: &str) -> [Vec<u8>; 5] {
    let report = serde_json::to_vec(&json!({
        "protocol": "quoin.assurance-report/v1", "schemaVersion": 1,
        "evidenceSetId": "widget-evidence",
        "subjects": [{
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "artifactName": "widget.tar.gz", "sha256": archive, "sourceRevision": commit
        }],
        "sources": [{"id": "unit-tests", "sha256": results}],
        "testActivities": [{"record": {"entries": [{"outcome": "pass"}]}}],
        "populationCompleteness": {"state": "complete"}
    }))
    .expect("encode report");
    let (page, text, summary) = (b"<p></p>", b"# r", b"# s");
    let manifest = serde_json::to_vec(&json!({
        "protocol": "quoin.assurance-report-manifest/v1", "schemaVersion": 1,
        "evidenceSetId": "widget-evidence", "modelSha256": digest_hex(&report),
        "inputs": {"unit-tests": results},
        "outputs": {
            "index.html": digest_hex(page), "assurance-report.json": digest_hex(&report),
            "assurance-report.md": digest_hex(text), "workflow-summary.md": digest_hex(summary)
        }
    }))
    .expect("encode report manifest");
    [
        page.to_vec(),
        report,
        text.to_vec(),
        summary.to_vec(),
        manifest,
    ]
}

/// The evidence set of one fictional archive built from `commit`.
fn evidence_set_of(commit: &str, archive: &str) -> String {
    json!({
        "protocol": EVIDENCE_SET_PROTOCOL, "version": 1,
        "evidenceSetId": "widget-evidence",
        "subjects": [{
            "protocol": SOFTWARE_SUBJECT_PROTOCOL, "schemaVersion": 1,
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "sourceRevision": commit, "artifactName": "widget.tar.gz", "digest": archive
        }],
        "intendedUse": null, "scope": "fictional scope", "requiredPopulation": [],
        "evidence": [], "producers": [], "policies": [],
        "createdAt": "2026-12-06T00:00:00Z"
    })
    .to_string()
}

/// The Quoin report request for that archive and its one test result.
fn report_request_of(commit: &str, archive: &str, results: &str) -> String {
    json!({
        "protocol": "quoin.assurance-report-request/v1", "schemaVersion": 1,
        "operation": "generate",
        "inputRoot": "package/evidence", "outputDirectory": "package/report",
        "evidenceSetId": "widget-evidence", "scope": "fictional scope",
        "subjects": [{
            "subjectId": "widget", "name": "widget", "version": "1.2.3",
            "artifactName": "widget.tar.gz", "sha256": archive, "sourceRevision": commit
        }],
        "expectedPopulation": {
            "declarationId": "widget-tests",
            "items": [{"itemId": "unit-tests-linux", "kind": "test_activity", "subjectId": "widget"}]
        },
        "inputs": [{
            "id": "unit-tests", "role": "test_activity", "path": "unit-tests.json",
            "sha256": results, "format": "json", "visibility": "public",
            "subjectId": "widget", "activityKind": "source_library",
            "platform": "linux-x86_64", "runIdentity": "unit-tests-1",
            "relationships": [{"relation": "satisfies_expected", "targetId": "unit-tests-linux"}]
        }]
    })
    .to_string()
}

/// Puts the report files where a stand-in renderer copies them from.
fn prepare_stand_in(root: &Path, rendered: [Vec<u8>; 5]) {
    let directory = root.join("rendered");
    fs::create_dir(&directory).expect("rendered directory");
    for ((path, _), bytes) in REPORT_MEMBERS.iter().zip(rendered) {
        let name = Path::new(path).file_name().expect("file name");
        fs::write(directory.join(name), bytes).expect("rendered file");
    }
}

/// Writes a workspace that is complete up to the renderer, with a statement
/// signed by a fictional Sigstore instance, and its prepare request file.
fn renderable_workspace(root: &Path, renderer: &Path) -> PathBuf {
    let package = root.join("package");
    for directory in ["package/evidence", "package/attestations", "checkout"] {
        fs::create_dir_all(root.join(directory)).expect("workspace directory");
    }
    let mut members: Vec<MemberDeclaration> = REPORT_MEMBERS
        .iter()
        .map(|(path, kind)| MemberDeclaration {
            path: (*path).to_owned(),
            kind: *kind,
        })
        .collect();
    let mut member = |path: &str, kind, bytes: &[u8]| {
        fs::write(package.join(path), bytes).expect("package member");
        members.push(MemberDeclaration {
            path: path.to_owned(),
            kind,
        });
        digest_hex(bytes)
    };
    let commit = "4".repeat(40);
    let archive = member(
        "widget.tar.gz",
        PackageMemberKind::SoftwareArchive,
        b"fictional software",
    );
    let results = member(
        "evidence/unit-tests.json",
        PackageMemberKind::Evidence,
        json!({
            "schemaVersion": 1, "suite": "SUITE-001", "tool": "widget-runner 1.0.0",
            "evidenceKind": "test", "timestamp": "2026-01-02T03:00:00Z",
            "entries": [{"symbol": "widget::starts", "outcome": "pass"}]
        })
        .to_string()
        .as_bytes(),
    );
    member(
        "evidence/set.json",
        PackageMemberKind::Evidence,
        evidence_set_of(&commit, &archive).as_bytes(),
    );
    let workflow = offline_fixture::Workflow {
        repository: "example/widget",
        path: ".github/workflows/build.yml",
        reference: "refs/tags/v1.2.3",
        source_repository: "example/widget",
        source_path: ".github/workflows/build.yml",
        source_reference: "refs/tags/v1.2.3",
    };
    let payload = json!({
        "_type": "https://in-toto.io/Statement/v1",
        "subject": [{"name": "widget.tar.gz", "digest": {"sha256": archive}}],
        "predicateType": "https://example.test/build/v1",
        "predicate": {}
    })
    .to_string();
    let instance = offline_fixture::Instance::new();
    let bundle = instance.bundle(&workflow, &commit, payload.as_bytes());
    let payload_path = "attestations/build.json";
    let bundle_path = "attestations/build.sigstore.json";
    member(
        payload_path,
        PackageMemberKind::Attestation,
        payload.as_bytes(),
    );
    member(
        bundle_path,
        PackageMemberKind::OriginalBundle,
        bundle.as_bytes(),
    );
    fs::write(root.join("trusted-root.json"), instance.trusted_root()).expect("trusted root");

    prepare_stand_in(root, rendered_files(&archive, Some(&commit), &results));
    let report_request = report_request_of(&commit, &archive, &results);
    fs::write(root.join("report-request.json"), &report_request).expect("report request");

    let mut request = prepare_request(root);
    request.prepare.report_request_sha256 = digest_hex(report_request.as_bytes());
    request.prepare.renderer_executable = renderer.to_owned();
    request.prepare.renderer_sha256 = digest_hex(&fs::read(renderer).expect("renderer"));
    request.prepare.signed_statements = vec![SignedStatement {
        payload_path: payload_path.to_owned(),
        bundle_path: bundle_path.to_owned(),
        subject_kind: SignedSubjectKind::Sha256,
        expected_subject: archive,
        signer: SignerPolicy {
            issuer: offline_fixture::ISSUER.to_owned(),
            ..signer(workflow.repository, workflow.path)
        },
        ..statement()
    }];
    request.prepare.expected_members = members;
    request.prepare.attempt.predecessor = None;
    request.prepare.attempt.predecessor_receipt = None;
    let path = root.join("prepare.json");
    fs::write(&path, serde_json::to_vec(&request).expect("encode")).expect("request");
    path
}

/// `prepare` with a home directory of its own, in a new workspace.
fn prepare_with(renderer: &Path) -> Output {
    let workspace = tempfile::tempdir().expect("workspace");
    let root = workspace.path().canonicalize().expect("canonical root");
    let request = renderable_workspace(&root, renderer);
    Command::new(env!("CARGO_BIN_EXE_engineering-assurance"))
        .args(["assurance-package", "prepare", "--request"])
        .arg(request)
        .env("HOME", root.join("home"))
        .output()
        .expect("command starts")
}

/// Where the refusal says the printed install puts the native executable, below
/// the directory it installs into.
const PRINTED_EXECUTABLE: &str = "node_modules/@agent-ix/quoin-<platform>/bin/quoin";

fn assert_names_the_release_to_install(output: &Output, renderer: &Path) {
    assert_eq!(
        error_code(output),
        "assurance_package_renderer_command_missing"
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    for part in [
        renderer.to_str().expect("UTF-8 path"),
        "`dossier assurance-report`",
        "0.46.0",
        "`npm install --prefix $HOME/.local/share/quoin-0.46.0 @agent-ix/quoin@0.46.0`",
        "`rendererExecutable`",
        &format!("`$HOME/.local/share/quoin-0.46.0/{PRINTED_EXECUTABLE}`"),
        "`rendererSha256`",
    ] {
        assert!(printed.contains(part), "{part}: {printed}");
    }
}

#[cfg(unix)]
#[test]
#[trace("FR-099-AC-25")]
fn prepare_names_the_quoin_to_install_when_the_renderer_lacks_the_command() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().expect("renderer directory");
    let directory = directory.path().canonicalize().expect("canonical path");
    let stand_in = |name: &str, stderr: &str, status: i32| {
        let path = directory.join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\necho '{stderr}' >&2\nexit {status}\n"),
        )
        .expect("renderer");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
        path
    };
    let not_found = "Error: command dossier:assurance-report not found";
    let missing = directory.join("missing");
    renderer_with(&missing, "another command", None);
    assert_names_the_release_to_install(&prepare_with(&missing), &missing);
    // Another status or another message is not that report.
    for renderer in [
        stand_in("status", not_found, 1),
        stand_in("other", "could not read assurance-report request", 2),
    ] {
        assert_eq!(
            error_code(&prepare_with(&renderer)),
            "assurance_package_renderer_failed"
        );
    }
}

/// A renderer that has only `command`. It answers any other argument list as
/// Quoin does: it reports the words before the first option as a
/// command that is not found, and exits 2. It notes each call beside itself.
/// With its command, it writes the report, or fails with `failure` if given.
#[cfg(unix)]
fn renderer_with(path: &Path, command: &str, failure: Option<i32>) {
    use std::os::unix::fs::PermissionsExt;
    let action = failure.map_or_else(
        || {
            "for request; do :; done\nbase=${request%/*}\n\
             exec /bin/cp -R \"$base/rendered\" \"$base/package/report\""
                .to_owned()
        },
        |status| format!("echo 'could not write the report' >&2\nexit {status}"),
    );
    let script = format!(
        "#!/bin/sh\nwords=\nfor word; do\n  case $word in -*) break ;; esac\n  \
         words=${{words:+$words }}$word\ndone\necho \"$words\" >> \"$0.calls\"\n\
         if [ \"$words\" = '{command}' ]; then\n{action}\nfi\n\
         name=\nfor word in $words; do name=${{name:+$name:}}$word; done\n\
         echo \" >   Error: command $name not found\" >&2\nexit 2\n"
    );
    fs::write(path, script).expect("renderer");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("mode");
}

#[cfg(unix)]
#[test]
#[trace("FR-099-AC-32")]
fn prepare_runs_the_report_command_that_the_renderer_says_it_has() {
    const OF_QUOIN: &str = "dossier assurance-report";
    const OF_DOSSIER: &str = "assurance-report";
    let directory = tempfile::tempdir().expect("renderer directory");
    let directory = directory.path().canonicalize().expect("canonical path");
    let both: &[&str] = &[OF_QUOIN, OF_DOSSIER];
    // The file names say the opposite of what the programs have.
    for (name, command, failure, calls, refusal) in [
        ("dossier", OF_QUOIN, None, &both[..1], None),
        ("quoin", OF_DOSSIER, None, both, None),
        (
            "first-fails",
            OF_QUOIN,
            Some(2),
            &both[..1],
            Some("assurance_package_renderer_failed"),
        ),
        (
            "second-fails",
            OF_DOSSIER,
            Some(2),
            both,
            Some("assurance_package_renderer_failed"),
        ),
        (
            "neither",
            "another command",
            None,
            both,
            Some("assurance_package_renderer_command_missing"),
        ),
    ] {
        let renderer = directory.join(name);
        renderer_with(&renderer, command, failure);
        let output = prepare_with(&renderer);
        let noted = fs::read_to_string(directory.join(format!("{name}.calls"))).expect("calls");
        assert_eq!(noted.lines().collect::<Vec<_>>(), calls, "{name}");
        if let Some(refusal) = refusal {
            assert_eq!(error_code(&output), refusal, "{name}");
            continue;
        }
        assert_renders(&output);
    }
}

/// The prepare result names the package and each file of the report.
fn assert_renders(output: &Output) {
    assert!(output.status.success(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout).expect("prepare result");
    assert_eq!(result["packageId"], "widget-1");
    let members = result["manifest"]["members"].as_array().expect("members");
    for (path, _) in REPORT_MEMBERS {
        assert!(
            members.iter().any(|member| member["path"] == path),
            "{path}: {result}"
        );
    }
}

/// The native executable beside the npm launcher of a published release.
#[cfg(feature = "real-tool-tests")]
fn native_quoin(version: &str) -> PathBuf {
    let launcher = quoin_releases::quoin(version)
        .canonicalize()
        .expect("npm launcher");
    let scope = launcher.ancestors().nth(3).expect("package scope");
    let system = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let machine = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    // npm put it where the refusal says, for this platform.
    let printed = PRINTED_EXECUTABLE.replace("<platform>", &format!("{system}-{machine}"));
    let executable = scope.join(format!("quoin-{system}-{machine}/bin/quoin"));
    assert!(executable.ends_with(printed), "{}", executable.display());
    executable
}

#[cfg(feature = "real-tool-tests")]
#[test]
#[trace("FR-099-AC-25")]
fn published_quoin_renders_the_report_of_a_package_or_is_refused_by_name() {
    assert_renders(&prepare_with(&native_quoin(quoin_releases::WITH_COMMANDS)));

    let renderer = native_quoin(quoin_releases::WITHOUT_COMMANDS);
    assert_names_the_release_to_install(&prepare_with(&renderer), &renderer);
}

/// The same check for any other renderer, such as a build of Dossier.
#[cfg(feature = "real-tool-tests")]
#[test]
#[ignore = "needs EA_TEST_REPORT_RENDERER, the absolute path of a renderer"]
#[trace("FR-099-AC-32")]
fn the_named_renderer_renders_the_report_of_a_package() {
    let renderer = std::env::var_os("EA_TEST_REPORT_RENDERER").expect("a named renderer");
    assert_renders(&prepare_with(Path::new(&renderer)));
}
