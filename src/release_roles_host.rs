// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Bounded source lookup and private-store verification for release roles
//! (FR-067).

use engineering_assurance::identifiers::GITHUB_ORIGIN;
use std::{cell::RefCell, ffi::OsStr, path::PathBuf};

use engineering_assurance::{
    approval_gate::{GateErrorCode, GateResult, GateStatus, RolePolicy, parse_policy},
    approval_statement::{ApprovalStatementStatus, report_lines, verify_approval_statements},
    attestation_signing::{
        BundleVerifier, SigstoreSigner, TransparencyRequirement, WorkflowIdentityDocument,
        WorkflowRole,
    },
    producer_execution::private_git_store::{
        GitDestinationResolver, GitPrivateStore, HttpsGitDestinationResolver,
        RecordPublisherIdentity,
    },
    record_sink::{
        config::{SinkConfig, SinkKind, SinkSelection, Visibility, resolve_sink_for_repository},
        sink::{
            ApprovalStatementLookup, ApprovalStatementReadError, ApprovalStatementReader,
            RetainedApprovalStatement,
        },
    },
};
use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::github_trust_root_host::{TrustRootError, VerifierFor};
use crate::{receipt_host, release_host};

pub(crate) const REQUEST_PROTOCOL: &str = "engineering-assurance.release-roles-request/v1";
const RESULT_PROTOCOL: &str = "engineering-assurance.release-roles-result/v1";
const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_POLICY_BYTES: usize = 1024 * 1024;
const MEANINGS_PATH: &str = ".engineering-assurance/release-meanings.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) protocol: String,
    pub(crate) repository: PathBuf,
    pub(crate) github_repository: String,
    pub(crate) base_branch: String,
    pub(crate) tag: String,
    pub(crate) commit: String,
}

#[derive(Serialize)]
struct ResultLine {
    protocol: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pull_request: Option<String>,
    commit: String,
    missing_roles: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    approvals: Vec<RoleApproval>,
}

/// What one retained approval statement says.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct RoleApproval {
    pub(crate) role: String,
    pub(crate) approver: String,
    pub(crate) meaning: String,
}

#[derive(Debug, Error)]
pub(crate) enum ReleaseRolesError {
    #[error("release role request is invalid")]
    Request,
    #[error("protected release role policy is unavailable or invalid")]
    Policy,
    #[error("release source lookup is unavailable")]
    SourceUnavailable,
    #[error("no merged pull request has the release commit as its merge result")]
    NoPullRequest,
    #[error("release approval statements have not been retained yet")]
    StatementsPending,
    #[error("retained release approval statements are not verifiable")]
    StatementsUnverifiable,
    #[error("the release role policy is not satisfied: {0}")]
    RolesUnsatisfied(String),
    #[error("the release role policy names an unstaffed role: {0}")]
    RoleUnstaffed(String),
    #[error(
        "the approval of the role {role} by {approver} states {meaning:?}, which `{MEANINGS_PATH}` of the protected base does not list for this role; if these words approve, add them exactly as written under roles, and if they do not, the release is not approved"
    )]
    MeaningNotApproving {
        role: String,
        approver: String,
        meaning: String,
    },
    #[error(
        "`{MEANINGS_PATH}` of the protected base names role meanings and has no list for the required role {0}"
    )]
    MeaningsMissing(String),
    #[error(
        "cannot use `{MEANINGS_PATH}` of the protected base; it must be a regular file, a JSON object with the members protocol (`engineering-assurance.release-meanings/v1`), release_tag, a list of at least one meaning, and optionally roles, a list of at least one meaning for each role"
    )]
    MeaningsInvalid,
    #[error("release role result cannot be encoded")]
    Encoding,
    #[error(transparent)]
    TrustRoot(TrustRootError),
}

