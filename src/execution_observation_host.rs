// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Authenticate one signed execution observation and report what its signing
//! certificate says about the run that produced it (FR-092).

use engineering_assurance::identifiers::github_url;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use engineering_assurance::attestation_signing::{
    AuthenticatedRunClaims, BundleVerifier, STATEMENT_V1_TYPE, StatementV1, SubjectV1,
    TransparencyRequirement, VerificationFailure, WorkflowIdentityDocument, WorkflowIdentityPolicy,
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::github_trust_root_host::{TrustRootError, VerifierFor};
use crate::receipt_host;

const REQUEST_PROTOCOL: &str = "engineering-assurance.execution-observation-verify-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.execution-observation-verify-result/v1";
const PREDICATE_TYPE: &str = "application/vnd.agent-ix.execution-observation.v1+json";
const PREDICATE_VERSION: u64 = 1;
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_SUBJECT_BYTES: usize = 4 * 1024 * 1024;
const MAX_BUNDLE_BYTES: usize = 32 * 1024 * 1024;
const MAX_SUBJECTS: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: String,
    repository: PathBuf,
    github_repository: String,
    base_branch: String,
    bundle_path: PathBuf,
    subject_path: PathBuf,
}

/// Why an observation was not verified. A refusal is a result, not a command
/// failure: the caller records the observation as unevaluated or contradicted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Refusal {
    PolicyUnavailable,
    BundleUnreadable,
    BundleInvalid,
    PredicateUnsupported,
    SubjectMismatch,
    SignatureInvalid,
    UntrustedSigner,
    RunClaimsInvalid,
    TrustRootUnavailable,
}

impl Refusal {
    const fn code(self) -> &'static str {
        match self {
            Self::PolicyUnavailable => "policy_unavailable",
            Self::BundleUnreadable => "bundle_unreadable",
            Self::BundleInvalid => "bundle_invalid",
            Self::PredicateUnsupported => "predicate_unsupported",
            Self::SubjectMismatch => "subject_mismatch",
            Self::SignatureInvalid => "signature_invalid",
            Self::UntrustedSigner => "untrusted_signer",
            Self::RunClaimsInvalid => "run_claims_invalid",
            Self::TrustRootUnavailable => "github_trust_root_unavailable",
        }
    }
}

/// What the signing certificate and the signed predicate say about one run.
#[derive(Debug, Serialize)]
struct Observation {
    repository: String,
    workflow_path: String,
    #[serde(rename = "ref")]
    reference: String,
    commit: String,
    run_id: u64,
    run_attempt: u64,
    event: String,
    predicate: Value,
}

#[derive(Serialize)]
struct ResultLine {
    protocol: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(flatten)]
    observation: Option<Observation>,
}

#[derive(Debug, Error)]
pub(crate) enum ExecutionObservationError {
    #[error("execution observation verification request is invalid")]
    Request,
    #[error("execution observation verification result cannot be encoded")]
    Encoding,
}

impl ExecutionObservationError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "execution_observation_request_invalid",
            Self::Encoding => "execution_observation_result_encoding_failed",
        }
    }
}

pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ExecutionObservationError> {
    execute_with(bytes, OsStr::new("gh"), &|transparency| {
        receipt_host::sigstore_verifier(transparency)
            .map(|verifier| Box::new(verifier) as Box<dyn BundleVerifier>)
    })
}

#[implements("FR-092-AC-1")]
fn execute_with(
    bytes: &[u8],
    gh: &OsStr,
    verifier_for: &VerifierFor<'_>,
) -> Result<Vec<u8>, ExecutionObservationError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(ExecutionObservationError::Request);
    }
    let request: Request =
        serde_json::from_slice(bytes).map_err(|_| ExecutionObservationError::Request)?;
    validate_request(&request)?;
    let line = match verify(&request, gh, verifier_for) {
        Ok(observation) => ResultLine {
            protocol: RESULT_PROTOCOL,
            status: "verified",
            reason: None,
            observation: Some(observation),
        },
        Err(refusal) => ResultLine {
            protocol: RESULT_PROTOCOL,
            status: "refused",
            reason: Some(refusal.code()),
            observation: None,
        },
    };
    let mut encoded = serde_json::to_vec(&line).map_err(|_| ExecutionObservationError::Encoding)?;
    encoded.push(b'\n');
    Ok(encoded)
}

