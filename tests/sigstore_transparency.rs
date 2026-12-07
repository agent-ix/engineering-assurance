// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! What the production bundle verifier asks of each transparency requirement,
//! checked with real Sigstore material.
//!
//! No signature material is committed here. The published bundles are read at
//! test time from the test data published inside the Apache-2.0
//! `sigstore-verify` crate of the sigstore-rust project that this build
//! resolves, and the published trusted roots are the ones that dependency ships.
//! Where a case needs an authority's key, the test makes throwaway material.

use std::{collections::BTreeSet, fs, path::PathBuf, process::Command, sync::OnceLock};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use engineering_assurance::attestation_signing::{
    BundleVerifier, ExpectedSubject, SigstoreBundleVerifier, SubjectKind, TransparencyRequirement,
    VerificationFailure, VerificationStatus, WorkflowIdentityPolicy, verify_statement,
};
use ix_trace_rs::trace;
use serde_json::{Value, json};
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

/// The extensions of the throwaway certificates.
const EXTENSIONS: &str = "\
[authority]
basicConstraints=critical,CA:TRUE
keyUsage=critical,keyCertSign,cRLSign
subjectKeyIdentifier=hash
[intermediate]
basicConstraints=critical,CA:TRUE,pathlen:0
keyUsage=critical,keyCertSign,cRLSign
extendedKeyUsage=codeSigning
subjectKeyIdentifier=hash
authorityKeyIdentifier=keyid
[signer]
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=codeSigning
subjectAltName=critical,URI:https://github.com/fictional/repository/.github/workflows/release.yml@refs/heads/main
authorityKeyIdentifier=keyid
1.3.6.1.4.1.57264.1.1=ASN1:UTF8String:https://token.actions.githubusercontent.com
1.3.6.1.4.1.57264.1.8=ASN1:UTF8String:https://token.actions.githubusercontent.com
[timestamper]
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=critical,timeStamping
authorityKeyIdentifier=keyid
[tsa]
default_tsa=clock
[clock]
serial=serial
signer_digest=sha256
default_policy=1.2.3.4.1
digests=sha256
";

const DSSE_TYPE: &str = "application/vnd.in-toto+json";

/// Fictional signing material, made for one test run with the OpenSSL `openssl`
/// command: a `GitHub, Inc.` authority, another authority and a timestamp
/// authority in one root; a bundle signed under the first; and a bundle signed
/// under an intermediate that bears the `GitHub, Inc.` name but that the other
/// authority issued.
struct Authorities {
    directory: tempfile::TempDir,
    trusted_root: TrustedRoot,
    genuine: String,
    forged: String,
}

