// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! One positive check for each `offline-verify` route, over the fictional
//! project `fictional/project`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use engineering_assurance::{
    attestation_signing::{STATEMENT_V1_TYPE, StatementV1, git_object_sha256},
    attestation_verify::{
        ApprovalSource, AttestationVerificationError, CYCLONEDX_PREDICATE, PROVENANCE_PREDICATE,
        ReleaseInputs, ReleaseVerdicts, SignedStatement, SummaryFacts, TEST_RESULT_PREDICATE,
        VERIFICATION_SUMMARY_PREDICATE, build_verification_summary_with, canonical_digest,
        policy_uri, verifier_id,
    },
    change_record::PREDICATE_TYPE as CHANGE_RECORD_PREDICATE,
    receipt::{RECEIPT_NOTES_REF, ReceiptBundleSet},
};
use ix_signet::{
    ErrorLayer,
    enrollment::{PublicEnrollment, PublicKey},
    keys::{KeyRole, KeyType, SignerMode},
    openssh::AuthenticatorClass,
    session,
    statement::{
        NAMESPACES, PROTOCOL_VERSION, Profile, Purpose, Request, Response, SignatureEntry,
        Statement, StatementFields, digest,
    },
};
use serde_json::{Value, json};

use crate::offline_fixture::{Instance, RUN, Repository, Workflow, blob_id, sha256, tag_payload};
use crate::offline_ssh_key::TestKey;

/// The approval tag every fixture repository has.
pub const TAG: &str = "approval-one";
/// A registered identity and issuer that no fixture certificate has.
pub const OTHER_IDENTITY: &str = "other@example.invalid";
pub const OTHER_ISSUER: &str = "https://other.example";
const PROJECT: &str = "fictional/project";
const PULL_REQUEST: &str = "fictional/project#1";
const APPROVAL_PREDICATE: &str = "https://schemas.agent-ix.ai/attestation/approval/v1";
const PACKAGE_PREDICATE: &str =
    "https://schemas.agent-ix.ai/attestation/release-assurance-package/v1";
const RECORD_PATH: &str = "releases/one.md";
const SNAPSHOT_PATH: &str = "releases/one.json";
const ARTIFACT: &[u8] = b"fictional software";

const RELEASE_WORKFLOW: Workflow = Workflow {
    repository: "fictional/tooling",
    path: ".github/workflows/attest.yml",
    reference: "refs/tags/v1",
    source_repository: PROJECT,
    source_path: ".github/workflows/release.yml",
    source_reference: "refs/tags/v1.0.0",
};
const MAIN_WORKFLOW: Workflow = Workflow {
    source_path: ".github/workflows/main.yml",
    source_reference: "refs/heads/main",
    ..RELEASE_WORKFLOW
};

/// Path, kind and content of a package member.
pub type Member = (&'static str, &'static str, Vec<u8>);

/// The bundle `line` with one character of its signature changed.
pub fn damaged(line: &str) -> String {
    let mut bundle: Value = serde_json::from_str(line).expect("bundle is JSON");
    let signature = bundle
        .pointer_mut("/dsseEnvelope/signatures/0/sig")
        .expect("bundle has a signature");
    let mut text = signature.as_str().expect("signature is text").to_owned();
    let changed = if text.as_bytes()[40] == b'A' {
        "B"
    } else {
        "A"
    };
    text.replace_range(40..=40, changed);
    *signature = text.into();
    bundle.to_string()
}

/// Test results that are no clean pass, each with the lines a refusal states.
pub fn unclean_tests() -> Vec<(Value, Vec<(&'static str, &'static str)>)> {
    let failed = ("failed test", "signature-check");
    let warned = ("warned test", "slow-check");
    vec![
        (
            json!({"result": "FAILED", "failedTests": ["signature-check"]}),
            vec![("test result", "FAILED"), failed],
        ),
        (
            json!({"result": "PASSED", "failedTests": ["signature-check"]}),
            vec![("test result", "PASSED"), failed],
        ),
        (
            json!({"result": "FAILED", "failedTests": []}),
            vec![("test result", "FAILED")],
        ),
        (
            json!({"result": "WARNED", "warnedTests": ["slow-check"]}),
            vec![("test result", "WARNED"), warned],
        ),
        (
            json!({"result": "PASSED", "warnedTests": ["slow-check"]}),
            vec![("test result", "PASSED"), warned],
        ),
        (json!({"result": "passed"}), vec![("test result", "passed")]),
        (json!({"result": true}), vec![("test result", "true")]),
        (json!({}), vec![("test result", "none stated")]),
        (
            json!({"result": "PASSED", "failedTests": "signature-check"}),
            vec![
                ("test result", "PASSED"),
                ("failed test", "not a list: signature-check"),
            ],
        ),
        (
            json!({"result": "PASSED", "failedTests": null}),
            vec![
                ("test result", "PASSED"),
                ("failed test", "not a list: null"),
            ],
        ),
    ]
}