fn validate_request(request: &Request) -> Result<(), ExecutionObservationError> {
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !request.repository.is_dir()
        || !receipt_host::valid_github_repository(&request.github_repository)
        || !receipt_host::valid_branch(&request.base_branch)
        || !request.bundle_path.is_absolute()
        || !request.subject_path.is_absolute()
    {
        return Err(ExecutionObservationError::Request);
    }
    Ok(())
}

#[implements("FR-092-AC-2", "FR-092-AC-3", "FR-101-AC-4")]
fn verify(
    request: &Request,
    gh: &OsStr,
    verifier_for: &VerifierFor<'_>,
) -> Result<Observation, Refusal> {
    let base_ref = format!("refs/heads/{}", request.base_branch);
    let (policies, transparency) = observer_policies(request, gh, &base_ref)?;
    let bundle =
        read_bounded(&request.bundle_path, MAX_BUNDLE_BYTES).ok_or(Refusal::BundleUnreadable)?;
    let bundle = String::from_utf8(bundle).map_err(|_| Refusal::BundleInvalid)?;
    let parsed = sigstore_types::Bundle::from_json(&bundle).map_err(|_| Refusal::BundleInvalid)?;
    let sigstore_types::SignatureContent::DsseEnvelope(envelope) = parsed.content else {
        return Err(Refusal::BundleInvalid);
    };
    if envelope.payload_type != "application/vnd.in-toto+json" {
        return Err(Refusal::BundleInvalid);
    }
    let payload = envelope.payload.as_ref();
    let statement: StatementV1 =
        serde_json::from_slice(payload).map_err(|_| Refusal::BundleInvalid)?;
    if statement.type_ != STATEMENT_V1_TYPE
        || statement.predicate_type != PREDICATE_TYPE
        || statement.predicate.get("version").and_then(Value::as_u64) != Some(PREDICATE_VERSION)
    {
        return Err(Refusal::PredicateUnsupported);
    }
    require_subjects(&request.subject_path, &statement.subject)?;

    // The result line has no room for the cause, which goes to standard error.
    let verifier = verifier_for(transparency).map_err(|error| {
        eprintln!("{error}");
        match error {
            TrustRootError::GitHub(_) => Refusal::TrustRootUnavailable,
            TrustRootError::Production => Refusal::PolicyUnavailable,
        }
    })?;
    let mut refusal = Refusal::UntrustedSigner;
    for policy in &policies {
        match verifier.verify_with_run_claims(payload, &bundle, policy) {
            Ok(claims) => {
                let claims = claims.ok_or(Refusal::RunClaimsInvalid)?;
                return observation(request, policy, claims, statement);
            }
            Err(VerificationFailure::UntrustedSigner) => {}
            Err(
                VerificationFailure::InvalidSignature
                | VerificationFailure::WrongSubject
                | VerificationFailure::InvalidStatement,
            ) => refusal = Refusal::SignatureInvalid,
        }
    }
    Err(refusal)
}

/// The signers listed on the protected base branch, never the ones in the
/// caller's worktree.
fn observer_policies(
    request: &Request,
    gh: &OsStr,
    base_ref: &str,
) -> Result<(Vec<WorkflowIdentityPolicy>, TransparencyRequirement), Refusal> {
    let base = receipt_host::protected_base(gh, &request.github_repository, &request.base_branch)
        .map_err(|()| Refusal::PolicyUnavailable)?;
    let identities = receipt_host::git_show_base_file(
        &request.repository,
        &base.commit,
        ".engineering-assurance/workflow-identities.json",
    )
    .map_err(|()| Refusal::PolicyUnavailable)?;
    let policies = WorkflowIdentityDocument::parse(&identities)
        .map_err(|_| Refusal::PolicyUnavailable)?
        .execution_observers(&request.github_repository, base_ref, base.transparency);
    if policies.is_empty() {
        return Err(Refusal::UntrustedSigner);
    }
    Ok((policies, base.transparency))
}

