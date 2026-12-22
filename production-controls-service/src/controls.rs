// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Private production deployment and access review evidence (FR-106).
//!
//! The caller supplies authenticated source facts and a resolved governance
//! snapshot. This module links and evaluates those facts without I/O.

use std::collections::{BTreeMap, BTreeSet};

use ix_trace_rs::implements;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::approval_result::ValidatedApproval;
use engineering_assurance::approval_gate::{AccountRef, AccountType};
use engineering_assurance::approval_tag::{compose_message, is_trailer_record_value};
use engineering_assurance::release_history::{is_commit_hash, is_tag_name};

/// Meaning the system owner signs when confirming an access review.
pub const ACCESS_REVIEW_MEANING: &str = "Access review confirmed";

/// A refusal of malformed or inconsistent control inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum ControlError {
    /// The governance snapshot does not describe an unambiguous policy.
    #[error("invalid governance snapshot")]
    Governance,
    /// The event is incomplete, unsuccessful or outside production.
    #[error("invalid or non-production deployment event")]
    Event,
    /// The release or change inventory cannot be joined to the event.
    #[error("release inventory does not match deployment or is incomplete")]
    Release,
    /// The review is incomplete, inconsistent or out of sequence.
    #[error("invalid access review")]
    Review,
    /// The stated owner is not authorized to review this system.
    #[error("access review owner is not authorized")]
    Owner,
    /// The review could not be canonically serialized.
    #[error("control evidence encoding failed")]
    Encoding,
}

fn text(value: &str) -> bool {
    !value.is_empty() && value.trim() == value && !value.chars().any(char::is_control)
}

fn reference(value: &str) -> bool {
    value.strip_prefix("ix://").is_some_and(|id| {
        id.split('/').count() >= 3
            && id.split('/').all(|part| !part.is_empty())
            && !id.chars().any(char::is_whitespace)
            && text(id)
    })
}

fn instant(value: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339).ok()
}

/// The four organization-specific role references used to assess these controls.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Roles {
    /// The role required to author a change.
    pub author: String,
    /// The role required to approve a change.
    pub approver: String,
    /// The role required to deploy a release.
    pub deployer: String,
    /// The role responsible for periodic system access reviews.
    pub system_owner: String,
}

/// A resolved governance principal's classification.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    /// A human person.
    Person,
    /// An automated agent.
    Agent,
    /// A service account.
    Service,
    /// An unclassified principal.
    Unknown,
}

/// A principal and its stable account aliases, resolved by the caller.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Principal {
    /// Governance principal reference.
    pub id: String,
    /// Kind declared by the governance object.
    pub kind: PrincipalKind,
    /// Stable identities from the respective source systems.
    pub accounts: Vec<AccountRef>,
}

/// A resolved governance role assignment. References are the targets of the
/// corresponding governance declaration relationships.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoleAssignment {
    /// Reference to the originating `role_assignment` declaration.
    pub id: String,
    /// Target of `assigned_principal`.
    pub assigned_principal: String,
    /// Target of `assigned_role`.
    pub assigned_role: String,
    /// Target of `applies_to_scope`.
    pub applies_to_scope: String,
    /// Inclusive validity start in RFC 3339 form.
    pub start: String,
    /// Exclusive validity end, when one is declared.
    pub end: Option<String>,
}

/// Private policy projection of validated governance declarations and identity
/// bindings. The snapshot is bound to a caller-selected system and scope.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Governance {
    /// Immutable reference to the source snapshot.
    pub source: String,
    /// System covered by the control.
    pub system: String,
    /// Organization or team reference used for assignment scope.
    pub scope: String,
    /// Role references for the duties.
    pub roles: Roles,
    /// Governance principals and their account bindings.
    pub principals: Vec<Principal>,
    /// Resolved role assignments.
    pub assignments: Vec<RoleAssignment>,
}

struct Policy<'a> {
    governance: &'a Governance,
    principals: BTreeMap<&'a str, &'a Principal>,
    accounts: BTreeMap<&'a AccountRef, &'a Principal>,
}