impl ReleaseRolesError {
    pub(crate) const fn code(&self) -> &'static str {
        match self {
            Self::Request => "release_roles_request_invalid",
            Self::Policy => "release_roles_policy_unavailable",
            Self::SourceUnavailable => "release_roles_source_unavailable",
            Self::NoPullRequest => "release_roles_no_pull_request",
            Self::StatementsPending => "release_roles_statements_pending",
            Self::StatementsUnverifiable => "release_roles_statements_unverifiable",
            Self::RolesUnsatisfied(_) => "release_roles_unsatisfied",
            Self::RoleUnstaffed(_) => "approval_role_unstaffed",
            Self::MeaningNotApproving { .. } => "release_roles_meaning_not_approving",
            Self::MeaningsMissing(_) => "release_roles_approving_meanings_missing",
            Self::MeaningsInvalid => "release_roles_approving_meanings_invalid",
            Self::Encoding => "release_roles_result_encoding_failed",
            Self::TrustRoot(error) => error.code(),
        }
    }
}

/// Where the role evaluation reads from: the GitHub CLI, the private record
/// store and the Sigstore verifier.
pub(crate) struct RoleSources<'a> {
    pub(crate) gh: &'a OsStr,
    pub(crate) resolver: &'a dyn GitDestinationResolver,
    pub(crate) verifier_for: &'a VerifierFor<'a>,
}

/// The role statements that satisfied the policy of the protected base.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Satisfied {
    pub(crate) pull_request: String,
    /// What each retained statement says, by role and approver.
    pub(crate) approvals: Vec<RoleApproval>,
    base_commit: String,
    required_roles: Vec<String>,
}

/// What the role step found for a release.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RoleOutcome {
    /// Retained statements satisfied the roles.
    Satisfied(Satisfied),
    /// The repository retains no approval statements (sink `none`); the signed
    /// release tag is the only approval.
    NotRetained,
}

pub(crate) fn execute(bytes: &[u8]) -> Result<Vec<u8>, ReleaseRolesError> {
    let resolver =
        HttpsGitDestinationResolver::new(GITHUB_ORIGIN).map_err(|_| ReleaseRolesError::Policy)?;
    execute_with(
        bytes,
        &RoleSources {
            gh: OsStr::new("gh"),
            resolver: &resolver,
            verifier_for: &|transparency| {
                receipt_host::sigstore_verifier(transparency)
                    .map(|verifier| Box::new(verifier) as Box<dyn BundleVerifier>)
            },
        },
    )
}

/// `release-roles` over the given sources.
pub(crate) fn execute_with(
    bytes: &[u8],
    sources: &RoleSources<'_>,
) -> Result<Vec<u8>, ReleaseRolesError> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(ReleaseRolesError::Request);
    }
    let request: Request = serde_json::from_slice(bytes).map_err(|_| ReleaseRolesError::Request)?;
    validate_request(&request)?;
    let outcome = evaluate(&request, sources)?;
    if let RoleOutcome::Satisfied(satisfied) = &outcome {
        judge_meanings(&request, satisfied)?;
    }
    encode_result(outcome, request.commit)
}

