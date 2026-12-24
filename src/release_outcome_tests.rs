// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Outcomes of the release role evaluation, the signed summary and
//! `attestation-verify` over one fictional release: a real repository with an
//! SSH-signed tag, a local bare private store, a fixture verifier and a fake
//! `gh`.

use engineering_assurance::identifiers::github_url;
use std::{
    fs,
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use engineering_assurance::{
    attestation_signing::{
        AuthenticatedWorkflowClaims, BundleVerifier, TransparencyRequirement, VerificationFailure,
        WorkflowIdentityPolicy,
    },
    producer_execution::private_git_store::{
        GitDestinationResolver, GitPrivateStore, RecordPublisherIdentity,
    },
    record_sink::{
        config::{PolicySource, SinkKind},
        form::{PrivateRecord, PublicRecord, RecordId, Signature},
        leak::PublicPathProof,
        sink::{ApprovalStatementPublishOutcome, PrivateStore, Signer, SigningFailed, StoreError},
    },
};
use ix_trace_rs::trace;
use serde_json::{Value, json};

use crate::{
    attestation_verify_host,
    github_trust_root_host::TrustRootError,
    release_roles_host,
    release_roles_host::RoleSources,
    release_summary_host,
    test_support::{fake_gh, run_in},
};

const REPOSITORY: &str = "fictional/product";
const EA: &str = "agent-ix/engineering-assurance";
const EA_WORKFLOW: &str = ".github/workflows/release-attestation.yml";
const EA_REF: &str = "refs/tags/v0.9.0";
const OWNER: &str = "owner@example.test";

fn url(tail: &str) -> String {
    github_url(tail)
}

/// A bundle binds exactly one payload to one signing repository.
fn signature_of(payload: &[u8], repository: &str) -> String {
    let mut bound = repository.as_bytes().to_vec();
    bound.extend_from_slice(payload);
    format!("AA{}==", sigstore_verify::crypto::sha256(&bound).to_hex())
}

fn dsse(payload: &[u8]) -> String {
    json!({
        "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
        "verificationMaterial": {"certificate": {"rawBytes": "dGVzdA=="}},
        "dsseEnvelope": {
            "payloadType": "application/vnd.in-toto+json",
            "payload": STANDARD.encode(payload),
            "signatures": [{"sig": "dGVzdA=="}]
        }
    })
    .to_string()
}

#[derive(Clone)]
struct Signatures;

impl Signer for Signatures {
    fn sign_for_public_log(&self, _: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
        Err(SigningFailed)
    }

    fn sign_without_public_log(&self, canonical: &[u8]) -> Result<String, SigningFailed> {
        Ok(signature_of(canonical, REPOSITORY))
    }

    fn signed_payload(&self, _: &str) -> Result<Vec<u8>, SigningFailed> {
        Err(SigningFailed)
    }
}

impl BundleVerifier for Signatures {
    fn verify(
        &self,
        payload: &[u8],
        bundle: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<(), VerificationFailure> {
        let attested = policy.repository == EA && bundle == dsse(payload);
        if attested || bundle == signature_of(payload, &policy.repository) {
            Ok(())
        } else {
            Err(VerificationFailure::InvalidSignature)
        }
    }

    fn verify_with_claims(
        &self,
        payload: &[u8],
        bundle: &str,
        policy: &WorkflowIdentityPolicy,
    ) -> Result<Option<AuthenticatedWorkflowClaims>, VerificationFailure> {
        self.verify(payload, bundle, policy)?;
        Ok(Some(AuthenticatedWorkflowClaims {
            source_repository_uri: Some(url(REPOSITORY)),
            source_repository_ref: Some("refs/tags/v1".into()),
            build_config_uri: Some(url(&format!(
                "{REPOSITORY}/.github/workflows/release.yml@refs/tags/v1"
            ))),
            build_trigger: Some("push".into()),
        }))
    }
}

/// The store keeps `outcome` bundles in the shape its signature type accepts.
struct Outcomes<'a> {
    last: std::cell::RefCell<Vec<u8>>,
    inner: &'a Signatures,
}

impl Signer for Outcomes<'_> {
    fn sign_for_public_log(&self, proof: &PublicPathProof<'_>) -> Result<String, SigningFailed> {
        self.inner.sign_for_public_log(proof)
    }

    fn sign_without_public_log(&self, canonical: &[u8]) -> Result<String, SigningFailed> {
        *self.last.borrow_mut() = canonical.to_vec();
        self.inner.sign_without_public_log(canonical)
    }

    fn signed_payload(&self, _: &str) -> Result<Vec<u8>, SigningFailed> {
        Ok(self.last.borrow().clone())
    }

    fn verification_bundle(&self, bundle: &str) -> Result<String, SigningFailed> {
        engineering_assurance::attestation_signing::record_signature_bundle(bundle)
    }
}