impl<'a> Policy<'a> {
    #[implements("FR-106-AC-3", "FR-106-AC-4")]
    fn new(governance: &'a Governance) -> Result<Self, ControlError> {
        let roles = [
            &governance.roles.author,
            &governance.roles.approver,
            &governance.roles.deployer,
            &governance.roles.system_owner,
        ];
        if !text(&governance.source)
            || !reference(&governance.system)
            || !reference(&governance.scope)
            || !roles.iter().all(|role| reference(role))
            || roles.into_iter().collect::<BTreeSet<_>>().len() != roles.len()
        {
            return Err(ControlError::Governance);
        }
        let mut principals = BTreeMap::new();
        let mut accounts = BTreeMap::new();
        for principal in &governance.principals {
            if !reference(&principal.id)
                || principals
                    .insert(principal.id.as_str(), principal)
                    .is_some()
            {
                return Err(ControlError::Governance);
            }
            for account in &principal.accounts {
                if !text(&account.source)
                    || !text(&account.id)
                    || accounts.insert(account, principal).is_some()
                {
                    return Err(ControlError::Governance);
                }
            }
        }
        let mut assignment_ids = BTreeSet::new();
        for assignment in &governance.assignments {
            let start = instant(&assignment.start).ok_or(ControlError::Governance)?;
            if !reference(&assignment.id)
                || !assignment_ids.insert(&assignment.id)
                || !principals.contains_key(assignment.assigned_principal.as_str())
                || !reference(&assignment.assigned_role)
                || !reference(&assignment.applies_to_scope)
                || assignment
                    .end
                    .as_ref()
                    .is_some_and(|end| instant(end).is_none_or(|end| end <= start))
            {
                return Err(ControlError::Governance);
            }
        }
        Ok(Self {
            governance,
            principals,
            accounts,
        })
    }

    fn authorized(&self, principal: &str, role: &str, at: OffsetDateTime) -> bool {
        self.governance.assignments.iter().any(|assignment| {
            assignment.assigned_principal == principal
                && assignment.assigned_role == role
                && assignment.applies_to_scope == self.governance.scope
                && instant(&assignment.start).is_some_and(|start| start <= at)
                && assignment
                    .end
                    .as_ref()
                    .is_none_or(|end| instant(end).is_some_and(|end| at < end))
        })
    }

    fn resolve(&self, account: &AccountRef) -> Option<&'a Principal> {
        self.accounts.get(account).copied()
    }

    fn owner(&self, principal: &str, at: OffsetDateTime) -> bool {
        self.principals
            .get(principal)
            .is_some_and(|owner| owner.kind == PrincipalKind::Person)
            && self.authorized(principal, &self.governance.roles.system_owner, at)
    }
}

/// A source-neutral actor assertion from an upstream change or approval source.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActorEvent {
    /// Stable account identifier in the source's namespace.
    pub account: AccountRef,
    /// Classification reported by the source.
    pub account_type: AccountType,
    /// Source event reference for audit and reproduction.
    pub source_reference: String,
    /// Time of the source event.
    pub at: String,
}

fn actor_time(actor: &ActorEvent) -> Option<OffsetDateTime> {
    if !text(&actor.account.source) || !text(&actor.account.id) || !text(&actor.source_reference) {
        return None;
    }
    instant(&actor.at)
}

/// A complete released change and the actors asserted by its sources.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// Stable record or change identifier.
    pub id: String,
    /// Author event from the change source.
    pub author: ActorEvent,
    /// Verified approval events from the approval source.
    pub approvers: Vec<ActorEvent>,
}

/// Identity and complete change inventory of one verified release.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseInventory {
    /// Source repository (`owner/name`).
    pub repository: String,
    /// Release tag without `refs/tags/`.
    pub tag: String,
    /// Full commit id of the deployed release.
    pub commit: String,
    /// Reference to verified release evidence.
    pub evidence: String,
    /// Changes included in the release.
    pub changes: Vec<Change>,
}