/// The signed subjects must be exactly the files the caller holds.
fn require_subjects(subject_path: &Path, signed: &[SubjectV1]) -> Result<(), Refusal> {
    let expected = read_bounded(subject_path, MAX_SUBJECT_BYTES)
        .and_then(|bytes| serde_json::from_slice::<Vec<SubjectV1>>(&bytes).ok())
        .ok_or(Refusal::SubjectMismatch)?;
    let key = |subject: &SubjectV1| {
        subject
            .digest
            .get("sha256")
            .map(|digest| (subject.name.clone(), digest.clone()))
    };
    let mut wanted = expected.iter().map(key).collect::<Vec<_>>();
    let mut actual = signed.iter().map(key).collect::<Vec<_>>();
    wanted.sort();
    actual.sort();
    if wanted.is_empty()
        || wanted.len() > MAX_SUBJECTS
        || wanted.iter().any(Option::is_none)
        || wanted != actual
    {
        return Err(Refusal::SubjectMismatch);
    }
    Ok(())
}

/// Bind the certificate's claims to this repository's own workflow at a listed ref
/// (its base branch, or a tag ref under a listed prefix), and take the commit and run from the certificate alone.
#[implements("FR-092-AC-4")]
fn observation(
    request: &Request,
    policy: &WorkflowIdentityPolicy,
    claims: AuthenticatedRunClaims,
    statement: StatementV1,
) -> Result<Observation, Refusal> {
    let repository_uri = github_url(format_args!("{}", request.github_repository));
    let workflow = claims.workflow;
    let signer_ref = workflow
        .source_repository_ref
        .clone()
        .ok_or(Refusal::UntrustedSigner)?;
    let config_uri = format!("{repository_uri}/{}@{signer_ref}", policy.workflow_path);
    let listed = policy.references.contains(&signer_ref)
        || policy
            .reference_prefixes
            .iter()
            .any(|prefix| signer_ref.starts_with(prefix.as_str()));
    if workflow.source_repository_uri.as_deref() != Some(repository_uri.as_str())
        || !listed
        || workflow.build_config_uri.as_deref() != Some(config_uri.as_str())
    {
        return Err(Refusal::UntrustedSigner);
    }
    let event = workflow.build_trigger.ok_or(Refusal::RunClaimsInvalid)?;
    if !policy.reference_prefixes.is_empty() && event != "push" {
        return Err(Refusal::UntrustedSigner);
    }
    let commit = claims
        .source_repository_digest
        .filter(|commit| receipt_host::is_full_object_id(commit))
        .ok_or(Refusal::RunClaimsInvalid)?;
    let (run_id, run_attempt) = claims
        .run_invocation_uri
        .as_deref()
        .and_then(|uri| uri.strip_prefix(&format!("{repository_uri}/actions/runs/")))
        .and_then(|tail| tail.split_once("/attempts/"))
        .and_then(|(run, attempt)| Some((run.parse().ok()?, attempt.parse().ok()?)))
        .ok_or(Refusal::RunClaimsInvalid)?;
    Ok(Observation {
        repository: request.github_repository.clone(),
        workflow_path: policy.workflow_path.clone(),
        reference: signer_ref,
        commit,
        run_id,
        run_attempt,
        event,
        predicate: Value::Object(statement.predicate.into_iter().collect()),
    })
}