struct LocalStore(String);

impl GitDestinationResolver for LocalStore {
    fn resolve(&self, _: &str) -> Result<String, StoreError> {
        Ok(self.0.clone())
    }
}

struct Policy(Vec<u8>);

impl PolicySource for Policy {
    fn base_branch_protected(&self) -> Option<bool> {
        Some(true)
    }

    fn read_from_base_branch(&self, _: &str) -> Option<Vec<u8>> {
        Some(self.0.clone())
    }
}

fn run(program: &str, directory: &Path, arguments: &[&str]) -> String {
    String::from_utf8(run_in(program, directory, arguments))
        .expect("utf-8")
        .trim()
        .to_owned()
}

fn git(repository: &Path, arguments: &[&str]) -> String {
    let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    all.extend_from_slice(arguments);
    run("git", repository, &all)
}

/// The protected workflow identities of the fictional repository. A baseline
/// repository (sink `none`) lists only the release attester.
fn workflow_identities(retaining: bool) -> Vec<u8> {
    let mut identities = if retaining {
        vec![
            json!({"role": "record_publisher", "issuer": "i", "repository": REPOSITORY,
             "workflow_path": ".github/workflows/publish.yml", "ref": "refs/heads/main"}),
            json!({"role": "statement_writer", "issuer": "i", "repository": REPOSITORY,
             "workflow_path": ".github/workflows/writer.yml", "ref": "refs/heads/main"}),
        ]
    } else {
        Vec::new()
    };
    identities.push(
        json!({"role": "release_attester", "issuer": "i", "repository": EA,
             "workflow_path": EA_WORKFLOW, "ref": EA_REF, "source_repository": REPOSITORY,
             "source_workflow_path": ".github/workflows/release.yml", "event": "push",
             "provenance_workflow_path": ".github/workflows/native-release-build.yml",
             "source_ref_prefix": "refs/tags/v"}),
    );
    json!({
        "protocol": "engineering-assurance.workflow-identities/v1",
        "identities": identities
    })
    .to_string()
    .into_bytes()
}