/// Input for the production deployment evidence command.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeploymentRequest {
    /// The exact request protocol.
    pub protocol: String,
    /// Native GitHub `deployment_status` event payload.
    pub event: Value,
    /// Exact production environment names configured by the caller.
    pub production_environments: Vec<String>,
    /// Release evidence and change inventory to join to the event.
    pub release: ReleaseInventory,
    /// The governance policy applicable to this system.
    pub governance: Governance,
}

/// Facts extracted from the successful deployment event.
#[derive(Clone, Debug, Serialize)]
pub struct Deployment {
    /// Repository identity.
    pub repository: String,
    /// GitHub deployment id.
    pub deployment_id: u64,
    /// GitHub deployment status id.
    pub status_id: u64,
    /// Release tag, normalized by removing `refs/tags/` if present.
    pub tag: String,
    /// Exact commit id declared by the deployment.
    pub commit: String,
    /// Production environment from the event.
    pub environment: String,
    /// Deployment creator, with the creation time and source event reference.
    pub deployer: ActorEvent,
    /// Success status creation time.
    pub completed_at: String,
}

fn string_at<'a>(value: &'a Value, pointer: &str) -> Result<&'a str, ControlError> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|value| text(value))
        .ok_or(ControlError::Event)
}

fn positive_id(value: &Value, pointer: &str) -> Result<u64, ControlError> {
    value
        .pointer(pointer)
        .and_then(Value::as_u64)
        // The evidence is encoded as canonical JSON, whose numbers must be
        // representable without a loss of integer precision.
        .filter(|id| (1..=9_007_199_254_740_991).contains(id))
        .ok_or(ControlError::Event)
}

#[implements("FR-106-AC-1")]
fn deployment(request: &DeploymentRequest) -> Result<Deployment, ControlError> {
    let event = &request.event;
    if string_at(event, "/deployment_status/state")? != "success" {
        return Err(ControlError::Event);
    }
    let repository = string_at(event, "/repository/full_name")?;
    if engineering_assurance::record_sink::form::Reference::repo(repository).is_err() {
        return Err(ControlError::Event);
    }
    let environment = string_at(event, "/deployment_status/environment")?;
    if string_at(event, "/deployment/environment")? != environment
        || !request
            .production_environments
            .iter()
            .any(|name| name == environment)
    {
        return Err(ControlError::Event);
    }
    let supplied_ref = string_at(event, "/deployment/ref")?;
    let tag = supplied_ref
        .strip_prefix("refs/tags/")
        .unwrap_or(supplied_ref);
    let commit = string_at(event, "/deployment/sha")?;
    if !is_tag_name(tag) || !is_commit_hash(commit) {
        return Err(ControlError::Event);
    }
    let deployment_id = positive_id(event, "/deployment/id")?;
    let status_id = positive_id(event, "/deployment_status/id")?;
    let created_at = string_at(event, "/deployment/created_at")?;
    let completed_at = string_at(event, "/deployment_status/created_at")?;
    let created = instant(created_at).ok_or(ControlError::Event)?;
    let completed = instant(completed_at).ok_or(ControlError::Event)?;
    if created > completed {
        return Err(ControlError::Event);
    }
    let account_type = match string_at(event, "/deployment/creator/type")? {
        "User" => AccountType::Human,
        "Bot" => AccountType::BotOrApp,
        _ => AccountType::Unknown,
    };
    let actor = ActorEvent {
        account: AccountRef {
            source: "github".into(),
            id: positive_id(event, "/deployment/creator/id")?.to_string(),
        },
        account_type,
        source_reference: format!("github:{repository}:deployment:{deployment_id}"),
        at: created_at.to_owned(),
    };
    Ok(Deployment {
        repository: repository.to_owned(),
        deployment_id,
        status_id,
        tag: tag.to_owned(),
        commit: commit.to_owned(),
        environment: environment.to_owned(),
        deployer: actor,
        completed_at: completed_at.to_owned(),
    })
}

/// One duty in the production control.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Duty {
    /// Change author.
    Author,
    /// Change approver.
    Approver,
    /// Release deployer.
    Deployer,
}