/// What a package says about its evidence and its tests.
pub struct PackageContent {
    /// Folder of the package, below the evidence folder.
    pub folder: &'static str,
    /// `requiredPopulation` of the evidence set, which holds `provenance` only.
    pub required: Value,
    /// `populationCompleteness.state` of the report.
    pub population: &'static str,
    /// `testActivities` of the report.
    pub activities: Value,
}

impl PackageContent {
    /// Evidence for the one required name and one passed test.
    pub fn complete(folder: &'static str) -> Self {
        Self {
            folder,
            required: json!(["provenance"]),
            population: "complete",
            activities: json!([{ "record": { "entries": [{ "outcome": "pass" }] } }]),
        }
    }
}

/// A fictional project with everything signed for it.
pub struct Evidence {
    _directory: tempfile::TempDir,
    pub root: PathBuf,
    pub instance: Instance,
    pub repository: Repository,
    /// The key of Alice, who approves records and releases.
    pub key: TestKey,
    pub base: String,
    /// The commit that adds the release record.
    pub release: String,
    /// The meaning a release tag made by [`Evidence::release_tag`] states.
    pub tag_meaning: String,
    /// The meaning the approval statement of a receipt states.
    pub statement_meaning: String,
    /// The test-result predicate of a receipt.
    pub receipt_tests: Value,
    /// The status of the change record of a receipt: `passed` or `failed`.
    pub receipt_status: &'static str,
    /// Another commit on top of the base.
    pub merged: String,
    allowed_signers: String,
    pub trusted_root: String,
}