fn policy_files(
    public_key: &str,
    identities: &[u8],
    required_roles: &[&str],
    unstaffed: &[&str],
    sink: &Value,
) -> [(&'static str, Vec<u8>); 4] {
    let mut roles = serde_json::Map::new();
    let mut individuals = serde_json::Map::new();
    for (index, role) in required_roles.iter().enumerate() {
        let person = format!("person{index}");
        let staffed = !unstaffed.contains(role);
        roles.insert(
            (*role).to_owned(),
            if staffed { json!([person]) } else { json!([]) },
        );
        individuals.insert(
            person,
            json!([{"source": "github", "id": format!("{}", 1234 + index)}]),
        );
    }
    [
        (
            "allowed_signers",
            format!("{OWNER} {public_key}").into_bytes(),
        ),
        ("workflow-identities.json", identities.to_vec()),
        (
            "approval-policy.json",
            json!({
                "protocol": "engineering-assurance.approval-policy/v1",
                "required_roles": required_roles,
                "individuals": individuals,
                "roles": roles
            })
            .to_string()
            .into_bytes(),
        ),
        ("sinks.json", sink.to_string().into_bytes()),
    ]
}

struct Release {
    root: tempfile::TempDir,
    commit: String,
    identities: Vec<u8>,
    resolver: LocalStore,
}

impl Release {
    fn new(required_roles: &[&str], unstaffed: &[&str]) -> Self {
        Self::with_sink(
            required_roles,
            unstaffed,
            &json!({
                "protocol": "engineering-assurance.sink-config/v1",
                "sink": "private_store",
                "private_store": {"destination": "fictional/private-records"}
            }),
        )
    }

    fn with_sink(required_roles: &[&str], unstaffed: &[&str], sink: &Value) -> Self {
        Self::build(required_roles, unstaffed, sink, None)
    }

    /// A release whose protected base has this meanings file.
    fn with_meanings(required_roles: &[&str], meanings: &Value) -> Self {
        Self::build(
            required_roles,
            &[],
            &json!({
                "protocol": "engineering-assurance.sink-config/v1",
                "sink": "private_store",
                "private_store": {"destination": "fictional/private-records"}
            }),
            Some(meanings),
        )
    }

    fn build(
        required_roles: &[&str],
        unstaffed: &[&str],
        sink: &Value,
        meanings: Option<&Value>,
    ) -> Self {
        let root = tempfile::tempdir().expect("fixture root");
        let key = root.path().join("key");
        run(
            "ssh-keygen",
            root.path(),
            &["-q", "-t", "ed25519", "-N", "", "-f", "key"],
        );
        let public_key = fs::read_to_string(key.with_extension("pub")).expect("public key");
        let repository = root.path().join("repo");
        let policy_directory = repository.join(".engineering-assurance");
        fs::create_dir_all(&policy_directory).expect("policy directory");
        let retaining = sink["sink"] != "none";
        let identities = workflow_identities(retaining);
        let files = policy_files(&public_key, &identities, required_roles, unstaffed, sink);
        for (name, bytes) in files {
            // A baseline repository holds no role policy.
            if !retaining && name == "approval-policy.json" {
                continue;
            }
            fs::write(policy_directory.join(name), bytes).expect("policy file");
        }
        if let Some(meanings) = meanings {
            fs::write(
                policy_directory.join("release-meanings.json"),
                meanings.to_string(),
            )
            .expect("meanings file");
        }
        fs::write(repository.join("a.md"), "item\n").expect("item");
        git(&repository, &["init", "-q", "-b", "main"]);
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "baseline"]);
        let baseline = git(&repository, &["rev-parse", "HEAD"]);
        fs::write(
            repository.join("record.md"),
            format!(
                "---\nid: REL-1\ntitle: R\ntype: Release\nname: R\nbaseline_commit: \"{baseline}\"\nsnapshot_path: snapshot.json\ndecision_owner: {OWNER}\naccepted_anomalies: []\n---\n\nRelease.\n"
            ),
        )
        .expect("record");
        fs::write(
            repository.join("snapshot.json"),
            "{\"m\":\"snapshot-bytes\"}\n",
        )
        .expect("snapshot");
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "release"]);
        let commit = git(&repository, &["rev-parse", "HEAD"]);
        git(
            &repository,
            &[
                "remote",
                "add",
                "origin",
                &url(&format!("{REPOSITORY}.git")),
            ],
        );
        git(
            &repository,
            &["update-ref", "refs/remotes/origin/main", &commit],
        );
        let bare = root.path().join("store.git");
        run(
            "git",
            root.path(),
            &["init", "-q", "--bare", "-b", "main", "store.git"],
        );
        let resolver = LocalStore(format!("file://{}", bare.display()));
        let release = Self {
            root,
            commit,
            identities,
            resolver,
        };
        release.tag(true);
        release
    }

    fn repository(&self) -> PathBuf {
        self.root.path().join("repo")
    }

    /// Point `v1` at the release commit, signed or merely annotated.
    fn tag(&self, signed: bool) {
        self.tag_stating(signed, "approved");
    }

    fn tag_stating(&self, signed: bool, meaning: &str) {
        let repository = self.repository();
        let record = git(&repository, &["rev-parse", "HEAD:record.md"]);
        let message = format!(
            "R\n\nApproved-Record-Id: REL-1\nApproved-Record-Digest: git-blob:{record}\nSigned-off-meaning: {meaning}"
        );
        let key = format!(
            "user.signingkey={}",
            self.root.path().join("key.pub").display()
        );
        let kind = if signed { "-s" } else { "-a" };
        git(
            &repository,
            &[
                "-c",
                "gpg.format=ssh",
                "-c",
                &key,
                "tag",
                "-f",
                kind,
                "-m",
                &message,
                "v1",
                &self.commit,
            ],
        );
    }

    fn gh(&self, pull_requests: Option<Value>) -> PathBuf {
        let pulls = format!(
            "repos/{REPOSITORY}/commits/{}/pulls?per_page=100",
            self.commit
        );
        let mut responses = vec![
            (
                "repos/fictional/product",
                json!({"default_branch": "main", "private": true}),
            ),
            (
                "repos/fictional/product/branches/main",
                json!({"protected": true, "commit": {"sha": self.commit}}),
            ),
        ];
        if let Some(rows) = pull_requests {
            responses.push((&pulls, rows));
        }
        fake_gh(self.root.path(), &responses)
    }

    fn commit_object_sha256(&self) -> String {
        engineering_assurance::attestation_signing::git_object_sha256(&run_in(
            "git",
            &self.root.path().join("repo"),
            &["cat-file", "commit", &self.commit],
        ))
    }

    fn merged(&self) -> Value {
        json!([{"number": 27, "merged_at": "2026-11-27T00:00:00Z",
                     "merge_commit_sha": self.commit}])
    }

    /// Retain one published approval of `role` by the policy's `index`th person.
    fn approve(&self, role: &str, index: u8) {
        self.approve_stating(role, index, "approve release");
    }

    /// Retain one published approval that states `meaning`.
    fn approve_stating(&self, role: &str, index: u8, meaning: &str) {
        let signatures = Signatures;
        let outcomes = Outcomes {
            last: Vec::new().into(),
            inner: &signatures,
        };
        let policy = Policy(self.identities.clone());
        let store = GitPrivateStore::new(
            &self.resolver,
            &outcomes,
            &signatures,
            &policy,
            &RecordPublisherIdentity {
                repository: REPOSITORY.to_owned(),
                workflow_path: ".github/workflows/publish.yml".to_owned(),
                reference: "refs/heads/main".to_owned(),
            },
            REPOSITORY,
            "git",
        )
        .expect("publisher is listed");
        let statement = json!({
            "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
            "subject": [{"name": REPOSITORY, "digest": {
                "gitCommit": self.commit, "sha256": self.commit_object_sha256()}}],
            "predicateType": "https://schemas.agent-ix.ai/attestation/approval/v1",
            "predicate": {
                "source": "github",
                "approver": format!("github:{}", 1234 + u32::from(index)),
                "approver_name": "fixture person",
                "role": role,
                "meaning": meaning,
                "signed_at": "2026-11-14T10:00:00Z",
                "head_commit": self.commit,
                "pull_request": format!("{REPOSITORY}#27"),
                "merged_commit": self.commit
            }
        });
        let canonical = serde_json_canonicalizer::to_vec(&statement).expect("canonical");
        let digest = sigstore_verify::crypto::sha256(&canonical).to_hex();
        let id = RecordId::from_random_bytes([index + 1; 16]);
        let public = PublicRecord::from_json(
            json!({
                "protocol": "engineering-assurance.record-public/v1",
                "record_id": id.as_str(),
                "kind": "approval",
                "subject": {"kind": "repo", "id": REPOSITORY},
                "references": [],
                "hashes": {"statement": format!("sha256:{digest}")},
                "verdicts": {"approval": "satisfied"},
                "timestamps": {"created": "2026-11-14T10:00:00Z"}
            })
            .to_string()
            .as_bytes(),
        )
        .expect("public form");
        let mut private = PrivateRecord::new(public.record_id.clone());
        private.statement = Some(json!({
            "statement": statement,
            "signature_bundle": signature_of(&canonical, REPOSITORY)
        }));
        let destination = "fictional/private-records";
        store
            .prepare_record(destination, &private, &public, SinkKind::PrivateStore)
            .expect("record prepares");
        let mut signed = public.clone();
        let public_bytes = public.signed_bytes().expect("public bytes");
        // The production signer stores the base64 of the bundle in this member.
        let bundle = STANDARD.encode(signature_of(&public_bytes, REPOSITORY));
        signed.signature = Some(Signature::try_from(bundle).expect("bundle"));
        store
            .write_public(destination, &signed)
            .expect("public form");
        store
            .write_publish_outcome(
                destination,
                &public.record_id,
                SinkKind::PrivateStore,
                ApprovalStatementPublishOutcome::Published,
            )
            .expect("outcome");
    }

    fn sources<'a>(&'a self, gh: &'a Path) -> RoleSources<'a> {
        RoleSources {
            gh: gh.as_os_str(),
            resolver: &self.resolver,
            verifier_for: &|_| Ok(Box::new(Signatures)),
        }
    }

    /// The role evaluation's result code, or the satisfied pull request.
    fn roles(&self, pull_requests: Option<Value>) -> Result<String, &'static str> {
        self.outcome(pull_requests).map(|outcome| match outcome {
            release_roles_host::RoleOutcome::Satisfied(found) => found.pull_request,
            release_roles_host::RoleOutcome::NotRetained => "not_retained".to_owned(),
        })
    }

    fn outcome(
        &self,
        pull_requests: Option<Value>,
    ) -> Result<release_roles_host::RoleOutcome, &'static str> {
        let gh = self.gh(pull_requests);
        release_roles_host::evaluate(
            &release_roles_host::Request {
                protocol: release_roles_host::REQUEST_PROTOCOL.to_owned(),
                repository: self.repository(),
                github_repository: REPOSITORY.to_owned(),
                base_branch: "main".to_owned(),
                tag: "v1".to_owned(),
                commit: self.commit.clone(),
            },
            &self.sources(&gh),
        )
        .map_err(|error| error.code())
    }

    /// Write a two-artifact attestation set, signing the summary with the
    /// production builder, and return the `attestation-verify` request.
    fn attestation_set(&self) -> Vec<u8> {
        self.attestation_set_with_role_status("satisfied")
    }

    fn attestation_set_with_role_status(&self, role_status: &str) -> Vec<u8> {
        let root = self.root.path();
        let mut subjects = Vec::new();
        let mut artifacts = Vec::new();
        for name in ["one.tar.gz", "two.tar.gz"] {
            fs::write(root.join(name), name).expect("artifact");
            let digest = sigstore_verify::crypto::sha256(name.as_bytes()).to_hex();
            subjects.push(json!({"name": name, "digest": {"sha256": digest}}));
            artifacts.push(json!({"name": name, "path": root.join(name)}));
        }
        let predicates = [
            (
                "provenance",
                engineering_assurance::attestation_verify::PROVENANCE_PREDICATE,
            ),
            (
                "sbom",
                engineering_assurance::attestation_verify::CYCLONEDX_PREDICATE,
            ),
            (
                "test_result",
                engineering_assurance::attestation_verify::TEST_RESULT_PREDICATE,
            ),
        ];
        let mut statements = serde_json::Map::new();
        let mut files = |name: &str, payload: &[u8], bundle: &str| {
            let paths = (
                root.join(format!("{name}.json")),
                root.join(format!("{name}.bundle")),
            );
            fs::write(&paths.0, payload).expect("payload");
            fs::write(&paths.1, bundle).expect("bundle");
            statements.insert(
                name.to_owned(),
                json!({"payload": paths.0, "bundle": paths.1}),
            );
        };
        for (name, predicate_type) in predicates {
            let payload = json!({
                "_type": engineering_assurance::attestation_signing::STATEMENT_V1_TYPE,
                "subject": subjects,
                "predicateType": predicate_type,
                "predicate": {"result": "PASSED"}
            })
            .to_string();
            files(name, payload.as_bytes(), &dsse(payload.as_bytes()));
        }
        let output = root.join("summary.signed");
        let request = release_summary_host::parse(
            json!({
                "protocol": "engineering-assurance.release-summary-request/v1",
                "github_repository": REPOSITORY,
                "base_branch": "main",
                "tag": "v1",
                "commit": self.commit,
                "signer_repository": EA,
                "signer_workflow_path": EA_WORKFLOW,
                "signer_ref": EA_REF,
                "transparency": "timestamp_only",
                "release_status": "released",
                "role_status": role_status,
                "provenance_bundle": root.join("provenance.bundle"),
                "sbom_bundle": root.join("sbom.bundle"),
                "test_result_bundle": root.join("test_result.bundle"),
                "output_bundle": output
            })
            .to_string()
            .as_bytes(),
        )
        .expect("summary request");
        let signed = std::cell::RefCell::new(Vec::new());
        release_summary_host::summarize(
            &request,
            TransparencyRequirement::TimestampOnly,
            &Signatures,
            &|canonical| {
                *signed.borrow_mut() = canonical.to_vec();
                Ok(dsse(canonical))
            },
        )
        .expect("summary is signed");
        let bundle = fs::read_to_string(&output).expect("summary bundle");
        files("summary", &signed.borrow(), &bundle);
        json!({
            "protocol": "engineering-assurance.attestation-verify-request/v1",
            "github_repository": REPOSITORY,
            "repository": self.repository(),
            "tag": "v1",
            "record_path": "record.md",
            "allowed_signers_path": ".engineering-assurance/allowed_signers",
            "base_branch": "main",
            "signer_repository": EA,
            "signer_workflow_path": EA_WORKFLOW,
            "signer_ref": EA_REF,
            "transparency": "timestamp_only",
            "artifacts": artifacts,
            "statements": statements
        })
        .to_string()
        .into_bytes()
    }

    /// Signs another test result into the written set, and a summary that
    /// states `PASSED` over it.
    fn replace_test_result(&self, predicate: &Value) {
        self.rewrite_set(predicate, |_| {});
    }

    /// Like [`Self::replace_test_result`], with a further edit of the summary.
    fn rewrite_set(&self, predicate: &Value, edit: impl FnOnce(&mut Value)) {
        let root = self.root.path();
        let read = |name: &str| -> Value {
            let bytes = fs::read(root.join(format!("{name}.json"))).expect("statement");
            serde_json::from_slice(&bytes).expect("statement JSON")
        };
        let write = |name: &str, statement: &Value| {
            let payload = serde_json_canonicalizer::to_vec(statement).expect("canonical");
            fs::write(root.join(format!("{name}.json")), &payload).expect("payload");
            fs::write(root.join(format!("{name}.bundle")), dsse(&payload)).expect("bundle");
            sigstore_verify::crypto::sha256(&payload).to_hex()
        };
        let mut tests = read("test_result");
        tests["predicate"] = predicate.clone();
        let digest = write("test_result", &tests);
        let mut summary = read("summary");
        assert_eq!(summary["predicate"]["verificationResult"], "PASSED");
        summary["predicate"]["inputAttestations"][2]["digest"]["sha256"] = json!(digest);
        edit(&mut summary);
        write("summary", &summary);
    }

    fn refusal(&self, request: &[u8]) -> (&'static str, String) {
        let gh = self.gh(Some(self.merged()));
        let error = attestation_verify_host::execute_with(request, &self.sources(&gh))
            .expect_err("the set is refused");
        (error.code(), error.to_string())
    }

    fn verify_set(&self, request: &[u8]) -> Result<Value, &'static str> {
        self.verify_set_with(request, Some(self.merged()))
    }

    fn verify_set_with(
        &self,
        request: &[u8],
        pull_requests: Option<Value>,
    ) -> Result<Value, &'static str> {
        let gh = self.gh(pull_requests);
        attestation_verify_host::execute_with(request, &self.sources(&gh))
            .map(|line| serde_json::from_slice(&line).expect("result"))
            .map_err(|error| error.code())
    }
}

