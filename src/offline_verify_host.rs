// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Runs the checks of one `offline-verify` request (FR-114): no process, no
//! network, and no trust input other than the ones the request names.

use std::cell::Cell;
use std::path::Path;

use engineering_assurance::approval_gate::parse_policy;
use engineering_assurance::approval_statement::{self, ApprovalStatementLookup};
use engineering_assurance::approval_verify::{self, Approval, TrustedAtMissing, TrustedTime};
use engineering_assurance::attestation_signing::{
    SigstoreBundleVerifier, SourceWorkflowPolicy, WorkflowIdentityPolicy, git_object_sha256,
};
use engineering_assurance::offline_verify::{
    ALLOWED_SIGNERS, ApprovalTagTrust, Check, CheckResult, ContractError, Fact, GitsignInput,
    Outcome, ReceiptTrust, Request, ResultDocument, RouteInput,
};
use engineering_assurance::receipt::{
    ExpectedReceiptSubject, RECEIPT_NOTES_REF, ReceiptBundleSet, ReceiptStatus,
    ReceiptVerificationContext, ReceiptVerificationError, ReceiptVerifyResult, UnverifiableReason,
    VERIFY_RESULT_PROTOCOL, signed_test_result, verify_receipt_groups,
};
use engineering_assurance::record_sink::sink::{
    ApprovalStatementPublishOutcome, ApprovalStatementReadError, ApprovalStatementReader,
    RetainedApprovalStatement,
};
use engineering_assurance::second_signature::{SECOND_SIGNATURE_NAMESPACE, armor};
use engineering_assurance::signature_grade::{ApprovalKind, SecondEvidence, SshRecord};
use engineering_assurance::signature_verify::{
    GitsignIdentity, GitsignTrust, PrincipalLookup, Probe, Reason, Run, SignatureFormat, SplitTag,
    SshCheck, TagObservation, TargetKind, TrustedKeys, Verdict, classify_gitsign, classify_tag,
    split_tag_object, tagger_signed_at,
};
use ix_trace_rs::implements;
use serde::Serialize;
use serde_json::Value;

use crate::approval_rekor::{self, EmbeddedEntry};
use crate::approval_verify_host::{Assessment, LogLookup, assess};
use crate::assurance_package_host::{verify_offline_package, workflow_policy};
use crate::attestation_verify_host::{
    MAX_ARTIFACT_BYTES, absolute_file, read_bounded, sha256_file,
};
use crate::offline_git::{Commit, LocalGitError, LocalRepository, TagTarget, tag_trailers};
use crate::offline_revocation::RevokedKeys;
use crate::offline_ssh::{UnsupportedEntry, check_signature};
use crate::producer_identity::ProducerIdentity;
use crate::signature_verify_host::{
    AllowedSignersSnapshot, AllowedSignersSource, CaptureFailure, CheckedTag, ENROLLMENT_SUFFIX,
    Grading, LoadedTag, POLICY_SUFFIX, TagReading, capture_allowed_signers, parse_registry,
};
use crate::{offline_release_host, offline_signet_host};

/// Largest trusted root, identity registry, policy or approval statement read.
pub(crate) const MAX_TRUST_BYTES: u64 = 4 * 1024 * 1024;

/// The temporary folder cannot hold the private copy of the signer list.
const TEMPORARY_FOLDER_UNWRITABLE: Refusal = "temporary_folder_unwritable";

/// The `ssh-keygen -Y` namespace of a Git object signature.
const GIT_NAMESPACE: &str = "git";

/// Why a check has no domain result.
pub(crate) type Refusal = &'static str;

/// Runs every check of the request and returns the results in request order.
#[implements("FR-114-AC-1", "FR-114-AC-9", "FR-114-AC-13")]
pub(crate) fn execute(bytes: &[u8]) -> Result<ResultDocument, ContractError> {
    let request = Request::decode(bytes)?;
    let clock = ProducerIdentity::sample();
    let host_seconds = clock
        .as_ref()
        .map_or(0, ProducerIdentity::generated_seconds);
    let checks = request
        .checks
        .into_iter()
        .map(|check| {
            let files = file_facts(&check);
            let mut facts = check.facts();
            let mut basis = Vec::new();
            let outcome = match evaluate(&check, host_seconds, &mut facts, &mut basis) {
                Ok(result) => Outcome::Domain { result },
                Err(code) => Outcome::Refused { code },
            };
            facts.extend(files);
            CheckResult {
                route: check.input.route(),
                outcome,
                id: check.id,
                facts,
                basis,
            }
        })
        .collect();
    let checked_at = clock.map_or_else(
        || "unavailable".to_owned(),
        |clock| clock.generated_at().to_owned(),
    );
    Ok(ResultDocument::new(checks, checked_at))
}