impl Evidence {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().expect("temporary directory");
        // A link in the temporary path would make every path below it one.
        #[cfg(unix)]
        let root = directory.path().canonicalize().expect("temporary path");
        #[cfg(not(unix))]
        let root = directory.path().to_owned();
        let repository = Repository::new(&root.join("repository"));
        let base = repository.commit(None, &[("src/lib.rs", b"first")]);
        let merged = repository.commit(Some(&base), &[("src/lib.rs", b"second")]);
        let mut evidence = Self {
            _directory: directory,
            root,
            instance: Instance::new(),
            repository,
            key: TestKey::ed25519(1),
            base,
            release: String::new(),
            tag_meaning: "reviewed".to_owned(),
            statement_meaning: "approve".to_owned(),
            receipt_tests: passed_tests(),
            receipt_status: "passed",
            merged,
            allowed_signers: String::new(),
            trusted_root: String::new(),
        };
        let line = format!("alice {}\n", evidence.key.public_line());
        evidence.allowed_signers = evidence.write("allowed-signers", line.as_bytes());
        let root = evidence.instance.trusted_root();
        evidence.trusted_root = evidence.write("trusted-root", root.as_bytes());
        let record = evidence.release_record();
        evidence.release = evidence.repository.commit(
            Some(&evidence.base),
            &[(RECORD_PATH, record.as_bytes()), (SNAPSHOT_PATH, b"{}")],
        );
        let tag = tag_payload(TAG, &evidence.base, "REC-1", "sha256:one");
        evidence.repository.tag(TAG, &evidence.signed_tag(&tag));
        evidence
    }

    /// Writes a file and returns its absolute path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.root.join(name);
        fs::write(&path, bytes).expect("fixture file");
        path_text(path)
    }

    fn write_json(&self, name: &str, value: &Value) -> String {
        self.write(name, value.to_string().as_bytes())
    }

    /// A tag object with Alice's SSH signature.
    pub fn signed_tag(&self, payload: &str) -> Vec<u8> {
        let signature = self.key.sign("git", payload.as_bytes());
        format!("{payload}{signature}").into_bytes()
    }

    pub fn approval(&self) -> Value {
        tag_check(self, "approval", TAG)
    }

    pub fn gitsign_approval(&self) -> Value {
        let (tag, email) = ("gitsign", "approver@example.invalid");
        let issuer = crate::offline_fixture::ISSUER;
        let payload = tag_payload(tag, &self.base, "REC-1", "sha256:one");
        let object = self.instance.gitsign(email, &payload, true);
        self.repository.tag(tag, &object);
        // The registry names every pair a test expects, so that only the
        // certificate can fail to match.
        let entries: Vec<Value> = [
            (email, issuer),
            (OTHER_IDENTITY, issuer),
            (email, OTHER_ISSUER),
        ]
        .into_iter()
        .map(|(identity, issuer)| {
            json!({
                "certificate_identity": identity,
                "certificate_oidc_issuer": issuer,
                "principal": "alice"
            })
        })
        .collect();
        let registry = json!({
            "protocol": "engineering-assurance.gitsign-identity-registry/v1",
            "entries": entries
        });
        let mut check = tag_check(self, "gitsign", tag);
        check["trust"]["gitsign"] = json!({
            "certificate_identity": email,
            "certificate_oidc_issuer": issuer,
            "identity_registry_path": self.write_json("registry", &registry),
            "trusted_root_path": self.trusted_root
        });
        check
    }

    /// A response that names the key `enrolled` and is signed by `signer`,
    /// with a window from 100 to 200.
    pub fn response(&self, enrolled: &TestKey, signer: &TestKey) -> Value {
        let public = PublicEnrollment::new(
            "alice",
            vec![PublicKey {
                role: KeyRole::Primary,
                mode: SignerMode::Software,
                key_type: KeyType::Ed25519,
                declared_class: AuthenticatorClass::Software,
                fingerprint: enrolled.fingerprint(),
                allowed_signers_line: format!(
                    "alice namespaces=\"{}\" {}",
                    NAMESPACES.join(","),
                    enrolled.public_line()
                ),
            }],
        )
        .expect("fixture enrollment");
        let policy = self.root.join("signet-policy");
        if !policy.exists() {
            let record = serde_json::to_vec(&public).expect("enrollment is JSON");
            session::private_dir(&policy, ErrorLayer::Policy).expect("policy directory");
            for (name, bytes) in [
                ("allowed-signers", public.allowed_signers()),
                ("trusted-signer.json", record),
            ] {
                session::write_new(&policy.join(name), &bytes, ErrorLayer::Policy)
                    .expect("policy file");
            }
        }
        let subject = digest(b"subject");
        let statement = Statement::try_from(StatementFields {
            version: PROTOCOL_VERSION,
            purpose: Purpose::EaApproval {
                repository: PROJECT.to_owned(),
                record_id: "REC-1".to_owned(),
            },
            audience: "fictional".to_owned(),
            subject_digest: subject.clone(),
            principal: "alice".to_owned(),
            signers: public.signers(),
            request_id: "11111111-1111-4111-8111-111111111111".to_owned(),
            nonce: Some("22222222-2222-4222-8222-222222222222".to_owned()),
            issued_at: 100,
            expires_at: Some(200),
        })
        .expect("fixture statement");
        let request = Request::new(statement, Profile::FullV2).expect("fixture request");
        let signature = signer.sign(
            request.statement().fields().purpose.namespace(),
            &request.signing_bytes().expect("signing bytes"),
        );
        let entry = SignatureEntry {
            role: KeyRole::Primary,
            signature,
        };
        let response = Response::new(request, vec![entry]).expect("fixture response");
        let response = serde_json::to_value(&response).expect("response is JSON");
        let name = format!("response-{}", &sha256(signer.public_line().as_bytes())[..8]);
        json!({
            "id": "response",
            "route": "signed-response",
            "artifact": self.write_json(&name, &response),
            "trust": {
                "policy_directory": path_text(policy),
                "purpose": "ea_approval",
                "audience": "fictional",
                "subject_digest": subject,
                "principal": "alice",
                "evaluation_time": 150
            }
        })
    }

    /// Writes a statement and its bundle; returns the paths as a request does.
    fn signed_files(&self, name: &str, workflow: &Workflow, commit: &str, payload: &[u8]) -> Value {
        let bundle = self.instance.bundle(workflow, commit, payload);
        json!({
            "payload_path": self.write(&format!("{name}.json"), payload),
            "bundle_path": self.write(&format!("{name}.bundle"), bundle.as_bytes())
        })
    }

    /// The receipt of the merged commit.
    pub fn receipt(&self) -> Value {
        json!({
            "id": "receipt",
            "route": "receipt",
            "artifact": path_text(self.repository.path.clone()),
            "trust": self.receipt_trust(&self.merged)
        })
    }

    /// Notes the receipt of the merged commit on `commit` too.
    pub fn copy_receipt_to(&self, commit: &str) {
        let note = self.receipt_note(&self.merged).1;
        self.repository.note(RECEIPT_NOTES_REF, commit, &note);
    }

    /// The change record, test result and summary lines of one receipt of
    /// `commit`, with an approval statement or without one.
    pub fn receipt_lines(
        &self,
        commit: &str,
        time_verified: &str,
        passed: bool,
        approved: bool,
    ) -> [String; 3] {
        let tests = if passed {
            passed_tests()
        } else {
            failed_tests()
        };
        self.receipt_lines_with(commit, time_verified, passed, approved, &tests)
    }

    /// The same lines over another test result.
    pub fn receipt_lines_with(
        &self,
        commit: &str,
        time_verified: &str,
        passed: bool,
        approved: bool,
        tests: &Value,
    ) -> [String; 3] {
        let group = self
            .receipt_group(commit, time_verified, passed, approved, tests)
            .1;
        [&group.change_record, &group.test_result, &group.summary].map(Value::to_string)
    }

    /// Replaces the note of `commit`.
    pub fn note_receipts(&self, commit: &str, lines: &[&str]) {
        let note = lines.join("\n") + "\n";
        self.repository
            .note(RECEIPT_NOTES_REF, commit, note.as_bytes());
    }

    fn receipt_trust(&self, commit: &str) -> Value {
        let (approval, note) = self.receipt_note(commit);
        self.repository.note(RECEIPT_NOTES_REF, commit, &note);
        let policy = json!({
            "protocol": "engineering-assurance.approval-policy/v1",
            "required_roles": ["engineer"],
            "individuals": { "alice": [{ "source": "github", "id": "123" }] },
            "roles": { "engineer": ["alice"] },
            "agents": []
        });
        let name = format!("approval-{}", &commit[..8]);
        json!({
            "repository": PROJECT,
            "commit": commit,
            "merged_pull_request": PULL_REQUEST,
            "trusted_root_path": self.trusted_root,
            "receipt_signer": MAIN_WORKFLOW.signer(),
            "receipt_source": {
                "repository": PROJECT,
                "workflow_path": MAIN_WORKFLOW.source_path,
                "event": "push",
                "source_ref": MAIN_WORKFLOW.source_reference
            },
            "approval_signer": MAIN_WORKFLOW.signer(),
            "role_policy_path": self.write_json("role-policy", &policy),
            "approval_statements": [
                self.signed_files(&name, &MAIN_WORKFLOW, commit, &approval)
            ]
        })
    }

    /// The approval statement of `commit` and the receipt note that covers it.
    fn receipt_note(&self, commit: &str) -> (Vec<u8>, Vec<u8>) {
        let (approval, bundles) = self.receipt_group(
            commit,
            "2026-01-01T00:00:00Z",
            self.receipt_status == "passed",
            true,
            &self.receipt_tests,
        );
        (approval, bundles.encode_note().expect("receipt note"))
    }

    /// The approval statement of `commit` and a receipt that covers it.
    fn receipt_group(
        &self,
        commit: &str,
        time_verified: &str,
        passed: bool,
        approved: bool,
        tests: &Value,
    ) -> (Vec<u8>, ReceiptBundleSet) {
        let commit_sha256 = git_object_sha256(&self.repository.commit_bytes(commit));
        let subject = json!([{
            "name": PROJECT,
            "digest": {
                "gitCommit": commit,
                "gitTree": self.repository.tree_of(commit),
                "sha256": commit_sha256
            }
        }]);
        let approval = statement(
            &json!([{
                "name": PROJECT,
                "digest": { "gitCommit": commit, "sha256": commit_sha256 }
            }]),
            APPROVAL_PREDICATE,
            &json!({
                "source": "github",
                "approver": "github:123",
                "approver_name": "alice",
                "role": "engineer",
                "meaning": self.statement_meaning,
                "signed_at": "2026-01-01T00:00:00Z",
                "head_commit": self.base,
                "pull_request": PULL_REQUEST,
                "merged_commit": commit
            }),
        );
        let test_result = statement(&subject, TEST_RESULT_PREDICATE, tests);
        let approvals = if approved {
            json!([{
                "role": "engineer",
                "verdict": "covered",
                "statement_digest": statement_digest(&approval)
            }])
        } else {
            json!([{ "role": "engineer", "verdict": "missing" }])
        };
        let zero = format!("sha256:{}", "0".repeat(64));
        let change_record = statement(
            &subject,
            CHANGE_RECORD_PREDICATE,
            &json!({
                "record_id": "11111111-1111-4111-8111-111111111111",
                "status": if passed { "passed" } else { "failed" },
                "ticket": { "kind": "linear_issue", "id": "FIC-1" },
                "criteria": [],
                "spec_criteria": [],
                "reviews": [],
                "approvals": approvals,
                "test_results": statement_digest(&test_result),
                "agent_bom": zero,
                "private_form": zero,
                "failures": if passed { json!([]) } else { json!(["gate_failed"]) }
            }),
        );
        let summary = statement(
            &subject,
            VERIFICATION_SUMMARY_PREDICATE,
            &json!({
                "verifier": { "id": "fictional" },
                "timeVerified": time_verified,
                "resourceUri": "fictional",
                "policy": { "uri": "fictional" },
                "inputAttestations": [
                    { "uri": "change", "digest": { "sha256": statement_digest(&change_record) } },
                    { "uri": "test", "digest": { "sha256": statement_digest(&test_result) } }
                ],
                "verificationResult": if passed { "PASSED" } else { "FAILED" },
                "verifiedLevels": []
            }),
        );
        let bundle = |payload: &[u8]| {
            let bundle = self.instance.bundle(&MAIN_WORKFLOW, commit, payload);
            serde_json::from_str(&bundle).expect("bundle is JSON")
        };
        let bundles = ReceiptBundleSet {
            change_record: bundle(&change_record),
            test_result: bundle(&test_result),
            summary: bundle(&summary),
        };
        (approval, bundles)
    }

    pub fn release_record(&self) -> String {
        format!(
            "---\nid: REL-1\ntitle: Release one\ntype: Release\nname: Release one\n\
             baseline_commit: \"{}\"\nsnapshot_path: {SNAPSHOT_PATH}\n\
             decision_owner: alice\n---\n\nThe release record.\n",
            self.base
        )
    }

    /// The digest an approval of the release record names.
    pub fn record_digest(&self) -> String {
        format!("git-blob:{}", blob_id(self.release_record().as_bytes()))
    }

    /// Tags `commit` as Alice's approval of the release record; returns `name`.
    pub fn release_tag<'a>(&self, name: &'a str, commit: &str, record_digest: &str) -> &'a str {
        let payload = tag_payload(name, commit, "REL-1", record_digest).replace(
            "Signed-off-meaning: reviewed",
            &format!("Signed-off-meaning: {}", self.tag_meaning),
        );
        self.repository.tag(name, &self.signed_tag(&payload));
        name
    }

    /// The release attestation set. With `retained`, the approvals of the
    /// release commit are in its receipt rather than in the signed tag alone.
    pub fn release(&self, retained: bool) -> Value {
        self.release_over(
            retained,
            &[("project.tar.gz", ARTIFACT)],
            &passed_tests(),
            true,
        )
    }

    /// Like [`Self::release`], over the named release artifacts.
    pub fn release_of(&self, retained: bool, artifacts: &[(&str, &[u8])]) -> Value {
        self.release_over(retained, artifacts, &passed_tests(), true)
    }

    /// The same set over another test result, under a summary that states
    /// `PASSED` whatever that result is.
    pub fn release_with_tests(&self, retained: bool, tests: &Value) -> Value {
        self.release_over(retained, &[("project.tar.gz", ARTIFACT)], tests, true)
    }

    /// The same set under a summary that names no `approvalSource`, as
    /// versions before 0.13.0 wrote it.
    pub fn release_without_approval_source(&self) -> Value {
        let artifacts: &[(&str, &[u8])] = &[("project.tar.gz", ARTIFACT)];
        self.release_over(false, artifacts, &passed_tests(), false)
    }

    fn release_over(
        &self,
        retained: bool,
        artifacts: &[(&str, &[u8])],
        tests: &Value,
        names_approval_source: bool,
    ) -> Value {
        let tag = self.release_tag("v1.0.0", &self.release, &self.record_digest());
        let subject: Value = artifacts
            .iter()
            .map(|(name, bytes)| json!({ "name": name, "digest": { "sha256": sha256(bytes) } }))
            .collect();
        let provenance = statement(&subject, PROVENANCE_PREDICATE, &json!({}));
        let sbom = statement(&subject, CYCLONEDX_PREDICATE, &json!({}));
        let test_result = statement(&subject, TEST_RESULT_PREDICATE, tests);
        let unsigned = |payload| SignedStatement {
            payload,
            bundle_json: "",
        };
        let mut summary = build_verification_summary_with(
            &SummaryFacts {
                repository: PROJECT.to_owned(),
                tag: tag.to_owned(),
                commit: self.release.clone(),
                policy_uri: policy_uri(PROJECT, "main"),
                verifier_id: verifier_id(
                    RELEASE_WORKFLOW.repository,
                    RELEASE_WORKFLOW.path,
                    RELEASE_WORKFLOW.reference,
                ),
                resource_uri: None,
                time_verified: "2026-01-01T00:00:00Z".to_owned(),
                verdicts: ReleaseVerdicts {
                    release_verified: true,
                    roles_satisfied: true,
                    approval_source: if retained {
                        ApprovalSource::PerPrStatements
                    } else {
                        ApprovalSource::SignedTag
                    },
                },
            },
            ReleaseInputs {
                provenance: unsigned(&provenance),
                sbom: unsigned(&sbom),
                test_result: unsigned(&test_result),
            },
            |bytes| Ok(sha256(bytes)),
            |document, _| {
                serde_json::from_slice(document.payload)
                    .map_err(|_| AttestationVerificationError::PredicateInvalid)
            },
        )
        .expect("release summary");
        summary
            .predicate
            .insert("verificationResult".to_owned(), json!("PASSED"));
        if !names_approval_source {
            summary
                .predicate
                .remove("approvalSource")
                .expect("the summary named its source");
        }
        let summary = summary.canonical_bytes().expect("summary is JSON");
        let sink = sink_config(retained);
        let files = |name: &str, payload: &[u8]| {
            let name = format!("{name}-{retained}");
            self.signed_files(&name, &RELEASE_WORKFLOW, &self.release, payload)
        };
        let mut check = json!({
            "id": "release",
            "route": "release-attestation",
            "artifact": path_text(self.repository.path.clone()),
            "trust": {
                "repository": PROJECT,
                "base_branch": "main",
                "tag": tag,
                "record_path": RECORD_PATH,
                "allowed_signers_path": self.allowed_signers,
                "trusted_root_path": self.trusted_root,
                "signer": RELEASE_WORKFLOW.signer(),
                "source": {
                    "repository": PROJECT,
                    "workflow_path": RELEASE_WORKFLOW.source_path,
                    "event": "push",
                    "source_ref_prefix": "refs/tags/v"
                },
                "sink_config_path": self.write_json(&format!("sink-{retained}"), &sink),
                "artifacts": artifacts
                    .iter()
                    .map(|(name, bytes)| json!({ "name": name, "path": self.write(name, bytes) }))
                    .collect::<Vec<_>>(),
                "statements": {
                    "provenance": files("provenance", &provenance),
                    "sbom": files("sbom", &sbom),
                    "test_result": files("test-result", &test_result),
                    "summary": files("summary", &summary)
                }
            }
        });
        if retained {
            check["trust"]["receipt"] = self.receipt_trust(&self.release);
        }
        check
    }

    /// The assurance report over `provenance` and the manifest that binds it.
    fn reports(&self, provenance: &[u8], content: &PackageContent) -> (Vec<u8>, Vec<u8>) {
        let report = json!({
            "protocol": "quoin.assurance-report/v1",
            "schemaVersion": 1,
            "evidenceSetId": "evidence-one",
            "subjects": [{
                "subjectId": "project",
                "name": "Project",
                "version": "1.0.0",
                "artifactName": "project.tar.gz",
                "sha256": sha256(ARTIFACT),
                "sourceRevision": self.release
            }],
            "populationCompleteness": { "state": content.population },
            "testActivities": content.activities,
            "sources": [{ "id": "provenance", "sha256": sha256(provenance) }]
        })
        .to_string()
        .into_bytes();
        let report_manifest = json!({
            "protocol": "quoin.assurance-report-manifest/v1",
            "schemaVersion": 1,
            "evidenceSetId": "evidence-one",
            "modelSha256": sha256(&report),
            "outputs": {
                "index.html": sha256(b"html"),
                "assurance-report.json": sha256(&report),
                "assurance-report.md": sha256(b"markdown"),
                "workflow-summary.md": sha256(b"summary")
            },
            "inputs": { "provenance": sha256(provenance) }
        })
        .to_string()
        .into_bytes();
        (report, report_manifest)
    }

    /// The members of the assurance package and its evidence set digest.
    fn package_members(&self, content: &PackageContent) -> (Vec<Member>, String) {
        let subject = json!({
            "protocol": "engineering-assurance.software-subject/v1",
            "schemaVersion": 1,
            "subjectId": "project",
            "name": "Project",
            "version": "1.0.0",
            "sourceRevision": self.release,
            "artifactName": "project.tar.gz",
            "digest": sha256(ARTIFACT)
        });
        let provenance = statement(
            &json!([{ "name": "project.tar.gz", "digest": { "sha256": sha256(ARTIFACT) } }]),
            PROVENANCE_PREDICATE,
            &json!({}),
        );
        let provenance_bundle = self
            .instance
            .bundle(&RELEASE_WORKFLOW, &self.release, &provenance);
        let evidence_set = json!({
            "protocol": "engineering-assurance.evidence-set/v1",
            "version": 1,
            "evidenceSetId": "evidence-one",
            "subjects": [subject],
            "intendedUse": null,
            "scope": "fictional",
            "requiredPopulation": content.required,
            "evidence": [{
                "evidenceId": "provenance",
                "location": "evidence/provenance.json",
                "digest": sha256(&provenance),
                "producerId": "builder",
                "subjects": [{ "subjectId": "project", "digest": sha256(ARTIFACT) }]
            }],
            "producers": [{
                "producerId": "builder",
                "name": "Fictional builder",
                "version": "1",
                "invocationId": "run-1"
            }],
            "policies": [],
            "createdAt": "2026-01-01T00:00:00Z"
        });
        let evidence_digest = sha256(
            &serde_json_canonicalizer::to_vec(&evidence_set).expect("canonical evidence set"),
        );
        let (report, report_manifest) = self.reports(&provenance, content);
        let members = vec![
            (
                "evidence/evidence-set.json",
                "evidence",
                evidence_set.to_string().into_bytes(),
            ),
            (
                "evidence/provenance.bundle",
                "original_bundle",
                provenance_bundle.into_bytes(),
            ),
            ("evidence/provenance.json", "attestation", provenance),
            ("reports/assurance-report.json", "json_report", report),
            (
                "reports/assurance-report.md",
                "markdown_report",
                b"markdown".to_vec(),
            ),
            ("reports/index.html", "html_report", b"html".to_vec()),
            ("reports/manifest.json", "evidence", report_manifest),
            (
                "reports/workflow-summary.md",
                "workflow_summary",
                b"summary".to_vec(),
            ),
            (
                "software/project.tar.gz",
                "software_archive",
                ARTIFACT.to_vec(),
            ),
        ];
        (members, evidence_digest)
    }

    /// Writes and signs the package; returns its manifest digest.
    fn seal_package(&self, root: &Path, members: &[Member], evidence_digest: &str) -> String {
        let mut inventory = Vec::new();
        for (path, kind, bytes) in members {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("member directory")).expect("package tree");
            fs::write(file, bytes).expect("package member");
            inventory.push(json!({
                "path": path,
                "kind": kind,
                "byteLength": bytes.len(),
                "digest": sha256(bytes)
            }));
        }
        let manifest = serde_json_canonicalizer::to_vec(&json!({
            "protocol": "engineering-assurance.package-manifest/v1",
            "version": 1,
            "packageId": "package-one",
            "evidenceSetDigest": evidence_digest,
            "members": inventory,
            "detachedSignaturePath": "attestations/package-manifest.sigstore.json",
            "manifestPath": "manifest.json",
            "attempt": {
                "protocol": "engineering-assurance.verification-attempt/v1",
                "version": 1,
                "attemptId": "attempt-one",
                "packageId": "package-one",
                "kind": "initial",
                "predecessor": null,
                "reason": null,
                "actor": "fictional",
                "occurredAt": "2026-01-01T00:00:00Z",
                "predecessorReceipt": null
            }
        }))
        .expect("canonical manifest");
        let manifest_sha256 = sha256(&manifest);
        let sealed: StatementV1 = serde_json::from_slice(&statement(
            &json!([{ "name": "manifest.json", "digest": { "sha256": manifest_sha256 } }]),
            PACKAGE_PREDICATE,
            &json!({
                "protocol": "engineering-assurance.package-predicate/v1",
                "packageId": "package-one",
                "manifestSha256": manifest_sha256,
                "evidenceSetSha256": evidence_digest
            }),
        ))
        .expect("package statement");
        let signature = self.instance.bundle(
            &RELEASE_WORKFLOW,
            &self.release,
            &sealed.canonical_bytes().expect("canonical statement"),
        );
        fs::create_dir_all(root.join("attestations")).expect("package tree");
        fs::write(root.join("manifest.json"), &manifest).expect("package manifest");
        fs::write(
            root.join("attestations/package-manifest.sigstore.json"),
            signature,
        )
        .expect("package signature");
        manifest_sha256
    }

    /// A sealed assurance package.
    pub fn package(&self) -> Value {
        self.package_with(&PackageContent::complete("package"))
    }

    /// A sealed assurance package with the given content, signed like
    /// [`Self::package`].
    pub fn package_with(&self, content: &PackageContent) -> Value {
        let root = self.root.join(content.folder);
        let (members, evidence_digest) = self.package_members(content);
        self.sealed_check(root, members, evidence_digest)
    }

    /// [`Self::package_with`] with members, and the evidence-set digest the
    /// manifest names, altered before the manifest is written and signed.
    pub fn package_altered(
        &self,
        content: &PackageContent,
        alter: &dyn Fn(&mut Vec<Member>, &mut String),
    ) -> Value {
        let root = self.root.join(content.folder);
        let (mut members, mut evidence_digest) = self.package_members(content);
        alter(&mut members, &mut evidence_digest);
        self.sealed_check(root, members, evidence_digest)
    }

    fn sealed_check(&self, root: PathBuf, members: Vec<Member>, evidence_digest: String) -> Value {
        let manifest_sha256 = self.seal_package(&root, &members, &evidence_digest);
        json!({
            "id": "package",
            "route": "signed-package",
            "artifact": path_text(root),
            "trust": {
                "expected_package_id": "package-one",
                "expected_manifest_sha256": manifest_sha256,
                "expected_evidence_set_sha256": evidence_digest,
                "evidence_set_path": "evidence/evidence-set.json",
                "trusted_root_path": self.trusted_root,
                "signer": RELEASE_WORKFLOW.signer(),
                "expected_subjects": [{
                    "subjectId": "project",
                    "name": "Project",
                    "version": "1.0.0",
                    "sourceRevision": self.release,
                    "artifactName": "project.tar.gz",
                    "digest": sha256(ARTIFACT)
                }],
                "signed_statements": [{
                    "id": "provenance",
                    "payloadPath": "evidence/provenance.json",
                    "bundlePath": "evidence/provenance.bundle",
                    "predicateType": PROVENANCE_PREDICATE,
                    "subject": { "softwareSubjects": ["project"] },
                    "expectedSourceRevision": self.release,
                    "expectedRunInvocationUri": RUN,
                    "signer": RELEASE_WORKFLOW.signer()
                }],
                "required_statement_ids": ["provenance"]
            }
        })
    }
}