/// Why a change failed the segregation control.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Exception {
    /// The change has no verified approval.
    MissingApproval,
    /// The actor did not resolve to a governance principal.
    UnknownPrincipal,
    /// The actor was not established as a person.
    NonPerson,
    /// No active assignment authorizes that person for that duty.
    Unauthorized,
    /// The same person performed two different duties.
    OverlappingDuties,
}

/// One identified exception and the relevant duty and actor.
#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    /// The failing control condition.
    pub reason: Exception,
    /// The affected duty.
    pub duty: Duty,
    /// The other duty, for overlap findings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_duty: Option<Duty>,
    /// The implicated principal, when resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub principal: Option<String>,
    /// Source identity, when one is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountRef>,
    #[serde(skip)]
    occurrence: Option<ActorOccurrence>,
}

impl Finding {
    /// Returns the actor event for this finding from the assessed change and deployment.
    #[must_use]
    pub fn source_event<'a>(
        &self,
        change: &'a Change,
        deployment: &'a Deployment,
    ) -> Option<&'a ActorEvent> {
        match self.occurrence? {
            ActorOccurrence::Author => Some(&change.author),
            ActorOccurrence::Approver(index) => change.approvers.get(index),
            ActorOccurrence::Deployer => Some(&deployment.deployer),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ActorOccurrence {
    Author,
    Approver(usize),
    Deployer,
}

impl ActorOccurrence {
    const fn duty(self) -> Duty {
        match self {
            Self::Author => Duty::Author,
            Self::Approver(_) => Duty::Approver,
            Self::Deployer => Duty::Deployer,
        }
    }
}

struct CheckedActor<'a> {
    source: &'a ActorEvent,
    occurrence: ActorOccurrence,
    principal: Option<&'a Principal>,
}

fn finding(reason: Exception, actor: &CheckedActor<'_>, other_duty: Option<Duty>) -> Finding {
    Finding {
        reason,
        duty: actor.occurrence.duty(),
        other_duty,
        principal: actor.principal.map(|principal| principal.id.clone()),
        account: Some(actor.source.account.clone()),
        occurrence: Some(actor.occurrence),
    }
}

#[implements("FR-106-AC-3")]
fn check_actor<'a>(
    policy: &Policy<'a>,
    actor: &'a ActorEvent,
    occurrence: ActorOccurrence,
    at: OffsetDateTime,
    findings: &mut Vec<Finding>,
) -> CheckedActor<'a> {
    let checked = CheckedActor {
        source: actor,
        occurrence,
        principal: policy.resolve(&actor.account),
    };
    if actor.account_type != AccountType::Human
        || checked
            .principal
            .is_some_and(|p| p.kind != PrincipalKind::Person)
    {
        findings.push(finding(Exception::NonPerson, &checked, None));
    }
    if let Some(principal) = checked.principal {
        let role = match occurrence.duty() {
            Duty::Author => &policy.governance.roles.author,
            Duty::Approver => &policy.governance.roles.approver,
            Duty::Deployer => &policy.governance.roles.deployer,
        };
        if !policy.authorized(&principal.id, role, at) {
            findings.push(finding(Exception::Unauthorized, &checked, None));
        }
    } else {
        findings.push(finding(Exception::UnknownPrincipal, &checked, None));
    }
    checked
}

#[implements("FR-106-AC-2")]
fn compare(left: &CheckedActor<'_>, right: &CheckedActor<'_>, findings: &mut Vec<Finding>) {
    if left
        .principal
        .zip(right.principal)
        .is_some_and(|(a, b)| a.id == b.id)
    {
        findings.push(finding(
            Exception::OverlappingDuties,
            left,
            Some(right.occurrence.duty()),
        ));
    }
}

/// Result for a single released change.
#[derive(Clone, Debug, Serialize)]
pub struct ChangeResult {
    /// Stable change id.
    pub id: String,
    /// Whether every check for this change satisfied the policy.
    pub satisfied: bool,
    /// Every identified exception for this change.
    pub findings: Vec<Finding>,
}