/// The files a check names, each with the digest it has when the check starts.
#[implements("FR-114-AC-16")]
fn file_facts(check: &Check) -> Vec<Fact> {
    let mut files = Vec::new();
    for (label, path) in check.files() {
        if label == ALLOWED_SIGNERS {
            files.extend(
                [
                    ("authenticator enrollment", ENROLLMENT_SUFFIX),
                    ("verifier policy", POLICY_SUFFIX),
                ]
                .map(|(label, suffix)| (label, format!("{path}{suffix}")))
                .into_iter()
                .filter(|(_, path)| Path::new(path).exists()),
            );
        }
        files.push((label, path));
    }
    files
        .into_iter()
        .map(|(label, path)| {
            let digest = absolute_file(Path::new(&path), MAX_ARTIFACT_BYTES)
                .and_then(|path| sha256_file(&path))
                .map_or_else(|()| "unavailable".to_owned(), |hex| format!("sha256:{hex}"));
            Fact::new(label, format!("{digest} {path}"))
        })
        .collect()
}

/// The report lines of an approval by a signed tag.
#[implements("FR-114-AC-19")]
pub(crate) fn tag_approval(signers: &TagSigners, approval: Option<&Approval>) -> Vec<Fact> {
    let Some(approval) = approval else {
        return Vec::new();
    };
    approval_verify::report_lines(approval)
        .into_iter()
        .chain([("revocation", signers.revocation(Some(approval)).to_owned())])
        .map(|(label, value)| Fact::new(label, value))
        .collect()
}

const SIGNING_KEY_REVOKED: &str = "signing_key_revoked";

/// Reaches the result of one check, adds what it read to `facts` and what the
/// result rests on to `basis`.
fn evaluate(
    check: &Check,
    host_seconds: u64,
    facts: &mut Vec<Fact>,
    basis: &mut Vec<Fact>,
) -> Result<Value, Refusal> {
    let artifact = Path::new(&check.artifact);
    if !artifact.is_absolute() {
        return Err("artifact_path_invalid");
    }
    match &check.input {
        RouteInput::ApprovalTag(trust) => {
            let repository = LocalRepository::open(artifact).map_err(LocalGitError::code)?;
            let assessment = approval_tag(&repository, trust, host_seconds, facts, basis)?;
            encode(&assessment)
        }
        RouteInput::SignedResponse(trust) => offline_signet_host::verify(artifact, trust, basis),
        RouteInput::Receipt(trust) => {
            let repository = LocalRepository::open(artifact).map_err(LocalGitError::code)?;
            let mut unclean = Vec::new();
            let result = encode(&receipt(&repository, trust, basis, &mut unclean)?)?;
            Ok(with_test_results(result, unclean))
        }
        RouteInput::ReleaseAttestation(trust) => {
            let repository = LocalRepository::open(artifact).map_err(LocalGitError::code)?;
            let mut unclean = Vec::new();
            let result = offline_release_host::verify(
                &repository,
                trust,
                host_seconds,
                facts,
                basis,
                &mut unclean,
            )?;
            Ok(with_test_results(result, unclean))
        }
        RouteInput::SignedPackage(trust) => {
            if !trust.trusted_root_path.is_absolute() {
                return Err("trusted_root_invalid");
            }
            encode(&verify_offline_package(artifact, trust).map_err(|error| error.code())?)
        }
    }
}

pub(crate) fn encode(result: &impl Serialize) -> Result<Value, Refusal> {
    serde_json::to_value(result).map_err(|_| "result_encoding_failed")
}

/// The date the tag claims, in Unix seconds, or `host_time` when its tagger line
/// holds no readable one.
fn claimed_time(split: &SplitTag<'_>, host_time: i64) -> i64 {
    tagger_signed_at(split.payload)
        .and_then(|signed| {
            time::OffsetDateTime::parse(
                signed.as_str(),
                &time::format_description::well_known::Rfc3339,
            )
            .ok()
        })
        .map_or(host_time, time::OffsetDateTime::unix_timestamp)
}

/// Who may sign a tag: the captured allowed signers and, for a gitsign tag, the
/// expected identity with its registry and trusted root.
pub(crate) struct TagSigners {
    allowed: AllowedSignersSnapshot,
    allowed_text: String,
    revoked: Option<RevokedKeys>,
    gitsign: Option<(GitsignTrust, String)>,
}