impl Authorities {
    fn openssl(directory: &tempfile::TempDir, arguments: &str, last: &[&str]) {
        let output = Command::new("openssl")
            .args(arguments.split_whitespace())
            .args(last)
            .current_dir(directory.path())
            .output()
            .expect("openssl runs");
        assert!(
            output.status.success(),
            "openssl {arguments}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A key and a certificate: self-signed, or signed by `issuer`.
    fn certificate(
        directory: &tempfile::TempDir,
        name: &str,
        subject: &str,
        issuer: Option<&str>,
        extensions: &str,
    ) {
        Self::openssl(
            directory,
            &format!(
                "genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 \
                 -pkeyopt ec_param_enc:named_curve -out {name}.key"
            ),
            &[],
        );
        Self::openssl(
            directory,
            &format!("req -new -config extensions -key {name}.key -out {name}.csr -subj"),
            &[subject],
        );
        let signed_by = issuer.map_or_else(
            || format!("-signkey {name}.key"),
            |issuer| format!("-CA {issuer}.pem -CAkey {issuer}.key -CAcreateserial"),
        );
        Self::openssl(
            directory,
            &format!(
                "x509 -req -in {name}.csr {signed_by} -days 30 -sha256 \
                 -extfile extensions -extensions {extensions} -out {name}.pem"
            ),
            &[],
        );
        Self::openssl(
            directory,
            &format!("x509 -in {name}.pem -outform der -out {name}.der"),
            &[],
        );
    }

    fn encoded(directory: &tempfile::TempDir, file: &str) -> String {
        STANDARD.encode(fs::read(directory.path().join(file)).expect("openssl wrote the file"))
    }

    /// A bundle without a log entry: `signer`'s signature over the statement,
    /// timed by the timestamp authority, with `chain` as its certificates.
    fn bundle(directory: &tempfile::TempDir, signer: &str, chain: &[&str]) -> String {
        Self::openssl(
            directory,
            &format!("dgst -sha256 -sign {signer}.key -out {signer}.sig signed"),
            &[],
        );
        Self::openssl(
            directory,
            &format!("ts -query -data {signer}.sig -sha256 -cert -out {signer}.tsq"),
            &[],
        );
        Self::openssl(
            directory,
            &format!(
                "ts -reply -config extensions -queryfile {signer}.tsq -signer timestamper.pem \
                 -inkey timestamper.key -out {signer}.tsr"
            ),
            &[],
        );
        let certificates: Vec<Value> = chain
            .iter()
            .map(|name| json!({ "rawBytes": Self::encoded(directory, &format!("{name}.der")) }))
            .collect();
        // A single certificate takes the current bundle form; a chain is only
        // allowed by the earlier one.
        let (media_type, member, value) = match certificates.as_slice() {
            [leaf] => (
                "application/vnd.dev.sigstore.bundle.v0.3+json",
                "certificate",
                leaf.clone(),
            ),
            _ => (
                "application/vnd.dev.sigstore.bundle+json;version=0.2",
                "x509CertificateChain",
                json!({ "certificates": certificates }),
            ),
        };
        let statement = fs::read(directory.path().join("statement")).expect("statement");
        let time = Self::encoded(directory, &format!("{signer}.tsr"));
        let mut bundle = json!({
            "mediaType": media_type,
            "verificationMaterial": {
                "tlogEntries": [],
                "timestampVerificationData": {
                    "rfc3161Timestamps": [{ "signedTimestamp": time }]
                }
            },
            "dsseEnvelope": {
                "payload": STANDARD.encode(statement),
                "payloadType": DSSE_TYPE,
                "signatures": [{ "sig": Self::encoded(directory, &format!("{signer}.sig")) }]
            }
        });
        bundle["verificationMaterial"][member] = value;
        bundle.to_string()
    }

    fn new() -> Self {
        let version = Command::new("openssl")
            .arg("version")
            .output()
            .expect("openssl runs");
        assert!(
            version.stdout.starts_with(b"OpenSSL "),
            "this test needs OpenSSL on PATH: others sign timestamps with SHA-1"
        );
        let directory = tempfile::tempdir().expect("temporary directory");
        let write = |name: &str, content: &[u8]| {
            fs::write(directory.path().join(name), content).expect("temporary file");
        };
        write(
            "extensions",
            format!("[req]\ndistinguished_name=dn\n[dn]\n{EXTENSIONS}").as_bytes(),
        );
        write("serial", b"01\n");
        let statement = json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [{ "name": "artifact", "digest": { "sha256": "0".repeat(64) } }],
            "predicateType": "example/predicate/v1",
            "predicate": {}
        })
        .to_string();
        write("statement", statement.as_bytes());
        // The DSSE pre-authentication encoding, which is what gets signed.
        let signed = format!(
            "DSSEv1 {} {DSSE_TYPE} {} {statement}",
            DSSE_TYPE.len(),
            statement.len()
        );
        write("signed", signed.as_bytes());

        let github = "/O=GitHub, Inc./CN=Fictional Authority";
        let other = "/O=Example/CN=Fictional Other Authority";
        let clock = "/O=GitHub, Inc./CN=Fictional Clock";
        for (name, subject, issuer, extensions) in [
            ("github", github, None, "authority"),
            ("other", other, None, "authority"),
            ("clockroot", clock, None, "authority"),
            (
                "timestamper",
                "/O=Example/CN=Fictional Timestamper",
                Some("clockroot"),
                "timestamper",
            ),
            ("forged", github, Some("other"), "intermediate"),
            ("genuineleaf", "/CN=genuine", Some("github"), "signer"),
            ("forgedleaf", "/CN=forged", Some("forged"), "signer"),
        ] {
            Self::certificate(&directory, name, subject, issuer, extensions);
        }

        let authority = |organization: &str, names: &[&str]| {
            let certificates: Vec<Value> = names
                .iter()
                .map(
                    |name| json!({ "rawBytes": Self::encoded(&directory, &format!("{name}.der")) }),
                )
                .collect();
            json!({
                "subject": { "organization": organization },
                "uri": "fictional",
                "certChain": { "certificates": certificates },
                "validFor": { "start": "2020-01-01T00:00:00Z" }
            })
        };
        let trusted_root = root(
            &json!({
                "mediaType": "application/vnd.dev.sigstore.trustedroot+json;version=0.1",
                "tlogs": [],
                "ctlogs": [],
                "certificateAuthorities": [
                    authority("GitHub, Inc.", &["github"]),
                    authority("Example", &["other"])
                ],
                "timestampAuthorities": [
                    authority("GitHub, Inc.", &["timestamper", "clockroot"])
                ]
            })
            .to_string(),
        );
        let genuine = Self::bundle(&directory, "genuineleaf", &["genuineleaf"]);
        let forged = Self::bundle(&directory, "forgedleaf", &["forgedleaf", "forged"]);
        Self {
            directory,
            trusted_root,
            genuine,
            forged,
        }
    }
}

/// The excuse belongs to the authority that ends the certificate's path. A key
/// of another authority in the root can issue an intermediate that bears the
/// `GitHub, Inc.` name, and the bundle can carry it.
#[test]
#[trace("FR-064-AC-32", "FR-064-AC-33")]
fn only_a_path_to_a_github_instance_authority_waives_the_certificate_timestamp() {
    let Authorities {
        directory,
        trusted_root,
        genuine,
        forged,
    } = Authorities::new();
    let check = |trusted_root: &TrustedRoot, bundle: &str, transparency| {
        verifier(trusted_root).verify(
            &payload(bundle),
            bundle,
            &policy(
                "fictional/repository",
                ".github/workflows/release.yml",
                "refs/heads/main",
                transparency,
            ),
        )
    };
    let invalid = Err(VerificationFailure::InvalidSignature);
    let timestamp_only = TransparencyRequirement::TimestampOnly;

    assert_eq!(check(&trusted_root, &genuine, timestamp_only), Ok(()));
    assert_eq!(check(&trusted_root, &forged, timestamp_only), invalid);
    for bundle in [&genuine, &forged] {
        let public_log = TransparencyRequirement::PublicLog;
        assert_eq!(check(&trusted_root, bundle, public_log), invalid);
    }

    // The same certificate and path, once the root no longer names its
    // authority, or its timestamp authority, as GitHub's.
    let mut unnamed = trusted_root.clone();
    unnamed.certificate_authorities[0].subject.organization = Some("Example".to_owned());
    assert_eq!(check(&unnamed, &genuine, timestamp_only), invalid);
    let mut unnamed_time = trusted_root.clone();
    unnamed_time.timestamp_authorities[0].subject.organization = None;
    assert_eq!(check(&unnamed_time, &genuine, timestamp_only), invalid);
    drop(directory);
}