/// A private deployment record and per-change segregation results.
#[derive(Debug, Serialize)]
pub struct DeploymentEvidence<'a> {
    /// Protocol identifying this evidence document.
    pub protocol: &'static str,
    /// Actual event facts.
    pub deployment: Deployment,
    /// Matched released changes and source actor facts.
    pub release: &'a ReleaseInventory,
    /// The governance snapshot used for the decision.
    pub governance: &'a Governance,
    /// Overall segregation result.
    pub satisfied: bool,
    /// Per-change results, in inventory order.
    pub changes: Vec<ChangeResult>,
}

/// Links a deployment to its release and checks each change independently.
///
/// # Errors
/// Returns a typed refusal when the input facts are invalid or incomplete.
#[implements("FR-106-AC-1", "FR-106-AC-2", "FR-106-AC-3")]
pub fn assess_deployment(
    request: &DeploymentRequest,
) -> Result<DeploymentEvidence<'_>, ControlError> {
    let policy = Policy::new(&request.governance)?;
    let deployment = deployment(request)?;
    let release = &request.release;
    if request.protocol != "engineering-assurance.controls-deploy-request/v1"
        || deployment.repository != release.repository
        || deployment.tag != release.tag
        || deployment.commit != release.commit
        || !text(&release.evidence)
        || release.changes.is_empty()
    {
        return Err(ControlError::Release);
    }
    let deploy_time = actor_time(&deployment.deployer).ok_or(ControlError::Event)?;
    let mut changes = Vec::new();
    let mut ids = BTreeSet::new();
    for change in &release.changes {
        if !text(&change.id) || !ids.insert(&change.id) {
            return Err(ControlError::Release);
        }
        let author_time = actor_time(&change.author)
            .filter(|at| *at <= deploy_time)
            .ok_or(ControlError::Release)?;
        let mut findings = Vec::new();
        let author = check_actor(
            &policy,
            &change.author,
            ActorOccurrence::Author,
            author_time,
            &mut findings,
        );
        let deployer = check_actor(
            &policy,
            &deployment.deployer,
            ActorOccurrence::Deployer,
            deploy_time,
            &mut findings,
        );
        compare(&author, &deployer, &mut findings);
        if change.approvers.is_empty() {
            findings.push(Finding {
                reason: Exception::MissingApproval,
                duty: Duty::Approver,
                other_duty: None,
                principal: None,
                account: None,
                occurrence: None,
            });
        }
        for (index, approval) in change.approvers.iter().enumerate() {
            let at = actor_time(approval)
                .filter(|at| author_time <= *at && *at <= deploy_time)
                .ok_or(ControlError::Release)?;
            let approver = check_actor(
                &policy,
                approval,
                ActorOccurrence::Approver(index),
                at,
                &mut findings,
            );
            compare(&author, &approver, &mut findings);
            compare(&approver, &deployer, &mut findings);
        }
        changes.push(ChangeResult {
            id: change.id.clone(),
            satisfied: findings.is_empty(),
            findings,
        });
    }
    Ok(DeploymentEvidence {
        protocol: "engineering-assurance.production-deployment/v1",
        deployment,
        release,
        governance: &request.governance,
        satisfied: changes.iter().all(|change| change.satisfied),
        changes,
    })
}

/// Decision for one reviewed permission. An open removal stays visible until
/// its completion evidence is recorded.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
pub enum AccessDecision {
    /// The system owner confirms this permission is still needed.
    Retain,
    /// The owner requires removal, but it is not yet complete.
    RemoveOpen,
    /// The permission was removed and the source evidence is retained.
    RemoveCompleted {
        /// When the permission was removed.
        removed_at: String,
        /// Reference to removal evidence in the relevant access system.
        evidence: String,
    },
}

/// One permission in an inventory, including the owner's decision.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccessEntry {
    /// Governance principal who holds or held access.
    pub principal: String,
    /// Stable permission/account/grant identifier in the access source.
    pub permission: String,
    /// Description or source reference of that permission.
    pub description: String,
    /// The review decision.
    pub decision: AccessDecision,
}