fn read_bounded(path: &Path, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;

    if !std::fs::symlink_metadata(path).ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use crate::test_support::run_in;

    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use engineering_assurance::attestation_signing::AuthenticatedWorkflowClaims;
    use ix_trace_rs::trace;
    use serde_json::json;

    use super::*;

    const REPOSITORY: &str = "fictional/product";
    const WORKFLOW: &str = ".github/workflows/evidence-observation.yml";

    fn url(tail: &str) -> String {
        github_url(tail)
    }

    #[derive(Clone)]
    struct Verifier {
        outcome: Result<(), VerificationFailure>,
        claims: Option<AuthenticatedRunClaims>,
    }

    impl BundleVerifier for Verifier {
        fn verify(
            &self,
            _: &[u8],
            _: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<(), VerificationFailure> {
            if policy.workflow_path != WORKFLOW {
                return Err(VerificationFailure::UntrustedSigner);
            }
            self.outcome
        }

        fn verify_with_run_claims(
            &self,
            payload: &[u8],
            bundle: &str,
            policy: &WorkflowIdentityPolicy,
        ) -> Result<Option<AuthenticatedRunClaims>, VerificationFailure> {
            self.verify(payload, bundle, policy)?;
            Ok(self.claims.clone())
        }
    }

    fn claims() -> AuthenticatedRunClaims {
        AuthenticatedRunClaims {
            workflow: AuthenticatedWorkflowClaims {
                source_repository_uri: Some(url(REPOSITORY)),
                source_repository_ref: Some("refs/heads/main".into()),
                build_config_uri: Some(url(&format!("{REPOSITORY}/{WORKFLOW}@refs/heads/main"))),
                build_trigger: Some("workflow_dispatch".into()),
            },
            source_repository_digest: Some("a".repeat(40)),
            run_invocation_uri: Some(url(&format!("{REPOSITORY}/actions/runs/41/attempts/2"))),
            ..AuthenticatedRunClaims::default()
        }
    }

    struct Fixture {
        root: tempfile::TempDir,
        base_commit: String,
    }

    impl Fixture {
        fn new(role: &str) -> Self {
            Self::with_identities(&json!([{
                "role": role,
                "issuer": "fictional-issuer",
                "repository": REPOSITORY,
                "workflow_path": WORKFLOW,
                "ref": "refs/heads/main"
            }]))
        }

        fn with_identities(identities: &Value) -> Self {
            let root = tempfile::tempdir().expect("fixture root");
            let repository = root.path().join("repo");
            fs::create_dir_all(repository.join(".engineering-assurance")).expect("policy dir");
            fs::write(
                repository.join(".engineering-assurance/workflow-identities.json"),
                json!({
                    "protocol": "engineering-assurance.workflow-identities/v1",
                    "identities": identities
                })
                .to_string(),
            )
            .expect("policy");
            let git = |arguments: &[&str]| {
                let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
                all.extend_from_slice(arguments);
                String::from_utf8(run_in("git", &repository, &all))
                    .expect("utf-8")
                    .trim()
                    .to_owned()
            };
            git(&["init", "-q"]);
            git(&["add", "."]);
            git(&["commit", "-q", "-m", "policy"]);
            let base_commit = git(&["rev-parse", "HEAD"]);
            // The worktree is not the trust source.
            fs::write(
                repository.join(".engineering-assurance/workflow-identities.json"),
                "{}",
            )
            .expect("worktree change");
            Self { root, base_commit }
        }

        fn gh(&self, protected: bool) -> PathBuf {
            crate::test_support::fake_gh(
                self.root.path(),
                &[
                    (
                        "repos/fictional/product",
                        json!({"default_branch": "main", "private": false}),
                    ),
                    (
                        "repos/fictional/product/branches/main",
                        json!({"protected": protected, "commit": {"sha": self.base_commit}}),
                    ),
                ],
            )
        }

        fn request(&self, predicate_type: &str, version: u64) -> Vec<u8> {
            let subject =
                json!([{"name": "run-record.json", "digest": {"sha256": "b".repeat(64)}}]);
            let statement = json!({
                "_type": STATEMENT_V1_TYPE,
                "subject": subject,
                "predicateType": predicate_type,
                "predicate": {"version": version, "job": "gate"}
            });
            let bundle = json!({
                "mediaType": "application/vnd.dev.sigstore.bundle.v0.3+json",
                "verificationMaterial": {"certificate": {"rawBytes": "dGVzdA=="}},
                "dsseEnvelope": {
                    "payloadType": "application/vnd.in-toto+json",
                    "payload": STANDARD.encode(statement.to_string()),
                    "signatures": [{"sig": "dGVzdA=="}]
                }
            });
            let root = self.root.path();
            fs::write(root.join("bundle.json"), bundle.to_string()).expect("bundle");
            fs::write(root.join("subjects.json"), subject.to_string()).expect("subjects");
            json!({
                "protocol": REQUEST_PROTOCOL,
                "repository": root.join("repo"),
                "github_repository": REPOSITORY,
                "base_branch": "main",
                "bundle_path": root.join("bundle.json"),
                "subject_path": root.join("subjects.json")
            })
            .to_string()
            .into_bytes()
        }
    }

    fn run(request: &[u8], gh: &Path, verifier: &Verifier) -> Value {
        let transparency_seen = Cell::new(false);
        let line = execute_with(request, gh.as_os_str(), &|transparency| {
            transparency_seen.set(transparency == TransparencyRequirement::PublicLog);
            Ok(Box::new(verifier.clone()))
        })
        .expect("a well-formed request always yields a result");
        serde_json::from_slice(&line).expect("result JSON")
    }

    type Change = fn(&mut AuthenticatedRunClaims);

    fn accepting() -> Verifier {
        Verifier {
            outcome: Ok(()),
            claims: Some(claims()),
        }
    }

    #[trace("FR-101-AC-4")]
    #[test]
    fn an_unobtainable_github_root_is_its_own_refusal_reason() {
        let fixture = Fixture::new("execution_observer");
        let line = execute_with(
            &fixture.request(PREDICATE_TYPE, 1),
            fixture.gh(true).as_os_str(),
            &|_| Err(TrustRootError::GitHub("fixture outage".to_owned())),
        )
        .expect("a well-formed request always yields a result");
        let result: Value = serde_json::from_slice(&line).expect("result JSON");
        assert_eq!(result["status"], "refused");
        assert_eq!(result["reason"], "github_trust_root_unavailable");
    }

    #[trace("FR-092-AC-1", "FR-092-AC-4")]
    #[test]
    fn a_verified_observation_reports_the_certificate_run_and_signed_predicate() {
        let fixture = Fixture::new("execution_observer");
        let result = run(
            &fixture.request(PREDICATE_TYPE, 1),
            &fixture.gh(true),
            &accepting(),
        );
        assert_eq!(
            result,
            json!({
                "protocol": RESULT_PROTOCOL,
                "status": "verified",
                "repository": REPOSITORY,
                "workflow_path": WORKFLOW,
                "ref": "refs/heads/main",
                "commit": "a".repeat(40),
                "run_id": 41,
                "run_attempt": 2,
                "event": "workflow_dispatch",
                "predicate": {"version": 1, "job": "gate"}
            })
        );
    }

    fn assert_refused(result: &Value, reason: &str) {
        assert_eq!(
            result,
            &json!({"protocol": RESULT_PROTOCOL, "status": "refused", "reason": reason})
        );
    }

    #[trace("FR-092-AC-2")]
    #[test]
    fn only_a_listed_observer_on_a_protected_base_branch_is_trusted() {
        let listed = Fixture::new("execution_observer");
        let request = listed.request(PREDICATE_TYPE, 1);
        assert_refused(
            &run(&request, &listed.gh(false), &accepting()),
            "policy_unavailable",
        );
        for (outcome, reason) in [
            (VerificationFailure::UntrustedSigner, "untrusted_signer"),
            (VerificationFailure::InvalidSignature, "signature_invalid"),
        ] {
            let verifier = Verifier {
                outcome: Err(outcome),
                claims: None,
            };
            assert_refused(&run(&request, &listed.gh(true), &verifier), reason);
        }
        let other_role = Fixture::new("statement_writer");
        assert_refused(
            &run(
                &other_role.request(PREDICATE_TYPE, 1),
                &other_role.gh(true),
                &accepting(),
            ),
            "untrusted_signer",
        );
    }

    #[trace("FR-092-AC-3")]
    #[test]
    fn an_unknown_predicate_other_subjects_or_a_raw_document_is_refused() {
        let fixture = Fixture::new("execution_observer");
        let gh = fixture.gh(true);
        assert_refused(
            &run(&fixture.request(PREDICATE_TYPE, 2), &gh, &accepting()),
            "predicate_unsupported",
        );
        assert_refused(
            &run(&fixture.request("urn:other", 1), &gh, &accepting()),
            "predicate_unsupported",
        );
        let request = fixture.request(PREDICATE_TYPE, 1);
        fs::write(
            fixture.root.path().join("subjects.json"),
            json!([{"name": "run-record.json", "digest": {"sha256": "c".repeat(64)}}]).to_string(),
        )
        .expect("other subjects");
        assert_refused(&run(&request, &gh, &accepting()), "subject_mismatch");
        fs::write(
            fixture.root.path().join("bundle.json"),
            "{\"job\":\"gate\"}",
        )
        .expect("raw object");
        assert_refused(&run(&request, &gh, &accepting()), "bundle_invalid");
        fs::remove_file(fixture.root.path().join("bundle.json")).expect("remove");
        assert_refused(&run(&request, &gh, &accepting()), "bundle_unreadable");
    }

    #[trace("FR-092-AC-4")]
    #[test]
    fn certificate_claims_for_another_ref_repository_or_run_are_refused() {
        let fixture = Fixture::new("execution_observer");
        let request = fixture.request(PREDICATE_TYPE, 1);
        let gh = fixture.gh(true);
        let changes: [(Change, &str); 4] = [
            (
                |claims| claims.workflow.source_repository_ref = Some("refs/heads/topic".into()),
                "untrusted_signer",
            ),
            (
                |claims| {
                    claims.workflow.source_repository_uri = Some(url("fictional/other"));
                },
                "untrusted_signer",
            ),
            (
                |claims| claims.source_repository_digest = None,
                "run_claims_invalid",
            ),
            (
                |claims| {
                    claims.run_invocation_uri =
                        Some(url("fictional/other/actions/runs/41/attempts/2"));
                },
                "run_claims_invalid",
            ),
        ];
        for (change, reason) in changes {
            let mut other = claims();
            change(&mut other);
            let verifier = Verifier {
                outcome: Ok(()),
                claims: Some(other),
            };
            assert_refused(&run(&request, &gh, &verifier), reason);
        }
    }

    fn tag_observer(extra: &Value) -> Value {
        let mut entry = json!({
            "role": "execution_observer",
            "issuer": "fictional-issuer",
            "repository": REPOSITORY,
            "workflow_path": WORKFLOW,
            "event": "push",
            "source_ref_prefix": "refs/tags/v"
        });
        entry
            .as_object_mut()
            .expect("entry")
            .extend(extra.as_object().expect("extra").clone());
        entry
    }

    fn tag_claims(reference: &str, event: &str) -> AuthenticatedRunClaims {
        let mut claims = claims();
        claims.workflow.source_repository_ref = Some(reference.into());
        claims.workflow.build_config_uri =
            Some(url(&format!("{REPOSITORY}/{WORKFLOW}@{reference}")));
        claims.workflow.build_trigger = Some(event.into());
        claims
    }

    fn with_claims(claims: AuthenticatedRunClaims) -> Verifier {
        Verifier {
            outcome: Ok(()),
            claims: Some(claims),
        }
    }

    #[trace("FR-092-AC-5")]
    #[test]
    fn a_tag_push_observation_verifies_against_a_source_ref_prefix_entry() {
        let fixture = Fixture::with_identities(&json!([tag_observer(&json!({}))]));
        let result = run(
            &fixture.request(PREDICATE_TYPE, 1),
            &fixture.gh(true),
            &with_claims(tag_claims("refs/tags/v1.2.3", "push")),
        );
        assert_eq!(result["status"], "verified", "{result}");
        assert_eq!(result["ref"], "refs/tags/v1.2.3");
        assert_eq!(result["event"], "push");
    }

    #[trace("FR-092-AC-5")]
    #[test]
    fn a_prefix_entry_refuses_other_refs_and_other_events() {
        let fixture = Fixture::with_identities(&json!([tag_observer(&json!({}))]));
        let request = fixture.request(PREDICATE_TYPE, 1);
        let gh = fixture.gh(true);
        for (reference, event) in [
            ("refs/heads/main", "push"),
            ("refs/pull/7/merge", "pull_request"),
            ("refs/tags/release-1", "push"),
            ("refs/tags/v1", "workflow_dispatch"),
        ] {
            assert_refused(
                &run(&request, &gh, &with_claims(tag_claims(reference, event))),
                "untrusted_signer",
            );
        }
    }

    #[trace("FR-092-AC-5")]
    #[test]
    fn a_branch_entry_does_not_trust_a_tag_ref_and_a_double_form_entry_is_invalid() {
        let branch = Fixture::new("execution_observer");
        assert_refused(
            &run(
                &branch.request(PREDICATE_TYPE, 1),
                &branch.gh(true),
                &with_claims(tag_claims("refs/tags/v1", "push")),
            ),
            "untrusted_signer",
        );
        let both =
            Fixture::with_identities(&json!([tag_observer(&json!({"ref": "refs/heads/main"}))]));
        assert_refused(
            &run(
                &both.request(PREDICATE_TYPE, 1),
                &both.gh(true),
                &with_claims(tag_claims("refs/tags/v1", "push")),
            ),
            "policy_unavailable",
        );
    }
}