#[trace(
    "FR-067-AC-5",
    "FR-067-AC-1",
    "FR-066-AC-1",
    "FR-068-AC-1",
    "FR-064-AC-17"
)]
#[test]
fn statements_pending_then_the_same_release_attests_and_verifies() {
    let release = Release::new(&["release_owner"], &[]);
    assert_eq!(
        release.roles(Some(release.merged())),
        Err("release_roles_statements_pending")
    );
    let request = release.attestation_set();
    assert_eq!(
        release.verify_set(&request),
        Err("release_roles_statements_pending")
    );

    release.approve("release_owner", 0);

    assert_eq!(
        release.roles(Some(release.merged())),
        Ok(format!("{REPOSITORY}#27"))
    );
    let result = release.verify_set(&request).expect("set verifies");
    assert_eq!(result["status"], "verified");
    assert_eq!(result["commit"], release.commit);
    let summary: Value = serde_json::from_slice(
        &fs::read(release.root.path().join("summary.json")).expect("summary"),
    )
    .expect("summary JSON");
    let names = summary["subject"]
        .as_array()
        .expect("subjects")
        .iter()
        .map(|subject| subject["name"].as_str().expect("name"))
        .collect::<Vec<_>>();
    assert_eq!(names, ["one.tar.gz", "two.tar.gz", "git-commit"]);
    assert_eq!(summary["subject"][2]["digest"]["gitCommit"], release.commit);
    assert_eq!(summary["predicate"]["verificationResult"], "PASSED");
    assert!(!summary.to_string().contains("snapshot-bytes"));
}