impl TagSigners {
    /// Captures the signer inputs a request names.
    #[implements("FR-114-AC-18")]
    pub(crate) fn capture(
        allowed_signers_path: &str,
        revoked_keys_path: Option<&str>,
        gitsign: Option<&GitsignInput>,
    ) -> Result<Self, Refusal> {
        let path = Path::new(allowed_signers_path);
        if !path.is_absolute() {
            return Err("allowed_signers_invalid");
        }
        // The repository argument selects a committed source, which this is not.
        let allowed =
            capture_allowed_signers(path, &AllowedSignersSource::File(path.to_path_buf()))
                .map_err(|failure| match failure {
                    CaptureFailure::TemporaryFolder => TEMPORARY_FOLDER_UNWRITABLE,
                    CaptureFailure::Invalid | CaptureFailure::Git(_) => "allowed_signers_invalid",
                })?;
        // The private copy was written from valid UTF-8, so a failed read back
        // is the temporary folder's.
        let allowed_text =
            std::fs::read_to_string(&allowed.path).map_err(|_| TEMPORARY_FOLDER_UNWRITABLE)?;
        let revoked = revoked_keys_path
            .map(|path| RevokedKeys::read(Path::new(path)))
            .transpose()?;
        let gitsign = gitsign
            .map(|input| {
                let identity = GitsignIdentity::new(
                    input.certificate_identity.clone(),
                    input.certificate_oidc_issuer.clone(),
                )
                .ok_or("gitsign_identity_invalid")?;
                let registry = read_text(&input.identity_registry_path)
                    .and_then(|text| parse_registry(&text))
                    .ok_or("identity_registry_invalid")?;
                let root = read_text(&input.trusted_root_path).ok_or("trusted_root_invalid")?;
                Ok::<_, Refusal>((GitsignTrust::new(identity, registry), root))
            })
            .transpose()?;
        Ok(Self {
            allowed,
            allowed_text,
            revoked,
            gitsign,
        })
    }