/// The one role evaluation of FR-067, shared by `release-roles` and
/// `attestation-verify`. Returns the merged pull request whose statements
/// satisfy the protected role policy.
#[implements("FR-067-AC-1", "FR-067-AC-4", "FR-067-AC-5", "FR-067-AC-7")]
pub(crate) fn evaluate(
    request: &Request,
    sources: &RoleSources<'_>,
) -> Result<RoleOutcome, ReleaseRolesError> {
    let base =
        receipt_host::protected_base(sources.gh, &request.github_repository, &request.base_branch)
            .map_err(|()| ReleaseRolesError::Policy)?;
    let sink = protected_sink(request, &base)?;
    if sink.sink == SinkKind::None {
        return Ok(RoleOutcome::NotRetained);
    }
    let protected = protected_policy(request, &base, &sink)?;
    let pull_request = merged_pull_request_for_commit(request, sources.gh)?;
    let verifier =
        (sources.verifier_for)(protected.transparency).map_err(ReleaseRolesError::TrustRoot)?;
    let destination = protected
        .private_store_destination
        .as_deref()
        .ok_or(ReleaseRolesError::Policy)?;
    let signer = SigstoreSigner::new();
    let publisher = RecordPublisherIdentity {
        repository: protected.record_publisher.0.clone(),
        workflow_path: protected.record_publisher.1.clone(),
        reference: protected.record_publisher.2.clone(),
    };
    let store = GitPrivateStore::new(
        sources.resolver,
        &signer,
        verifier.as_ref(),
        &protected.policy_source,
        &publisher,
        &request.github_repository,
        "git",
    )
    .map_err(|_| ReleaseRolesError::SourceUnavailable)?
    .report_failures_to(&crate::process_host::report_store_git);
    let merged_commit_sha256 =
        receipt_host::git_object_digest(&request.repository, "commit", &request.commit)
            .map_err(|_| ReleaseRolesError::SourceUnavailable)?;
    let lookup = ApprovalStatementLookup {
        repository: &request.github_repository,
        merged_pull_request: &pull_request,
        merged_commit: &request.commit,
        merged_commit_sha256: &merged_commit_sha256,
    };
    let retained = Retained {
        store: &store,
        statements: RefCell::default(),
    };
    let statements = verify_approval_statements(
        &retained,
        destination,
        lookup,
        &protected.statement_signer,
        &protected.role_policy,
        verifier.as_ref(),
    );
    if let Some(error) = statement_failure(statements.status, statements.reason) {
        return Err(error);
    }
    if let Some(error) = role_failure(&statements.role_verdict) {
        return Err(error);
    }
    Ok(RoleOutcome::Satisfied(Satisfied {
        pull_request,
        approvals: role_approvals(&retained.statements.into_inner())?,
        base_commit: base.commit,
        required_roles: protected.role_policy.required_roles,
    }))
}

/// The private store, keeping the bytes of the statements it returns.
struct Retained<'a> {
    store: &'a dyn ApprovalStatementReader,
    statements: RefCell<Vec<Vec<u8>>>,
}

impl ApprovalStatementReader for Retained<'_> {
    fn lookup_approval_statements(
        &self,
        destination: &str,
        lookup: ApprovalStatementLookup<'_>,
    ) -> Result<Vec<RetainedApprovalStatement>, ApprovalStatementReadError> {
        let found = self.store.lookup_approval_statements(destination, lookup)?;
        *self.statements.borrow_mut() = found
            .iter()
            .map(|statement| statement.statement_bytes.clone())
            .collect();
        Ok(found)
    }
}