#[trace("FR-068-AC-8")]
#[test]
fn a_set_with_an_unclean_test_result_is_refused_whatever_its_summary_says() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    let request = release.attestation_set();
    for clean in [
        json!({"result": "PASSED"}),
        json!({"result": "PASSED", "failedTests": [], "warnedTests": []}),
    ] {
        release.replace_test_result(&clean);
        assert_eq!(
            release.verify_set(&request).expect("set verifies")["status"],
            "verified"
        );
    }
    for (tests, lines) in crate::offline_evidence::unclean_tests() {
        release.replace_test_result(&tests);
        let (code, message) = release.refusal(&request);
        assert_eq!(code, "release_tests_not_passed", "{tests}");
        for (label, value) in lines {
            assert!(message.contains(&format!("{label} {value:?}")), "{message}");
        }
    }
    release.replace_test_result(&json!({"result": "FAILED", "failedTests": ["a\n\u{1b}[2Kb"]}));
    let (_, message) = release.refusal(&request);
    assert!(message.contains(r"a\n\u{1b}[2Kb"), "{message}");
}

#[trace("FR-068-AC-10")]
#[test]
fn a_summary_without_an_approval_source_is_named_as_such() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    let request = release.attestation_set();
    release.rewrite_set(&json!({"result": "PASSED"}), |summary| {
        summary["predicate"]
            .as_object_mut()
            .expect("predicate")
            .remove("approvalSource")
            .expect("the summary named its source");
    });
    let (code, message) = release.refusal(&request);
    assert_eq!(code, "release_summary_approval_source_missing");
    assert!(message.contains("names no approvalSource"), "{message}");
}