    /// What the report says about revocation below an approval by this tag.
    #[implements("FR-114-AC-22")]
    pub(crate) fn revocation(&self, approval: Option<&Approval>) -> &'static str {
        let ssh = approval.is_some_and(|approval| {
            matches!(
                approval.trusted_time,
                TrustedTime::Missing {
                    trusted_at_missing: TrustedAtMissing::SshSignature
                }
            )
        });
        match (&self.revoked, ssh) {
            (None, _) => "not checked; the request names no revoked-keys file",
            (Some(_), true) => "the signing key is not in the revoked-keys file",
            (Some(_), false) => "not checked; a revoked-keys file applies to SSH keys only",
        }
    }

    fn is_revoked(&self, key: &[u8]) -> bool {
        self.revoked.as_ref().is_some_and(|keys| keys.contains(key))
    }

    /// Verifies and grades one tag, and decides whether it approves the record.
    #[implements("FR-114-AC-2", "FR-041-AC-28")]
    pub(crate) fn check(
        &self,
        target: TagTarget,
        (record_id, record_digest): (&str, &str),
        kind: ApprovalKind,
        host_seconds: u64,
    ) -> Result<Assessment, Refusal> {
        let root = self.gitsign.as_ref().map_or("", |(_, root)| root.as_str());
        let log = LogLookup::new(root, approval_rekor::verify);
        let checked = match target {
            TagTarget::Commit => {
                let mut checked = CheckedTag::unread(Reason::LightweightTag);
                checked.verdict =
                    classify_tag(&TagObservation::Lightweight, || TrustedKeys::EveryEntryRead);
                checked
            }
            TagTarget::Annotated { id, object, .. } => {
                let split = split_tag_object(&object);
                let host_time = i64::try_from(host_seconds).unwrap_or(i64::MAX);
                let signed_time = split
                    .as_ref()
                    .map_or(host_time, |split| claimed_time(split, host_time));
                let reading = self.reading(&object, split.as_ref(), signed_time)?;
                let trailers = tag_trailers(&object);
                let revoked = Cell::new(false);
                let checked = self.allowed.finish_tag(
                    Grading {
                        kind: Some(kind),
                        host_seconds,
                        log_time: Some(&|object| log.integrated_seconds(object)),
                    },
                    LoadedTag::new(id, object, trailers),
                    reading,
                    |payload, value, principal| {
                        self.second_signature(payload, value, principal, signed_time, &revoked)
                    },
                );
                if revoked.get() {
                    return Err(SIGNING_KEY_REVOKED);
                }
                checked
            }
        };
        Ok(assess(&checked, record_id, record_digest, &log))
    }

    /// Classifies the signature of an annotated tag.
    fn reading(
        &self,
        object: &[u8],
        split: Option<&SplitTag<'_>>,
        signed_time: i64,
    ) -> Result<Result<TagReading, Reason>, Refusal> {
        let unnamed = |verdict| TagReading {
            verdict,
            record: None,
            fingerprint: None,
        };
        let classify = |observation: &TagObservation| {
            unnamed(classify_tag(observation, || TrustedKeys::EveryEntryRead))
        };
        let Some(split) = split else {
            return Ok(Ok(classify(&TagObservation::NoSignature)));
        };
        let observed = |check, principal| TagObservation::Signature {
            format: split.format,
            verify_accepted: matches!(principal, PrincipalLookup::Found(_)),
            check: Some(check),
            principal,
        };
        if split.format == SignatureFormat::Cms {
            return Ok(Ok(unnamed(self.gitsign_verdict(object))));
        }
        if split.format != SignatureFormat::Ssh {
            return Ok(Ok(classify(&observed(
                SshCheck::NotStarted,
                PrincipalLookup::NotRun,
            ))));
        }
        let Some(signature) = check_signature(split.signature, GIT_NAMESPACE, split.payload) else {
            return Ok(Err(Reason::UnsupportedKeyType));
        };
        if !signature.valid {
            return Ok(Ok(classify(&observed(
                SshCheck::Rejected,
                PrincipalLookup::NotRun,
            ))));
        }
        if self.is_revoked(&signature.blob) {
            return Err(SIGNING_KEY_REVOKED);
        }
        let principal = signature
            .principal(&self.allowed_text, GIT_NAMESPACE, signed_time, None)
            .map_err(|UnsupportedEntry| "allowed_signers_entry_unsupported")?;
        let Some(principal) = principal else {
            return Ok(Ok(classify(&observed(
                SshCheck::Accepted,
                PrincipalLookup::Rejected,
            ))));
        };
        let accepted = classify(&observed(
            SshCheck::Accepted,
            PrincipalLookup::Found(principal),
        ));
        Ok(Ok(TagReading {
            verdict: accepted
                .verdict
                .with_gesture(signature.flags.evidenced_gesture()),
            record: Some(SshRecord {
                key_type: signature.key_type,
                fingerprint: signature.fingerprint.clone(),
            }),
            fingerprint: Some(signature.fingerprint),
        }))
    }

    /// Classifies a CMS signature with the procedure of the online command,
    /// asking the in-process verifier what that command asks `gitsign`.
    #[implements("FR-114-AC-4")]
    fn gitsign_verdict(&self, object: &[u8]) -> Verdict {
        let entry = approval_rekor::extract_bound(object);
        let gitsign = self.gitsign.as_ref();
        classify_gitsign(
            TargetKind::Tag,
            gitsign.map(|(trust, _)| trust),
            false,
            |probe| {
                let (EmbeddedEntry::Bundle { artifact, bundle }, Some((trust, root))) =
                    (&entry, gitsign)
                else {
                    return Run::Exit(1);
                };
                let identity = trust.identity();
                let (identity, issuer) = match probe {
                    Probe::Exact => (
                        Some(identity.certificate_identity()),
                        Some(identity.certificate_oidc_issuer()),
                    ),
                    Probe::AnyIdentityAnyIssuer => (None, None),
                    Probe::ExactIdentityAnyIssuer => (Some(identity.certificate_identity()), None),
                    Probe::AnyIdentityExactIssuer => {
                        (None, Some(identity.certificate_oidc_issuer()))
                    }
                };
                let accepted =
                    approval_rekor::verify_for_identity(bundle, artifact, root, identity, issuer);
                Run::Exit(i32::from(accepted.is_none()))
            },
        )
    }

    /// Checks a second signature of `principal` as FR-098 defines it.
    #[implements("FR-098-AC-17")]
    fn second_signature(
        &self,
        payload: &[u8],
        value: &str,
        principal: &str,
        signed_time: i64,
        revoked: &Cell<bool>,
    ) -> SecondEvidence {
        let armored = armor(value);
        let Some(signature) =
            check_signature(armored.as_bytes(), SECOND_SIGNATURE_NAMESPACE, payload)
        else {
            return SecondEvidence::Unchecked(Reason::UnsupportedKeyType);
        };
        if !signature.valid {
            return SecondEvidence::Rejected;
        }
        if self.is_revoked(&signature.blob) {
            revoked.set(true);
            return SecondEvidence::Rejected;
        }
        match signature.principal(
            &self.allowed_text,
            SECOND_SIGNATURE_NAMESPACE,
            signed_time,
            Some(principal),
        ) {
            Ok(Some(_)) => SecondEvidence::Verified(SshRecord {
                key_type: signature.key_type,
                fingerprint: signature.fingerprint,
            }),
            Ok(None) => SecondEvidence::Rejected,
            Err(UnsupportedEntry) => SecondEvidence::Unchecked(Reason::UnrecognizedOutput),
        }
    }
}