/// What the statements say. Call it only for statements that all verified.
#[implements("FR-067-AC-21")]
fn role_approvals(statements: &[Vec<u8>]) -> Result<Vec<RoleApproval>, ReleaseRolesError> {
    let mut approvals = statements
        .iter()
        .map(|bytes| {
            let lines = report_lines(bytes)?;
            let line = |label: &str| {
                lines
                    .iter()
                    .find(|(name, _)| *name == label)
                    .map(|(_, value)| value.clone())
            };
            Some(RoleApproval {
                role: line("role")?,
                approver: line("approver")?,
                meaning: line("meaning")?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(ReleaseRolesError::StatementsUnverifiable)?;
    approvals.sort();
    Ok(approvals)
}

/// Refuses an approval of a required role whose meaning the protected base does
/// not list, when its meanings file names role meanings. Only the command that
/// issues on the result judges.
#[implements("FR-067-AC-20", "FR-067-AC-21")]
fn judge_meanings(request: &Request, satisfied: &Satisfied) -> Result<(), ReleaseRolesError> {
    let address = format!("{}:{MEANINGS_PATH}", satisfied.base_commit);
    let file = release_host::committed_meanings_file(&request.repository, &address)
        .map_err(|()| ReleaseRolesError::MeaningsInvalid)?;
    let Some(roles) = file.and_then(|file| file.roles) else {
        return Ok(());
    };
    for role in &satisfied.required_roles {
        let listed = roles
            .get(role)
            .ok_or_else(|| ReleaseRolesError::MeaningsMissing(role.clone()))?;
        if let Some(refused) = satisfied
            .approvals
            .iter()
            .find(|approval| approval.role == *role && !listed.approve(&[&approval.meaning]))
        {
            return Err(ReleaseRolesError::MeaningNotApproving {
                role: role.clone(),
                approver: refused.approver.clone(),
                meaning: refused.meaning.clone(),
            });
        }
    }
    Ok(())
}

struct ProtectedPolicy {
    policy_source: ProtectedPolicySource,
    role_policy: RolePolicy,
    private_store_destination: Option<String>,
    record_publisher: (String, String, String),
    statement_signer: engineering_assurance::attestation_signing::WorkflowIdentityPolicy,
    transparency: TransparencyRequirement,
}

struct ProtectedPolicySource {
    workflow_identities: Vec<u8>,
}

impl engineering_assurance::record_sink::config::PolicySource for ProtectedPolicySource {
    fn base_branch_protected(&self) -> Option<bool> {
        Some(true)
    }

    fn read_from_base_branch(&self, path: &str) -> Option<Vec<u8>> {
        (path == ".engineering-assurance/workflow-identities.json")
            .then(|| self.workflow_identities.clone())
    }
}

/// The sink the repository's protected base branch configures.
fn protected_sink(
    request: &Request,
    base: &receipt_host::ProtectedBase,
) -> Result<SinkSelection, ReleaseRolesError> {
    let sink_bytes = receipt_host::git_show_base_file(
        &request.repository,
        &base.commit,
        ".engineering-assurance/sinks.json",
    )
    .map_err(|()| ReleaseRolesError::Policy)?;
    let sink_config = SinkConfig::parse(&sink_bytes).map_err(|_| ReleaseRolesError::Policy)?;
    let visibility = if base.private {
        Visibility::Private
    } else {
        Visibility::Public
    };
    resolve_sink_for_repository(Some(&sink_config), visibility, &request.github_repository)
        .map_err(|_| ReleaseRolesError::Policy)
}

fn protected_policy(
    request: &Request,
    base: &receipt_host::ProtectedBase,
    sink_selection: &SinkSelection,
) -> Result<ProtectedPolicy, ReleaseRolesError> {
    let (base_commit, transparency) = (base.commit.clone(), base.transparency);
    let identities = receipt_host::git_show_base_file(
        &request.repository,
        &base_commit,
        ".engineering-assurance/workflow-identities.json",
    )
    .map_err(|()| ReleaseRolesError::Policy)?;
    let identity_document =
        WorkflowIdentityDocument::parse(&identities).map_err(|_| ReleaseRolesError::Policy)?;
    let role_bytes = receipt_host::git_show_base_file(
        &request.repository,
        &base_commit,
        ".engineering-assurance/approval-policy.json",
    )
    .map_err(|()| ReleaseRolesError::Policy)?;
    if role_bytes.len() > MAX_POLICY_BYTES {
        return Err(ReleaseRolesError::Policy);
    }
    let role_policy = parse_policy(&role_bytes).map_err(|_| ReleaseRolesError::Policy)?;
    let record_publisher = identity_document
        .sole_signer_identity(WorkflowRole::RecordPublisher)
        .ok_or(ReleaseRolesError::Policy)?;
    let (statement_repository, statement_path, statement_ref) = identity_document
        .sole_signer_identity(WorkflowRole::StatementWriter)
        .ok_or(ReleaseRolesError::Policy)?;
    let statement_signer = identity_document
        .signer_policy(
            WorkflowRole::StatementWriter,
            &statement_repository,
            &statement_path,
            &statement_ref,
            transparency,
        )
        .ok_or(ReleaseRolesError::Policy)?;
    Ok(ProtectedPolicy {
        policy_source: ProtectedPolicySource {
            workflow_identities: identities,
        },
        role_policy,
        private_store_destination: sink_selection.private_store_destination.clone(),
        record_publisher,
        statement_signer,
        transparency,
    })
}

fn merged_pull_request_for_commit(
    request: &Request,
    gh: &OsStr,
) -> Result<String, ReleaseRolesError> {
    let rows = receipt_host::gh_api_json_with(
        gh,
        &format!(
            "repos/{}/commits/{}/pulls?per_page=100",
            request.github_repository, request.commit
        ),
    )
    .map_err(|()| ReleaseRolesError::SourceUnavailable)?;
    select_merged_pull_request(&rows, &request.github_repository, &request.commit)
}

/// Select the one source-reported merged pull request whose merge result is
/// exactly the tag's peeled commit. Head commits and non-tip rebases do not
/// establish that binding.
#[implements("FR-067-AC-6", "FR-067-AC-8")]
fn select_merged_pull_request(
    rows: &Value,
    repository: &str,
    commit: &str,
) -> Result<String, ReleaseRolesError> {
    let rows = rows
        .as_array()
        .ok_or(ReleaseRolesError::SourceUnavailable)?;
    if rows.len() >= 100 {
        return Err(ReleaseRolesError::SourceUnavailable);
    }
    let mut matches = rows.iter().filter(|pull_request| {
        pull_request.get("merge_commit_sha").and_then(Value::as_str) == Some(commit)
            && pull_request
                .get("merged_at")
                .is_some_and(|value| !value.is_null())
    });
    let number = matches
        .next()
        .and_then(|pull_request| pull_request.get("number"))
        .and_then(Value::as_u64)
        .ok_or(ReleaseRolesError::NoPullRequest)?;
    if matches.next().is_some() {
        return Err(ReleaseRolesError::SourceUnavailable);
    }
    Ok(format!("{repository}#{number}"))
}

#[implements("FR-067-AC-5")]
fn statement_failure(
    status: ApprovalStatementStatus,
    reason: Option<engineering_assurance::approval_statement::ApprovalStatementReason>,
) -> Option<ReleaseRolesError> {
    match (status, reason) {
        (ApprovalStatementStatus::Verified, _) => None,
        (
            ApprovalStatementStatus::Unverifiable,
            Some(engineering_assurance::approval_statement::ApprovalStatementReason::StatementsNotRetained),
        ) => Some(ReleaseRolesError::StatementsPending),
        _ => Some(ReleaseRolesError::StatementsUnverifiable),
    }
}

#[implements("FR-067-AC-4")]
fn role_failure(verdict: &GateResult) -> Option<ReleaseRolesError> {
    if verdict.status == GateStatus::Unavailable {
        return Some(ReleaseRolesError::SourceUnavailable);
    }
    if verdict.error == Some(GateErrorCode::ApprovalRoleUnstaffed) {
        let role = verdict
            .missing
            .first()
            .map_or_else(|| "unknown".to_owned(), |missing| missing.role.clone());
        return Some(ReleaseRolesError::RoleUnstaffed(role));
    }
    if verdict.status != GateStatus::Satisfied {
        let missing = verdict
            .missing
            .iter()
            .map(|missing| missing.role.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Some(ReleaseRolesError::RolesUnsatisfied(missing));
    }
    None
}

fn validate_request(request: &Request) -> Result<(), ReleaseRolesError> {
    if request.protocol != REQUEST_PROTOCOL
        || !request.repository.is_absolute()
        || !request.repository.is_dir()
        || !receipt_host::valid_github_repository(&request.github_repository)
        || !receipt_host::valid_branch(&request.base_branch)
        || request.tag.is_empty()
        || request.tag.len() > 256
        || request.tag.starts_with('-')
        || request.tag.contains(['\n', '\r', '\0'])
        || !receipt_host::is_full_object_id(&request.commit)
    {
        return Err(ReleaseRolesError::Request);
    }
    Ok(())
}

fn encode_result(outcome: RoleOutcome, commit: String) -> Result<Vec<u8>, ReleaseRolesError> {
    let (status, pull_request, approvals) = match outcome {
        RoleOutcome::Satisfied(found) => ("satisfied", Some(found.pull_request), found.approvals),
        RoleOutcome::NotRetained => ("not_retained", None, Vec::new()),
    };
    let mut bytes = serde_json::to_vec(&ResultLine {
        protocol: RESULT_PROTOCOL,
        status,
        pull_request,
        commit,
        missing_roles: Vec::new(),
        approvals,
    })
    .map_err(|_| ReleaseRolesError::Encoding)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engineering_assurance::approval_gate::{Assignment, MissingReason, MissingRole};
    use ix_trace_rs::trace;

    const RELEASE_COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn pull_request(merge_commit: &str, head: &str) -> Value {
        serde_json::json!({
            "number": 27,
            "merged_at": "2026-11-27T00:00:00Z",
            "merge_commit_sha": merge_commit,
            "head": {"sha": head}
        })
    }

    #[trace("FR-067-AC-6", "FR-067-AC-8")]
    #[test]
    fn release_role_lookup_requires_one_exact_merged_commit() {
        let matching = pull_request(RELEASE_COMMIT, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(
            select_merged_pull_request(
                &serde_json::json!([matching]),
                "fictional/product",
                RELEASE_COMMIT,
            )
            .expect("exact merge result resolves"),
            "fictional/product#27"
        );

        let head_only = pull_request("cccccccccccccccccccccccccccccccccccccccc", RELEASE_COMMIT);
        assert!(matches!(
            select_merged_pull_request(
                &serde_json::json!([head_only]),
                "fictional/product",
                RELEASE_COMMIT,
            ),
            Err(ReleaseRolesError::NoPullRequest)
        ));
        assert!(matches!(
            select_merged_pull_request(&serde_json::json!([]), "fictional/product", RELEASE_COMMIT),
            Err(ReleaseRolesError::NoPullRequest)
        ));
    }

    #[trace("FR-067-AC-4")]
    #[test]
    fn role_policy_failure_names_missing_or_unstaffed_roles() {
        let missing = GateResult {
            protocol: engineering_assurance::approval_gate::RESULT_PROTOCOL,
            status: GateStatus::Unsatisfied,
            required_roles: vec!["security".to_owned(), "owner".to_owned()],
            assignments: vec![Assignment {
                role: "owner".to_owned(),
                individual: "alice".to_owned(),
                account: engineering_assurance::approval_gate::AccountRef {
                    source: "github".to_owned(),
                    id: "1".to_owned(),
                },
            }],
            missing: vec![MissingRole {
                role: "security".to_owned(),
                reason: MissingReason::NoApproval,
            }],
            error: None,
            unavailable_accounts: vec![],
        };
        assert!(matches!(
            role_failure(&missing),
            Some(ReleaseRolesError::RolesUnsatisfied(roles)) if roles == "security"
        ));

        let unstaffed = GateResult {
            error: Some(GateErrorCode::ApprovalRoleUnstaffed),
            ..missing
        };
        assert!(matches!(
            role_failure(&unstaffed),
            Some(ReleaseRolesError::RoleUnstaffed(role)) if role == "security"
        ));
    }

    #[trace("FR-067-AC-5")]
    #[test]
    fn no_retained_statements_is_retryable_but_other_unverifiable_results_are_not_pending() {
        use engineering_assurance::approval_statement::ApprovalStatementReason;

        assert!(matches!(
            statement_failure(
                ApprovalStatementStatus::Unverifiable,
                Some(ApprovalStatementReason::StatementsNotRetained),
            ),
            Some(ReleaseRolesError::StatementsPending)
        ));
        assert!(matches!(
            statement_failure(
                ApprovalStatementStatus::Unverifiable,
                Some(ApprovalStatementReason::InputUnreadable),
            ),
            Some(ReleaseRolesError::StatementsUnverifiable)
        ));
        assert!(statement_failure(ApprovalStatementStatus::Verified, None).is_none());
    }
}