#[trace("FR-067-AC-4")]
#[test]
fn a_missing_or_unstaffed_role_is_named() {
    let partial = Release::new(&["developer", "release_owner", "security"], &[]);
    partial.approve("developer", 0);
    partial.approve("release_owner", 1);
    assert_eq!(
        partial.roles(Some(partial.merged())),
        Err("release_roles_unsatisfied")
    );

    let unstaffed = Release::new(&["release_owner", "security"], &["security"]);
    unstaffed.approve("release_owner", 0);
    assert_eq!(
        unstaffed.roles(Some(unstaffed.merged())),
        Err("approval_role_unstaffed")
    );
}

#[trace("FR-067-AC-6", "FR-067-AC-7", "FR-067-AC-8")]
#[test]
fn only_the_merged_commit_finds_statements_and_a_failed_lookup_is_retryable() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    assert_eq!(release.roles(None), Err("release_roles_source_unavailable"));
    assert_eq!(
        release.roles(Some(json!([]))),
        Err("release_roles_no_pull_request")
    );
    let head_only = json!([{"number": 27, "merged_at": "2026-11-27T00:00:00Z",
        "merge_commit_sha": "c".repeat(40), "head": {"sha": release.commit}}]);
    assert_eq!(
        release.roles(Some(head_only)),
        Err("release_roles_no_pull_request")
    );
    // A squash merge, or the tip of a rebase merge, is the merge result.
    assert!(release.roles(Some(release.merged())).is_ok());
}