/// The FR-041 result of one tag of the repository.
fn approval_tag(
    repository: &LocalRepository,
    trust: &ApprovalTagTrust,
    host_seconds: u64,
    facts: &mut Vec<Fact>,
    basis: &mut Vec<Fact>,
) -> Result<Assessment, Refusal> {
    let signers = TagSigners::capture(
        &trust.allowed_signers_path,
        trust.revoked_keys_path.as_deref(),
        trust.gitsign.as_ref(),
    )?;
    let target = repository.tag(&trust.tag).map_err(LocalGitError::code)?;
    if let TagTarget::Annotated {
        commit: Some(commit),
        ..
    } = &target
    {
        facts.push(Fact::new("commit", commit));
    }
    let assessment = signers.check(
        target,
        (&trust.record_id, &trust.record_digest),
        ApprovalKind::ChangeApproval,
        host_seconds,
    )?;
    basis.extend(tag_approval(&signers, assessment.approval()));
    Ok(assessment)
}

/// The report lines of a signed test result, as written. One that is not a
/// `PASSED` naming no warned or failed test is kept for the JSON result too.
#[implements("FR-114-AC-23")]
pub(crate) fn state_test_result(
    label: &'static str,
    predicate: &Value,
    basis: &mut Vec<Fact>,
    unclean: &mut Vec<Value>,
) {
    let written = |value: &Value| {
        value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned)
    };
    let result = predicate.get("result");
    basis.push(Fact::new(
        label,
        result.map_or_else(|| "none stated".to_owned(), written),
    ));
    let mut clean = result.and_then(Value::as_str) == Some("PASSED");
    for (member, line) in [
        ("warnedTests", "warned test"),
        ("failedTests", "failed test"),
    ] {
        for test in predicate
            .get(member)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            clean = false;
            basis.push(Fact::new(line, written(test)));
        }
    }
    if !clean {
        unclean.push(predicate.clone());
    }
}

/// The domain result, with the signed test results that were not clean.
fn with_test_results(mut result: Value, unclean: Vec<Value>) -> Value {
    if let Some(members) = result.as_object_mut()
        && !unclean.is_empty()
    {
        members.insert("test_results".to_owned(), Value::Array(unclean));
    }
    result
}

/// The FR-078 result for the receipt note of one commit.
#[implements("FR-114-AC-6")]
pub(crate) fn receipt(
    repository: &LocalRepository,
    trust: &ReceiptTrust,
    basis: &mut Vec<Fact>,
    unclean: &mut Vec<Value>,
) -> Result<ReceiptVerifyResult, Refusal> {
    let commit = repository
        .commit(&trust.commit)
        .map_err(LocalGitError::code)?;
    let (status, reason) = match receipt_groups(repository, &commit) {
        Ok(groups) => match receipt_status(&groups, &commit, trust, basis, unclean)? {
            ReceiptStatus::Unverifiable => (
                ReceiptStatus::Unverifiable,
                Some(UnverifiableReason::StatementsNotRetained),
            ),
            status => (status, None),
        },
        Err(reason) => (ReceiptStatus::Unverifiable, Some(reason)),
    };
    Ok(ReceiptVerifyResult {
        protocol: VERIFY_RESULT_PROTOCOL.to_owned(),
        status,
        reason,
    })
}

fn receipt_groups(
    repository: &LocalRepository,
    commit: &Commit,
) -> Result<Vec<ReceiptBundleSet>, UnverifiableReason> {
    let note = repository
        .note(RECEIPT_NOTES_REF, commit)
        .map_err(|_| UnverifiableReason::NoteUnreadable)?
        .ok_or(UnverifiableReason::NoteAbsent)?;
    ReceiptBundleSet::parse_note_groups(&note).map_err(|_| UnverifiableReason::NoteUnreadable)
}