/// The three required access inventories. An empty vector is an explicit
/// statement that no permissions are present in that area.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccessInventories {
    /// Access to change code.
    pub code: Vec<AccessEntry>,
    /// Access to change production.
    pub production: Vec<AccessEntry>,
    /// Access to change data.
    pub data: Vec<AccessEntry>,
}

/// One periodic system-owner review, whose canonical bytes the signature binds.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AccessReview {
    /// The review document protocol.
    pub protocol: String,
    /// Stable id of this review.
    pub id: String,
    /// System reference.
    pub system: String,
    /// Governance principal who conducted the review.
    pub owner: String,
    /// Inclusive period start.
    pub period_start: String,
    /// End of the period covered by the review.
    pub period_end: String,
    /// Instant of the owner's review.
    pub reviewed_at: String,
    /// Date and time the next review is due.
    pub next_due_at: String,
    /// Stable id of the preceding review, when one exists.
    pub previous_review_id: Option<String>,
    /// Access inventories for all three areas.
    pub access: AccessInventories,
}

/// Input for preparing a review or verifying its later signature.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    /// Governance snapshot selected for the review.
    pub governance: Governance,
    /// The unsigned review document.
    pub review: AccessReview,
    /// The preceding review as retained by the caller, when named by the review.
    pub previous: Option<AccessReview>,
}

fn inventories(review: &AccessReview) -> [&[AccessEntry]; 3] {
    [
        &review.access.code,
        &review.access.production,
        &review.access.data,
    ]
}

fn review_dates(
    review: &AccessReview,
) -> Result<(OffsetDateTime, OffsetDateTime, OffsetDateTime), ControlError> {
    let start = instant(&review.period_start).ok_or(ControlError::Review)?;
    let end = instant(&review.period_end).ok_or(ControlError::Review)?;
    let reviewed = instant(&review.reviewed_at).ok_or(ControlError::Review)?;
    let due = instant(&review.next_due_at).ok_or(ControlError::Review)?;
    if start >= end || end > reviewed || reviewed >= due {
        return Err(ControlError::Review);
    }
    Ok((start, end, reviewed))
}

#[implements("FR-106-AC-5")]
fn outstanding_removals(
    previous: &AccessReview,
    current: &AccessReview,
) -> Result<(), ControlError> {
    let previous_reviewed = instant(&previous.reviewed_at).ok_or(ControlError::Review)?;
    for (old_area, new_area) in inventories(previous).into_iter().zip(inventories(current)) {
        for old in old_area
            .iter()
            .filter(|entry| matches!(entry.decision, AccessDecision::RemoveOpen))
        {
            let decision = new_area
                .iter()
                .find(|new| new.principal == old.principal && new.permission == old.permission)
                .map(|new| &new.decision);
            let retained = match decision {
                Some(AccessDecision::RemoveOpen) => true,
                Some(AccessDecision::RemoveCompleted { removed_at, .. }) => {
                    instant(removed_at).is_some_and(|at| at >= previous_reviewed)
                }
                Some(AccessDecision::Retain) | None => false,
            };
            if !retained {
                return Err(ControlError::Review);
            }
        }
    }
    Ok(())
}

fn review_identity(review: &AccessReview) -> bool {
    review.protocol == "engineering-assurance.access-review/v1"
        && is_trailer_record_value(&review.id)
        && text(&review.id)
        && reference(&review.system)
        && reference(&review.owner)
}

/// The prepared review and its signature binding. The review and governance
/// snapshot remain private and are retained by the caller alongside the tag.
#[derive(Debug, Serialize)]
pub struct PreparedReview<'a> {
    /// Protocol of this preparation result.
    pub protocol: &'static str,
    /// Review document to retain and sign.
    pub review: &'a AccessReview,
    /// Policy snapshot against which the owner was checked.
    pub governance: &'a Governance,
    /// Earlier review used for checking open removals.
    pub previous: &'a Option<AccessReview>,
    /// SHA-256 of RFC 8785 canonical review bytes.
    pub digest: String,
    /// Exact FR-041 tag message for the system owner to sign.
    pub tag_message: String,
}