/// Where a release keeps its records: a private store when `retained`.
fn sink_config(retained: bool) -> Value {
    if retained {
        json!({
            "protocol": "engineering-assurance.sink-config/v1",
            "sink": "private_store",
            "private_store": { "destination": "fictional/records" }
        })
    } else {
        json!({ "protocol": "engineering-assurance.sink-config/v1", "sink": "none" })
    }
}

/// The check of a tag that approves record REC-1.
pub fn tag_check(evidence: &Evidence, id: &str, tag: &str) -> Value {
    json!({
        "id": id,
        "route": "approval-tag",
        "artifact": path_text(evidence.repository.path.clone()),
        "trust": {
            "tag": tag,
            "record_id": "REC-1",
            "record_digest": "sha256:one",
            "allowed_signers_path": evidence.allowed_signers
        }
    })
}

fn path_text(path: PathBuf) -> String {
    path.into_os_string().into_string().expect("UTF-8 path")
}

fn failed_tests() -> Value {
    json!({
        "result": "FAILED",
        "configuration": {},
        "passedTests": [],
        "warnedTests": [],
        "failedTests": ["fictional"]
    })
}

fn passed_tests() -> Value {
    json!({
        "result": "PASSED",
        "configuration": {},
        "passedTests": ["fictional"],
        "warnedTests": [],
        "failedTests": []
    })
}

fn statement(subject: &Value, predicate_type: &str, predicate: &Value) -> Vec<u8> {
    json!({
        "_type": STATEMENT_V1_TYPE,
        "subject": subject,
        "predicateType": predicate_type,
        "predicate": predicate
    })
    .to_string()
    .into_bytes()
}

/// The digest a receipt names a statement by.
fn statement_digest(payload: &[u8]) -> String {
    let digest = canonical_digest(payload, |bytes| Ok(sha256(bytes)));
    format!("sha256:{}", digest.expect("canonical statement"))
}