#[trace("FR-067-AC-9")]
#[test]
fn a_moved_or_unsigned_tag_fails_the_set_despite_satisfied_roles() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    let request = release.attestation_set();
    assert!(release.verify_set(&request).is_ok());
    assert_eq!(
        release.verify_set_with(&request, None),
        Err("release_roles_source_unavailable")
    );

    let repository = release.repository();
    let parent = git(&repository, &["rev-parse", &format!("{}^", release.commit)]);
    git(&repository, &["tag", "-f", "v1", &parent]);
    assert_eq!(release.verify_set(&request), Err("release_not_verified"));

    release.tag(false);
    assert!(release.roles(Some(release.merged())).is_ok());
    assert_eq!(release.verify_set(&request), Err("release_not_verified"));
}

#[trace("FR-068-AC-2")]
#[test]
fn a_summary_is_refused_over_bundles_of_another_tag() {
    let release = Release::new(&["release_owner"], &[]);
    let _ = release.attestation_set();
    let root = release.root.path();
    let request = release_summary_host::parse(
        json!({
            "protocol": "engineering-assurance.release-summary-request/v1",
            "github_repository": REPOSITORY,
            "base_branch": "main",
            "tag": "v2",
            "commit": release.commit,
            "signer_repository": EA,
            "signer_workflow_path": EA_WORKFLOW,
            "signer_ref": EA_REF,
            "transparency": "timestamp_only",
            "release_status": "released",
            "role_status": "satisfied",
            "provenance_bundle": root.join("provenance.bundle"),
            "sbom_bundle": root.join("sbom.bundle"),
            "test_result_bundle": root.join("test_result.bundle"),
            "output_bundle": root.join("other.signed")
        })
        .to_string()
        .as_bytes(),
    )
    .expect("summary request");
    let refused = release_summary_host::summarize(
        &request,
        TransparencyRequirement::TimestampOnly,
        &Signatures,
        &|_| panic!("nothing is signed"),
    )
    .expect_err("bundles of another tag");
    assert_eq!(refused.code(), "release_summary_input_unverified");
}

fn no_sink() -> Value {
    json!({"protocol": "engineering-assurance.sink-config/v1", "sink": "none"})
}

#[trace("FR-067-AC-11", "FR-068-AC-7", "FR-071-AC-5")]
#[test]
fn a_sink_none_release_attests_on_the_signed_tag_without_statements() {
    let release = Release::with_sink(&["release_owner"], &[], &no_sink());
    // No pull request lookup and no private store read: the lookup would fail.
    assert_eq!(
        release.outcome(None),
        Ok(release_roles_host::RoleOutcome::NotRetained)
    );
    let request = release.attestation_set_with_role_status("not_retained");
    let result = release
        .verify_set_with(&request, None)
        .expect("set verifies");
    assert_eq!(result["status"], "verified");
    let summary: Value = serde_json::from_slice(
        &fs::read(release.root.path().join("summary.json")).expect("summary"),
    )
    .expect("summary JSON");
    assert_eq!(summary["predicate"]["verificationResult"], "PASSED");
    assert_eq!(summary["predicate"]["approvalSource"], "signed_tag");

    // A summary that claims per-pull-request approvals is not the baseline tier.
    let claimed = release.attestation_set_with_role_status("satisfied");
    assert_eq!(
        release.verify_set_with(&claimed, None),
        Err("attestation_set_invalid")
    );
    // An unsigned tag is still no release.
    release.tag(false);
    assert_eq!(
        release.verify_set_with(&request, None),
        Err("release_not_verified")
    );
}

#[trace("FR-067-AC-11", "FR-068-AC-7")]
#[test]
fn a_retaining_sink_never_accepts_the_signed_tag_as_the_only_approval() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    let request = release.attestation_set_with_role_status("not_retained");
    assert_eq!(release.verify_set(&request), Err("attestation_set_invalid"));
    let satisfied = release.attestation_set();
    assert!(release.verify_set(&satisfied).is_ok());
}