/// Validates a private access review and computes its FR-041 signature binding.
///
/// # Errors
/// Returns a refusal for invalid review inputs or an unauthorized system owner.
#[implements("FR-106-AC-4", "FR-106-AC-5")]
pub fn prepare_review(input: &ReviewInput) -> Result<PreparedReview<'_>, ControlError> {
    let review = &input.review;
    let policy = Policy::new(&input.governance)?;
    let (start, _, reviewed) = review_dates(review)?;
    if !review_identity(review) || review.system != policy.governance.system {
        return Err(ControlError::Review);
    }
    if !policy.owner(&review.owner, reviewed) {
        return Err(ControlError::Owner);
    }
    for area in inventories(review) {
        let mut permissions = BTreeSet::new();
        for entry in area {
            if !policy.principals.contains_key(entry.principal.as_str())
                || !text(&entry.permission)
                || !text(&entry.description)
                || !permissions.insert((&entry.principal, &entry.permission))
            {
                return Err(ControlError::Review);
            }
            if let AccessDecision::RemoveCompleted {
                removed_at,
                evidence,
            } = &entry.decision
                && (!text(evidence) || instant(removed_at).is_none_or(|at| at > reviewed))
            {
                return Err(ControlError::Review);
            }
        }
    }
    match (&review.previous_review_id, &input.previous) {
        (None, None) => {}
        (Some(id), Some(previous))
            if id == &previous.id
                && id != &review.id
                && previous.system == review.system
                && review_identity(previous) =>
        {
            let (_, previous_end, previous_reviewed) = review_dates(previous)?;
            if previous_end != start || previous_reviewed >= reviewed {
                return Err(ControlError::Review);
            }
            outstanding_removals(previous, review)?;
        }
        _ => return Err(ControlError::Review),
    }
    let bytes = serde_json_canonicalizer::to_vec(review).map_err(|_| ControlError::Encoding)?;
    let digest = format!("sha256:{:x}", Sha256::digest(bytes));
    let tag_message = compose_message(&review.id, &digest, ACCESS_REVIEW_MEANING, None);
    Ok(PreparedReview {
        protocol: "engineering-assurance.access-review-prepared/v1",
        review,
        governance: &input.governance,
        previous: &input.previous,
        digest,
        tag_message,
    })
}

/// Checks the verified FR-041 result against the owner, exact review binding,
/// approval meaning and review time. Only use a freshly delegated verifier
/// result from the consumer's own trust inputs.
#[must_use]
#[implements("FR-106-AC-6")]
pub fn review_signature_matches(
    input: &ReviewInput,
    prepared: &PreparedReview<'_>,
    approval: &ValidatedApproval,
) -> bool {
    let approval = approval.as_value();
    let Some(signed) = approval
        .get("signed_at")
        .and_then(Value::as_str)
        .and_then(instant)
    else {
        return false;
    };
    approval.get("protocol").and_then(Value::as_str)
        == Some("engineering-assurance.approval-verify-result/v1")
        && approval.get("status").and_then(Value::as_str) == Some("approved")
        && approval.get("record_id").and_then(Value::as_str) == Some(prepared.review.id.as_str())
        && approval.get("record_digest").and_then(Value::as_str) == Some(prepared.digest.as_str())
        && approval.get("approver").and_then(Value::as_str) == Some(prepared.review.owner.as_str())
        && approval
            .get("meaning")
            .and_then(Value::as_array)
            .is_some_and(|meanings| {
                meanings.len() == 1
                    && meanings.first().and_then(Value::as_str) == Some(ACCESS_REVIEW_MEANING)
            })
        && approval
            .get("tag_object_id")
            .and_then(Value::as_str)
            .is_some_and(is_commit_hash)
        && instant(&prepared.review.reviewed_at).is_some_and(|reviewed| signed >= reviewed)
        && Policy::new(&input.governance)
            .is_ok_and(|policy| policy.owner(&prepared.review.owner, signed))
}