fn receipt_status(
    groups: &[ReceiptBundleSet],
    commit: &Commit,
    trust: &ReceiptTrust,
    basis: &mut Vec<Fact>,
    unclean: &mut Vec<Value>,
) -> Result<ReceiptStatus, Refusal> {
    let subject = ExpectedReceiptSubject {
        repository: trust.repository.clone(),
        commit: commit.id.clone(),
        commit_sha256: git_object_sha256(&commit.bytes),
        tree: commit.tree.clone(),
        merged_pull_request: trust.merged_pull_request.clone(),
    };
    let role_policy = read_bounded(Path::new(&trust.role_policy_path), MAX_TRUST_BYTES)
        .ok()
        .and_then(|bytes| parse_policy(&bytes).ok())
        .ok_or("role_policy_invalid")?;
    let statements = trust
        .approval_statements
        .iter()
        .map(|files| {
            let statement = read_bounded(Path::new(&files.payload_path), MAX_TRUST_BYTES);
            let bundle = read_text(&files.bundle_path);
            Ok(RetainedApprovalStatement {
                statement_bytes: statement.map_err(|()| "approval_statement_unavailable")?,
                signature_bundle: bundle.ok_or("approval_statement_unavailable")?,
                publish_outcome: ApprovalStatementPublishOutcome::Published,
            })
        })
        .collect::<Result<Vec<_>, Refusal>>()?;
    // A verified receipt has verified every one of these statements.
    let stated = statements
        .iter()
        .map(|statement| approval_statement::report_lines(&statement.statement_bytes))
        .collect::<Vec<_>>();
    let context = ReceiptVerificationContext {
        subject: &subject,
        receipt_signer: &signer(&trust.receipt_signer)?,
        receipt_source: &SourceWorkflowPolicy::from(&trust.receipt_source),
        approval_signer: &signer(&trust.approval_signer)?,
        role_policy: &role_policy,
        approval_reader: &SuppliedStatements(statements),
        private_destination: "supplied with the request",
        verifier: &bundle_verifier(&trust.trusted_root_path)?,
    };
    let result = verify_receipt_groups(groups, &context);
    if matches!(
        result,
        Ok(ReceiptStatus::Verified | ReceiptStatus::VerifiedFailed)
    ) {
        for lines in stated {
            let lines = lines.ok_or("approval_statement_unavailable")?;
            basis.extend(
                lines
                    .into_iter()
                    .map(|(label, value)| Fact::new(label, value)),
            );
        }
        for group in groups {
            let verified = matches!(
                verify_receipt_groups(std::slice::from_ref(group), &context),
                Ok(ReceiptStatus::Verified | ReceiptStatus::VerifiedFailed)
            );
            if let Some(predicate) = signed_test_result(group).filter(|_| verified) {
                state_test_result("receipt test result", &predicate, basis, unclean);
            }
        }
    }
    Ok(match result {
        Ok(status) => status,
        Err(ReceiptVerificationError::BundleInvalid) => ReceiptStatus::SignatureInvalid,
        Err(
            ReceiptVerificationError::PredicateInvalid
            | ReceiptVerificationError::DigestUnavailable,
        ) => ReceiptStatus::PredicateInvalid,
    })
}

/// The approval statements the receiver supplied. Every one is verified against
/// the merged commit, whichever the lookup names.
struct SuppliedStatements(Vec<RetainedApprovalStatement>);

impl ApprovalStatementReader for SuppliedStatements {
    fn lookup_approval_statements(
        &self,
        _destination: &str,
        _lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        Ok(self.0.clone())
    }
}

/// The signer identity a request names, checked as FR-099 checks it.
pub(crate) fn signer(
    policy: &engineering_assurance::assurance_package::request::SignerPolicy,
) -> Result<WorkflowIdentityPolicy, Refusal> {
    workflow_policy(policy).map_err(|_| "signer_identity_invalid")
}

/// A Sigstore verifier over the trusted root file at `path` alone.
pub(crate) fn bundle_verifier(path: &str) -> Result<SigstoreBundleVerifier, Refusal> {
    read_text(path)
        .and_then(|text| sigstore_verify::trust_root::TrustedRoot::from_json(&text).ok())
        .and_then(|root| SigstoreBundleVerifier::new(&root).ok())
        .ok_or("trusted_root_invalid")
}

pub(crate) fn read_text(path: &str) -> Option<String> {
    read_bounded(Path::new(path), MAX_TRUST_BYTES)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}