#[trace("FR-101-AC-4")]
#[test]
fn release_roles_name_an_unobtainable_trust_root() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    let gh = release.gh(Some(release.merged()));
    let mut sources = release.sources(&gh);
    sources.verifier_for = &|_| Err(TrustRootError::GitHub("fixture outage".to_owned()));
    let outcome = release_roles_host::evaluate(
        &release_roles_host::Request {
            protocol: release_roles_host::REQUEST_PROTOCOL.to_owned(),
            repository: release.repository(),
            github_repository: REPOSITORY.to_owned(),
            base_branch: "main".to_owned(),
            tag: "v1".to_owned(),
            commit: release.commit.clone(),
        },
        &sources,
    );
    assert_eq!(
        outcome.map(|_| ()).map_err(|error| error.code()),
        Err("github_trust_root_unavailable")
    );
}

impl Release {
    /// What `release-roles` prints, or its code and message.
    fn release_roles(&self) -> Result<Value, (&'static str, String)> {
        let gh = self.gh(Some(self.merged()));
        let request = json!({
            "protocol": release_roles_host::REQUEST_PROTOCOL,
            "repository": self.repository(),
            "github_repository": REPOSITORY,
            "base_branch": "main",
            "tag": "v1",
            "commit": self.commit,
        });
        release_roles_host::execute_with(request.to_string().as_bytes(), &self.sources(&gh))
            .map(|line| serde_json::from_slice(&line).expect("result"))
            .map_err(|error| (error.code(), error.to_string()))
    }
}

fn role_meanings(roles: &Value) -> Value {
    json!({
        "protocol": "engineering-assurance.release-meanings/v1",
        "release_tag": ["approved"],
        "roles": roles
    })
}

#[trace("FR-067-AC-20")]
#[test]
fn a_role_approval_outside_the_meanings_file_is_refused_by_name() {
    let listed = role_meanings(&json!({"release_owner": ["approve release"]}));
    let release = Release::with_meanings(&["release_owner"], &listed);
    release.approve_stating("release_owner", 0, "rejected");
    let (code, message) = release.release_roles().expect_err("rejected");
    assert_eq!(code, "release_roles_meaning_not_approving");
    for part in ["release_owner", "github:1234", "\"rejected\""] {
        assert!(message.contains(part), "{message}");
    }
    // A second, listed approval of the role does not outvote it.
    release.approve("release_owner", 1);
    assert_eq!(
        release.release_roles().expect_err("still rejected").0,
        "release_roles_meaning_not_approving"
    );

    let release = Release::with_meanings(&["release_owner"], &listed);
    release.approve("release_owner", 0);
    let result = release.release_roles().expect("a listed meaning");
    assert_eq!(result["status"], "satisfied");
    assert_eq!(
        result["approvals"],
        json!([{"role": "release_owner", "approver": "github:1234", "meaning": "approve release"}])
    );

    for (roles, code) in [
        (
            json!({"security": ["approve release"]}),
            "release_roles_approving_meanings_missing",
        ),
        (
            json!({"release_owner": []}),
            "release_roles_approving_meanings_invalid",
        ),
        (Value::Null, "release_roles_approving_meanings_invalid"),
    ] {
        let release = Release::with_meanings(&["release_owner"], &role_meanings(&roles));
        release.approve("release_owner", 0);
        assert_eq!(
            release.release_roles().expect_err("refused").0,
            code,
            "{roles}"
        );
    }
}

#[trace("FR-067-AC-21")]
#[test]
fn without_role_meanings_a_role_approval_is_shown_and_not_judged() {
    let tag_only = json!({
        "protocol": "engineering-assurance.release-meanings/v1",
        "release_tag": ["approved"]
    });
    for release in [
        Release::new(&["release_owner"], &[]),
        Release::with_meanings(&["release_owner"], &tag_only),
    ] {
        release.approve_stating("release_owner", 0, "rejected");
        let result = release.release_roles().expect("not judged");
        assert_eq!(result["status"], "satisfied");
        assert_eq!(result["approvals"][0]["meaning"], "rejected");
    }
}

#[trace("FR-068-AC-9")]
#[test]
fn a_verified_set_states_what_the_tag_and_the_roles_say() {
    let release = Release::new(&["release_owner"], &[]);
    release.approve("release_owner", 0);
    release.tag_stating(true, "rejected");
    let request = release.attestation_set();
    let result = release.verify_set(&request).expect("verified");
    assert_eq!(result["status"], "verified");
    assert_eq!(result["approval"]["meaning"], json!(["rejected"]));
    assert_eq!(result["approval"]["approver"], OWNER);
    assert_eq!(
        result["role_approvals"],
        json!([{"role": "release_owner", "approver": "github:1234", "meaning": "approve release"}])
    );
}
